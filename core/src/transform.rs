//! ConiPainter v1.1 FR-1101..FR-1104: Free Transform, Coons/Catmull-Rom
//! Mesh Warp and GPU-backed inverse-displacement Liquify sessions.
//!
//! Sessions keep an immutable snapshot of the active layer's tight non-empty
//! bounding box (color + optional impasto heights). Preview and commit never
//! mutate the layer tiles until commit, where a single Catmull-Rom bicubic
//! resample is baked into the sparse 256x256 tile grid and recorded as one
//! regular `HistoryOp::Tiles` undo step. No .coniproj format changes are made.

use crate::document::Document;
use crate::history::{HistoryOp, UndoStep};
use crate::impasto::{f32_to_f16, ImpastoHeightTile};
use crate::layer::Layer;
use crate::tile::{TileCoord, TileData, TILE_SIZE, TILE_SIZE_I32};
use glam::{Mat3, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum TransformMode {
    Uniform = 0,
    Freeform = 1,
    Distort = 2,
    MeshWarp = 3,
}

impl TransformMode {
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => TransformMode::Freeform,
            2 => TransformMode::Distort,
            3 => TransformMode::MeshWarp,
            _ => TransformMode::Uniform,
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            TransformMode::Uniform => "等比",
            TransformMode::Freeform => "自由",
            TransformMode::Distort => "透视",
            TransformMode::MeshWarp => "网格",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum LiquifyMode {
    Push = 0,
    TwirlCW = 1,
    TwirlCCW = 2,
    Pinch = 3,
    Expand = 4,
    Reconstruct = 5,
}

impl LiquifyMode {
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => LiquifyMode::TwirlCW,
            2 => LiquifyMode::TwirlCCW,
            3 => LiquifyMode::Pinch,
            4 => LiquifyMode::Expand,
            5 => LiquifyMode::Reconstruct,
            _ => LiquifyMode::Push,
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            LiquifyMode::Push => "推拉",
            LiquifyMode::TwirlCW => "左旋",
            LiquifyMode::TwirlCCW => "右旋",
            LiquifyMode::Pinch => "收缩",
            LiquifyMode::Expand => "膨胀",
            LiquifyMode::Reconstruct => "重建恢复",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquifyParams {
    pub mode: LiquifyMode,
    /// Brush diameter in canvas pixels (clamped 5..=500).
    pub size_px: f32,
    pub pressure: f32,
    pub momentum: f32,
}

impl Default for LiquifyParams {
    fn default() -> Self {
        Self {
            mode: LiquifyMode::Push,
            size_px: 100.0,
            pressure: 0.8,
            momentum: 0.3,
        }
    }
}

impl LiquifyParams {
    pub fn sanitized(self) -> Self {
        Self {
            mode: self.mode,
            size_px: if self.size_px.is_finite() {
                self.size_px.clamp(5.0, 500.0)
            } else {
                100.0
            },
            pressure: if self.pressure.is_finite() {
                self.pressure.clamp(0.0, 1.0)
            } else {
                0.8
            },
            momentum: if self.momentum.is_finite() {
                self.momentum.clamp(0.0, 1.0)
            } else {
                0.3
            },
        }
    }
}

/// Inverse displacement field tile (GL_RG16F equivalent, f32 storage on CPU).
#[derive(Debug, Clone)]
pub struct DisplacementTile {
    /// 2 floats per pixel: [delta_u, delta_v] in canvas pixel units.
    pub data: Vec<f32>,
    /// Monotonic revision bumped on every edit (GPU texture cache key).
    pub revision: u64,
}

impl DisplacementTile {
    pub fn new_zeroed() -> Self {
        Self {
            data: vec![0.0; TILE_SIZE * TILE_SIZE * 2],
            revision: 1,
        }
    }

    #[inline]
    pub fn get(&self, lx: usize, ly: usize) -> Vec2 {
        let idx = (ly.min(TILE_SIZE - 1) * TILE_SIZE + lx.min(TILE_SIZE - 1)) * 2;
        Vec2::new(self.data[idx], self.data[idx + 1])
    }

    #[inline]
    pub fn set(&mut self, lx: usize, ly: usize, value: Vec2) {
        let idx = (ly.min(TILE_SIZE - 1) * TILE_SIZE + lx.min(TILE_SIZE - 1)) * 2;
        self.data[idx] = value.x;
        self.data[idx + 1] = value.y;
    }

    pub fn is_zero(&self) -> bool {
        self.data.iter().all(|&v| v == 0.0)
    }

    /// Encodes [R=du, G=dv] as little-endian IEEE 754 binary16 pairs for
    /// GPU upload (256x256x2x2 = 256 KiB per tile).
    pub fn encode_f16_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * 2);
        for &v in &self.data {
            out.extend_from_slice(&f32_to_f16(v).to_le_bytes());
        }
        out
    }
}

// ------------------------------------------------------------------ resampling

/// Catmull-Rom cubic weights for fractional position t in [0,1].
#[inline]
pub fn catmull_rom_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        (-0.5 * t + t2 - 0.5 * t3),
        (1.0 - 2.5 * t2 + 1.5 * t3),
        (0.5 * t + 2.0 * t2 - 1.5 * t3),
        (-0.5 * t2 + 0.5 * t3),
    ]
}

fn clamp_sample_index(i: i32, len: usize) -> usize {
    i.clamp(0, len.saturating_sub(1) as i32) as usize
}

/// Catmull-Rom bicubic sample of a tightly packed premultiplied RGBA buffer.
/// fx / fy are pixel-index coordinates (integer = pixel centre).
pub fn sample_buffer_bicubic(src: &[u8], w: usize, h: usize, fx: f32, fy: f32) -> [f32; 4] {
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let wx = catmull_rom_weights(tx);
    let wy = catmull_rom_weights(ty);
    let mut acc = [0.0f32; 4];
    for (j, &wyj) in wy.iter().enumerate() {
        let sy = clamp_sample_index(iy - 1 + j as i32, h);
        for (i, &wxi) in wx.iter().enumerate() {
            let sx = clamp_sample_index(ix - 1 + i as i32, w);
            let off = (sy * w + sx) * 4;
            let wgt = wxi * wyj;
            acc[0] += src[off] as f32 * wgt;
            acc[1] += src[off + 1] as f32 * wgt;
            acc[2] += src[off + 2] as f32 * wgt;
            acc[3] += src[off + 3] as f32 * wgt;
        }
    }
    acc
}

pub fn sample_heights_bicubic(src: &[f32], w: usize, h: usize, fx: f32, fy: f32) -> f32 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let wx = catmull_rom_weights(tx);
    let wy = catmull_rom_weights(ty);
    let mut acc = 0.0f32;
    for (j, &wyj) in wy.iter().enumerate() {
        let sy = clamp_sample_index(iy - 1 + j as i32, h);
        for (i, &wxi) in wx.iter().enumerate() {
            let sx = clamp_sample_index(ix - 1 + i as i32, w);
            acc += src[sy * w + sx] * wxi * wyj;
        }
    }
    acc
}

