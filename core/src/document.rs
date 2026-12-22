use crate::brush::{Dab, StrokeInterpolator, StrokePoint, Tool};
use crate::history::{History, HistoryOp, UndoStep, MAX_UNDO_STEPS, TRIM_UNDO_STEPS};
use crate::layer::{argb_to_rgba, Layer};
use crate::tile::{TileCoord, TileData, TILE_SIZE, TILE_SIZE_I32};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const CANVAS_DEFAULT: u32 = 2048;
pub const MAX_DRAW_LAYERS: usize = 10;
pub const BACKGROUND_LAYER_ID: u32 = 1;
pub const FIRST_PAINT_LAYER_ID: u32 = 2;

pub const PAPER_WHITE: u32 = 0xFFFF_FFFF;
pub const PAPER_CREAM: u32 = 0xFFF5_EBD3;
pub const PAPER_GRAY: u32 = 0xFFD8_DCE2;
pub const PAPER_BLACK: u32 = 0xFF16_171A;

/// State of the stroke currently being drawn. Pixel writes go straight into
/// COW tiles; the original Arc of each touched tile is kept for undo/redo or
/// for rollback on ACTION_CANCEL.
///
/// Each dab is accumulated into a per-pixel coverage mask (max coverage) and
/// the layer tile pixel is recomputed as `before + stroke` with the stroke
/// opacity applied once. That keeps a 50%-opacity stroke uniformly 50%
/// translucent even though consecutive dabs overlap (12% spacing), and gives
/// the eraser the same single-pass DstOut behaviour.
pub struct ActiveStroke {
    pub layer_id: u32,
    pub tool: Tool,
    pub opacity: f32,
    pub color_argb: u32,
    pub interp: StrokeInterpolator,
    pub before: HashMap<TileCoord, Option<Arc<TileData>>>,
    pub mask: HashMap<TileCoord, Vec<u8>>,
    pub touched_order: Vec<TileCoord>,
}

pub struct Document {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub bg_color: u32,
    /// Per-canvas stroke stabilizer strength (0.0 ~ 1.0), persisted with the
    /// project file (FR-205 "按画布独立记忆").
    pub stabilizer_level: f32,
    /// Bottom -> top. Index 0 is always the locked paper background layer.
    pub layers: Vec<Layer>,
    pub active_layer_id: u32,
    pub next_layer_id: u32,
    pub next_layer_number: u32,
    pub history: History,
    pub stroke: Option<ActiveStroke>,
}

impl Document {
    pub fn new(width: u32, height: u32, bg_color: u32) -> Self {
        Self::new_with_dpi(width, height, bg_color, 300)
    }

    pub fn new_with_dpi(width: u32, height: u32, bg_color: u32, dpi: u32) -> Self {
        let width = width.clamp(64, 4096);
        let height = height.clamp(64, 4096);
        let dpi = dpi.clamp(36, 600);
        let background = Layer::new_background(BACKGROUND_LAYER_ID, bg_color);
        let first = Layer::new_paint_layer(FIRST_PAINT_LAYER_ID, "图层 1".to_string());
        let active_layer_id = first.id;
        Self {
            width,
            height,
            dpi,
            bg_color,
            stabilizer_level: 0.0,
            layers: vec![background, first],
            active_layer_id,
            next_layer_id: FIRST_PAINT_LAYER_ID + 1,
            next_layer_number: 2,
            history: History::new(MAX_UNDO_STEPS),
            stroke: None,
        }
    }

    pub fn from_loaded(
        width: u32,
        height: u32,
        dpi: u32,
        bg_color: u32,
        stabilizer_level: f32,
        layers: Vec<Layer>,
        active_layer_id: u32,
        next_layer_id: u32,
        next_layer_number: u32,
    ) -> Self {
        Self {
            width,
            height,
            dpi: dpi.clamp(36, 600),
            bg_color,
            stabilizer_level: if stabilizer_level.is_finite() {
                stabilizer_level.clamp(0.0, 1.0)
            } else {
                0.0
            },
            layers,
            active_layer_id,
            next_layer_id,
            next_layer_number,
            history: History::new(MAX_UNDO_STEPS),
            stroke: None,
        }
    }

