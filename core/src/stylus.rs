//! v0.5 tablet & active stylus pipeline (FR-501..FR-504).
//!
//! - packed 240/360 Hz stylus sample frames shared with the JNI bridge
//! - 256-level cubic Bezier pressure response lookup table (O(1), branchless)
//! - tilt-aware side-shading mapping for pencil-like presets
//! - predicted-stroke overlay model (never touches document tiles)
//! - standalone stylus settings persisted outside the project format

use crate::brush_preset::BrushId;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Number of f32 values per sample in the packed JNI FloatArray:
/// screen_x, screen_y, pressure, tilt_rad, orientation_rad, is_predicted.
pub const SAMPLE_STRIDE: usize = 6;
/// v1.0.3 packed layout: legacy 6 fields plus timestamp_ms in milliseconds.
pub const TIMED_SAMPLE_STRIDE: usize = 7;
/// A tilt of 15 degrees or less keeps the regular tip shape.
pub const TILT_THRESHOLD_RAD: f32 = 15.0 * std::f32::consts::PI / 180.0;

/// Raw screen-space stylus sample with true event timing and azimuth before
/// any viewport inverse transform (v1.0.3 FR-1031).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RawStylusSample {
    pub screen_x: f32,
    pub screen_y: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    /// Stylus azimuth angle in screen coordinates (radians).
    pub azimuth_rad: f32,
    pub timestamp_ms: u64,
}

/// Rust mirror of the v0.5 packed stylus sample. Layout matches the JNI
/// FloatArray contract exactly (6 f32 per sample).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StylusSample {
    pub screen_x: f32,
    pub screen_y: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    pub orientation_rad: f32,
    pub is_predicted: bool,
}

impl StylusSample {
    #[inline]
    pub fn sanitize(mut self) -> Self {
        self.screen_x = if self.screen_x.is_finite() { self.screen_x } else { 0.0 };
        self.screen_y = if self.screen_y.is_finite() { self.screen_y } else { 0.0 };
        self.pressure = if self.pressure.is_finite() {
            self.pressure.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.tilt_rad = if self.tilt_rad.is_finite() {
            self.tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
        } else {
            0.0
        };
        self.orientation_rad = if self.orientation_rad.is_finite() {
            self.orientation_rad.clamp(-std::f32::consts::PI, std::f32::consts::PI)
        } else {
            0.0
        };
        self
    }
}

/// Parses a packed FloatArray into validated samples. `sample_count` is
/// clamped to the number of complete 6-float records available so malformed
/// JNI calls can never panic.
pub fn parse_packed_samples(packed: &[f32], sample_count: usize) -> Vec<StylusSample> {
    let available = packed.len() / SAMPLE_STRIDE;
    let count = sample_count.min(available);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let b = i * SAMPLE_STRIDE;
        out.push(
            StylusSample {
                screen_x: packed[b],
                screen_y: packed[b + 1],
                pressure: packed[b + 2],
                tilt_rad: packed[b + 3],
                orientation_rad: packed[b + 4],
                is_predicted: packed[b + 5] >= 0.5,
            }
            .sanitize(),
        );
    }
    out
}

/// Stylus sample paired with its event timestamp (v1.0.3 FR-1031/1032).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedStylusSample {
    pub sample: StylusSample,
    pub timestamp_ms: u64,
}

/// Parses the v1.0.3 packed layout (7 floats per sample, last field is the
/// event timestamp in milliseconds). Real samples with non-monotonic or
/// duplicate timestamps inside the batch are dropped; predicted samples are
/// kept untouched.
pub fn parse_packed_timed_samples(packed: &[f32], sample_count: usize) -> Vec<TimedStylusSample> {
    let available = packed.len() / TIMED_SAMPLE_STRIDE;
    let count = sample_count.min(available);
    let mut out = Vec::with_capacity(count);
    let mut last_real_ts: Option<u64> = None;
    for i in 0..count {
        let b = i * TIMED_SAMPLE_STRIDE;
        let sample = StylusSample {
            screen_x: packed[b],
            screen_y: packed[b + 1],
            pressure: packed[b + 2],
            tilt_rad: packed[b + 3],
            orientation_rad: packed[b + 4],
            is_predicted: packed[b + 5] >= 0.5,
        }
        .sanitize();
        let ts_raw = packed[b + 6];
        let timestamp_ms = if ts_raw.is_finite() && ts_raw > 0.0 {
            ts_raw.round() as u64
        } else {
            0
        };
        if !sample.is_predicted {
            if let Some(last) = last_real_ts {
                if timestamp_ms <= last {
                    continue;
                }
            }
            last_real_ts = Some(timestamp_ms);
        }
        out.push(TimedStylusSample {
            sample,
            timestamp_ms,
        });
    }
    out
}