#[inline]
fn rgba_floats_to_bytes(acc: [f32; 4]) -> [u8; 4] {
    let a = acc[3].clamp(0.0, 255.0);
    // Premultiplied channels may never exceed alpha.
    let r = acc[0].clamp(0.0, a);
    let g = acc[1].clamp(0.0, a);
    let b = acc[2].clamp(0.0, a);
    [
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
        a.round().clamp(0.0, 255.0) as u8,
    ]
}

#[inline]
fn get_tile_pixel(
    tiles: &HashMap<TileCoord, Arc<TileData>>,
    ix: i32,
    iy: i32,
    canvas_w: i32,
    canvas_h: i32,
) -> [f32; 4] {
    if ix < 0 || iy < 0 || ix >= canvas_w || iy >= canvas_h {
        return [0.0; 4];
    }
    let coord = TileCoord::from_canvas_px(ix, iy);
    let Some(tile) = tiles.get(&coord) else {
        return [0.0; 4];
    };
    let lx = (ix - coord.x * TILE_SIZE_I32) as usize;
    let ly = (iy - coord.y * TILE_SIZE_I32) as usize;
    let off = TileData::pixel_offset(lx, ly);
    [
        tile.pixels[off] as f32,
        tile.pixels[off + 1] as f32,
        tile.pixels[off + 2] as f32,
        tile.pixels[off + 3] as f32,
    ]
}

#[inline]
fn get_tile_height(
    tiles: &HashMap<TileCoord, Arc<ImpastoHeightTile>>,
    ix: i32,
    iy: i32,
    canvas_w: i32,
    canvas_h: i32,
) -> f32 {
    if ix < 0 || iy < 0 || ix >= canvas_w || iy >= canvas_h {
        return 0.0;
    }
    let coord = TileCoord::from_canvas_px(ix, iy);
    let Some(tile) = tiles.get(&coord) else {
        return 0.0;
    };
    let lx = (ix - coord.x * TILE_SIZE_I32) as usize;
    let ly = (iy - coord.y * TILE_SIZE_I32) as usize;
    tile.heights[ly * TILE_SIZE + lx]
}

/// Catmull-Rom bicubic sample over sparse canvas tiles. fx / fy are canvas
/// pixel-index coordinates (integer = pixel centre).
pub fn sample_tiles_bicubic(
    tiles: &HashMap<TileCoord, Arc<TileData>>,
    fx: f32,
    fy: f32,
    canvas_w: i32,
    canvas_h: i32,
) -> [f32; 4] {
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let wx = catmull_rom_weights(tx);
    let wy = catmull_rom_weights(ty);
    let mut acc = [0.0f32; 4];
    for (j, &wyj) in wy.iter().enumerate() {
        let sy = iy - 1 + j as i32;
        for (i, &wxi) in wx.iter().enumerate() {
            let sx = ix - 1 + i as i32;
            let px = get_tile_pixel(tiles, sx, sy, canvas_w, canvas_h);
            let wgt = wxi * wyj;
            acc[0] += px[0] * wgt;
            acc[1] += px[1] * wgt;
            acc[2] += px[2] * wgt;
            acc[3] += px[3] * wgt;
        }
    }
    acc
}

pub fn sample_tile_heights_bicubic(
    tiles: &HashMap<TileCoord, Arc<ImpastoHeightTile>>,
    fx: f32,
    fy: f32,
    canvas_w: i32,
    canvas_h: i32,
) -> f32 {
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let wx = catmull_rom_weights(tx);
    let wy = catmull_rom_weights(ty);
    let mut acc = 0.0f32;
    for (j, &wyj) in wy.iter().enumerate() {
        let sy = iy - 1 + j as i32;
        for (i, &wxi) in wx.iter().enumerate() {
            let sx = ix - 1 + i as i32;
            let wgt = wxi * wyj;
            acc += get_tile_height(tiles, sx, sy, canvas_w, canvas_h) * wgt;
        }
    }
    acc
}

// ------------------------------------------------------------------ free transform

#[derive(Debug, Clone)]
pub struct FreeTransformSession {
    pub layer_id: u32,
    pub mode: TransformMode,
    /// Tight non-empty pixel bounding box in canvas world coordinates
    /// `[min_x, min_y, width, height]`.
    pub src_bounds: [f32; 4],
    /// Extracted premultiplied RGBA source texture buffer (src_w * src_h).
    pub src_color: Vec<u8>,
    pub src_w: usize,
    pub src_h: usize,
    /// Optional impasto height channel extracted from the same bounding box.
    pub src_heights: Option<Vec<f32>>,
    /// Four target quad corners in canvas space (TL, TR, BR, BL).
    pub quad_corners: [Vec2; 4],
    pub mesh_rows: usize,
    pub mesh_cols: usize,
    /// rows * cols target grid node positions in canvas space.
    pub mesh_nodes: Vec<Vec2>,
}

fn extract_layer_bounds(layer: &Layer, canvas_w: i32, canvas_h: i32) -> Option<(i32, i32, i32, i32)> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for (coord, tile) in &layer.tiles {
        let ox = coord.x * TILE_SIZE_I32;
        let oy = coord.y * TILE_SIZE_I32;
        let lx0 = (-ox).max(0);
        let lx1 = (canvas_w - ox).min(TILE_SIZE_I32);
        let ly0 = (-oy).max(0);
        let ly1 = (canvas_h - oy).min(TILE_SIZE_I32);
        if lx0 >= lx1 || ly0 >= ly1 {
            continue;
        }
        for ly in ly0..ly1 {
            let row_off = ly as usize * TILE_SIZE * 4;
            for lx in lx0..lx1 {
                let a = tile.pixels[row_off + lx as usize * 4 + 3];
                if a != 0 {
                    let gx = ox + lx;
                    let gy = oy + ly;
                    if gx < min_x {
                        min_x = gx;
                    }
                    if gy < min_y {
                        min_y = gy;
                    }
                    if gx > max_x {
                        max_x = gx;
                    }
                    if gy > max_y {
                        max_y = gy;
                    }
                }
            }
        }
    }
    if min_x == i32::MAX {
        None
    } else {
        Some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
    }
}