    pub fn tile_cols(&self) -> i32 {
        (self.width as i32 + TILE_SIZE_I32 - 1) / TILE_SIZE_I32
    }

    pub fn tile_rows(&self) -> i32 {
        (self.height as i32 + TILE_SIZE_I32 - 1) / TILE_SIZE_I32
    }

    pub fn layer_index(&self, id: u32) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn layer(&self, id: u32) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn draw_layer_count(&self) -> usize {
        self.layers.iter().filter(|l| !l.is_background).count()
    }

    pub fn active_layer(&self) -> Option<&Layer> {
        self.layer(self.active_layer_id)
    }

    /// Total number of tile pixel buffers currently alive (including tiles
    /// pinned in undo/redo snapshots) - useful for tests and memory reporting.
    pub fn live_tile_count(&self) -> usize {
        self.layers.iter().map(|l| l.tile_count()).sum()
    }

    fn ensure_active_layer(&mut self) {
        let valid = self
            .layers
            .iter()
            .any(|l| l.id == self.active_layer_id && !l.is_background);
        if !valid {
            self.active_layer_id = self
                .layers
                .iter()
                .rev()
                .find(|l| !l.is_background)
                .map(|l| l.id)
                .unwrap_or(0);
        }
    }

    // ----------------------------------------------------------------- layers

    pub fn add_layer(&mut self) -> Option<u32> {
        if self.draw_layer_count() >= MAX_DRAW_LAYERS {
            return None;
        }
        let id = self.next_layer_id;
        let number = self.next_layer_number;
        self.next_layer_id += 1;
        self.next_layer_number += 1;
        let layer = Layer::new_paint_layer(id, format!("图层 {}", number));
        let index = self.layers.len();
        self.layers.push(layer.clone());
        self.active_layer_id = id;
        self.history.push(HistoryOp::LayerAdded { layer, index });
        Some(id)
    }

