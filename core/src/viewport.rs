use glam::{Mat3, Mat4, Vec2, Vec4};
use std::f32::consts::TAU;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
/// Canvas fills 84% of the smaller viewport dimension at zoom 1.0, leaving
/// exactly 8% margin on every side.
pub const FIT_FILL: f32 = 0.84;
/// At least 15% of the canvas must remain visible while panning.
pub const VISIBLE_MARGIN: f32 = 0.15;
/// 90-degree angle snapping threshold (degrees).
pub const SNAP_THRESHOLD_DEG: f32 = 2.5;

/// 2D viewport transform (v0.2): uniform scale, free 360-degree rotation and
/// translation. `zoom` is relative to the fit-to-screen scale; `rotation` is
/// in radians, normalized to [0, 2*PI).
///
/// screen = R(rotation) * (canvas - canvas_center) * fit_scale * zoom
///          + view_center + pan
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub view_w: f32,
    pub view_h: f32,
    pub zoom: f32,
    pub rotation: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            view_w: 0.0,
            view_h: 0.0,
            zoom: 1.0,
            rotation: 0.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

#[inline]
fn normalize_rotation(rad: f32) -> f32 {
    if rad.is_finite() {
        rad.rem_euclid(TAU)
    } else {
        0.0
    }
}

impl Viewport {
    pub fn fit_scale(&self, canvas_w: u32, canvas_h: u32) -> f32 {
        if self.view_w <= 0.0 || self.view_h <= 0.0 {
            return 0.0;
        }
        let longest = canvas_w.max(canvas_h).max(1) as f32;
        (self.view_w.min(self.view_h) * FIT_FILL / longest).max(1e-6)
    }

    pub fn eff_scale(&self, canvas_w: u32, canvas_h: u32) -> f32 {
        self.fit_scale(canvas_w, canvas_h) * self.zoom
    }

    pub fn rotation_deg(&self) -> f32 {
        self.rotation.to_degrees()
    }

    pub fn set_size(&mut self, view_w: f32, view_h: f32, canvas_w: u32, canvas_h: u32) {
        if view_w > 0.0 && view_h > 0.0 {
            self.view_w = view_w;
            self.view_h = view_h;
            self.clamp_pan(canvas_w, canvas_h);
        }
    }

