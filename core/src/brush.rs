use crate::brush_preset::{BrushId, BrushPreset};

/// Tool kinds supported by the engine. Numeric values match the Android
/// ConiPainterJNI toolType contract: 0=BRUSH, 1=ERASER, 2=EYEDROPPER,
/// 3=FLOOD_FILL, 4=BLENDER.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Tool {
    Brush = 0,
    Eraser = 1,
    Eyedropper = 2,
    FloodFill = 3,
    Blender = 4,
}

impl Tool {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Tool::Eraser,
            2 => Tool::Eyedropper,
            3 => Tool::FloodFill,
            4 => Tool::Blender,
            _ => Tool::Brush,
        }
    }

    #[inline]
    pub fn as_u8(self) -> u8 {
        self as u8
    }

    /// Default brush preset used by the legacy begin_stroke() entry point.
    #[inline]
    pub fn default_preset(self) -> BrushPreset {
        match self {
            Tool::Brush | Tool::Eyedropper | Tool::FloodFill | Tool::Blender => {
                *BrushId::HardRound.preset()
            }
            Tool::Eraser => *BrushId::HardEraser.preset(),
        }
    }
}

/// GLSL-compatible `smoothstep(edge0, edge1, x)`.
#[inline]
pub fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() <= f32::EPSILON {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Shared radial hardness falloff used by both the CPU rasterizers and the
/// GPU `InstancedDabBatcher` fragment shader:
/// `falloff = 1.0 - smoothstep(hardness * 0.98, 1.0, d)` with `d` normalized
/// ellipse distance (0 at the dab centre, 1 at the outer tip edge).
#[inline]
pub fn dab_falloff(d: f32, hardness: f32) -> f32 {
    if !(d < 1.0) {
        return 0.0;
    }
    if d <= 0.0 {
        return 1.0;
    }
    let inner = (hardness.clamp(0.0, 1.0) * 0.98).min(0.98);
    (1.0 - smoothstep_f32(inner, 1.0, d)).clamp(0.0, 1.0)
}

/// Enforces the premultiplied RGBA invariant `r <= a && g <= a && b <= a`
/// after 8-bit rounding. Used by every rasterizer tile write.
#[inline]
pub fn clamp_premul_pixel(p: &mut [u8]) {
    if p.len() < 4 {
        return;
    }
    let a = p[3];
    p[0] = p[0].min(a);
    p[1] = p[1].min(a);
    p[2] = p[2].min(a);
}

/// Premultiplied Porter-Duff SourceOver for 8-bit tile pixels.
#[inline]
pub fn source_over_premul_pixel(
    dst: &mut [u8],
    sr: f32,
    sg: f32,
    sb: f32,
    sa: f32,
) {
    if dst.len() < 4 {
        return;
    }
    let inv = 1.0 - sa;
    let a = (255.0 * sa + dst[3] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
    dst[0] = (sr * sa + dst[0] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
    dst[1] = (sg * sa + dst[1] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
    dst[2] = (sb * sa + dst[2] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
    dst[3] = a;
    clamp_premul_pixel(dst);
}

/// One raw input sample in canvas coordinates.
#[derive(Debug, Clone, Copy)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// A stamped brush dab in canvas coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Dab {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub pressure: f32,
    /// v0.5 stylus tilt (radians from screen normal, 0 = perpendicular).
    pub tilt_rad: f32,
    /// v0.5 ellipse orientation in canvas space (radians from +x).
    pub orientation_rad: f32,
}

/// Legacy v0.2 pressure mapping (kept for API/test compatibility). New
/// strokes always use the selected BrushPreset's own pressure curve.
#[inline]
pub fn pressure_factor(pressure: f32) -> f32 {
    0.2 + 0.8 * pressure.clamp(0.0, 1.0)
}

#[inline]
pub fn diameter_for(base_size: f32, pressure: f32) -> f32 {
    base_size.clamp(1.0, 300.0) * pressure_factor(pressure)
}

#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Incremental Catmull-Rom interpolator that emits dabs at the preset's
/// spacing ratio of the current diameter. Residual arc length is carried
/// across segments so spacing stays even and independent of event rate.
#[derive(Clone)]
pub struct StrokeInterpolator {
    points: Vec<StrokePoint>,
    base_size: f32,
    preset: BrushPreset,
    last_x: f32,
    last_y: f32,
    carry: f32,
    tilt_rad: f32,
    orientation_rad: f32,
}

impl StrokeInterpolator {
    /// Starts a stroke with the legacy default preset (HardRound / HardEraser).
    pub fn new(p0: StrokePoint, base_size: f32) -> (Self, Dab) {
        Self::new_with_preset(p0, base_size, *BrushId::HardRound.preset())
    }

    /// Starts a stroke driven by a v0.3 brush preset.
    pub fn new_with_preset(p0: StrokePoint, base_size: f32, preset: BrushPreset) -> (Self, Dab) {
        Self::new_with_preset_tilt(p0, base_size, preset, 0.0, 0.0)
    }

    /// v0.5: starts a stroke with stylus tilt/orientation for side shading.
    pub fn new_with_preset_tilt(
        p0: StrokePoint,
        base_size: f32,
        preset: BrushPreset,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> (Self, Dab) {
        let base_size = base_size.clamp(1.0, 300.0);
        let tilt_rad = sanitize_tilt(tilt_rad);
        let orientation_rad = sanitize_orientation(orientation_rad);
        let diameter = preset.diameter_for(base_size, p0.pressure);
        let interpolator = Self {
            points: vec![p0],
            base_size,
            preset,
            last_x: p0.x,
            last_y: p0.y,
            carry: 0.0,
            tilt_rad,
            orientation_rad,
        };
        let first = Dab {
            x: p0.x,
            y: p0.y,
            pressure: p0.pressure.clamp(0.0, 1.0),
            radius: (diameter * 0.5).max(0.05),
            tilt_rad,
            orientation_rad,
        };
        (interpolator, first)
    }

    /// Updates the tilt/orientation used by subsequent pushed samples.
    pub fn set_tilt(&mut self, tilt_rad: f32, orientation_rad: f32) {
        self.tilt_rad = sanitize_tilt(tilt_rad);
        self.orientation_rad = sanitize_orientation(orientation_rad);
    }

    pub fn tilt(&self) -> (f32, f32) {
        (self.tilt_rad, self.orientation_rad)
    }

    pub fn last_point(&self) -> StrokePoint {
        *self.points.last().unwrap()
    }

    pub fn sample_count(&self) -> usize {
        self.points.len()
    }

    pub fn preset(&self) -> BrushPreset {
        self.preset
    }

    /// Adds a raw input point and returns all dabs that should be stamped for
    /// the Catmull-Rom segment between the previous point and this one.
    pub fn push_point(&mut self, p: StrokePoint, _base_size: f32) -> Vec<Dab> {
        let n = self.points.len();
        let p1 = self.points[n - 1];
        let p0 = if n >= 2 { self.points[n - 2] } else { p1 };
        let p2 = p;
        let p3 = StrokePoint {
            x: p2.x + (p2.x - p1.x),
            y: p2.y + (p2.y - p1.y),
            pressure: p2.pressure,
        };

        let chord = ((p2.x - p1.x).powi(2) + (p2.y - p1.y).powi(2)).sqrt();
        let mut dabs = Vec::new();
        if chord < 0.01 && (p2.pressure - p1.pressure).abs() < 0.0005 {
            return dabs;
        }

        let base_size = self.base_size;
        let preset = self.preset;
        let min_diameter = preset
            .diameter_for(base_size, p1.pressure.min(p2.pressure))
            .max(0.4);
        let max_step = (min_diameter * 0.04).clamp(0.15, 2.0);
        let steps = ((chord / max_step).ceil() as usize).clamp(1, 512);

        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let x = catmull_rom(p0.x, p1.x, p2.x, p3.x, t);
            let y = catmull_rom(p0.y, p1.y, p2.y, p3.y, t);
            let pressure = lerp(p1.pressure, p2.pressure, t);

            let step_dist = ((x - self.last_x).powi(2) + (y - self.last_y).powi(2)).sqrt();
            self.carry += step_dist;
            self.last_x = x;
            self.last_y = y;

            let diameter = preset.diameter_for(base_size, pressure);
            let spacing = (diameter * preset.spacing_ratio).max(0.35);
            if self.carry >= spacing {
                dabs.push(Dab {
                    x,
                    y,
                    pressure: pressure.clamp(0.0, 1.0),
                    radius: (diameter * 0.5).max(0.05),
                    tilt_rad: self.tilt_rad,
                    orientation_rad: self.orientation_rad,
                });
                self.carry %= spacing;
            }
        }

        self.points.push(p);
        dabs
    }
}

#[inline]
fn sanitize_tilt(tilt_rad: f32) -> f32 {
    if tilt_rad.is_finite() {
        tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_orientation(orientation_rad: f32) -> f32 {
    if orientation_rad.is_finite() {
        orientation_rad.clamp(-std::f32::consts::PI, std::f32::consts::PI)
    } else {
        0.0
    }
}
