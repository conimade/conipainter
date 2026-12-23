//! v1.0.2 Willow Leaf (Lasso Fill) brush engine (FR-WL01..FR-WL05).
//!
//! Pure CPU / world-compatible implementation of the PDF contract:
//! WillowFillMode, WindingRule, WillowBrushParams, RawStrokePoint and
//! WillowContourBuilder plus a 4x SSAA scanline polygon rasterizer with
//! NonZero / EvenOdd winding, optional edge feather and preview encoding.

use glam::Vec2;

pub const MIN_TRIGGER_DISPLACEMENT_PX: f32 = 3.0;
pub const MAX_PREVIEW_DIMENSION: u32 = 1024;
const SSAA_SUBROWS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum WillowFillMode {
    LassoEnvelope = 0,
    PressureProfile = 1,
}

impl WillowFillMode {
    pub fn from_u32(value: u32) -> Self {
        if value == 1 {
            Self::PressureProfile
        } else {
            Self::LassoEnvelope
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum WindingRule {
    NonZero = 0,
    EvenOdd = 1,
}

impl WindingRule {
    pub fn from_u32(value: u32) -> Self {
        if value == 1 {
            Self::EvenOdd
        } else {
            Self::NonZero
        }
    }
}

#[derive(Debug, Clone)]
pub struct WillowBrushParams {
    pub mode: WillowFillMode,
    pub winding_rule: WindingRule,
    pub max_width_px: f32,
    pub taper_sharpness: f32,
    pub contour_smooth: f32,
    pub edge_feather_px: f32,
    pub is_eraser: bool,
}

impl Default for WillowBrushParams {
    fn default() -> Self {
        Self {
            mode: WillowFillMode::LassoEnvelope,
            winding_rule: WindingRule::NonZero,
            max_width_px: 48.0,
            taper_sharpness: 0.60,
            contour_smooth: 0.50,
            edge_feather_px: 0.0,
            is_eraser: false,
        }
    }
}

impl WillowBrushParams {
    pub fn sanitized(mut self) -> Self {
        self.max_width_px = if self.max_width_px.is_finite() {
            self.max_width_px.clamp(1.0, 300.0)
        } else {
            48.0
        };
        self.taper_sharpness = if self.taper_sharpness.is_finite() {
            self.taper_sharpness.clamp(0.0, 1.0)
        } else {
            0.60
        };
        self.contour_smooth = if self.contour_smooth.is_finite() {
            self.contour_smooth.clamp(0.0, 1.0)
        } else {
            0.50
        };
        self.edge_feather_px = if self.edge_feather_px.is_finite() {
            self.edge_feather_px.clamp(0.0, 20.0)
        } else {
            0.0
        };
        self
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RawStrokePoint {
    pub pos: Vec2,
    pub pressure: f32,
}

pub struct WillowContourBuilder {
    pub params: WillowBrushParams,
    raw_points: Vec<RawStrokePoint>,
    smoothed_points: Vec<RawStrokePoint>,
}

impl WillowContourBuilder {
    pub fn new(params: WillowBrushParams) -> Self {
        Self {
            params: params.sanitized(),
            raw_points: Vec::with_capacity(512),
            smoothed_points: Vec::with_capacity(512),
        }
    }

    pub fn push_point(&mut self, pos: Vec2, pressure: f32) {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return;
        }
        // Filter redundant near-duplicate samples (< 0.5px) to keep tangent
        // and normal math free of NaNs.
        if let Some(last) = self.raw_points.last() {
            if last.pos.distance_squared(pos) < 0.25 {
                return;
            }
        }
        let pressure = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.raw_points.push(RawStrokePoint { pos, pressure });
        self.rebuild_smoothed_spine();
    }

    /// Exponential moving average + local chord smoothing to remove hand
    /// jitter corners. Endpoints stay locked to the raw input.
    fn rebuild_smoothed_spine(&mut self) {
        let alpha = 1.0 - (self.params.contour_smooth * 0.75);
        self.smoothed_points.clear();
        for (i, pt) in self.raw_points.iter().enumerate() {
            if i == 0 || i == self.raw_points.len() - 1 {
                self.smoothed_points.push(*pt);
            } else {
                let prev = self.smoothed_points[i - 1];
                let pos = prev.pos.lerp(pt.pos, alpha);
                let pressure = prev.pressure + (pt.pressure - prev.pressure) * alpha;
                self.smoothed_points.push(RawStrokePoint { pos, pressure });
            }
        }
    }

    pub fn raw_points(&self) -> &[RawStrokePoint] {
        &self.raw_points
    }

    pub fn smoothed_points(&self) -> &[RawStrokePoint] {
        &self.smoothed_points
    }

    /// FR-WL03: a tap / tiny jitter below 3px displacement is discarded.
    pub fn meets_min_displacement(&self) -> bool {
        if self.raw_points.len() < 3 {
            return false;
        }
        let first = self.raw_points[0].pos;
        let mut min = first;
        let mut max = first;
        let mut max_from_first = 0.0f32;
        for p in &self.raw_points[1..] {
            max_from_first = max_from_first.max(p.pos.distance(first));
            min = min.min(p.pos);
            max = max.max(p.pos);
        }
        let diag = (max - min).length();
        max_from_first.max(diag) >= MIN_TRIGGER_DISPLACEMENT_PX
    }

    /// Builds the closed polygon vertex ring consumed by the rasterizer.
    pub fn build_closed_polygon(&self) -> Vec<Vec2> {
        if self.smoothed_points.len() < 3 {
            return Vec::new();
        }
        match self.params.mode {
            WillowFillMode::LassoEnvelope => {
                self.smoothed_points.iter().map(|p| p.pos).collect()
            }
            WillowFillMode::PressureProfile => {
                let n = self.smoothed_points.len();
                let mut left_side = Vec::with_capacity(n);
                let mut right_side = Vec::with_capacity(n);
                for i in 0..n {
                    let t = i as f32 / (n - 1) as f32;
                    let power = 0.5 + self.params.taper_sharpness * 1.5;
                    let envelope = (std::f32::consts::PI * t)
                        .sin()
                        .max(0.0)
                        .powf(power);
                    let half_w = 0.5
                        * self.params.max_width_px
                        * self.smoothed_points[i].pressure
                        * envelope;
                    let tangent = if i == 0 {
                        (self.smoothed_points[1].pos - self.smoothed_points[0].pos)
                            .normalize_or_zero()
                    } else if i == n - 1 {
                        (self.smoothed_points[n - 1].pos - self.smoothed_points[n - 2].pos)
                            .normalize_or_zero()
                    } else {
                        (self.smoothed_points[i + 1].pos - self.smoothed_points[i - 1].pos)
                            .normalize_or_zero()
                    };
                    let normal = Vec2::new(-tangent.y, tangent.x);
                    let center = self.smoothed_points[i].pos;
                    left_side.push(center + normal * half_w);
                    right_side.push(center - normal * half_w);
                }
                left_side.extend(right_side.into_iter().rev());
                left_side
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoverageBitmap {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    /// Row-major 8-bit coverage values in canvas coordinates starting at
    /// (origin_x, origin_y).
    pub pixels: Vec<u8>,
}

impl CoverageBitmap {
    pub fn empty() -> Self {
        Self {
            origin_x: 0,
            origin_y: 0,
            width: 0,
            height: 0,
            pixels: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.pixels.is_empty()
    }

    pub fn get(&self, canvas_x: i32, canvas_y: i32) -> u8 {
        let lx = canvas_x - self.origin_x;
        let ly = canvas_y - self.origin_y;
        if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
            return 0;
        }
        self.pixels[ly as usize * self.width as usize + lx as usize]
    }
}

#[inline]
fn polygon_bounds(polygon: &[Vec2]) -> Option<(f32, f32, f32, f32)> {
    if polygon.len() < 3 {
        return None;
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in polygon {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    if max_x < min_x || max_y < min_y {
        return None;
    }
    Some((min_x, min_y, max_x, max_y))
}

/// Rasterizes a closed polygon with exact horizontal coverage and 4 vertical
/// sub-scanlines (4x SSAA equivalent), supporting NonZero and EvenOdd winding
/// and optional box-blur edge feathering.
pub fn rasterize_polygon_coverage(
    polygon: &[Vec2],
    canvas_w: i32,
    canvas_h: i32,
    winding_rule: WindingRule,
    edge_feather_px: f32,
) -> CoverageBitmap {
    if canvas_w <= 0 || canvas_h <= 0 {
        return CoverageBitmap::empty();
    }
    let Some((min_x, min_y, max_x, max_y)) = polygon_bounds(polygon) else {
        return CoverageBitmap::empty();
    };
    let feather = if edge_feather_px.is_finite() {
        edge_feather_px.clamp(0.0, 20.0)
    } else {
        0.0
    };
    let margin = feather.ceil() as i32 + 1;
    let origin_x = (min_x.floor() as i32 - margin).clamp(0, canvas_w);
    let origin_y = (min_y.floor() as i32 - margin).clamp(0, canvas_h);
    let end_x = (max_x.ceil() as i32 + margin).clamp(0, canvas_w);
    let end_y = (max_y.ceil() as i32 + margin).clamp(0, canvas_h);
    let width = end_x - origin_x;
    let height = end_y - origin_y;
    if width <= 0 || height <= 0 {
        return CoverageBitmap::empty();
    }
    let w = width as usize;
    let h = height as usize;
    let mut raw = vec![0u8; w * h];

    struct Edge {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    }
    let mut edges: Vec<Edge> = Vec::with_capacity(polygon.len());
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if (a.y - b.y).abs() > 1e-9 {
            edges.push(Edge {
                x0: a.x,
                y0: a.y,
                x1: b.x,
                y1: b.y,
            });
        }
    }
    if edges.is_empty() {
        return CoverageBitmap {
            origin_x,
            origin_y,
            width: width as u32,
            height: height as u32,
            pixels: raw,
        };
    }

    let mut intersections: Vec<(f32, i32)> = Vec::with_capacity(edges.len());
    let mut acc = vec![0.0f32; w];
    for row in 0..h {
        acc.fill(0.0);
        for s in 0..SSAA_SUBROWS {
            let y = origin_y as f32 + row as f32 + (s as f32 + 0.5) / SSAA_SUBROWS as f32;
            intersections.clear();
            for e in &edges {
                let crosses = (e.y0 <= y && e.y1 > y) || (e.y1 <= y && e.y0 > y);
                if !crosses {
                    continue;
                }
                let denom = e.y1 - e.y0;
                let x = e.x0 + (y - e.y0) * (e.x1 - e.x0) / denom;
                let dir = if e.y1 > e.y0 { 1 } else { -1 };
                intersections.push((x, dir));
            }
            if intersections.len() < 2 {
                continue;
            }
            intersections.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0i32;
            for i in 0..intersections.len() - 1 {
                winding += intersections[i].1;
                let xa = intersections[i].0;
                let xb = intersections[i + 1].0;
                if xb <= xa {
                    continue;
                }
                let inside = match winding_rule {
                    WindingRule::NonZero => winding != 0,
                    WindingRule::EvenOdd => (winding & 1) != 0,
                };
                if !inside {
                    continue;
                }
                let xa = (xa - origin_x as f32).max(0.0);
                let xb = (xb - origin_x as f32).min(w as f32);
                if xb <= xa {
                    continue;
                }
                let px0 = xa.floor() as usize;
                let px1 = (xb.ceil() as usize).min(w);
                for px in px0..px1 {
                    let left = xa.max(px as f32);
                    let right = xb.min(px as f32 + 1.0);
                    if right > left {
                        acc[px] += right - left;
                    }
                }
            }
        }
        let row_base = row * w;
        let inv = 255.0 / SSAA_SUBROWS as f32;
        for x in 0..w {
            raw[row_base + x] = (acc[x] * inv + 0.5).clamp(0.0, 255.0) as u8;
        }
    }

    if feather > 0.5 {
        let r = ((feather * 0.5).ceil() as i32).max(1);
        raw = box_blur_2d(&raw, w, h, r as usize);
    }

    CoverageBitmap {
        origin_x,
        origin_y,
        width: w as u32,
        height: h as u32,
        pixels: raw,
    }
}

fn box_blur_2d(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let kernel = (radius * 2 + 1) as f32;
    let mut tmp = vec![0u8; w * h];
    let mut prefix = vec![0u64; w + 1];
    for y in 0..h {
        prefix[0] = 0;
        for x in 0..w {
            prefix[x + 1] = prefix[x] + src[y * w + x] as u64;
        }
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius + 1).min(w);
            let sum = prefix[x1] - prefix[x0];
            tmp[y * w + x] = (sum as f32 / kernel + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    let mut out = vec![0u8; w * h];
    let mut prefix = vec![0u64; h + 1];
    for x in 0..w {
        prefix[0] = 0;
        for y in 0..h {
            prefix[y + 1] = prefix[y] + tmp[y * w + x] as u64;
        }
        for y in 0..h {
            let y0 = y.saturating_sub(radius);
            let y1 = (y + radius + 1).min(h);
            let sum = prefix[y1] - prefix[y0];
            out[y * w + x] = (sum as f32 / kernel + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct WillowPreview {
    pub revision: u64,
    /// Canvas-space rectangle covered by the preview texture.
    pub canvas_x: f32,
    pub canvas_y: f32,
    pub canvas_w: f32,
    pub canvas_h: f32,
    pub tex_width: u32,
    pub tex_height: u32,
    /// Premultiplied RGBA8888 pixels (row-major, top-to-bottom).
    pub pixels: Vec<u8>,
}

/// Builds the live closed-polygon preview texture (downscaled to at most
/// 1024px on its longest side so 4K dragging stays >60fps).
pub fn rasterize_willow_preview(
    polygon: &[Vec2],
    params: &WillowBrushParams,
    color_argb: u32,
    opacity: f32,
    is_eraser: bool,
    canvas_w: i32,
    canvas_h: i32,
    revision: u64,
) -> Option<WillowPreview> {
    if canvas_w <= 0 || canvas_h <= 0 {
        return None;
    }
    let (min_x, min_y, max_x, max_y) = polygon_bounds(polygon)?;
    let feather = if params.edge_feather_px.is_finite() {
        params.edge_feather_px.clamp(0.0, 20.0)
    } else {
        0.0
    };
    let pad = feather.ceil() + 1.0;
    let ox = (min_x - pad).floor().clamp(0.0, canvas_w as f32);
    let oy = (min_y - pad).floor().clamp(0.0, canvas_h as f32);
    let ex = (max_x + pad).ceil().clamp(0.0, canvas_w as f32);
    let ey = (max_y + pad).ceil().clamp(0.0, canvas_h as f32);
    let rect_w = ex - ox;
    let rect_h = ey - oy;
    if rect_w <= 0.0 || rect_h <= 0.0 {
        return None;
    }
    let longest = rect_w.max(rect_h);
    let scale = (MAX_PREVIEW_DIMENSION as f32 / longest).min(1.0);
    let out_w = ((rect_w * scale).ceil() as i32).max(1);
    let out_h = ((rect_h * scale).ceil() as i32).max(1);
    let local: Vec<Vec2> = polygon
        .iter()
        .map(|p| Vec2::new((p.x - ox) * scale, (p.y - oy) * scale))
        .collect();
    let mut bitmap = rasterize_polygon_coverage(
        &local,
        out_w,
        out_h,
        params.winding_rule,
        feather * scale,
    );
    if bitmap.is_empty() {
        return None;
    }
    if bitmap.origin_x != 0 || bitmap.origin_y != 0 || bitmap.width as i32 != out_w || bitmap.height as i32 != out_h {
        // Keep the live preview rectangle stable even if the rasterizer clips
        // the bitmap to its padded bounds by re-cropping into a full quad.
        let mut full = vec![0u8; (out_w as usize) * (out_h as usize)];
        for y in 0..bitmap.height as i32 {
            for x in 0..bitmap.width as i32 {
                let dx = bitmap.origin_x + x;
                let dy = bitmap.origin_y + y;
                if dx >= 0 && dy >= 0 && dx < out_w && dy < out_h {
                    full[dy as usize * out_w as usize + dx as usize] =
                        bitmap.pixels[y as usize * bitmap.width as usize + x as usize];
                }
            }
        }
        bitmap = CoverageBitmap {
            origin_x: 0,
            origin_y: 0,
            width: out_w as u32,
            height: out_h as u32,
            pixels: full,
        };
    }
    let cr = ((color_argb >> 16) & 0xFF) as f32;
    let cg = ((color_argb >> 8) & 0xFF) as f32;
    let cb = (color_argb & 0xFF) as f32;
    let ca = ((color_argb >> 24) & 0xFF) as f32 / 255.0;
    let op = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eraser_scale = if is_eraser { 0.45 } else { 1.0 };
    let mut pixels = vec![0u8; bitmap.pixels.len() * 4];
    for (i, &cov) in bitmap.pixels.iter().enumerate() {
        if cov == 0 {
            continue;
        }
        let alpha = (cov as f32 / 255.0) * op * ca * eraser_scale;
        if alpha <= 0.0 {
            continue;
        }
        let o = i * 4;
        pixels[o] = (cr * alpha + 0.5).clamp(0.0, 255.0) as u8;
        pixels[o + 1] = (cg * alpha + 0.5).clamp(0.0, 255.0) as u8;
        pixels[o + 2] = (cb * alpha + 0.5).clamp(0.0, 255.0) as u8;
        pixels[o + 3] = (alpha * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }
    let inv_scale = if scale > 0.0 { 1.0 / scale } else { 1.0 };
    Some(WillowPreview {
        revision,
        canvas_x: ox + bitmap.origin_x as f32 * inv_scale,
        canvas_y: oy + bitmap.origin_y as f32 * inv_scale,
        canvas_w: bitmap.width as f32 * inv_scale,
        canvas_h: bitmap.height as f32 * inv_scale,
        tex_width: bitmap.width,
        tex_height: bitmap.height,
        pixels,
    })
}
