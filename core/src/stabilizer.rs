use glam::Vec2;

/// v0.2 hybrid stroke stabilizer (FR-205).
///
/// 0% ~ 50% uses a pure exponential moving average so the stroke stays
/// responsive; above 50% a virtual spring ("lazy mouse" string) is layered on
/// top with a dead zone of up to 36 px. On pen-up the remaining string length
/// is converged in at most 6 tail samples so the line always ends exactly on
/// the real lift point instead of hanging behind it.
#[derive(Debug, Clone)]
pub struct StrokeStabilizer {
    pub level: f32, // 0.0 ~ 1.0
    current_pos: Vec2,
    current_pressure: f32,
    is_active: bool,
}

impl Default for StrokeStabilizer {
    fn default() -> Self {
        Self::new()
    }
}

impl StrokeStabilizer {
    pub fn new() -> Self {
        Self {
            level: 0.0,
            current_pos: Vec2::ZERO,
            current_pressure: 0.0,
            is_active: false,
        }
    }

    pub fn set_level(&mut self, level: f32) {
        self.level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    pub fn reset(&mut self) {
        self.is_active = false;
        self.current_pos = Vec2::ZERO;
        self.current_pressure = 0.0;
    }

    pub fn begin(&mut self, pos: Vec2, pressure: f32) -> (Vec2, f32) {
        let pressure = sanitize_pressure(pressure);
        self.current_pos = pos;
        self.current_pressure = pressure;
        self.is_active = true;
        (pos, pressure)
    }

    pub fn filter(&mut self, target_pos: Vec2, target_pressure: f32) -> (Vec2, f32) {
        let target_pressure = sanitize_pressure(target_pressure);
        if !target_pos.is_finite() {
            return (self.current_pos, self.current_pressure);
        }
        if !self.is_active || self.level <= 0.01 {
            self.current_pos = target_pos;
            self.current_pressure = target_pressure;
            return (target_pos, target_pressure);
        }

        // 1. Virtual spring dead zone (max 36 px string at 100%).
        let string_radius = (self.level - 0.4).max(0.0) * 60.0;
        let delta = target_pos - self.current_pos;
        let dist = delta.length();
        let pulled_target = if dist > string_radius && dist > 1e-4 {
            target_pos - delta / dist * string_radius
        } else {
            self.current_pos
        };

        // 2. Exponential moving average damping.
        let alpha = (1.0 - self.level * 0.85).clamp(0.08, 1.0);
        self.current_pos = self.current_pos.lerp(pulled_target, alpha);
        self.current_pressure += (target_pressure - self.current_pressure) * alpha;
        (self.current_pos, self.current_pressure)
    }

    /// Pen-up tail convergence: at most 6 interpolated samples plus the exact
    /// lift point. Returns an empty list when there is nothing to converge.
    pub fn finish(&mut self, end_pos: Vec2, end_pressure: f32) -> Vec<(Vec2, f32)> {
        self.is_active = false;
        let end_pressure = sanitize_pressure(end_pressure);
        if !end_pos.is_finite() {
            return Vec::new();
        }
        if self.level <= 0.01 {
            return vec![(end_pos, end_pressure)];
        }
        let mut tail_points = Vec::with_capacity(7);
        for _ in 0..6 {
            if self.current_pos.distance(end_pos) < 0.5 {
                break;
            }
            self.current_pos = self.current_pos.lerp(end_pos, 0.45);
            self.current_pressure += (end_pressure - self.current_pressure) * 0.45;
            tail_points.push((self.current_pos, self.current_pressure));
        }
        tail_points.push((end_pos, end_pressure));
        tail_points
    }
}

#[inline]
fn sanitize_pressure(p: f32) -> f32 {
    if p.is_finite() {
        p.clamp(0.0, 1.0)
    } else {
        1.0
    }
}