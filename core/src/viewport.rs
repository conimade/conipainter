use glam::{Mat4, Vec4};

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
/// Canvas fills 84% of the smaller viewport dimension at zoom 1.0, leaving at
/// least 8% margin on every side.
pub const FIT_FILL: f32 = 0.84;
/// At least 15% of the canvas must remain visible while panning.
pub const VISIBLE_MARGIN: f32 = 0.15;

/// Viewport transform. zoom is relative to the fit-to-screen scale; pan is in
/// screen pixels away from the centered fit position. Screen = (canvas -
/// canvasCenter) * fitScale * zoom + viewCenter + pan.
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub view_w: f32,
    pub view_h: f32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            view_w: 0.0,
            view_h: 0.0,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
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

    pub fn set_size(&mut self, view_w: f32, view_h: f32, canvas_w: u32, canvas_h: u32) {
        if view_w > 0.0 && view_h > 0.0 {
            self.view_w = view_w;
            self.view_h = view_h;
            self.clamp_pan(canvas_w, canvas_h);
        }
    }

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

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn clamp_pan(&mut self, canvas_w: u32, canvas_h: u32) {
        let eff = self.eff_scale(canvas_w, canvas_h);
        if eff <= 0.0 {
            return;
        }
        let cw = canvas_w as f32 * eff;
        let ch = canvas_h as f32 * eff;
        // Derived from: left <= view_w - margin*cw and right >= margin*cw.
        let limit_x = self.view_w * 0.5 + (0.5 - VISIBLE_MARGIN) * cw;
        let limit_y = self.view_h * 0.5 + (0.5 - VISIBLE_MARGIN) * ch;
        self.pan_x = self.pan_x.clamp(-limit_x, limit_x);
        self.pan_y = self.pan_y.clamp(-limit_y, limit_y);
    }

    pub fn screen_to_canvas(&self, sx: f32, sy: f32, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let eff = self.eff_scale(canvas_w, canvas_h);
        if eff <= 0.0 {
            return (canvas_w as f32 * 0.5, canvas_h as f32 * 0.5);
        }
        let cx = (sx - self.view_w * 0.5 - self.pan_x) / eff + canvas_w as f32 * 0.5;
        let cy = (sy - self.view_h * 0.5 - self.pan_y) / eff + canvas_h as f32 * 0.5;
        (cx, cy)
    }

    pub fn canvas_to_screen(&self, cx: f32, cy: f32, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let eff = self.eff_scale(canvas_w, canvas_h);
        let sx = (cx - canvas_w as f32 * 0.5) * eff + self.view_w * 0.5 + self.pan_x;
        let sy = (cy - canvas_h as f32 * 0.5) * eff + self.view_h * 0.5 + self.pan_y;
        (sx, sy)
    }

    /// Combined canvas-pixel -> clip-space MVP matrix (column-major for GL).
    pub fn mvp(&self, canvas_w: u32, canvas_h: u32) -> Mat4 {
        let eff = self.eff_scale(canvas_w, canvas_h);
        if eff <= 0.0 {
            return Mat4::IDENTITY;
        }
        let tx_s = self.view_w * 0.5 + self.pan_x - eff * canvas_w as f32 * 0.5;
        let ty_s = self.view_h * 0.5 + self.pan_y - eff * canvas_h as f32 * 0.5;
        let a = 2.0 * eff / self.view_w;
        let b = -2.0 * eff / self.view_h;
        let tx = 2.0 * tx_s / self.view_w - 1.0;
        let ty = 1.0 - 2.0 * ty_s / self.view_h;
        Mat4::from_cols(
            Vec4::new(a, 0.0, 0.0, 0.0),
            Vec4::new(0.0, b, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::new(tx, ty, 0.0, 1.0),
        )
    }

    /// Whether an axis-aligned canvas rectangle intersects the viewport.
    pub fn canvas_rect_visible(&self, x: f32, y: f32, w: f32, h: f32, canvas_w: u32, canvas_h: u32) -> bool {
        let (x0, y0) = self.canvas_to_screen(x, y, canvas_w, canvas_h);
        let eff = self.eff_scale(canvas_w, canvas_h);
        let x1 = x0 + w * eff;
        let y1 = y0 + h * eff;
        x1 > 0.0 && y1 > 0.0 && x0 < self.view_w && y0 < self.view_h
    }
}