/// Converts Android's AXIS_ORIENTATION convention (0 = pointing up, positive
/// clockwise) to a screen-space angle from +x in the y-down coordinate system.
#[inline]
pub fn android_orientation_to_screen_angle(orientation_rad: f32) -> f32 {
    let o = if orientation_rad.is_finite() {
        orientation_rad
    } else {
        0.0
    };
    o - std::f32::consts::FRAC_PI_2
}

/// Screen-space ellipse angle -> canvas angle when the viewport is rotated.
#[inline]
pub fn screen_angle_to_canvas_angle(screen_angle_rad: f32, viewport_rotation_rad: f32) -> f32 {
    let a = if screen_angle_rad.is_finite() { screen_angle_rad } else { 0.0 };
    let r = if viewport_rotation_rad.is_finite() { viewport_rotation_rad } else { 0.0 };
    let mut out = (a - r) % std::f32::consts::TAU;
    if out > std::f32::consts::PI {
        out -= std::f32::consts::TAU;
    }
    if out < -std::f32::consts::PI {
        out += std::f32::consts::TAU;
    }
    out
}

/// 256-level cubic Bezier pressure response lookup table (FR-502).
/// Control points are P1(x1, y1), P2(x2, y2) with the implicit endpoints
/// P0 = (0, 0) and P3 = (1, 1). Queries are branchless O(1) table lookups.
#[derive(Debug, Clone, PartialEq)]
pub struct PressureCurveLUT {
    table: [f32; 256],
}

impl Default for PressureCurveLUT {
    fn default() -> Self {
        Self::linear()
    }
}

impl PressureCurveLUT {
    /// Standard linear response: P1 = (1/3, 1/3), P2 = (2/3, 2/3).
    pub fn linear() -> Self {
        Self::from_bezier((1.0 / 3.0, 1.0 / 3.0), (2.0 / 3.0, 2.0 / 3.0))
    }

    /// Light-touch preset (轻柔): lower pressure yields more output.
    pub fn soft() -> Self {
        Self::from_bezier((0.18, 0.42), (0.55, 0.80))
    }

    /// Heavy-hand preset (硬朗): more pressure is needed for the same width.
    pub fn hard() -> Self {
        Self::from_bezier((0.42, 0.14), (0.82, 0.55))
    }

    /// Precomputes the 256-entry table using Newton iteration to solve
    /// B_x(t) = target_x for each level. Non-finite or out-of-range control
    /// points are sanitized and clamped so the table is always valid.
    pub fn from_bezier(p1: (f32, f32), p2: (f32, f32)) -> Self {
        let x1 = sanitize_unit(p1.0, 1.0 / 3.0);
        let y1 = sanitize_unit(p1.1, 1.0 / 3.0);
        let x2 = sanitize_unit(p2.0, 2.0 / 3.0);
        let y2 = sanitize_unit(p2.1, 2.0 / 3.0);
        let mut table = [0.0f32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let target_x = i as f32 / 255.0;
            // A cubic Bezier with x controls in [0, 1] is monotonic in x.
            let mut t = target_x;
            for _ in 0..8 {
                let bx = Self::cubic_eval(t, x1, x2) - target_x;
                let dbx = Self::cubic_deriv(t, x1, x2).max(1e-4);
                t = (t - bx / dbx).clamp(0.0, 1.0);
            }
            *slot = Self::cubic_eval(t, y1, y2).clamp(0.0, 1.0);
        }
        Self { table }
    }

    /// Builds a LUT directly from a sampled 256-entry function (used by
    /// callers migrating saved curves if needed).
    pub fn from_table(table: [f32; 256]) -> Self {
        let mut out = [0.0f32; 256];
        for (dst, src) in out.iter_mut().zip(table.iter()) {
            *dst = if src.is_finite() { src.clamp(0.0, 1.0) } else { 0.0 };
        }
        Self { table: out }
    }

    #[inline(always)]
    pub fn map(&self, raw_pressure: f32) -> f32 {
        if !raw_pressure.is_finite() {
            return self.table[0];
        }
        let idx = (raw_pressure.clamp(0.0, 1.0) * 255.0) as usize;
        self.table[idx.min(255)]
    }

    #[inline]
    pub fn table(&self) -> &[f32; 256] {
        &self.table
    }

    #[inline]
    fn cubic_eval(t: f32, c1: f32, c2: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * t * c1 + 3.0 * u * t * t * c2 + t * t * t
    }

    #[inline]
    fn cubic_deriv(t: f32, c1: f32, c2: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * c1 + 6.0 * u * t * (c2 - c1) + 3.0 * t * t * (1.0 - c2)
    }
}