    pub fn delete_layer(&mut self, id: u32) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background || self.draw_layer_count() <= 1 {
            return false;
        }
        let layer = self.layers.remove(index);
        self.history.push(HistoryOp::LayerDeleted { layer, index });
        if self.active_layer_id == id {
            self.ensure_active_layer();
        }
        true
    }

    pub fn select_layer(&mut self, id: u32) -> bool {
        let selectable = self
            .layers
            .iter()
            .any(|l| l.id == id && !l.is_background);
        if selectable {
            self.active_layer_id = id;
            true
        } else {
            false
        }
    }

    pub fn set_layer_visibility(&mut self, id: u32, visible: bool) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        let before = self.layers[index].is_visible;
        if before == visible {
            return true;
        }
        self.layers[index].is_visible = visible;
        self.history.push(HistoryOp::LayerVisibility {
            layer_id: id,
            before,
            after: visible,
        });
        true
    }

    /// Live opacity update without touching history (used while dragging).
    pub fn set_layer_opacity_live(&mut self, id: u32, opacity: f32) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        self.layers[index].opacity = opacity.clamp(0.0, 1.0);
        true
    }

    /// Commits a single undo step for an opacity drag from before -> current.
    pub fn commit_layer_opacity(&mut self, id: u32, before: f32) -> bool {
        let Some(layer) = self.layer(id) else {
            return false;
        };
        let after = layer.opacity.clamp(0.0, 1.0);
        let before = before.clamp(0.0, 1.0);
        if (after - before).abs() < 1e-4 {
            return false;
        }
        self.history.push(HistoryOp::LayerOpacity {
            layer_id: id,
            before,
            after,
        });
        true
    }

    pub fn set_layer_opacity(&mut self, id: u32, opacity: f32) -> bool {
        let Some(layer) = self.layer(id) else {
            return false;
        };
        let before = layer.opacity;
        self.set_layer_opacity_live(id, opacity);
        self.commit_layer_opacity(id, before)
    }

    pub fn set_background_color(&mut self, argb: u32) -> bool {
        if let Some(bg) = self.layers.iter_mut().find(|l| l.is_background) {
            bg.solid_color = argb;
        } else {
            return false;
        }
        self.bg_color = argb;
        true
    }

    // ----------------------------------------------------------------- strokes

    fn active_paint_index(&self) -> Result<usize, String> {
        let Some(index) = self.layer_index(self.active_layer_id) else {
            return Err("未找到当前图层".to_string());
        };
        let layer = &self.layers[index];
        if layer.is_background || layer.is_locked {
            return Err("背景纸层已锁定，无法绘制".to_string());
        }
        if !layer.is_visible {
            return Err("当前图层已隐藏，无法绘制".to_string());
        }
        Ok(index)
    }

    pub fn begin_stroke(
        &mut self,
        tool: Tool,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
    ) -> Result<Vec<TileCoord>, String> {
        let index = self.active_paint_index()?;
        let layer_id = self.layers[index].id;
        let (interp, first) = StrokeInterpolator::new(p, base_size);
        let mut stroke = ActiveStroke {
            layer_id,
            tool,
            opacity: opacity.clamp(0.0, 1.0),
            color_argb,
            interp,
            before: HashMap::new(),
            mask: HashMap::new(),
            touched_order: Vec::new(),
        };
        let touched = stamp_dab(
            &mut self.layers,
            self.width as i32,
            self.height as i32,
            &mut stroke,
            &first,
        );
        self.stroke = Some(stroke);
        Ok(touched)
    }

    pub fn stroke_to(&mut self, p: StrokePoint) -> Vec<TileCoord> {
        let Some(stroke) = self.stroke.as_mut() else {
            return Vec::new();
        };
        let dabs = stroke.interp.push_point(p, 0.0);
        if dabs.is_empty() {
            return Vec::new();
        }
        let mut set: HashSet<TileCoord> = HashSet::new();
        for dab in &dabs {
            for coord in stamp_dab(
                &mut self.layers,
                self.width as i32,
                self.height as i32,
                stroke,
                dab,
            ) {
                set.insert(coord);
            }
        }
        let mut out: Vec<TileCoord> = set.into_iter().collect();
        out.sort();
        out
    }

    /// Finishes the active stroke and pushes one COW undo step. Returns the
    /// layer id when the stroke actually modified pixels.
    pub fn end_stroke(&mut self) -> Option<u32> {
        let mut stroke = self.stroke.take()?;
        if stroke.touched_order.is_empty() {
            return None;
        }
        let layer_id = stroke.layer_id;
        let mut modified_tiles = Vec::with_capacity(stroke.touched_order.len());
        for coord in &stroke.touched_order {
            let before = stroke.before.remove(coord).unwrap_or(None);
            modified_tiles.push((*coord, before));
        }
        self.history.push(HistoryOp::Tiles(UndoStep {
            layer_id,
            modified_tiles,
        }));
        Some(layer_id)
    }

    /// Cancels the active stroke and rolls every touched tile back to its
    /// original Arc. Returns the tiles that must be re-synced to the GPU.
    pub fn cancel_stroke(&mut self) -> Vec<TileCoord> {
        let Some(mut stroke) = self.stroke.take() else {
            return Vec::new();
        };
        if let Some(index) = self.layer_index(stroke.layer_id) {
            let layer = &mut self.layers[index];
            for coord in &stroke.touched_order {
                if let Some(before) = stroke.before.remove(coord) {
                    match before {
                        Some(arc) => {
                            layer.tiles.insert(*coord, arc);
                        }
                        None => {
                            layer.tiles.remove(coord);
                        }
                    }
                }
            }
        }
        stroke.touched_order
    }

    pub fn is_stroking(&self) -> bool {
        self.stroke.is_some()
    }

    // ----------------------------------------------------------------- history

    fn swap_tiles(&mut self, step: UndoStep) -> UndoStep {
        let layer_id = step.layer_id;
        let mut reverse = Vec::with_capacity(step.modified_tiles.len());
        if let Some(index) = self.layer_index(layer_id) {
            let layer = &mut self.layers[index];
            for (coord, replacement) in step.modified_tiles {
                let current = match replacement {
                    Some(arc) => layer.tiles.insert(coord, arc),
                    None => layer.tiles.remove(&coord),
                };
                reverse.push((coord, current));
            }
        }
        UndoStep {
            layer_id,
            modified_tiles: reverse,
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(op) = self.history.pop_undo() else {
            return false;
        };
        let redo_op = match op {
            HistoryOp::Tiles(step) => HistoryOp::Tiles(self.swap_tiles(step)),
            HistoryOp::LayerAdded { layer, index } => {
                if let Some(pos) = self.layer_index(layer.id) {
                    self.layers.remove(pos);
                }
                self.ensure_active_layer();
                HistoryOp::LayerAdded { layer, index }
            }
            HistoryOp::LayerDeleted { layer, index } => {
                let insert_at = index.min(self.layers.len());
                self.layers.insert(insert_at, layer.clone());
                HistoryOp::LayerDeleted { layer, index }
            }
            HistoryOp::LayerOpacity {
                layer_id,
                before,
                after,
            } => {
                self.set_layer_opacity_live(layer_id, before);
                HistoryOp::LayerOpacity {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerVisibility {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].is_visible = before;
                }
                HistoryOp::LayerVisibility {
                    layer_id,
                    before,
                    after,
                }
            }
        };
        self.history.push_redo(redo_op);
        self.ensure_active_layer();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(op) = self.history.pop_redo() else {
            return false;
        };
        let undo_op = match op {
            HistoryOp::Tiles(step) => HistoryOp::Tiles(self.swap_tiles(step)),
            HistoryOp::LayerAdded { layer, index } => {
                if self.layer_index(layer.id).is_none() {
                    let insert_at = index.min(self.layers.len());
                    self.layers.insert(insert_at, layer.clone());
                }
                if !layer.is_background {
                    self.active_layer_id = layer.id;
                }
                HistoryOp::LayerAdded { layer, index }
            }
            HistoryOp::LayerDeleted { layer, index } => {
                if let Some(pos) = self.layer_index(layer.id) {
                    self.layers.remove(pos);
                }
                self.ensure_active_layer();
                HistoryOp::LayerDeleted { layer, index }
            }
            HistoryOp::LayerOpacity {
                layer_id,
                before,
                after,
            } => {
                self.set_layer_opacity_live(layer_id, after);
                HistoryOp::LayerOpacity {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerVisibility {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].is_visible = after;
                }
                HistoryOp::LayerVisibility {
                    layer_id,
                    before,
                    after,
                }
            }
        };
        self.history.push_undo_keep_redo(undo_op);
        true
    }

    pub fn trim_history(&mut self) {
        self.history.trim_to(TRIM_UNDO_STEPS);
    }

    // ----------------------------------------------------------------- sampling

    /// CPU composite of a single canvas pixel, returned as straight
    /// RGBA8888. Fallback for the GPU eyedropper (and used by unit tests).
    pub fn composite_pixel_rgba(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let mut out = [0f32; 4];
        for layer in &self.layers {
            if !layer.is_visible || layer.opacity <= 0.0 {
                continue;
            }
            let lo = layer.opacity.clamp(0.0, 1.0);
            if layer.is_background {
                let [r, g, b, a] = argb_to_rgba(layer.solid_color);
                let sa = (a as f32 / 255.0) * lo;
                if sa <= 0.0 {
                    continue;
                }
                blend_premul_f32(
                    &mut out,
                    r as f32 * sa,
                    g as f32 * sa,
                    b as f32 * sa,
                    sa,
                );
                continue;
            }
            let coord = TileCoord::from_canvas_px(x, y);
            let Some(arc) = layer.tiles.get(&coord) else {
                continue;
            };
            let lx = (x - coord.x * TILE_SIZE_I32) as usize;
            let ly = (y - coord.y * TILE_SIZE_I32) as usize;
            let off = TileData::pixel_offset(lx, ly);
            let a = arc.pixels[off + 3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            blend_premul_f32(
                &mut out,
                arc.pixels[off] as f32 * lo,
                arc.pixels[off + 1] as f32 * lo,
                arc.pixels[off + 2] as f32 * lo,
                a * lo,
            );
        }
        let a = out[3];
        let (r, g, b) = if a <= 0.0 {
            (0.0, 0.0, 0.0)
        } else {
            (out[0] / a, out[1] / a, out[2] / a)
        };
        Some([
            r.clamp(0.0, 255.0) as u8,
            g.clamp(0.0, 255.0) as u8,
            b.clamp(0.0, 255.0) as u8,
            (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
        ])
    }

    /// 3x3 mean eyedropper sample in canvas space (FR-206 accuracy fallback).
    /// Returns a straight ARGB8888 colour, or None when the point is outside
    /// the canvas.
    pub fn sample_canvas_argb(&self, cx: i32, cy: i32) -> Option<u32> {
        if cx < 0 || cy < 0 || cx >= self.width as i32 || cy >= self.height as i32 {
            return None;
        }
        let mut acc = [0f32; 3];
        let mut n = 0f32;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if let Some(px) = self.composite_pixel_rgba(cx + dx, cy + dy) {
                    acc[0] += px[0] as f32;
                    acc[1] += px[1] as f32;
                    acc[2] += px[2] as f32;
                    n += 1.0;
                }
            }
        }
        if n <= 0.0 {
            return None;
        }
        let r = (acc[0] / n + 0.5).clamp(0.0, 255.0) as u32;
        let g = (acc[1] / n + 0.5).clamp(0.0, 255.0) as u32;
        let b = (acc[2] / n + 0.5).clamp(0.0, 255.0) as u32;
        Some(0xFF00_0000 | (r << 16) | (g << 8) | b)
    }

    // ----------------------------------------------------------------- export

    /// Composites all visible layers bottom -> top into a straight-alpha
    /// RGBA8888 buffer of width * height * 4 bytes (for PNG encoding).
    pub fn composite_rgba(&self) -> Vec<u8> {
        composite_layers_rgba(&self.layers, self.width, self.height)
    }
}