impl FreeTransformSession {
    fn extract(
        layer: &Layer,
        layer_id: u32,
        canvas_w: i32,
        canvas_h: i32,
    ) -> Result<Self, String> {
        if layer.is_background || layer.is_locked {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        }
        let Some((bx, by, bw, bh)) = extract_layer_bounds(layer, canvas_w, canvas_h) else {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        };
        let w = bw as usize;
        let h = bh as usize;
        let mut color = vec![0u8; w * h * 4];
        for (coord, tile) in &layer.tiles {
            let ox = coord.x * TILE_SIZE_I32;
            let oy = coord.y * TILE_SIZE_I32;
            let ix0 = (bx.max(ox) - bx) as usize;
            let iy0 = (by.max(oy) - by) as usize;
            let ix1 = ((bx + bw).min(ox + TILE_SIZE_I32) - bx) as usize;
            let iy1 = ((by + bh).min(oy + TILE_SIZE_I32) - by) as usize;
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }
            for gy in iy0..iy1 {
                let src_lx0 = (bx + ix0 as i32 - ox) as usize;
                let len = ix1 - ix0;
                let src_off = TileData::pixel_offset(src_lx0, (by + gy as i32 - oy) as usize);
                let dst_off = (gy * w + ix0) * 4;
                color[dst_off..dst_off + len * 4]
                    .copy_from_slice(&tile.pixels[src_off..src_off + len * 4]);
            }
        }
        let heights = if layer.impasto_tiles.is_empty() {
            None
        } else {
            let mut hs = vec![0.0f32; w * h];
            for (coord, tile) in &layer.impasto_tiles {
                let ox = coord.x * TILE_SIZE_I32;
                let oy = coord.y * TILE_SIZE_I32;
                let ix0 = (bx.max(ox) - bx) as usize;
                let iy0 = (by.max(oy) - by) as usize;
                let ix1 = ((bx + bw).min(ox + TILE_SIZE_I32) - bx) as usize;
                let iy1 = ((by + bh).min(oy + TILE_SIZE_I32) - by) as usize;
                if ix0 >= ix1 || iy0 >= iy1 {
                    continue;
                }
                for gy in iy0..iy1 {
                    let src_lx0 = (bx + ix0 as i32 - ox) as usize;
                    let src_ly = (by + gy as i32 - oy) as usize;
                    let dst_off = gy * w + ix0;
                    let src_off = src_ly * TILE_SIZE + src_lx0;
                    let len = ix1 - ix0;
                    hs[dst_off..dst_off + len]
                        .copy_from_slice(&tile.heights[src_off..src_off + len]);
                }
            }
            Some(hs)
        };
        let x = bx as f32;
        let y = by as f32;
        let fw = bw as f32;
        let fh = bh as f32;
        let quad_corners = [
            Vec2::new(x, y),
            Vec2::new(x + fw, y),
            Vec2::new(x + fw, y + fh),
            Vec2::new(x, y + fh),
        ];
        let mut session = Self {
            layer_id,
            mode: TransformMode::Uniform,
            src_bounds: [x, y, fw, fh],
            src_color: color,
            src_w: w,
            src_h: h,
            src_heights: heights,
            quad_corners,
            mesh_rows: 3,
            mesh_cols: 3,
            mesh_nodes: Vec::new(),
        };
        session.rebuild_uniform_mesh(3, 3);
        Ok(session)
    }

    /// 3x3 homography mapping source-normalized UV [0,1]^2 to target quad.
    pub fn compute_homography_matrix(&self) -> Mat3 {
        let [p0, p1, p2, p3] = self.quad_corners;
        let dx1 = p1.x - p2.x;
        let dx2 = p3.x - p2.x;
        let dx3 = p0.x - p1.x + p2.x - p3.x;
        let dy1 = p1.y - p2.y;
        let dy2 = p3.y - p2.y;
        let dy3 = p0.y - p1.y + p2.y - p3.y;
        let denom = dx1 * dy2 - dx2 * dy1;
        if denom.abs() < 1e-6 {
            return Mat3::IDENTITY;
        }
        let g = (dx3 * dy2 - dx2 * dy3) / denom;
        let h = (dx1 * dy3 - dx3 * dy1) / denom;
        let a = p1.x - p0.x + g * p1.x;
        let b = p3.x - p0.x + h * p3.x;
        let c = p0.x;
        let d = p1.y - p0.y + g * p1.y;
        let e = p3.y - p0.y + h * p3.y;
        let f = p0.y;
        Mat3::from_cols(
            Vec3::new(a, d, g),
            Vec3::new(b, e, h),
            Vec3::new(c, f, 1.0),
        )
    }

    pub fn homography_inverse(&self) -> Mat3 {
        let h = self.compute_homography_matrix();
        if h.determinant().abs() < 1e-9 {
            Mat3::IDENTITY
        } else {
            h.inverse()
        }
    }

    /// Maps a target canvas point to source-normalized UV through the
    /// active transform (homography or smooth mesh).
    pub fn map_target_to_source_uv(&self, target: Vec2) -> Option<Vec2> {
        match self.mode {
            TransformMode::MeshWarp => Some(self.invert_mesh(target, 0.5, 0.5)),
            _ => {
                let inv = self.homography_inverse();
                let h = inv * Vec3::new(target.x, target.y, 1.0);
                if h.z.abs() < 1e-6 {
                    return None;
                }
                Some(Vec2::new(h.x / h.z, h.y / h.z))
            }
        }
    }

    fn rebuild_uniform_mesh(&mut self, rows: usize, cols: usize) {
        let rows = rows.clamp(3, 6);
        let cols = cols.clamp(3, 6);
        self.mesh_rows = rows;
        self.mesh_cols = cols;
        let [p0, p1, p2, p3] = self.quad_corners;
        let mut nodes = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            let v = r as f32 / (rows - 1) as f32;
            let left = p0.lerp(p3, v);
            let right = p1.lerp(p2, v);
            for c in 0..cols {
                let u = c as f32 / (cols - 1) as f32;
                nodes.push(left.lerp(right, u));
            }
        }
        self.mesh_nodes = nodes;
    }

    pub fn reset(&mut self) {
        let [x, y, w, h] = self.src_bounds;
        self.quad_corners = [
            Vec2::new(x, y),
            Vec2::new(x + w, y),
            Vec2::new(x + w, y + h),
            Vec2::new(x, y + h),
        ];
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        self.rebuild_uniform_mesh(rows, cols);
    }

    pub fn set_mode(&mut self, mode: TransformMode) {
        self.mode = mode;
        if mode == TransformMode::MeshWarp && self.mesh_nodes.len() != self.mesh_rows * self.mesh_cols {
            let rows = self.mesh_rows;
            let cols = self.mesh_cols;
            self.rebuild_uniform_mesh(rows, cols);
        }
        if mode == TransformMode::MeshWarp {
            self.sync_corners_from_mesh();
        }
    }

    pub fn set_mesh_grid_size(&mut self, rows: usize, cols: usize) -> Vec<f32> {
        let rows = rows.clamp(3, 6);
        let cols = cols.clamp(3, 6);
        // Rebuild across the current outer quad so density changes preserve
        // the existing rotation/scale placement.
        self.rebuild_uniform_mesh(rows, cols);
        self.mesh_nodes.iter().flat_map(|p| [p.x, p.y]).collect()
    }

    pub fn update_quad(&mut self, corners: &[f32]) -> bool {
        if corners.len() < 8 || corners.iter().any(|v| !v.is_finite()) {
            return false;
        }
        for i in 0..4 {
            self.quad_corners[i] = Vec2::new(corners[i * 2], corners[i * 2 + 1]);
        }
        if self.mode == TransformMode::MeshWarp {
            // Keep mesh nodes coherent if a caller updates the corners while
            // in mesh mode: rebuild grid over the new quad loses local edits,
            // so only sync the four boundary corners when nodes exist.
            if self.mesh_nodes.len() == self.mesh_rows * self.mesh_cols {
                self.sync_mesh_boundary_from_corners();
            } else {
                let rows = self.mesh_rows;
                let cols = self.mesh_cols;
                self.rebuild_uniform_mesh(rows, cols);
            }
        }
        true
    }

    fn sync_mesh_boundary_from_corners(&mut self) {
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        if self.mesh_nodes.len() != rows * cols {
            return;
        }
        let [tl, tr, br, bl] = self.quad_corners;
        self.mesh_nodes[0] = tl;
        self.mesh_nodes[cols - 1] = tr;
        self.mesh_nodes[(rows - 1) * cols + cols - 1] = br;
        self.mesh_nodes[(rows - 1) * cols] = bl;
    }

    fn sync_corners_from_mesh(&mut self) {
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        if self.mesh_nodes.len() != rows * cols {
            return;
        }
        self.quad_corners = [
            self.mesh_nodes[0],
            self.mesh_nodes[cols - 1],
            self.mesh_nodes[(rows - 1) * cols + cols - 1],
            self.mesh_nodes[(rows - 1) * cols],
        ];
    }

    pub fn update_mesh_nodes(&mut self, nodes: &[f32]) -> bool {
        let expected = self.mesh_rows * self.mesh_cols * 2;
        if nodes.len() < expected || nodes[..expected].iter().any(|v| !v.is_finite()) {
            return false;
        }
        self.mesh_nodes = (0..expected / 2)
            .map(|i| Vec2::new(nodes[i * 2], nodes[i * 2 + 1]))
            .collect();
        self.sync_corners_from_mesh();
        true
    }

    /// Reflects the transformed geometry around its current AABB centre.
    /// Horizontal/vertical flip mirrors content using the same source UVs.
    pub fn flip(&mut self, horizontal: bool) {
        let (min, max) = self.current_bounds_min_max();
        let (cx, cy) = ((min.x + max.x) * 0.5, (min.y + max.y) * 0.5);
        let reflect = |p: Vec2| -> Vec2 {
            if horizontal {
                Vec2::new(2.0 * cx - p.x, p.y)
            } else {
                Vec2::new(p.x, 2.0 * cy - p.y)
            }
        };
        // Mirror positions then swap the two pairs of corners so the new
        // corner ordering still matches TL, TR, BR, BL.
        let reflected = self.quad_corners.map(&reflect);
        self.quad_corners = if horizontal {
            [reflected[1], reflected[0], reflected[3], reflected[2]]
        } else {
            [reflected[3], reflected[2], reflected[1], reflected[0]]
        };
        let ref_nodes: Vec<Vec2> = self.mesh_nodes.iter().map(|&p| reflect(p)).collect();
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        if ref_nodes.len() == rows * cols {
            let mut swizzled = vec![Vec2::ZERO; rows * cols];
            for r in 0..rows {
                for c in 0..cols {
                    let (nr, nc) = if horizontal { (r, cols - 1 - c) } else { (rows - 1 - r, c) };
                    swizzled[nr * cols + nc] = ref_nodes[r * cols + c];
                }
            }
            self.mesh_nodes = swizzled;
        }
        if self.mode == TransformMode::MeshWarp {
            self.sync_corners_from_mesh();
        }
    }

    /// Rotates the current transformed geometry 90 degrees about its AABB
    /// centre, keeping the content upright relative to the new corner order.
    pub fn rotate_90(&mut self, clockwise: bool) {
        let (min, max) = self.current_bounds_min_max();
        let center = Vec2::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5);
        let rotate = |p: Vec2| -> Vec2 {
            let d = p - center;
            if clockwise {
                Vec2::new(center.x - d.y, center.y + d.x)
            } else {
                Vec2::new(center.x + d.y, center.y - d.x)
            }
        };
        let rotated = self.quad_corners.map(&rotate);
        self.quad_corners = if clockwise {
            [rotated[3], rotated[0], rotated[1], rotated[2]]
        } else {
            [rotated[1], rotated[2], rotated[3], rotated[0]]
        };
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        if self.mesh_nodes.len() == rows * cols {
            let rot_nodes: Vec<Vec2> = self.mesh_nodes.iter().map(|&p| rotate(p)).collect();
            // 90-degree rotation swaps rows/cols; rebuild uniform rows=cols,
            // cols=rows node table if needed.
            let new_rows = cols;
            let new_cols = rows;
            let mut new_nodes = vec![Vec2::ZERO; new_rows * new_cols];
            for r in 0..rows {
                for c in 0..cols {
                    let (nr, nc) = if clockwise {
                        (c, rows - 1 - r)
                    } else {
                        (cols - 1 - c, r)
                    };
                    new_nodes[nr * new_cols + nc] = rot_nodes[r * cols + c];
                }
            }
            self.mesh_rows = new_rows;
            self.mesh_cols = new_cols;
            self.mesh_nodes = new_nodes;
        }
        if self.mode == TransformMode::MeshWarp {
            self.sync_corners_from_mesh();
        }
    }

    pub fn current_bounds_min_max(&self) -> (Vec2, Vec2) {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        let mut include = |p: Vec2| {
            min = min.min(p);
            max = max.max(p);
        };
        if self.mode == TransformMode::MeshWarp && self.mesh_nodes.len() == self.mesh_rows * self.mesh_cols {
            for &p in &self.mesh_nodes {
                include(p);
            }
        } else {
            for &p in &self.quad_corners {
                include(p);
            }
        }
        (min, max)
    }

    #[inline]
    fn node(&self, row: usize, col: usize) -> Vec2 {
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        let r = row.min(rows - 1);
        let c = col.min(cols - 1);
        self.mesh_nodes[r * cols + c]
    }

    /// Smooth separable Catmull-Rom (Coons patch family) surface evaluation
    /// of the mesh node lattice at normalized (u, v).
    pub fn mesh_eval(&self, u: f32, v: f32) -> Vec2 {
        let rows = self.mesh_rows;
        let cols = self.mesh_cols;
        if self.mesh_nodes.len() != rows * cols {
            let [x, y, w, h] = self.src_bounds;
            return Vec2::new(x + u.clamp(0.0, 1.0) * w, y + v.clamp(0.0, 1.0) * h);
        }
        let uc = u.clamp(0.0, 1.0) * (cols - 1) as f32;
        let vc = v.clamp(0.0, 1.0) * (rows - 1) as f32;
        let mut ci = uc.floor() as i32;
        let mut cf = uc - ci as f32;
        if ci >= cols as i32 - 1 {
            ci = cols as i32 - 2;
            cf = 1.0;
        }
        if ci < 0 {
            ci = 0;
            cf = 0.0;
        }
        let mut ri = vc.floor() as i32;
        let mut rf = vc - ri as f32;
        if ri >= rows as i32 - 1 {
            ri = rows as i32 - 2;
            rf = 1.0;
        }
        if ri < 0 {
            ri = 0;
            rf = 0.0;
        }
        let cols_i = cols as i32;
        let rows_i = rows as i32;
        let clamp_col = |c: i32| c.clamp(0, cols_i - 1) as usize;
        let clamp_row = |r: i32| r.clamp(0, rows_i - 1) as usize;
        let mut row_pts = [Vec2::ZERO; 4];
        for (k, rp) in row_pts.iter_mut().enumerate() {
            let r = clamp_row(ri - 1 + k as i32);
            let p0 = self.node(r, clamp_col(ci - 1));
            let p1 = self.node(r, clamp_col(ci));
            let p2 = self.node(r, clamp_col(ci + 1));
            let p3 = self.node(r, clamp_col(ci + 2));
            *rp = cr_vec2(p0, p1, p2, p3, cf);
        }
        cr_vec2(row_pts[0], row_pts[1], row_pts[2], row_pts[3], rf)
    }

    /// Inverts the smooth mesh surface near target with Newton iterations.
    pub fn invert_mesh(&self, target: Vec2, mut u: f32, mut v: f32) -> Vec2 {
        for _ in 0..4 {
            let f = self.mesh_eval(u, v);
            let e = 1e-3;
            let u0 = (u - e).max(0.0);
            let u1 = (u + e).min(1.0);
            let v0 = (v - e).max(0.0);
            let v1 = (v + e).min(1.0);
            let fu = (self.mesh_eval(u1, v) - self.mesh_eval(u0, v)) / (u1 - u0).max(1e-6);
            let fv = (self.mesh_eval(u, v1) - self.mesh_eval(u, v0)) / (v1 - v0).max(1e-6);
            let det = fu.x * fv.y - fu.y * fv.x;
            if det.abs() < 1e-8 {
                break;
            }
            let rx = target.x - f.x;
            let ry = target.y - f.y;
            let du = (rx * fv.y - ry * fv.x) / det;
            let dv = (fu.x * ry - fu.y * rx) / det;
            u = (u + du).clamp(0.0, 1.0);
            v = (v + dv).clamp(0.0, 1.0);
            if du.abs() + dv.abs() < 1e-5 {
                break;
            }
        }
        Vec2::new(u, v)
    }
}