#[inline]
fn sanitize_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

/// Effective tip deformation after applying stylus tilt/orientation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltMapping {
    /// True when the tilt exceeds 15 degrees on a tilt-aware preset.
    pub active: bool,
    /// Minor/major axis ratio: 1.0 = circle, smaller = flatter side tip.
    pub aspect: f32,
    /// Major-axis angle in canvas coordinates.
    pub angle_rad: f32,
    /// Radius multiplier for the elongated side-shading footprint.
    pub radius_scale: f32,
    /// Additional edge softness (shadow diffusion) in [0, 1].
    pub softness: f32,
}

/// Presets that respond to stylus tilt with side-shading ellipses.
#[inline]
pub fn supports_tilt(id: BrushId) -> bool {
    matches!(id, BrushId::Pencil2B | BrushId::WatercolorWash)
}

/// Maps raw tilt + orientation onto a brush tip ellipse. A tilt of 0 (or a
/// non-finite value from pens without tilt hardware) cleanly degrades to the
/// preset's regular tip with no division by zero or singular matrix.
pub fn tilt_mapping(
    tilt_rad: f32,
    orientation_rad: f32,
    base_aspect: f32,
    base_angle_rad: f32,
    preset_id: BrushId,
) -> TiltMapping {
    let base_aspect = if base_aspect.is_finite() {
        base_aspect.clamp(0.05, 1.0)
    } else {
        1.0
    };
    let base_angle = if base_angle_rad.is_finite() {
        base_angle_rad
    } else {
        0.0
    };
    let fallback = TiltMapping {
        active: false,
        aspect: base_aspect,
        angle_rad: base_angle,
        radius_scale: 1.0,
        softness: 0.0,
    };
    if !supports_tilt(preset_id) {
        return fallback;
    }
    let tilt = if tilt_rad.is_finite() {
        tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
    } else {
        return fallback;
    };
    if tilt <= TILT_THRESHOLD_RAD {
        return fallback;
    }
    let orient = if orientation_rad.is_finite() {
        orientation_rad
    } else {
        0.0
    };
    let span = (std::f32::consts::FRAC_PI_2 - TILT_THRESHOLD_RAD).max(1e-4);
    let t = ((tilt - TILT_THRESHOLD_RAD) / span).clamp(0.0, 1.0);
    // Smoothstep easing keeps the transition around 15 degrees continuous.
    let k = (t * t * (3.0 - 2.0 * t)).clamp(0.0, 1.0);
    let target_aspect = match preset_id {
        BrushId::Pencil2B => 0.34,
        BrushId::WatercolorWash => 0.55,
        _ => base_aspect,
    };
    let aspect = base_aspect + (target_aspect.min(base_aspect) - base_aspect) * k;
    let angle = if preset_id == BrushId::Pencil2B {
        orient
    } else {
        base_angle + (orient - base_angle) * k
    };
    TiltMapping {
        active: true,
        aspect: aspect.clamp(0.05, 1.0),
        angle_rad: angle,
        radius_scale: 1.0 + 0.75 * k,
        softness: 0.30 * k,
    }
}

/// Screen-space hover cursor description for the GPU overlay pass (FR-504).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverCursor {
    pub screen_x: f32,
    pub screen_y: f32,
    /// Major axis radius in surface pixels (1:1 size of the active tip).
    pub radius_px: f32,
    /// Minor/major axis ratio (1.0 = circle, <1 = tilted side-fringe ellipse).
    pub aspect: f32,
    /// Major axis direction in screen coordinates (radians from +x, y-down).
    pub angle_rad: f32,
}

/// Computes the screen-space hover cursor ellipse. Tilt > 15 degrees stretches
/// along the stylus orientation for tilt-aware presets; tilt == 0 / NaN safely
/// falls back to the preset's round/regular tip.
pub fn hover_cursor_geometry(
    tilt_rad: f32,
    screen_orientation_rad: f32,
    base_radius_px: f32,
    base_aspect: f32,
    base_angle_rad: f32,
    preset_id: BrushId,
) -> (f32, f32, f32) {
    let radius = if base_radius_px.is_finite() {
        base_radius_px.max(0.5)
    } else {
        0.5
    };
    let map = tilt_mapping(
        tilt_rad,
        screen_orientation_rad,
        base_aspect,
        base_angle_rad,
        preset_id,
    );
    let radius_px = (radius * map.radius_scale).clamp(0.5, 8192.0);
    let aspect = map.aspect.clamp(0.05, 1.0);
    let angle = if map.angle_rad.is_finite() {
        map.angle_rad
    } else {
        0.0
    };
    (radius_px, aspect, angle)
}