/// Composites the given layer stack (bottom -> top) into a straight-alpha
/// RGBA8888 buffer. Shared by PNG export, the gallery thumbnail generator and
/// the CPU eyedropper fallback.
pub fn composite_layers_rgba(layers: &[Layer], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    // Premultiplied RGBA bytes.
    let mut out = vec![0u8; w * h * 4];

    for layer in layers {
        if !layer.is_visible {
            continue;
        }
        let layer_opacity = layer.opacity.clamp(0.0, 1.0);
        if layer_opacity <= 0.0 {
            continue;
        }
        if layer.is_background {
            let [r, g, b, a] = argb_to_rgba(layer.solid_color);
            let sa = (a as f32 / 255.0) * layer_opacity;
            if sa <= 0.0 {
                continue;
            }
            let sr = r as f32 * sa;
            let sg = g as f32 * sa;
            let sb = b as f32 * sa;
            for px in out.chunks_exact_mut(4) {
                blend_premul(px, sr, sg, sb, sa);
            }
            continue;
        }

        for (coord, arc) in &layer.tiles {
            let ox = coord.x * TILE_SIZE_I32;
            let oy = coord.y * TILE_SIZE_I32;
            let tile = &arc.pixels;
            for ly in 0..TILE_SIZE {
                let py = oy + ly as i32;
                if py < 0 || py >= h as i32 {
                    continue;
                }
                let row_dst = (py as usize) * w * 4;
                for lx in 0..TILE_SIZE {
                    let px_x = ox + lx as i32;
                    if px_x < 0 || px_x >= w as i32 {
                        continue;
                    }
                    let toff = (ly * TILE_SIZE + lx) * 4;
                    let a = tile[toff + 3] as f32 / 255.0;
                    if a <= 0.0 {
                        continue;
                    }
                    let sr = tile[toff] as f32 * layer_opacity;
                    let sg = tile[toff + 1] as f32 * layer_opacity;
                    let sb = tile[toff + 2] as f32 * layer_opacity;
                    let sa = a * layer_opacity;
                    let doff = row_dst + (px_x as usize) * 4;
                    blend_premul(&mut out[doff..doff + 4], sr, sg, sb, sa);
                }
            }
        }
    }

    // Premultiplied -> straight alpha for PNG storage.
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let af = a as f32;
            px[0] = ((px[0] as f32 * 255.0) / af + 0.5).min(255.0) as u8;
            px[1] = ((px[1] as f32 * 255.0) / af + 0.5).min(255.0) as u8;
            px[2] = ((px[2] as f32 * 255.0) / af + 0.5).min(255.0) as u8;
        }
    }
    out
}

