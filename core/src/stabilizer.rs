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
    last_ts_ms: Option<u64>,
    last_target: Option<Vec2>,
}

/// Reference sample interval (60 Hz). Damping is normalized to this frame so
/// 60 Hz and 120 Hz input produce the same trajectory per unit time.
const REFERENCE_DT_MS: f32 = 1000.0 / 60.0;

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
            last_ts_ms: None,
            last_target: None,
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
        self.last_ts_ms = None;
        self.last_target = None;
    }

    pub fn begin(&mut self, pos: Vec2, pressure: f32) -> (Vec2, f32) {
        let pressure = sanitize_pressure(pressure);
        self.current_pos = pos;
        self.current_pressure = pressure;
        self.is_active = true;
        self.last_ts_ms = None;
        self.last_target = Some(pos);
        (pos, pressure)
    }

    pub fn begin_at(&mut self, pos: Vec2, pressure: f32, timestamp_ms: u64) -> (Vec2, f32) {
        let out = self.begin(pos, pressure);
        self.last_ts_ms = Some(timestamp_ms);
        out
    }

    /// Legacy frame-based filter (assumes one 60 Hz reference step).
    pub fn filter(&mut self, target_pos: Vec2, target_pressure: f32) -> (Vec2, f32) {
        self.filter_with_dt_ms(target_pos, target_pressure, REFERENCE_DT_MS)
    }

    /// Real-time filter: normalizes damping by the elapsed time since the
    /// previous sample, clamped to 1..=50 ms to reject timestamp glitches.
    pub fn filter_at(
        &mut self,
        target_pos: Vec2,
        target_pressure: f32,
        timestamp_ms: u64,
    ) -> (Vec2, f32) {
        let dt_ms = match self.last_ts_ms {
            Some(last) => {
                let delta = timestamp_ms.saturating_sub(last) as f32;
                delta.clamp(1.0, 50.0)
            }
            None => REFERENCE_DT_MS,
        };
        self.last_ts_ms = Some(timestamp_ms);
        self.filter_with_dt_ms(target_pos, target_pressure, dt_ms)
    }

    fn filter_with_dt_ms(
        &mut self,
        target_pos: Vec2,
        target_pressure: f32,
        dt_ms: f32,
    ) -> (Vec2, f32) {
        let target_pressure = sanitize_pressure(target_pressure);
        if !target_pos.is_finite() {
            return (self.current_pos, self.current_pressure);
        }
        if !self.is_active || self.level <= 0.01 {
            self.current_pos = target_pos;
            self.current_pressure = target_pressure;
            self.last_target = Some(target_pos);
            return (target_pos, target_pressure);
        }
        let dt_ms = if dt_ms.is_finite() {
            dt_ms.clamp(1.0, 50.0)
        } else {
            REFERENCE_DT_MS
        };
        let prev_target = self.last_target.unwrap_or(self.current_pos);
        // Sub-step long intervals (~4 ms) so 60/120/240 Hz streams integrate
        // the same continuous trajectory instead of sampling-rate artifacts.
        let steps = (dt_ms / 4.0).ceil().clamp(1.0, 16.0) as usize;
        let step_dt = dt_ms / steps as f32;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let sub_target = prev_target.lerp(target_pos, t);
            self.step(sub_target, target_pressure, step_dt);
        }
        self.last_target = Some(target_pos);
        (self.current_pos, self.current_pressure)
    }

    fn step(&mut self, target_pos: Vec2, target_pressure: f32, dt_ms: f32) {
        let base_alpha = (1.0 - self.level * 0.85).clamp(0.08, 1.0);
        let alpha = if (dt_ms - REFERENCE_DT_MS).abs() < 1e-4 {
            base_alpha
        } else {
            let exponent = dt_ms / REFERENCE_DT_MS;
            1.0 - (1.0 - base_alpha).powf(exponent)
        };
        let alpha = alpha.clamp(0.0, 1.0);

        // Virtual spring dead zone (max 36 px string at 100%). The effective
        // string pull distance is scaled with dt so the maximum tracking speed
        // is frequency independent.
        let string_radius = (self.level - 0.4).max(0.0) * 60.0;
        let delta = target_pos - self.current_pos;
        let dist = delta.length();
        let pulled_target = if string_radius <= 0.0 {
            target_pos
        } else {
            let eff_radius = if alpha > 1e-6 {
                (base_alpha * string_radius * (dt_ms / REFERENCE_DT_MS) / alpha).max(0.0)
            } else {
                string_radius
            };
            if dist > eff_radius && dist > 1e-4 {
                target_pos - delta / dist * eff_radius
            } else {
                self.current_pos
            }
        };
        self.current_pos = self.current_pos.lerp(pulled_target, alpha);
        self.current_pressure += (target_pressure - self.current_pressure) * alpha;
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