/// One GPU preview dab for the predicted-stroke overlay FBO.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictedDab {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub aspect: f32,
    pub angle_rad: f32,
    pub hardness: f32,
    pub opacity: f32,
    /// v0.6 FR-603 dab pressure for the paper grain threshold preview.
    pub pressure: f32,
}

/// Transient predicted-stroke overlay model (FR-501). Predicted samples are
/// rendered into an isolated offscreen FBO and are cleared/replaced whenever
/// real samples arrive; document layer tiles never see predicted pixels.
#[derive(Debug, Clone, Default)]
pub struct PredictedOverlay {
    pub layer_id: u32,
    pub color_argb: u32,
    pub dabs: Vec<PredictedDab>,
}

impl PredictedOverlay {
    pub fn clear(&mut self) {
        self.layer_id = 0;
        self.color_argb = 0;
        self.dabs.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.dabs.is_empty()
    }

    pub fn replace(&mut self, layer_id: u32, color_argb: u32, dabs: Vec<PredictedDab>) {
        self.layer_id = layer_id;
        self.color_argb = color_argb;
        self.dabs = dabs;
    }

    pub fn len(&self) -> usize {
        self.dabs.len()
    }
}

// ------------------------------------------------------------ settings model

pub const PALM_MODE_SMART: u8 = 0;
pub const PALM_MODE_STYLUS_ONLY: u8 = 1;
pub const SIDE_BUTTON_ERASER: u8 = 0;
pub const SIDE_BUTTON_EYEDROPPER: u8 = 1;
pub const SIDE_BUTTON_UNDO: u8 = 2;
pub const SIDE_BUTTON_NONE: u8 = 3;

/// Standalone v0.5 stylus settings. Persisted as a JSON file with atomic
/// write semantics; the project format is left untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StylusSettings {
    pub pressure_p1: [f32; 2],
    pub pressure_p2: [f32; 2],
    pub palm_mode: u8,
    pub side_button_action: u8,
    pub hover_cursor_enabled: bool,
}

impl Default for StylusSettings {
    fn default() -> Self {
        Self {
            pressure_p1: [1.0 / 3.0, 1.0 / 3.0],
            pressure_p2: [2.0 / 3.0, 2.0 / 3.0],
            palm_mode: PALM_MODE_SMART,
            side_button_action: SIDE_BUTTON_ERASER,
            hover_cursor_enabled: true,
        }
    }
}

impl StylusSettings {
    pub fn sanitize(&mut self) {
        let def = Self::default();
        self.pressure_p1[0] = sanitize_unit(self.pressure_p1[0], def.pressure_p1[0]);
        self.pressure_p1[1] = sanitize_unit(self.pressure_p1[1], def.pressure_p1[1]);
        self.pressure_p2[0] = sanitize_unit(self.pressure_p2[0], def.pressure_p2[0]);
        self.pressure_p2[1] = sanitize_unit(self.pressure_p2[1], def.pressure_p2[1]);
        if self.palm_mode > PALM_MODE_STYLUS_ONLY {
            self.palm_mode = def.palm_mode;
        }
        if self.side_button_action > SIDE_BUTTON_NONE {
            self.side_button_action = def.side_button_action;
        }
    }

    pub fn pressure_lut(&self) -> PressureCurveLUT {
        PressureCurveLUT::from_bezier(
            (self.pressure_p1[0], self.pressure_p1[1]),
            (self.pressure_p2[0], self.pressure_p2[1]),
        )
    }
}

pub const STYLUS_SETTINGS_FILE: &str = "stylus_settings.json";

pub fn load_stylus_settings(dir: &Path) -> StylusSettings {
    let path = dir.join(STYLUS_SETTINGS_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return StylusSettings::default();
    };
    match serde_json::from_str::<StylusSettings>(&text) {
        Ok(mut data) => {
            data.sanitize();
            data
        }
        Err(_) => StylusSettings::default(),
    }
}

/// Atomic settings save: write `.tmp`, fsync, then rename over the target.
/// Never opens the existing settings file for direct overwrite.
pub fn save_stylus_settings_atomic(dir: &Path, settings: &StylusSettings) -> bool {
    let mut clean = settings.clone();
    clean.sanitize();
    let Ok(json) = serde_json::to_string_pretty(&clean) else {
        return false;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let path = dir.join(STYLUS_SETTINGS_FILE);
    let tmp = dir.join(format!("{}.tmp", STYLUS_SETTINGS_FILE));
    {
        use std::io::Write;
        let Ok(mut file) = std::fs::File::create(&tmp) else {
            return false;
        };
        if file.write_all(json.as_bytes()).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if file.sync_all().is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
    }
    std::fs::rename(&tmp, &path).is_ok()
}
