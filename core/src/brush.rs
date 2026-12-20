/// Tool kinds supported by the v0.1 MVP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Brush = 0,
    Eraser = 1,
}

impl Tool {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Tool::Eraser,
            _ => Tool::Brush,
        }
    }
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
}

/// Pressure mapping from the PRD: stylus pressure drives 20% ~ 100% of the
/// configured brush diameter.
#[inline]
pub fn pressure_factor(pressure: f32) -> f32 {
    0.2 + 0.8 * pressure.clamp(0.0, 1.0)
}

#[inline]
pub fn diameter_for(base_size: f32, pressure: f32) -> f32 {
    base_size.clamp(1.0, 200.0) * pressure_factor(pressure)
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

/// Incremental Catmull-Rom interpolator that emits hard round dabs at 12% of
/// the current diameter spacing. Residual arc length is carried across
/// segments so spacing stays even and independent of input event rate.
pub struct StrokeInterpolator {
    points: Vec<StrokePoint>,
    base_size: f32,
    last_x: f32,
    last_y: f32,
    carry: f32,
}

impl StrokeInterpolator {
    /// Starts a stroke and returns the interpolator plus the first dab.
    pub fn new(p0: StrokePoint, base_size: f32) -> (Self, Dab) {
        let base_size = base_size.clamp(1.0, 200.0);
        let diameter = diameter_for(base_size, p0.pressure);
        let interpolator = Self {
            points: vec![p0],
            base_size,
            last_x: p0.x,
            last_y: p0.y,
            carry: 0.0,
        };
        let first = Dab {
            x: p0.x,
            y: p0.y,
            radius: (diameter * 0.5).max(0.05),
        };
        (interpolator, first)
    }

    pub fn last_point(&self) -> StrokePoint {
        *self.points.last().unwrap()
    }

    pub fn sample_count(&self) -> usize {
        self.points.len()
    }

    /// Adds a raw input point and returns all dabs that should be stamped for
    /// the Catmull-Rom segment between the previous point and this one.
    pub fn push_point(&mut self, p: StrokePoint, _base_size: f32) -> Vec<Dab> {
        let n = self.points.len();
        let p1 = self.points[n - 1];
        let p0 = if n >= 2 { self.points[n - 2] } else { p1 };
        let p2 = p;
        // Extrapolate the next control point so the curve continues smoothly.
        let p3 = StrokePoint {
            x: p2.x + (p2.x - p1.x),
            y: p2.y + (p2.y - p1.y),
            pressure: p2.pressure,
        };

        let chord = ((p2.x - p1.x).powi(2) + (p2.y - p1.y).powi(2)).sqrt();
        let mut dabs = Vec::new();
        if chord < 0.01 && (p2.pressure - p1.pressure).abs() < 0.0005 {
            // Coalesce duplicate samples (common with high-report-rate pens).
            return dabs;
        }

        let base_size = self.base_size;
        let min_diameter = diameter_for(base_size, p1.pressure.min(p2.pressure)).max(0.4);
        // Subdivide finely enough that the arc-length estimate is accurate.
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

            let diameter = diameter_for(base_size, pressure);
            let spacing = (diameter * 0.12).max(0.4);
            if self.carry >= spacing {
                dabs.push(Dab {
                    x,
                    y,
                    radius: (diameter * 0.5).max(0.05),
                });
                self.carry %= spacing;
            }
        }

        self.points.push(p);
        dabs
    }
}