    /// Legacy v0.1 entry point: zoom + pan, rotation preserved.
    pub fn set_transform(
        &mut self,
        zoom: f32,
        pan_x: f32,
        pan_y: f32,
        canvas_w: u32,
        canvas_h: u32,
    ) {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        };
        self.pan_x = if pan_x.is_finite() { pan_x } else { 0.0 };
        self.pan_y = if pan_y.is_finite() { pan_y } else { 0.0 };
        self.clamp_pan(canvas_w, canvas_h);
    }

    /// v0.2 entry point: zoom + free rotation + pan. Applies 90-degree
    /// magnetic snapping and returns true when a snap target was hit (the
    /// Kotlin layer uses that to trigger haptic feedback).
    pub fn set_transform_full(
        &mut self,
        zoom: f32,
        rotation_rad: f32,
        pan_x: f32,
        pan_y: f32,
        canvas_w: u32,
        canvas_h: u32,
    ) -> bool {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        };
        self.pan_x = if pan_x.is_finite() { pan_x } else { 0.0 };
        self.pan_y = if pan_y.is_finite() { pan_y } else { 0.0 };
        let snapped = self.apply_angle_snapping(rotation_rad);
        self.clamp_pan(canvas_w, canvas_h);
        snapped
    }

    /// Snaps raw rotation to 0/90/180/270 when within 2.5 degrees. Returns
    /// true when snapped (caller triggers a light haptic tick).
    pub fn apply_angle_snapping(&mut self, raw_rad: f32) -> bool {
        let deg = normalize_rotation(raw_rad).to_degrees();
        let targets = [0.0f32, 90.0, 180.0, 270.0, 360.0];
        for target in targets {
            if (deg - target).abs() <= SNAP_THRESHOLD_DEG {
                self.rotation = normalize_rotation(target.to_radians());
                return true;
            }
        }
        self.rotation = normalize_rotation(raw_rad);
        false
    }

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        self.rotation = 0.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    /// Quick Pinch: rotation back to 0 and centered fit with 8% margin.
    pub fn reset_to_fit(&mut self) {
        self.rotation = 0.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.zoom = 1.0;
    }

    /// Half extent of the rotated canvas AABB in screen pixels.
    pub fn rotated_half_extent(&self, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let eff = self.eff_scale(canvas_w, canvas_h);
        let (s, c) = self.rotation.sin_cos();
        let w = canvas_w as f32 * eff;
        let h = canvas_h as f32 * eff;
        let hw = (w * c.abs() + h * s.abs()) * 0.5;
        let hh = (w * s.abs() + h * c.abs()) * 0.5;
        (hw, hh)
    }

    pub fn clamp_pan(&mut self, canvas_w: u32, canvas_h: u32) {
        let eff = self.eff_scale(canvas_w, canvas_h);
        if eff <= 0.0 {
            return;
        }
        let (hw, hh) = self.rotated_half_extent(canvas_w, canvas_h);
        // Derived from: left <= view_w - margin*canvas and right >= margin*canvas.
        let limit_x = self.view_w * 0.5 + (0.5 - VISIBLE_MARGIN) * 2.0 * hw;
        let limit_y = self.view_h * 0.5 + (0.5 - VISIBLE_MARGIN) * 2.0 * hh;
        self.pan_x = self.pan_x.clamp(-limit_x, limit_x);
        self.pan_y = self.pan_y.clamp(-limit_y, limit_y);
    }

    /// Canvas-local pixel -> screen pixel affine matrix (glam Mat3).
    pub fn canvas_to_screen_matrix(&self, canvas_w: u32, canvas_h: u32) -> Mat3 {
        let eff = self.eff_scale(canvas_w, canvas_h);
        let view_center = Vec2::new(self.view_w * 0.5, self.view_h * 0.5);
        let canvas_center = Vec2::new(canvas_w as f32 * 0.5, canvas_h as f32 * 0.5);
        Mat3::from_translation(view_center + Vec2::new(self.pan_x, self.pan_y))
            * Mat3::from_angle(self.rotation)
            * Mat3::from_scale(Vec2::splat(eff))
            * Mat3::from_translation(-canvas_center)
    }

    /// Screen pixel -> canvas pixel (inverse affine mapping).
    pub fn screen_to_canvas(&self, sx: f32, sy: f32, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let m = self.canvas_to_screen_matrix(canvas_w, canvas_h);
        let det = m.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return (canvas_w as f32 * 0.5, canvas_h as f32 * 0.5);
        }
        let p = m.inverse().transform_point2(Vec2::new(sx, sy));
        (p.x, p.y)
    }

    pub fn canvas_to_screen(&self, cx: f32, cy: f32, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let p = self
            .canvas_to_screen_matrix(canvas_w, canvas_h)
            .transform_point2(Vec2::new(cx, cy));
        (p.x, p.y)
    }

    /// Combined canvas-pixel -> clip-space MVP matrix (column-major for GL).
    pub fn mvp(&self, canvas_w: u32, canvas_h: u32) -> Mat4 {
        if self.view_w <= 0.0 || self.view_h <= 0.0 {
            return Mat4::IDENTITY;
        }
        let m = self.canvas_to_screen_matrix(canvas_w, canvas_h);
        let sx = 2.0 / self.view_w;
        let sy = -2.0 / self.view_h;
        Mat4::from_cols(
            Vec4::new(sx * m.x_axis.x, sy * m.x_axis.y, 0.0, 0.0),
            Vec4::new(sx * m.y_axis.x, sy * m.y_axis.y, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::new(sx * m.z_axis.x - 1.0, sy * m.z_axis.y + 1.0, 0.0, 1.0),
        )
    }

    /// Whether a canvas-space axis-aligned rectangle (tile) intersects the
    /// visible viewport. Rotation aware: tests the transformed AABB.
    pub fn canvas_rect_visible(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        canvas_w: u32,
        canvas_h: u32,
    ) -> bool {
        let m = self.canvas_to_screen_matrix(canvas_w, canvas_h);
        let corners = [
            m.transform_point2(Vec2::new(x, y)),
            m.transform_point2(Vec2::new(x + w, y)),
            m.transform_point2(Vec2::new(x, y + h)),
            m.transform_point2(Vec2::new(x + w, y + h)),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in corners {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        max_x > 0.0 && max_y > 0.0 && min_x < self.view_w && min_y < self.view_h
    }
}