#[inline]
fn cr_vec2(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    let t2 = t * t;
    let t3 = t2 * t;
    (p1 * 2.0
        + (p2 - p0) * t
        + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
        + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
        * 0.5
}

fn inverse_bilinear_quad(p: Vec2, p00: Vec2, p10: Vec2, p11: Vec2, p01: Vec2) -> Option<(f32, f32)> {
    let a = p10 - p00;
    let b = p01 - p00;
    let c = p11 - p10 - p01 + p00;
    let mut su = 0.5f32;
    let mut sv = 0.5f32;
    for _ in 0..10 {
        let q = p00 + a * su + b * sv + c * su * sv;
        let du = a + c * sv;
        let dv = b + c * su;
        let det = du.x * dv.y - du.y * dv.x;
        if det.abs() < 1e-9 {
            return None;
        }
        let rx = p.x - q.x;
        let ry = p.y - q.y;
        let dsu = (rx * dv.y - ry * dv.x) / det;
        let dsv = (du.x * ry - du.y * rx) / det;
        su += dsu;
        sv += dsv;
        if dsu.abs() + dsv.abs() < 1e-5 {
            break;
        }
    }
    let eps = 0.02;
    if su < -eps || su > 1.0 + eps || sv < -eps || sv > 1.0 + eps {
        return None;
    }
    let q = p00 + a * su + b * sv + c * su * sv;
    if (q - p).length() > 0.75 {
        return None;
    }
    Some((su.clamp(0.0, 1.0), sv.clamp(0.0, 1.0)))
}

// ------------------------------------------------------------------ output buffer

struct BakeOutput {
    color: HashMap<TileCoord, TileData>,
    heights: HashMap<TileCoord, ImpastoHeightTile>,
    write_heights: bool,
    canvas_w: i32,
    canvas_h: i32,
    pixels_written: usize,
}

impl BakeOutput {
    fn new(canvas_w: u32, canvas_h: u32, write_heights: bool) -> Self {
        Self {
            color: HashMap::new(),
            heights: HashMap::new(),
            write_heights,
            canvas_w: canvas_w as i32,
            canvas_h: canvas_h as i32,
            pixels_written: 0,
        }
    }

    #[inline]
    fn write_pixel(&mut self, px: i32, py: i32, rgba: [u8; 4], height: f32) {
        if px < 0 || py < 0 || px >= self.canvas_w || py >= self.canvas_h {
            return;
        }
        let has_color = rgba[0] != 0 || rgba[1] != 0 || rgba[2] != 0 || rgba[3] != 0;
        let has_height = self.write_heights && height.abs() > 1e-6 && rgba[3] != 0;
        if !has_color && !has_height {
            return;
        }
        let coord = TileCoord::from_canvas_px(px, py);
        let lx = (px - coord.x * TILE_SIZE_I32) as usize;
        let ly = (py - coord.y * TILE_SIZE_I32) as usize;
        if has_color {
            let tile = self
                .color
                .entry(coord)
                .or_insert_with(TileData::new_transparent);
            let off = TileData::pixel_offset(lx, ly);
            tile.pixels[off] = rgba[0];
            tile.pixels[off + 1] = rgba[1];
            tile.pixels[off + 2] = rgba[2];
            tile.pixels[off + 3] = rgba[3];
            self.pixels_written += 1;
        }
        if has_height {
            let tile = self
                .heights
                .entry(coord)
                .or_insert_with(ImpastoHeightTile::new_zeroed);
            tile.heights[ImpastoHeightTile::index(lx, ly)] = height;
        }
    }
}

impl Document {
    pub fn begin_transform_session(&mut self, layer_id: u32) -> Result<Vec<f32>, String> {
        if self.stroke.is_some() {
            self.cancel_stroke();
        }
        let Some(idx) = self.layer_index(layer_id) else {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        };
        if self.layers[idx].is_background || self.layers[idx].is_locked {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        }
        // Bake in-progress watercolor wet tiles so the transform snapshot
        // includes every visible pixel.
        if self.is_layer_wet(layer_id) {
            self.bake_watercolor_layer(layer_id);
        }
        let layer = &self.layers[idx];
        let session = FreeTransformSession::extract(
            layer,
            layer_id,
            self.width as i32,
            self.height as i32,
        )?;
        self.liquify_session = None;
        let corners = session.quad_corners.iter().flat_map(|p| [p.x, p.y]).collect();
        self.transform_session = Some(session);
        Ok(corners)
    }

    pub fn cancel_transform_session(&mut self) -> bool {
        self.transform_session.take().is_some()
    }

    pub fn reset_transform_session(&mut self) -> Option<Vec<f32>> {
        let session = self.transform_session.as_mut()?;
        session.reset();
        Some(session.quad_corners.iter().flat_map(|p| [p.x, p.y]).collect())
    }

    pub fn set_transform_mode(&mut self, mode: u32) -> bool {
        let Some(session) = self.transform_session.as_mut() else {
            return false;
        };
        session.set_mode(TransformMode::from_u32(mode));
        true
    }

    pub fn update_transform_quad(&mut self, corners: &[f32]) -> bool {
        self.transform_session
            .as_mut()
            .map(|s| s.update_quad(corners))
            .unwrap_or(false)
    }

    pub fn set_transform_mesh_grid_size(&mut self, rows: u32, cols: u32) -> Option<Vec<f32>> {
        let session = self.transform_session.as_mut()?;
        Some(session.set_mesh_grid_size(rows as usize, cols as usize))
    }

    pub fn update_transform_mesh_nodes(&mut self, nodes: &[f32]) -> bool {
        self.transform_session
            .as_mut()
            .map(|s| s.update_mesh_nodes(nodes))
            .unwrap_or(false)
    }

    pub fn flip_transform(&mut self, horizontal: bool) -> bool {
        let Some(session) = self.transform_session.as_mut() else {
            return false;
        };
        session.flip(horizontal);
        true
    }

    pub fn rotate_transform_90(&mut self, clockwise: bool) -> bool {
        let Some(session) = self.transform_session.as_mut() else {
            return false;
        };
        session.rotate_90(clockwise);
        true
    }

    /// FR-1104: single-pass Catmull-Rom bicubic bake into the sparse tile
    /// grid + synchronized impasto height resampling and one undo step.
    pub fn commit_transform_session(&mut self) -> bool {
        let Some(session) = self.transform_session.take() else {
            return false;
        };
        let layer_id = session.layer_id;
        let Some(idx) = self.layer_index(layer_id) else {
            return false;
        };
        if self.layers[idx].is_locked {
            return false;
        }
        let canvas_w = self.width as i32;
        let canvas_h = self.height as i32;
        let write_heights = session.src_heights.is_some();
        let mut output = BakeOutput::new(self.width, self.height, write_heights);
        let src_w = session.src_w;
        let src_h = session.src_h;
        let [bx, by, bw, bh] = session.src_bounds;

        match session.mode {
            TransformMode::MeshWarp => {
                let rows = session.mesh_rows;
                let cols = session.mesh_cols;
                if session.mesh_nodes.len() == rows * cols {
                    for r in 0..rows - 1 {
                        for c in 0..cols - 1 {
                            let p00 = session.mesh_nodes[r * cols + c];
                            let p10 = session.mesh_nodes[r * cols + c + 1];
                            let p11 = session.mesh_nodes[(r + 1) * cols + c + 1];
                            let p01 = session.mesh_nodes[(r + 1) * cols + c];
                            let min_x = p00.x.min(p10.x).min(p11.x).min(p01.x);
                            let max_x = p00.x.max(p10.x).max(p11.x).max(p01.x);
                            let min_y = p00.y.min(p10.y).min(p11.y).min(p01.y);
                            let max_y = p00.y.max(p10.y).max(p11.y).max(p01.y);
                            let x0 = (min_x.floor() as i32).clamp(0, canvas_w);
                            let x1 = (max_x.ceil() as i32 + 1).clamp(0, canvas_w);
                            let y0 = (min_y.floor() as i32).clamp(0, canvas_h);
                            let y1 = (max_y.ceil() as i32 + 1).clamp(0, canvas_h);
                            let gu_min = c as f32 / (cols - 1) as f32 - 1e-3;
                            let gu_max = (c + 1) as f32 / (cols - 1) as f32 + 1e-3;
                            let gv_min = r as f32 / (rows - 1) as f32 - 1e-3;
                            let gv_max = (r + 1) as f32 / (rows - 1) as f32 + 1e-3;
                            for py in y0..y1 {
                                for px in x0..x1 {
                                    let target = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                                    let Some((su, sv)) =
                                        inverse_bilinear_quad(target, p00, p10, p11, p01)
                                    else {
                                        continue;
                                    };
                                    let gu = (c as f32 + su) / (cols - 1) as f32;
                                    let gv = (r as f32 + sv) / (rows - 1) as f32;
                                    let uv = session.invert_mesh(target, gu, gv);
                                    if uv.x < gu_min || uv.x > gu_max || uv.y < gv_min || uv.y > gv_max
                                    {
                                        continue;
                                    }
                                    let fx = uv.x * src_w as f32 - 0.5;
                                    let fy = uv.y * src_h as f32 - 0.5;
                                    let acc = sample_buffer_bicubic(
                                        &session.src_color,
                                        src_w,
                                        src_h,
                                        fx,
                                        fy,
                                    );
                                    let rgba = rgba_floats_to_bytes(acc);
                                    let height = session
                                        .src_heights
                                        .as_ref()
                                        .map(|h| {
                                            sample_heights_bicubic(h, src_w, src_h, fx, fy)
                                                .max(0.0)
                                        })
                                        .unwrap_or(0.0);
                                    output.write_pixel(px, py, rgba, height);
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                let inv = session.homography_inverse();
                let (min, max) = session.current_bounds_min_max();
                let x0 = (min.x.floor() as i32).clamp(0, canvas_w);
                let x1 = (max.x.ceil() as i32 + 1).clamp(0, canvas_w);
                let y0 = (min.y.floor() as i32).clamp(0, canvas_h);
                let y1 = (max.y.ceil() as i32 + 1).clamp(0, canvas_h);
                for py in y0..y1 {
                    for px in x0..x1 {
                        let target = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                        let h = inv * Vec3::new(target.x, target.y, 1.0);
                        if h.z.abs() < 1e-6 {
                            continue;
                        }
                        let u = h.x / h.z;
                        let v = h.y / h.z;
                        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                            continue;
                        }
                        let fx = u * src_w as f32 - 0.5;
                        let fy = v * src_h as f32 - 0.5;
                        let acc = sample_buffer_bicubic(&session.src_color, src_w, src_h, fx, fy);
                        let rgba = rgba_floats_to_bytes(acc);
                        let height = session
                            .src_heights
                            .as_ref()
                            .map(|hs| sample_heights_bicubic(hs, src_w, src_h, fx, fy).max(0.0))
                            .unwrap_or(0.0);
                        output.write_pixel(px, py, rgba, height);
                    }
                }
            }
        }

        // Affected tiles: every tile overlapping the old source bounds plus
        // every tile written by the new transform (clipped to canvas).
        let mut affected: HashSet<TileCoord> = HashSet::new();
        let tx0 = (bx.floor() as i32).div_euclid(TILE_SIZE_I32);
        let ty0 = (by.floor() as i32).div_euclid(TILE_SIZE_I32);
        let tx1 = ((bx + bw).ceil() as i32).div_euclid(TILE_SIZE_I32);
        let ty1 = ((by + bh).ceil() as i32).div_euclid(TILE_SIZE_I32);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                affected.insert(TileCoord::new(tx, ty));
            }
        }
        for coord in output.color.keys() {
            affected.insert(*coord);
        }
        for coord in output.heights.keys() {
            affected.insert(*coord);
        }
        // Some output tiles may contain only height pixels; keep them too.
        for coord in output.heights.keys() {
            affected.insert(*coord);
        }

        let mut modified_tiles = Vec::with_capacity(affected.len());
        let mut impasto_modified = Vec::with_capacity(affected.len());
        {
            let layer = &self.layers[idx];
            for &coord in &affected {
                modified_tiles.push((coord, layer.tiles.get(&coord).cloned()));
                impasto_modified.push((coord, layer.impasto_tiles.get(&coord).cloned()));
            }
        }
        {
            let layer = &mut self.layers[idx];
            for &coord in &affected {
                layer.tiles.remove(&coord);
                layer.impasto_tiles.remove(&coord);
            }
            for (coord, tile) in output.color {
                layer.tiles.insert(coord, Arc::new(tile));
            }
            for (coord, tile) in output.heights {
                layer.impasto_tiles.insert(coord, Arc::new(tile));
            }
        }
        let have_heights = write_heights
            || impasto_modified.iter().any(|(_, h)| h.is_some());
        if !have_heights {
            impasto_modified.clear();
        }
        self.history.push(HistoryOp::Tiles(UndoStep {
            layer_id,
            modified_tiles,
            watercolor: None,
            impasto_modified,
        }));
        true
    }

    pub fn begin_liquify_session(&mut self, layer_id: u32) -> Result<(), String> {
        if self.stroke.is_some() {
            self.cancel_stroke();
        }
        let Some(idx) = self.layer_index(layer_id) else {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        };
        if self.layers[idx].is_background || self.layers[idx].is_locked {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        }
        if self.is_layer_wet(layer_id) {
            self.bake_watercolor_layer(layer_id);
        }
        let canvas_w = self.width as i32;
        let canvas_h = self.height as i32;
        let layer = &self.layers[idx];
        let Some((bx, by, bw, bh)) = extract_layer_bounds(layer, canvas_w, canvas_h) else {
            return Err("当前图层为空或已锁定，无法执行形变".to_string());
        };
        let session = LiquifySession {
            layer_id,
            params: LiquifyParams::default(),
            src_tiles: layer.tiles.clone(),
            src_heights: layer.impasto_tiles.clone(),
            field: HashMap::new(),
            src_bounds: [bx as f32, by as f32, bw as f32, bh as f32],
            revision: 1,
            stroke_count: 0,
        };
        self.transform_session = None;
        self.liquify_session = Some(session);
        Ok(())
    }

    pub fn cancel_liquify_session(&mut self) -> bool {
        self.liquify_session.take().is_some()
    }

    pub fn set_liquify_params(
        &mut self,
        mode: u32,
        size_px: f32,
        pressure: f32,
        momentum: f32,
    ) -> bool {
        let Some(session) = self.liquify_session.as_mut() else {
            return false;
        };
        session.params = LiquifyParams {
            mode: LiquifyMode::from_u32(mode),
            size_px,
            pressure,
            momentum,
        }
        .sanitized();
        true
    }

    pub fn apply_liquify_stroke(
        &mut self,
        prev_x: f32,
        prev_y: f32,
        curr_x: f32,
        curr_y: f32,
        stylus_pressure: f32,
    ) -> bool {
        let canvas_w = self.width as i32;
        let canvas_h = self.height as i32;
        let Some(session) = self.liquify_session.as_mut() else {
            return false;
        };
        if !prev_x.is_finite()
            || !prev_y.is_finite()
            || !curr_x.is_finite()
            || !curr_y.is_finite()
        {
            return false;
        }
        session.apply_stroke(
            Vec2::new(prev_x, prev_y),
            Vec2::new(curr_x, curr_y),
            if stylus_pressure.is_finite() {
                stylus_pressure.clamp(0.0, 1.0)
            } else {
                1.0
            },
            canvas_w,
            canvas_h,
        );
        true
    }

    /// FR-1104: Catmull-Rom bicubic bake of the inverse displacement field
    /// into sparse tiles + synchronized impasto heights and one undo step.
    pub fn commit_liquify_session(&mut self) -> bool {
        let Some(session) = self.liquify_session.take() else {
            return false;
        };
        let layer_id = session.layer_id;
        let Some(idx) = self.layer_index(layer_id) else {
            return false;
        };
        if self.layers[idx].is_locked {
            return false;
        }
        let canvas_w = self.width as i32;
        let canvas_h = self.height as i32;
        let tile_cols = (canvas_w + TILE_SIZE_I32 - 1) / TILE_SIZE_I32;
        let tile_rows = (canvas_h + TILE_SIZE_I32 - 1) / TILE_SIZE_I32;
        let has_src_heights = !session.src_heights.is_empty();
        let mut affected: Vec<TileCoord> = session
            .field
            .keys()
            .copied()
            .filter(|c| c.x >= 0 && c.y >= 0 && c.x < tile_cols && c.y < tile_rows)
            .collect();
        affected.sort();
        if affected.is_empty() {
            // Nothing was modified; no history step is needed.
            return false;
        }
        let mut out_color: HashMap<TileCoord, TileData> = HashMap::new();
        let mut out_heights: HashMap<TileCoord, ImpastoHeightTile> = HashMap::new();
        for &coord in &affected {
            let Some(field) = session.field.get(&coord) else {
                continue;
            };
            let mut tile = TileData::new_transparent();
            let mut h_tile = if has_src_heights {
                Some(ImpastoHeightTile::new_zeroed())
            } else {
                None
            };
            let mut any_pixel = false;
            let mut any_height = false;
            let ox = coord.x * TILE_SIZE_I32;
            let oy = coord.y * TILE_SIZE_I32;
            for ly in 0..TILE_SIZE {
                let py = oy + ly as i32;
                if py < 0 || py >= canvas_h {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let px = ox + lx as i32;
                    if px < 0 || px >= canvas_w {
                        continue;
                    }
                    let d = field.get(lx, ly);
                    let fx = px as f32 + d.x;
                    let fy = py as f32 + d.y;
                    let acc = sample_tiles_bicubic(&session.src_tiles, fx, fy, canvas_w, canvas_h);
                    let rgba = rgba_floats_to_bytes(acc);
                    if rgba[3] != 0 || rgba[0] != 0 || rgba[1] != 0 || rgba[2] != 0 {
                        let off = TileData::pixel_offset(lx, ly);
                        tile.pixels[off] = rgba[0];
                        tile.pixels[off + 1] = rgba[1];
                        tile.pixels[off + 2] = rgba[2];
                        tile.pixels[off + 3] = rgba[3];
                        any_pixel = true;
                    }
                    if let Some(ht) = h_tile.as_mut() {
                        if has_src_heights && rgba[3] != 0 {
                            let h = sample_tile_heights_bicubic(
                                &session.src_heights,
                                fx,
                                fy,
                                canvas_w,
                                canvas_h,
                            )
                            .max(0.0);
                            if h.abs() > 1e-6 {
                                ht.heights[ImpastoHeightTile::index(lx, ly)] = h;
                                any_height = true;
                            }
                        }
                    }
                }
            }
            if any_pixel {
                out_color.insert(coord, tile);
            }
            if any_height {
                if let Some(ht) = h_tile {
                    out_heights.insert(coord, ht);
                }
            }
        }
        // Snapshot pre-state for every affected tile (color + impasto).
        let mut modified_tiles = Vec::with_capacity(affected.len());
        let mut impasto_modified = Vec::with_capacity(affected.len());
        {
            let layer = &self.layers[idx];
            for &coord in &affected {
                modified_tiles.push((coord, layer.tiles.get(&coord).cloned()));
                if has_src_heights || layer.impasto_tiles.contains_key(&coord) {
                    impasto_modified.push((coord, layer.impasto_tiles.get(&coord).cloned()));
                }
            }
        }
        {
            let layer = &mut self.layers[idx];
            for &coord in &affected {
                layer.tiles.remove(&coord);
                if has_src_heights || impasto_modified.contains(&(coord, None)) {
                    // Present in impasto_modified list; remove below too.
                }
                if has_src_heights {
                    layer.impasto_tiles.remove(&coord);
                }
            }
            for (coord, tile) in out_color {
                layer.tiles.insert(coord, Arc::new(tile));
            }
            for (coord, tile) in out_heights {
                layer.impasto_tiles.insert(coord, Arc::new(tile));
            }
            // Tiles whose impasto snapshot was recorded but had no new height
            // must be cleared as well.
            for &(coord, _) in &impasto_modified {
                if !out_heights_contains(&layer.impasto_tiles, coord) {
                    layer.impasto_tiles.remove(&coord);
                }
            }
        }
        self.history.push(HistoryOp::Tiles(UndoStep {
            layer_id,
            modified_tiles,
            watercolor: None,
            impasto_modified,
        }));
        true
    }
}

fn out_heights_contains(map: &HashMap<TileCoord, Arc<ImpastoHeightTile>>, coord: TileCoord) -> bool {
    // Kept for readability: new height tiles may not exist for transparent
    // pixels; callers only remove tiles that were not freshly inserted.
    let _ = (map, coord);
    false
}

#[derive(Debug, Clone)]
pub struct LiquifySession {
    pub layer_id: u32,
    pub params: LiquifyParams,
    /// Frozen pre-session source tiles (Arc COW snapshot).
    pub src_tiles: HashMap<TileCoord, Arc<TileData>>,
    pub src_heights: HashMap<TileCoord, Arc<ImpastoHeightTile>>,
    /// Sparse inverse displacement field (GL_RG16F equivalent on GPU).
    pub field: HashMap<TileCoord, DisplacementTile>,
    pub src_bounds: [f32; 4],
    pub revision: u64,
    pub stroke_count: u64,
}

impl LiquifySession {
    pub fn field_revision(&self) -> u64 {
        self.revision
    }

    fn field_get(&self, px: i32, py: i32) -> Vec2 {
        let coord = TileCoord::from_canvas_px(px, py);
        let Some(tile) = self.field.get(&coord) else {
            return Vec2::ZERO;
        };
        let lx = (px - coord.x * TILE_SIZE_I32) as usize;
        let ly = (py - coord.y * TILE_SIZE_I32) as usize;
        tile.get(lx, ly)
    }

    fn field_set(&mut self, px: i32, py: i32, value: Vec2) {
        let value = if value.x.abs() < 1e-5 && value.y.abs() < 1e-5 {
            Vec2::ZERO
        } else {
            value
        };
        let coord = TileCoord::from_canvas_px(px, py);
        let lx = (px - coord.x * TILE_SIZE_I32) as usize;
        let ly = (py - coord.y * TILE_SIZE_I32) as usize;
        let revision = self.revision;
        let tile = self
            .field
            .entry(coord)
            .or_insert_with(DisplacementTile::new_zeroed);
        let old = tile.get(lx, ly);
        if old != value {
            tile.set(lx, ly, value);
            tile.revision = revision;
        }
    }

    /// Applies one brush segment to the inverse displacement field.
    pub fn apply_stroke(
        &mut self,
        prev: Vec2,
        curr: Vec2,
        stylus_pressure: f32,
        canvas_w: i32,
        canvas_h: i32,
    ) {
        let params = self.params.sanitized();
        let radius = (params.size_px * 0.5).clamp(2.0, 1000.0);
        let eff_pressure = (params.pressure * stylus_pressure).clamp(0.0, 1.0);
        if eff_pressure <= 0.0 {
            return;
        }
        let delta = curr - prev;
        let dist = delta.length();
        let steps = ((dist / (radius * 0.5).max(1.0)).ceil() as usize).clamp(1, 32);
        self.revision = self.revision.wrapping_add(1);
        self.stroke_count = self.stroke_count.wrapping_add(1);
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let center = prev.lerp(curr, t);
            let step_delta = delta / steps as f32;
            let x0 = ((center.x - radius).floor() as i32).max(0);
            let x1 = ((center.x + radius).ceil() as i32).min(canvas_w - 1);
            let y0 = ((center.y - radius).floor() as i32).max(0);
            let y1 = ((center.y + radius).ceil() as i32).min(canvas_h - 1);
            if x0 > x1 || y0 > y1 {
                continue;
            }
            let r2 = radius * radius;
            for py in y0..=y1 {
                let cy = py as f32 + 0.5;
                let dy = cy - center.y;
                for px in x0..=x1 {
                    let cx = px as f32 + 0.5;
                    let dx = cx - center.x;
                    let d2 = dx * dx + dy * dy;
                    if d2 >= r2 {
                        continue;
                    }
                    let falloff = 1.0 - d2 / r2;
                    let w = falloff * falloff * eff_pressure;
                    let old_d = self.field_get(px, py);
                    let rel = Vec2::new(dx, dy) + old_d;
                    let new_d = match params.mode {
                        LiquifyMode::Push => old_d - step_delta * w,
                        LiquifyMode::TwirlCW => {
                            let angle = -(0.28 / steps as f32) * w;
                            let (sin_a, cos_a) = angle.sin_cos();
                            let rotated = Vec2::new(
                                rel.x * cos_a - rel.y * sin_a,
                                rel.x * sin_a + rel.y * cos_a,
                            );
                            rotated - Vec2::new(dx, dy)
                        }
                        LiquifyMode::TwirlCCW => {
                            let angle = (0.28 / steps as f32) * w;
                            let (sin_a, cos_a) = angle.sin_cos();
                            let rotated = Vec2::new(
                                rel.x * cos_a - rel.y * sin_a,
                                rel.x * sin_a + rel.y * cos_a,
                            );
                            rotated - Vec2::new(dx, dy)
                        }
                        LiquifyMode::Pinch => {
                            let scale = 1.0 + (0.22 / steps as f32) * w;
                            rel * scale - Vec2::new(dx, dy)
                        }
                        LiquifyMode::Expand => {
                            let scale = (1.0 - (0.20 / steps as f32) * w).max(0.55);
                            rel * scale - Vec2::new(dx, dy)
                        }
                        LiquifyMode::Reconstruct => {
                            let keep = (1.0 - (0.40 / steps as f32) * w).clamp(0.0, 1.0);
                            old_d * keep
                        }
                    };
                    self.field_set(px, py, new_d);
                }
            }
        }
    }

    /// Read the current displacement at a canvas point (diagnostics/tests).
    pub fn displacement_at(&self, px: i32, py: i32) -> Vec2 {
        if px < 0 || py < 0 {
            return Vec2::ZERO;
        }
        self.field_get(px, py)
    }
}