#[inline]
fn blend_premul_f32(dst: &mut [f32; 4], sr: f32, sg: f32, sb: f32, sa: f32) {
    let inv = 1.0 - sa;
    dst[0] = sr + dst[0] * inv;
    dst[1] = sg + dst[1] * inv;
    dst[2] = sb + dst[2] * inv;
    dst[3] = sa + dst[3] * inv;
}
#[inline]
fn blend_premul(dst: &mut [u8], sr: f32, sg: f32, sb: f32, sa: f32) {
    let inv = 1.0 - sa;
    dst[0] = (sr + dst[0] as f32 * inv + 0.5).min(255.0) as u8;
    dst[1] = (sg + dst[1] as f32 * inv + 0.5).min(255.0) as u8;
    dst[2] = (sb + dst[2] as f32 * inv + 0.5).min(255.0) as u8;
    dst[3] = (sa * 255.0 + dst[3] as f32 * inv + 0.5).min(255.0) as u8;
}

/// Rasterizes one round dab into the sparse tile grid. Writes premultiplied
/// RGBA: hard round brush uses source-over, eraser uses DstOut. Returns the
/// tile coordinates whose pixels were modified.
fn stamp_dab(
    layers: &mut [Layer],
    canvas_w: i32,
    canvas_h: i32,
    stroke: &mut ActiveStroke,
    dab: &Dab,
) -> Vec<TileCoord> {
    let Some(layer_index) = layers.iter().position(|l| l.id == stroke.layer_id) else {
        return Vec::new();
    };
    let layer = &mut layers[layer_index];

    let radius = dab.radius.max(0.05);
    let aa = 0.75_f32; // 1.5px antialiased edge ramp
    let outer = radius + aa;

    let min_x = ((dab.x - outer).floor() as i32).max(0);
    let max_x = ((dab.x + outer).ceil() as i32).min(canvas_w);
    let min_y = ((dab.y - outer).floor() as i32).max(0);
    let max_y = ((dab.y + outer).ceil() as i32).min(canvas_h);
    if min_x >= max_x || min_y >= max_y {
        return Vec::new();
    }

    let opacity = stroke.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return Vec::new();
    }
    let is_eraser = stroke.tool == Tool::Eraser;
    let [cr, cg, cb, _] = argb_to_rgba(stroke.color_argb);
    let cr = cr as f32;
    let cg = cg as f32;
    let cb = cb as f32;

    let tx0 = min_x.div_euclid(TILE_SIZE_I32);
    let tx1 = (max_x - 1).div_euclid(TILE_SIZE_I32);
    let ty0 = min_y.div_euclid(TILE_SIZE_I32);
    let ty1 = (max_y - 1).div_euclid(TILE_SIZE_I32);

    let inner2 = (radius - aa).max(0.0).powi(2);
    let outer2 = outer * outer;
    let mut touched = Vec::new();

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let ox = tx * TILE_SIZE_I32;
            let oy = ty * TILE_SIZE_I32;
            let px0 = min_x.max(ox);
            let px1 = max_x.min(ox + TILE_SIZE_I32);
            let py0 = min_y.max(oy);
            let py1 = max_y.min(oy + TILE_SIZE_I32);

            // Cheap circle-vs-tile reject before allocating or cloning a tile.
            let nx = dab.x.clamp(px0 as f32, px1 as f32);
            let ny = dab.y.clamp(py0 as f32, py1 as f32);
            let ddx = dab.x - nx;
            let ddy = dab.y - ny;
            if ddx * ddx + ddy * ddy >= outer2 {
                continue;
            }

            let coord = TileCoord::new(tx, ty);
            if !stroke.before.contains_key(&coord) {
                let previous = layer.tiles.get(&coord).cloned();
                stroke.before.insert(coord, previous);
                stroke.touched_order.push(coord);
            }
            // Keep a cheap handle on the pre-stroke pixels of this tile.
            let base_tile: Option<Arc<TileData>> =
                stroke.before.get(&coord).and_then(|o| o.clone());
            let tile = layer.get_tile_mut(coord);
            let mask_tile = stroke
                .mask
                .entry(coord)
                .or_insert_with(|| vec![0u8; TILE_SIZE * TILE_SIZE]);

            for py in py0..py1 {
                let dy = py as f32 + 0.5 - dab.y;
                let dy2 = dy * dy;
                if dy2 >= outer2 {
                    continue;
                }
                for px in px0..px1 {
                    let dx = px as f32 + 0.5 - dab.x;
                    let d2 = dx * dx + dy2;
                    if d2 >= outer2 {
                        continue;
                    }
                    let coverage = if d2 <= inner2 {
                        1.0
                    } else {
                        (radius + aa - d2.sqrt()).clamp(0.0, 1.0)
                    };
                    if coverage <= 0.0 {
                        continue;
                    }
                    let lx = (px - ox) as usize;
                    let ly = (py - oy) as usize;
                    let off = TileData::pixel_offset(lx, ly);
                    let cov8 = (coverage * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    let m = &mut mask_tile[ly * TILE_SIZE + lx];
                    if cov8 <= *m {
                        continue;
                    }
                    *m = cov8;
                    let a = opacity * (cov8 as f32 / 255.0);
                    let base = match &base_tile {
                        Some(arc) => [
                            arc.pixels[off],
                            arc.pixels[off + 1],
                            arc.pixels[off + 2],
                            arc.pixels[off + 3],
                        ],
                        None => [0, 0, 0, 0],
                    };
                    let p = &mut tile.pixels[off..off + 4];
                    let inv = 1.0 - a;

                    if is_eraser {
                        p[0] = (base[0] as f32 * inv + 0.5) as u8;
                        p[1] = (base[1] as f32 * inv + 0.5) as u8;
                        p[2] = (base[2] as f32 * inv + 0.5) as u8;
                        p[3] = (base[3] as f32 * inv + 0.5) as u8;
                    } else {
                        p[0] = (cr * a + base[0] as f32 * inv + 0.5).min(255.0) as u8;
                        p[1] = (cg * a + base[1] as f32 * inv + 0.5).min(255.0) as u8;
                        p[2] = (cb * a + base[2] as f32 * inv + 0.5).min(255.0) as u8;
                        p[3] = (255.0 * a + base[3] as f32 * inv + 0.5).min(255.0) as u8;
                    }
                }
            }

            touched.push(coord);
        }
    }

    touched
}
