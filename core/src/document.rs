use crate::blend::source_over_blend;
use crate::blender::{
    premul_from_argb, premul_to_straight_rgba, BlendSampleSource, BlendStrokeState,
    SampleAllLayersCache,
};
use crate::brush::{clamp_premul_pixel, Dab, StrokeInterpolator, StrokePoint, Tool};
use crate::brush_preset::{BrushId, BrushPreset};
use crate::brush_studio::{
    dab_local_alpha_with, dab_texture_pixels, BrushDescriptor, V07Dab, V07StrokeGenerator,
};
use crate::flood_fill::{
    apply_antialiased_fill, canvas_pixel_seed, ScanlineFloodFill, TileGridCache,
};
use crate::history::{
    FloodUndoStep, History, HistoryOp, TileSnapshot, UndoStep, WatercolorUndoData, MAX_UNDO_STEPS,
    TRIM_UNDO_STEPS,
};
use crate::watercolor::{
    natural_dry_seconds, simulate_layer_watercolor, stamp_watercolor_pixels, WatercolorBrushId, WatercolorBrushParams, WatercolorDab, WatercolorLayerData,
};
use crate::impasto::{apply_height_dab_pixel, ImpastoGlobalSettings, ImpastoHeightTile};
use crate::layer::{argb_to_rgba, BlendMode, Layer};
use crate::paper::{
    default_brush_grain, texture_for, BrushGrainParams, PaperConfig, PaperStroke, PaperTexture,
};
use crate::stylus::tilt_mapping;
use crate::tile::{
    global_pixel_center, tile_range_for_aabb, TileCoord, TileData, TILE_SIZE, TILE_SIZE_I32,
};
use crate::willow_brush::{
    rasterize_polygon_coverage, rasterize_willow_preview, WillowBrushParams, WillowContourBuilder,
    WillowPreview,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const CANVAS_DEFAULT: u32 = 2048;
pub const MAX_DRAW_LAYERS: usize = 50;
pub const BACKGROUND_LAYER_ID: u32 = 1;
pub const FIRST_PAINT_LAYER_ID: u32 = 2;

pub const PAPER_WHITE: u32 = 0xFFFF_FFFF;
pub const PAPER_CREAM: u32 = 0xFFF5_EBD3;
pub const PAPER_GRAY: u32 = 0xFFD8_DCE2;
pub const PAPER_BLACK: u32 = 0xFF16_171A;

#[derive(Debug, Clone)]
pub struct FloodFillResult {
    pub elapsed_ms: u32,
    pub touched_tiles: Vec<TileCoord>,
    pub layer_id: u32,
    pub filled_pixels: usize,
}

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
    pub preset: BrushPreset,
    pub opacity: f32,
    pub color_argb: u32,
    pub interp: StrokeInterpolator,
    pub before: HashMap<TileCoord, Option<Arc<TileData>>>,
    pub mask: HashMap<TileCoord, Vec<u8>>,
    pub touched_order: Vec<TileCoord>,
    /// v0.6 FR-603 paper snapshot captured when the stroke starts. Historical
    /// strokes are already rasterized pixels and never re-sampled, so changing
    /// the paper later only affects subsequent strokes.
    pub paper: Option<PaperStroke>,
    /// v0.7 FR-702 brush descriptor when this stroke was started from the
    /// Brush Studio library. None keeps the legacy v0.3 preset pipeline.
    pub descriptor: Option<BrushDescriptor>,
    /// v0.7 deterministic dab generator (Xoshiro256++ seeded per stroke).
    pub v07_gen: Option<V07StrokeGenerator>,
    /// v0.8 pigment pickup/blending state. Frozen canvas snapshot + reservoir.
    pub blend: Option<BlendStrokeState>,
    /// v0.9 FR-901: Some(brush) when this stroke is driven by the Real
    /// Watercolor Engine instead of the regular rasterizer.
    pub watercolor_brush: Option<WatercolorBrushId>,
    /// v0.9 pre-stroke watercolor layer snapshot (undo/cancel restores it).
    pub watercolor_before: Option<WatercolorUndoData>,
    /// FR-1001: impasto height gain for this stroke (0 = no height writes).
    pub impasto_depth: f32,
    /// FR-1001: palette knife flatten + one-sided ridge mode.
    pub impasto_flatten: bool,
    /// Pre-stroke impasto height snapshots for undo/cancel.
    pub impasto_before: HashMap<TileCoord, Option<Arc<ImpastoHeightTile>>>,
    pub impasto_touched: Vec<TileCoord>,
    /// v1.0.2 FR-WL01: Willow Leaf contour builder while a lasso-fill stroke
    /// is in flight. No tiles are modified until touch-up baking.
    pub willow: Option<WillowContourBuilder>,
}

impl ActiveStroke {
    /// Builds the per-stroke paper grain snapshot (None for erasers or when
    /// the selected brush has paper grain disabled).
    fn paper_for_stroke(
        preset: BrushPreset,
        config: PaperConfig,
        custom: Option<&Arc<PaperTexture>>,
        grain: BrushGrainParams,
    ) -> Option<PaperStroke> {
        if preset.is_eraser || !grain.grain_enabled {
            return None;
        }
        texture_for(config.active_paper, custom)
            .map(|tex| PaperStroke::new(tex, config, grain))
    }
}

pub struct Document {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub bg_color: u32,
    /// Per-canvas stroke stabilizer strength (0.0 ~ 1.0), persisted with the
    /// project file (FR-205 "按画布独立记忆").
    pub stabilizer_level: f32,
    /// v0.6 FR-602 paper surface configuration (persisted in .coniproj v3).
    pub paper: PaperConfig,
    /// v0.6 FR-604 imported custom 512x512 height map (if any).
    pub custom_paper: Option<Arc<PaperTexture>>,
    /// v0.6 FR-602 paper grain parameters of the currently selected brush.
    pub brush_grain: BrushGrainParams,
    /// Bottom -> top. Index 0 is always the locked paper background layer.
    pub layers: Vec<Layer>,
    pub active_layer_id: u32,
    pub next_layer_id: u32,
    pub next_layer_number: u32,
    pub history: History,
    pub stroke: Option<ActiveStroke>,
    /// Monotonic per-document stroke seed for deterministic v0.7 dab RNG.
    pub next_stroke_seed: u64,
    /// v0.9 FR-903 runtime wet/dry watercolor state keyed by layer id. This
    /// map is memory-only; saving auto-bakes every wet tile into layer.tiles
    /// so .coniproj v3 serialization and old projects stay fully compatible.
    pub watercolor: HashMap<u32, WatercolorLayerData>,
    /// v0.9 FR-902 active real-watercolor simulation parameters.
    pub watercolor_params: WatercolorBrushParams,
    /// FR-1001 global impasto lighting settings (persisted in .coniproj v4).
    pub impasto_settings: ImpastoGlobalSettings,
    /// v1.0.2 live Willow preview invalidation counter.
    pub willow_revision: u64,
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
            paper: PaperConfig::default(),
            custom_paper: None,
            brush_grain: default_brush_grain(BrushId::HardRound),
            layers: vec![background, first],
            active_layer_id,
            next_layer_id: FIRST_PAINT_LAYER_ID + 1,
            next_layer_number: 2,
            history: History::new(MAX_UNDO_STEPS),
            stroke: None,
            next_stroke_seed: 1,
            watercolor: HashMap::new(),
            watercolor_params: WatercolorBrushParams::default(),
            impasto_settings: ImpastoGlobalSettings::default(),
            willow_revision: 1,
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
            paper: PaperConfig::default(),
            custom_paper: None,
            brush_grain: default_brush_grain(BrushId::HardRound),
            layers,
            active_layer_id,
            next_layer_id,
            next_layer_number,
            history: History::new(MAX_UNDO_STEPS),
            stroke: None,
            next_stroke_seed: 1,
            watercolor: HashMap::new(),
            watercolor_params: WatercolorBrushParams::default(),
            impasto_settings: ImpastoGlobalSettings::default(),
            willow_revision: 1,
        }
    }

    /// Installs persisted v0.6 paper state after loading a project.
    pub fn set_loaded_paper(
        &mut self,
        mut paper: PaperConfig,
        custom_paper: Option<Arc<PaperTexture>>,
    ) {
        paper.sanitize();
        if paper.active_paper == crate::paper::PaperId::CustomImported && custom_paper.is_none() {
            paper.active_paper = crate::paper::PaperId::FineSketchPaper;
        }
        self.paper = paper;
        self.custom_paper = custom_paper;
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
        // Switching the active layer auto-bakes any still-wet watercolor.
        self.bake_all_watercolor();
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
        self.bake_all_watercolor();
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        let unclip_children: Vec<u32> = if !self.layers[index].is_clipped {
            self.layers[index + 1..]
                .iter()
                .take_while(|l| l.is_clipped)
                .map(|l| l.id)
                .collect()
        } else {
            Vec::new()
        };
        let layer = self.layers.remove(index);
        if unclip_children.is_empty() {
            self.history.push(HistoryOp::LayerDeleted { layer, index });
        } else {
            for child in unclip_children {
                if let Some(pos) = self.layer_index(child) {
                    self.layers[pos].is_clipped = false;
                }
            }
            if self.active_layer_id == id {
                self.ensure_active_layer();
            }
            self.push_tree_snapshot(before_layers, before_active);
            return true;
        }
        if self.active_layer_id == id {
            self.ensure_active_layer();
        }
        true
    }


    fn push_tree_snapshot(&mut self, before_layers: Vec<Layer>, before_active_layer_id: u32) {
        let after_layers = self.layers.clone();
        let after_active_layer_id = self.active_layer_id;
        self.history.push(HistoryOp::TreeSnapshot {
            before_layers,
            before_active_layer_id,
            after_layers,
            after_active_layer_id,
        });
    }

    /// v0.4 FR-403 zero-copy duplicate inserted directly above the source.
    pub fn duplicate_layer(&mut self, id: u32) -> Result<u32, String> {
        let Some(index) = self.layer_index(id) else {
            return Err("未找到图层".to_string());
        };
        if self.layers[index].is_background {
            return Err("背景纸层不能复制".to_string());
        }
        if self.draw_layer_count() >= MAX_DRAW_LAYERS {
            return Err(format!("已达当前版本 {} 层上限", MAX_DRAW_LAYERS));
        }
        self.bake_all_watercolor();
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        let new_id = self.next_layer_id;
        self.next_layer_id += 1;
        let number = self.next_layer_number;
        self.next_layer_number += 1;
        let source = &self.layers[index];
        let mut name = format!("{} 副本", source.name);
        if name.chars().count() > 32 {
            name = name.chars().take(32).collect();
        }
        let duplicate = source.duplicate(new_id, name);
        let is_wc = self.watercolor.contains_key(&source.id);
        let dup_tiles = duplicate.tiles.clone();
        let _ = number;
        self.layers.insert(index + 1, duplicate);
        if is_wc && !self.watercolor.contains_key(&new_id) {
            let mut wc = WatercolorLayerData::new();
            wc.dry_tiles = dup_tiles;
            self.watercolor.insert(new_id, wc);
        }
        self.active_layer_id = new_id;
        self.push_tree_snapshot(before_layers, before_active);
        Ok(new_id)
    }

    /// v0.4 FR-403 reorder layers in bottom -> top document order. The paper
    /// background always stays at index 0 and can never be moved or covered.
    pub fn move_layer(&mut self, from_index: usize, to_index: usize) -> bool {
        let len = self.layers.len();
        if from_index >= len || to_index >= len || from_index < 1 || to_index < 1 {
            return false;
        }
        if self.layers[from_index].is_background || self.layers[to_index].is_background {
            return false;
        }
        if from_index == to_index {
            return true;
        }
        self.bake_all_watercolor();
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        let moved_id = self.layers[from_index].id;
        let moved_was_base = !self.layers[from_index].is_clipped;
        let clipped_children: Vec<u32> = if moved_was_base {
            self.layers[from_index + 1..]
                .iter()
                .take_while(|l| l.is_clipped)
                .map(|l| l.id)
                .collect()
        } else {
            Vec::new()
        };
        let layer = self.layers.remove(from_index);
        self.layers.insert(to_index, layer);
        // FR-1002: moving a base layer away auto-unclips the contiguous
        // clipped layers that were attached to it above.
        for child in clipped_children {
            let Some(mut pos) = self.layer_index(child) else {
                continue;
            };
            // Walk down to the nearest non-clipped base (index 0 is background).
            let mut base = pos;
            while base > 0 && self.layers[base].is_clipped {
                base -= 1;
            }
            if self.layers[base].id != moved_id {
                if let Some(p) = self.layer_index(child) {
                    pos = p;
                    self.layers[pos].is_clipped = false;
                }
            }
        }
        self.push_tree_snapshot(before_layers, before_active);
        true
    }

    pub fn can_merge_layer_down(&self, id: u32) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if index == 0 || self.layers[index].is_background {
            return false;
        }
        let below = &self.layers[index - 1];
        !below.is_background && below.is_visible
    }

    /// v0.4 FR-403 merge down: bake the visual result of this layer over the
    /// layer below (premultiplied source-over with blend modes + opacity),
    /// reset the merged layer to Normal / 100% opacity, and keep one undo step.
    pub fn merge_layer_down(&mut self, id: u32) -> Result<(), String> {
        let Some(index) = self.layer_index(id) else {
            return Err("未找到图层".to_string());
        };
        if self.layers[index].is_background {
            return Err("背景纸层不能合并".to_string());
        }
        if !self.can_merge_layer_down(id) {
            return Err("下方图层为背景纸层或已隐藏，无法向下合并".to_string());
        }
        self.bake_all_watercolor();
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        let below_id = self.layers[index - 1].id;
        let upper_id = self.layers[index].id;
        let merged = {
            let below = &self.layers[index - 1];
            let upper = &self.layers[index];
            let mut coords: Vec<TileCoord> = below
                .tiles
                .keys()
                .chain(upper.tiles.keys())
                .copied()
                .collect();
            coords.sort();
            coords.dedup();
            // Bake the exact visual appearance of the whole stack up to this
            // layer over the backdrop below, so the Normal result shows zero
            // colour jump (FR-403 boundary protection).
            let stack: Vec<&Layer> = self.layers[..=index].iter().collect();
            let content_ids: HashSet<u32> = [below_id, upper_id].into_iter().collect();
            let tiles = composite_region_tiles(&stack, &content_ids, &coords);
            let mut merged = below.clone();
            merged.tiles = tiles;
            merged.opacity = 1.0;
            merged.blend_mode = BlendMode::Normal;
            merged.is_locked = false;
            merged.is_visible = true;
            merged.alpha_locked = false;
            merged.is_background = false;
            merged
        };
        self.layers[index - 1] = merged;
        self.layers.remove(index);
        if self.active_layer_id == id || self.active_layer_id == below_id {
            self.active_layer_id = below_id;
        }
        self.push_tree_snapshot(before_layers, before_active);
        Ok(())
    }

    pub fn can_merge_visible_layers(&self) -> bool {
        self.layers
            .iter()
            .filter(|l| !l.is_background && l.is_visible)
            .count()
            >= 2
    }

    /// v0.4 FR-403 merge all visible draw layers (never the background paper
    /// layer) into one Normal layer at the topmost visible draw position.
    pub fn merge_visible_layers(&mut self) -> Result<(), String> {
        let visible_idx: Vec<usize> = self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.is_background && l.is_visible)
            .map(|(i, _)| i)
            .collect();
        if visible_idx.len() < 2 {
            return Err("没有可合并的可见图层".to_string());
        }
        self.bake_all_watercolor();
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        let top_index = *visible_idx.last().unwrap();
        let merged = {
            let visible_refs: Vec<&Layer> =
                visible_idx.iter().map(|&i| &self.layers[i]).collect();
            let content_ids: HashSet<u32> = visible_refs.iter().map(|l| l.id).collect();
            let mut coord_set: HashSet<TileCoord> = HashSet::new();
            for layer in &visible_refs {
                coord_set.extend(layer.tiles.keys().copied());
            }
            let mut coords: Vec<TileCoord> = coord_set.into_iter().collect();
            coords.sort();
            let stack: Vec<&Layer> = self.layers.iter().collect();
            let tiles = composite_region_tiles(&stack, &content_ids, &coords);
            let mut merged = self.layers[top_index].clone();
            merged.tiles = tiles;
            merged.opacity = 1.0;
            merged.blend_mode = BlendMode::Normal;
            merged.is_locked = false;
            merged.is_visible = true;
            merged.alpha_locked = false;
            merged.is_background = false;
            merged
        };
        let merged_id = merged.id;
        let old_layers = std::mem::take(&mut self.layers);
        let mut new_layers = Vec::with_capacity(old_layers.len() - visible_idx.len() + 1);
        let mut merged_opt = Some(merged);
        for (i, layer) in old_layers.into_iter().enumerate() {
            if i == top_index {
                if let Some(m) = merged_opt.take() {
                    new_layers.push(m);
                }
            } else if visible_idx.contains(&i) {
                // Dropped: baked into the merged layer.
            } else {
                new_layers.push(layer);
            }
        }
        self.layers = new_layers;
        self.active_layer_id = merged_id;
        self.push_tree_snapshot(before_layers, before_active);
        Ok(())
    }

    pub fn clear_layer(&mut self, id: u32) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background {
            return false;
        }
        let _ = self.bake_watercolor_layer(id);
        if self.layers[index].tiles.is_empty() && self.layers[index].impasto_tiles.is_empty() {
            return true;
        }
        let before_layers = self.layers.clone();
        let before_active = self.active_layer_id;
        self.layers[index].tiles.clear();
        self.layers[index].impasto_tiles.clear();
        self.push_tree_snapshot(before_layers, before_active);
        true
    }

    /// Live dropdown-scroll preview without touching the undo stack.
    pub fn set_layer_blend_mode_preview(&mut self, id: u32, mode: BlendMode) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background {
            return false;
        }
        self.layers[index].blend_mode = mode;
        true
    }

    pub fn set_layer_blend_mode(&mut self, id: u32, mode: BlendMode) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background {
            return false;
        }
        let before = self.layers[index].blend_mode;
        if before == mode {
            return true;
        }
        self.layers[index].blend_mode = mode;
        self.history.push(HistoryOp::LayerBlendMode {
            layer_id: id,
            before,
            after: mode,
        });
        true
    }

    pub fn set_layer_alpha_locked(&mut self, id: u32, locked: bool) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background {
            return false;
        }
        let before = self.layers[index].alpha_locked;
        if before == locked {
            return true;
        }
        self.layers[index].alpha_locked = locked;
        self.history.push(HistoryOp::LayerAlphaLock {
            layer_id: id,
            before,
            after: locked,
        });
        true
    }

    /// FR-1002 clipping mask (PSD semantics): clips this layer to the alpha of
    /// the nearest non-clipped base layer below it. Supports chains of up to
    /// 15 clipped layers; clipped layers keep their own blend mode and opacity.
    pub fn set_layer_clipped(&mut self, id: u32, clipped: bool) -> bool {
        let Some(index) = self.layer_index(id) else {
            return false;
        };
        if self.layers[index].is_background || index == 0 {
            return false;
        }
        let before = self.layers[index].is_clipped;
        if before == clipped {
            return true;
        }
        if clipped {
            // Locate the base layer and verify the chain length including
            // this layer stays within 15 clipped layers.
            let mut base = index;
            while base > 0 && self.layers[base].is_clipped {
                base -= 1;
            }
            if base == index {
                if index == 0 {
                    return false;
                }
                base = index - 1;
                while base > 0 && self.layers[base].is_clipped {
                    base -= 1;
                }
            }
            let chain_len = self.layers[base + 1..=index]
                .iter()
                .filter(|l| l.is_clipped || l.id == id)
                .count();
            if chain_len > 15 {
                return false;
            }
            // A layer with no layer below cannot clip (background is valid
            // base, index 0 is background which is never selectable itself).
            if base >= index {
                return false;
            }
        }
        self.layers[index].is_clipped = clipped;
        self.history.push(HistoryOp::LayerClipped {
            layer_id: id,
            before,
            after: clipped,
        });
        true
    }

    pub fn is_layer_clipped(&self, id: u32) -> bool {
        self.layer(id).map(|l| l.is_clipped).unwrap_or(false)
    }

    /// Number of contiguous clipped layers in the chain above a base layer.
    pub fn clipped_chain_len_after(&self, index: usize) -> usize {
        self.layers
            .iter()
            .skip(index + 1)
            .take_while(|l| l.is_clipped)
            .count()
    }

    pub fn select_layer(&mut self, id: u32) -> bool {
        let selectable = self
            .layers
            .iter()
            .any(|l| l.id == id && !l.is_background);
        if selectable {
            if self.active_layer_id != id {
                self.bake_all_watercolor();
                self.active_layer_id = id;
            }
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

    // ------------------------------------------------------------ v0.9 real watercolor

    /// v0.9 FR-902: updates the active real-watercolor physical parameters.
    pub fn set_watercolor_params(&mut self, params: WatercolorBrushParams) {
        self.watercolor_params = params.sanitized();
    }

    /// FR-1001: updates and clamps the global impasto lighting settings.
    pub fn set_impasto_settings(&mut self, settings: ImpastoGlobalSettings) -> ImpastoGlobalSettings {
        self.impasto_settings = settings.sanitized();
        self.impasto_settings
    }

    /// v0.9: creates a dedicated watercolor layer (UI "新建水彩层（💧）").
    pub fn add_watercolor_layer(&mut self) -> Option<u32> {
        if self.draw_layer_count() >= MAX_DRAW_LAYERS {
            return None;
        }
        self.bake_all_watercolor();
        let id = self.next_layer_id;
        let number = self.next_layer_number;
        self.next_layer_id += 1;
        self.next_layer_number += 1;
        let layer = Layer::new_paint_layer(id, format!("水彩 {}", number));
        let index = self.layers.len();
        self.layers.push(layer.clone());
        self.active_layer_id = id;
        self.history.push(HistoryOp::LayerAdded { layer, index });
        let mut wc = WatercolorLayerData::new();
        wc.dry_tiles.clear();
        self.watercolor.insert(id, wc);
        Some(id)
    }

    pub fn is_watercolor_layer(&self, layer_id: u32) -> bool {
        self.watercolor.contains_key(&layer_id)
    }

    pub fn is_layer_wet(&self, layer_id: u32) -> bool {
        self.watercolor
            .get(&layer_id)
            .map(|w| w.has_wet())
            .unwrap_or(false)
    }

    pub fn has_active_watercolor(&self) -> bool {
        self.watercolor.values().any(|w| w.has_wet())
    }

    pub fn active_wet_tile_count(&self) -> usize {
        self.watercolor
            .values()
            .map(|w| w.wet_tiles.len())
            .sum()
    }

    /// v0.9 FR-903: bakes one layer's wet state into its dry base and mirrors
    /// the baked result into Layer.tiles. Returns true when wet tiles existed.
    pub fn bake_watercolor_layer(&mut self, layer_id: u32) -> bool {
        let coords: Vec<TileCoord> = match self.watercolor.get(&layer_id) {
            Some(wc) if !wc.wet_tiles.is_empty() => wc.wet_tiles.keys().copied().collect(),
            _ => return false,
        };
        let layer_index = self.layer_index(layer_id);
        let wc = match self.watercolor.get_mut(&layer_id) {
            Some(w) => w,
            None => return false,
        };
        wc.bake_all_wet_to_dry();
        if let Some(index) = layer_index {
            let layer = &mut self.layers[index];
            for coord in &coords {
                match wc.dry_tiles.get(coord) {
                    Some(t) => {
                        layer.tiles.insert(*coord, t.clone());
                    }
                    None => {
                        layer.tiles.remove(coord);
                    }
                }
            }
        }
        true
    }

    /// v0.9 FR-903: bakes every still-wet watercolor layer to dry state.
    /// Called before project save, layer switch and structural operations.
    /// Returns the number of layers that had wet tiles baked.
    pub fn bake_all_watercolor(&mut self) -> usize {
        let ids: Vec<u32> = self
            .watercolor
            .iter()
            .filter(|(_, w)| !w.wet_tiles.is_empty())
            .map(|(id, _)| *id)
            .collect();
        let mut baked = 0;
        for id in ids {
            if self.bake_watercolor_layer(id) {
                baked += 1;
            }
        }
        baked
    }

    /// v0.9 FR-902: advances the wet-fluid simulation for all active layers.
    /// Marks changed tiles dirty through the returned (layer_id, coords) list.
    pub fn tick_watercolor(&mut self, dt: f32) -> Vec<(u32, Vec<TileCoord>)> {
        if !self.has_active_watercolor() || !dt.is_finite() || dt <= 0.0 {
            return Vec::new();
        }
        let texture = texture_for(self.paper.active_paper, self.custom_paper.as_ref());
        let config = self.paper.sanitized();
        let params = self.watercolor_params.sanitized();
        let mut out: Vec<(u32, Vec<TileCoord>)> = Vec::new();
        for layer in self.layers.iter_mut() {
            let Some(wc) = self.watercolor.get_mut(&layer.id) else {
                continue;
            };
            if !wc.has_wet() {
                continue;
            }
            let changed = simulate_layer_watercolor(
                wc,
                &mut layer.tiles,
                &params,
                texture.as_deref(),
                &config,
                dt,
            );
            if !changed.is_empty() {
                out.push((layer.id, changed));
            }
        }
        out
    }

    /// Convenience used by tests/JNI: natural evaporation window in seconds.
    pub fn watercolor_dry_seconds(&self) -> f32 {
        natural_dry_seconds(&self.watercolor_params)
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

    /// v0.9: injects a stream of v0.7 generator dabs into the active
    /// watercolor layer's wet fluid field and mirrors the visual result.
    fn stamp_watercolor_dabs(
        &mut self,
        stroke: &mut ActiveStroke,
        dabs: &[V07Dab],
    ) -> Vec<TileCoord> {
        let Some(brush) = stroke.watercolor_brush else {
            return Vec::new();
        };
        let Some(layer_index) = self.layer_index(stroke.layer_id) else {
            return Vec::new();
        };
        if dabs.is_empty() {
            return Vec::new();
        }
        let params = self.watercolor_params.sanitized();
        let canvas_w = self.width as i32;
        let canvas_h = self.height as i32;
        if !self.watercolor.contains_key(&stroke.layer_id) {
            let mut wc = WatercolorLayerData::new();
            wc.dry_tiles = self.layers[layer_index].tiles.clone();
            self.watercolor.insert(stroke.layer_id, wc);
        }
        let seed = self.next_stroke_seed.wrapping_mul(2_654_435_761) as u32;
        let base_opacity = stroke.opacity;
        let mut touched_set: HashSet<TileCoord> = HashSet::new();
        let layer = &mut self.layers[layer_index];
        let wc = self.watercolor.get_mut(&stroke.layer_id).unwrap();
        for dab in dabs {
            let wd = WatercolorDab {
                x: dab.x,
                y: dab.y,
                radius_x: dab.radius.max(0.5),
                radius_y: dab.radius_y.max(0.5),
                rotation_rad: dab.rotation_rad,
                pressure: dab.pressure,
                flow: dab.flow.clamp(0.05, 1.0),
            };
            let coords = stamp_watercolor_pixels(
                brush,
                &params,
                dab.color_argb,
                base_opacity,
                seed,
                &wd,
                wc,
                &mut layer.tiles,
                canvas_w,
                canvas_h,
            );
            for c in coords {
                touched_set.insert(c);
            }
        }
        let mut out: Vec<TileCoord> = touched_set.into_iter().collect();
        out.sort();
        out
    }

    pub fn begin_stroke(
        &mut self,
        tool: Tool,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
    ) -> Result<Vec<TileCoord>, String> {
        let preset = tool.default_preset();
        self.begin_stroke_with_preset(preset, base_size, opacity, color_argb, p)
    }

    /// v0.3 preset-driven stroke start. Eraser presets automatically switch
    /// to DstOut blending regardless of the Tool value.
    pub fn begin_stroke_with_preset(
        &mut self,
        preset: BrushPreset,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
    ) -> Result<Vec<TileCoord>, String> {
        self.begin_stroke_with_preset_tilt(preset, base_size, opacity, color_argb, p, 0.0, 0.0)
    }

    /// v0.5 FR-502: preset-driven stroke start carrying stylus tilt and
    /// screen/canvas orientation. A zero tilt degrades to the regular tip.
    pub fn begin_stroke_with_preset_tilt(
        &mut self,
        preset: BrushPreset,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> Result<Vec<TileCoord>, String> {
        let index = self.active_paint_index()?;
        let layer_id = self.layers[index].id;
        let _ = self.bake_watercolor_layer(layer_id);
        let tool = if preset.is_eraser {
            Tool::Eraser
        } else {
            Tool::Brush
        };
        let (interp, first) =
            StrokeInterpolator::new_with_preset_tilt(p, base_size, preset, tilt_rad, orientation_rad);
        let paper = ActiveStroke::paper_for_stroke(
            preset,
            self.paper,
            self.custom_paper.as_ref(),
            self.brush_grain,
        );
        let mut stroke = ActiveStroke {
            layer_id,
            tool,
            preset,
            opacity: opacity.clamp(0.0, 1.0),
            color_argb,
            interp,
            before: HashMap::new(),
            mask: HashMap::new(),
            touched_order: Vec::new(),
            paper,
            descriptor: None,
            v07_gen: None,
            blend: None,
            watercolor_brush: None,
            watercolor_before: None,
            impasto_depth: 0.0,
            impasto_flatten: false,
            impasto_before: HashMap::new(),
            impasto_touched: Vec::new(),
            willow: None,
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

    /// v0.7 FR-702: starts a stroke driven by a Brush Studio descriptor.
    pub fn begin_stroke_v07(
        &mut self,
        desc: &BrushDescriptor,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> Result<Vec<TileCoord>, String> {
        self.begin_stroke_v07_with_blend(
            desc,
            base_size,
            opacity,
            color_argb,
            p,
            tilt_rad,
            orientation_rad,
            1.0,
        )
    }

    /// v0.8 FR-801: same as `begin_stroke_v07`, but the toolbar "混色力度" is
    /// threaded into the pigment reservoir. `blend_strength` only matters for
    /// descriptors with `blend_enabled`.
    pub fn begin_stroke_v07_with_blend(
        &mut self,
        desc: &BrushDescriptor,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
        blend_strength: f32,
    ) -> Result<Vec<TileCoord>, String> {
        let index = self.active_paint_index()?;
        let layer_id = self.layers[index].id;
        let mut d = desc.clone();
        d.sanitize();
        if d.willow.enabled {
            let params = d.willow.to_params(d.is_eraser);
            return self.begin_stroke_willow(
                &d,
                params,
                base_size,
                opacity,
                color_argb,
                p,
                tilt_rad,
                orientation_rad,
                blend_strength,
            );
        }
        let is_eraser = d.is_eraser;
        let tool = if is_eraser { Tool::Eraser } else { Tool::Brush };
        let preset = if is_eraser {
            *BrushId::HardEraser.preset()
        } else {
            *BrushId::HardRound.preset()
        };
        let (interp, _first) =
            StrokeInterpolator::new_with_preset_tilt(p, base_size, preset, tilt_rad, orientation_rad);
        let paper = if d.grain_enabled && !is_eraser {
            let grain = BrushGrainParams {
                grain_enabled: true,
                grain_penetration: d.grain_penetration,
                pressure_to_grain: 0.5,
            }
            .sanitized();
            texture_for(self.paper.active_paper, self.custom_paper.as_ref())
                .map(|tex| PaperStroke::new(tex, self.paper, grain))
        } else {
            None
        };
        let seed = self.next_stroke_seed;
        self.next_stroke_seed = self.next_stroke_seed.wrapping_add(1).max(1);
        let mut gen = V07StrokeGenerator::new(
            &d,
            base_size,
            opacity.clamp(0.0, 1.0),
            color_argb,
            seed,
            p,
            tilt_rad,
            orientation_rad,
        );
        let first_dabs = gen.initial_dabs(p, tilt_rad, orientation_rad);
        // v0.9 FR-901..903: the five built-in watercolor brushes route their
        // dab stream into the real wet-fluid field instead of dry rasterizing.
        if let Some(wc_brush) = WatercolorBrushId::from_builtin_uuid(&d.uuid) {
            if !self.watercolor.contains_key(&layer_id) {
                let mut wc = WatercolorLayerData::new();
                wc.dry_tiles = self.layers[index].tiles.clone();
                self.watercolor.insert(layer_id, wc);
            } else {
                let needs_sync = self
                    .watercolor
                    .get(&layer_id)
                    .map(|w| w.wet_tiles.is_empty())
                    .unwrap_or(false);
                if needs_sync {
                    let tiles = self.layers[index].tiles.clone();
                    if let Some(wc) = self.watercolor.get_mut(&layer_id) {
                        wc.dry_tiles = tiles;
                    }
                }
            }
            let before = WatercolorUndoData {
                layer_tiles: self.layers[index].tiles.clone(),
                state: self.watercolor.get(&layer_id).cloned(),
            };
            let mut stroke = ActiveStroke {
                layer_id,
                tool,
                preset,
                opacity: opacity.clamp(0.0, 1.0),
                color_argb,
                interp,
                before: HashMap::new(),
                mask: HashMap::new(),
                touched_order: Vec::new(),
                paper,
                descriptor: Some(d),
                v07_gen: Some(gen),
                blend: None,
                watercolor_brush: Some(wc_brush),
                watercolor_before: Some(before),
                impasto_depth: 0.0,
                impasto_flatten: false,
                impasto_before: HashMap::new(),
                impasto_touched: Vec::new(),
                willow: None,
            };
            let touched = self.stamp_watercolor_dabs(&mut stroke, &first_dabs);
            for c in &touched {
                if !stroke.touched_order.contains(c) {
                    stroke.touched_order.push(*c);
                    stroke.before.insert(*c, None);
                }
            }
            self.stroke = Some(stroke);
            return Ok(touched);
        }
        let _ = self.bake_watercolor_layer(layer_id);
        // v0.8: freeze the sampling source before the first dab. Reads during
        // the stroke never observe this stroke's own writes (ping-pong safety).
        let blend = if d.blend_enabled && !is_eraser {
            let params = d.blend.sanitized();
            let source = if params.sample_all_layers {
                BlendSampleSource::AllLayers(SampleAllLayersCache::capture(
                    &self.layers,
                    self.width,
                    self.height,
                ))
            } else {
                BlendSampleSource::ActiveLayer(self.layers[index].tiles.clone())
            };
            Some(BlendStrokeState::new(
                params,
                premul_from_argb(color_argb),
                source,
                blend_strength,
                self.width as i32,
                self.height as i32,
            ))
        } else {
            None
        };
        let mut stroke = ActiveStroke {
            layer_id,
            tool,
            preset,
            opacity: opacity.clamp(0.0, 1.0),
            color_argb,
            interp,
            before: HashMap::new(),
            mask: HashMap::new(),
            touched_order: Vec::new(),
            paper,
            descriptor: Some(d.clone()),
            v07_gen: Some(gen),
            blend,
            watercolor_brush: None,
            watercolor_before: None,
            impasto_depth: if !is_eraser && self.impasto_settings.enabled {
                d.impasto_depth * self.impasto_settings.depth_scale
            } else {
                0.0
            },
            impasto_flatten: !is_eraser && d.uuid == "builtin-oil-19",
            impasto_before: HashMap::new(),
            impasto_touched: Vec::new(),
            willow: None,
        };
        let mut set: HashSet<TileCoord> = HashSet::new();
        for dab in &first_dabs {
            for coord in stamp_v07_dab(
                &mut self.layers,
                self.width as i32,
                self.height as i32,
                &mut stroke,
                dab,
            ) {
                set.insert(coord);
            }
        }
        self.stroke = Some(stroke);
        let mut out: Vec<TileCoord> = set.into_iter().collect();
        out.sort();
        Ok(out)
    }

    /// v1.0.2 FR-WL01/FR-WL05: starts a Willow Leaf (lasso fill) stroke.
    /// The closed polygon is only previewed while dragging; touch-up bakes
    /// the anti-aliased polygon into COW tiles and one undo step.
    pub fn begin_stroke_willow(
        &mut self,
        desc: &BrushDescriptor,
        params: WillowBrushParams,
        base_size: f32,
        opacity: f32,
        color_argb: u32,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
        blend_strength: f32,
    ) -> Result<Vec<TileCoord>, String> {
        let index = self.active_paint_index()?;
        let layer_id = self.layers[index].id;
        let _ = self.bake_watercolor_layer(layer_id);
        let mut d = desc.clone();
        d.sanitize();
        let mut params = params.sanitized();
        params.is_eraser = params.is_eraser || d.is_eraser;
        let is_eraser = params.is_eraser;
        let tool = if is_eraser { Tool::Eraser } else { Tool::Brush };
        let preset = if is_eraser {
            *BrushId::HardEraser.preset()
        } else {
            *BrushId::HardRound.preset()
        };
        let (interp, _first) = StrokeInterpolator::new_with_preset_tilt(
            p,
            base_size,
            preset,
            tilt_rad,
            orientation_rad,
        );
        let paper = if d.grain_enabled && !is_eraser {
            let grain = BrushGrainParams {
                grain_enabled: true,
                grain_penetration: d.grain_penetration,
                pressure_to_grain: 0.5,
            }
            .sanitized();
            texture_for(self.paper.active_paper, self.custom_paper.as_ref())
                .map(|tex| PaperStroke::new(tex, self.paper, grain))
        } else {
            None
        };
        let mut builder = WillowContourBuilder::new(params);
        builder.push_point(glam::Vec2::new(p.x, p.y), p.pressure);
        let _ = blend_strength;
        let stroke = ActiveStroke {
            layer_id,
            tool,
            preset,
            opacity: opacity.clamp(0.0, 1.0),
            color_argb,
            interp,
            before: HashMap::new(),
            mask: HashMap::new(),
            touched_order: Vec::new(),
            paper,
            descriptor: Some(d.clone()),
            v07_gen: None,
            blend: None,
            watercolor_brush: None,
            watercolor_before: None,
            impasto_depth: if !is_eraser && self.impasto_settings.enabled {
                d.impasto_depth * self.impasto_settings.depth_scale
            } else {
                0.0
            },
            impasto_flatten: !is_eraser && d.uuid == "builtin-oil-19",
            impasto_before: HashMap::new(),
            impasto_touched: Vec::new(),
            willow: Some(builder),
        };
        self.willow_revision = self.willow_revision.wrapping_add(1);
        self.stroke = Some(stroke);
        Ok(Vec::new())
    }

    pub fn stroke_to(&mut self, p: StrokePoint) -> Vec<TileCoord> {
        let Some(stroke) = self.stroke.as_mut() else {
            return Vec::new();
        };
        if stroke.willow.is_some() {
            if let Some(builder) = stroke.willow.as_mut() {
                builder.push_point(glam::Vec2::new(p.x, p.y), p.pressure);
            }
            self.willow_revision = self.willow_revision.wrapping_add(1);
            return Vec::new();
        }
        let mut set: HashSet<TileCoord> = HashSet::new();
        if stroke.v07_gen.is_some() {
            let (tilt, orientation) = stroke.interp.tilt();
            let dabs = match stroke.v07_gen.as_mut() {
                Some(gen) => gen.push_point(p, tilt, orientation, 8.0),
                None => Vec::new(),
            };
            if !dabs.is_empty() {
                let mut stroke = self.stroke.take().unwrap();
                if stroke.watercolor_brush.is_some() {
                    for coord in self.stamp_watercolor_dabs(&mut stroke, &dabs) {
                        if !stroke.touched_order.contains(&coord) {
                            stroke.touched_order.push(coord);
                            stroke.before.insert(coord, None);
                        }
                        set.insert(coord);
                    }
                } else {
                    for dab in &dabs {
                        for coord in stamp_v07_dab(
                            &mut self.layers,
                            self.width as i32,
                            self.height as i32,
                            &mut stroke,
                            dab,
                        ) {
                            set.insert(coord);
                        }
                    }
                }
                self.stroke = Some(stroke);
            }
        } else {
            let dabs = stroke.interp.push_point(p, 0.0);
            if !dabs.is_empty() {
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
            }
        }
        let mut out: Vec<TileCoord> = set.into_iter().collect();
        out.sort();
        out
    }

    /// v1.0.2: live preview of the in-flight Willow closed polygon (None when
    /// no Willow stroke is active).
    pub fn willow_preview(&self) -> Option<WillowPreview> {
        let stroke = self.stroke.as_ref()?;
        let builder = stroke.willow.as_ref()?;
        let polygon = builder.build_closed_polygon();
        if polygon.len() < 3 {
            return None;
        }
        let is_eraser = builder.params.is_eraser
            || stroke.tool == Tool::Eraser
            || stroke
                .descriptor
                .as_ref()
                .map(|d| d.is_eraser)
                .unwrap_or(false);
        rasterize_willow_preview(
            &polygon,
            &builder.params,
            stroke.color_argb,
            stroke.opacity,
            is_eraser,
            self.width as i32,
            self.height as i32,
            self.willow_revision,
        )
    }

    /// v1.0.2 FR-WL01/FR-WL04/FR-WL05: rasterizes the closed Willow polygon
    /// into sparse COW tiles on touch-up, honoring alpha lock, clipping
    /// masks, paper grain, impasto height and eraser DstOut.
    fn bake_willow_stroke(&mut self, stroke: &mut ActiveStroke) -> Vec<TileCoord> {
        let (polygon, params, pressure_avg) = match stroke.willow.as_ref() {
            Some(builder) => {
                if !builder.meets_min_displacement() {
                    return Vec::new();
                }
                let polygon = builder.build_closed_polygon();
                if polygon.len() < 3 {
                    return Vec::new();
                }
                let points = builder.smoothed_points();
                let sum: f32 = points.iter().map(|p| p.pressure).sum();
                let avg = if points.is_empty() {
                    0.5
                } else {
                    (sum / points.len() as f32).clamp(0.0, 1.0)
                };
                (polygon, builder.params.clone().sanitized(), avg)
            }
            None => return Vec::new(),
        };
        let coverage = rasterize_polygon_coverage(
            &polygon,
            self.width as i32,
            self.height as i32,
            params.winding_rule,
            params.edge_feather_px,
        );
        if coverage.is_empty() {
            return Vec::new();
        }
        let Some(layer_index) = self.layer_index(stroke.layer_id) else {
            return Vec::new();
        };
        let is_eraser = params.is_eraser
            || stroke.tool == Tool::Eraser
            || stroke
                .descriptor
                .as_ref()
                .map(|d| d.is_eraser)
                .unwrap_or(false);
        let alpha_locked = self.layers[layer_index].alpha_locked;
        if alpha_locked && is_eraser {
            return Vec::new();
        }
        let layer_is_clipped = self.layers[layer_index].is_clipped;
        let clip_base = if layer_is_clipped {
            clip_base_index(&self.layers, layer_index)
        } else {
            None
        };
        if layer_is_clipped && clip_base.is_none() {
            return Vec::new();
        }
        if let Some(bi) = clip_base {
            let base = &self.layers[bi];
            if !base.is_visible || base.opacity <= 0.0 {
                return Vec::new();
            }
        }
        let stroke_op = stroke.opacity.clamp(0.0, 1.0);
        if stroke_op <= 0.0 {
            return Vec::new();
        }
        let [cr, cg, cb, ca] = argb_to_rgba(stroke.color_argb);
        let color_a = ca as f32 / 255.0;
        if !is_eraser && color_a <= 0.0 {
            return Vec::new();
        }
        let impasto_depth = if !is_eraser && stroke.impasto_depth > 0.0 {
            stroke.impasto_depth * (0.35 + 0.65 * pressure_avg) * 0.5
        } else {
            0.0
        };
        let flatten = stroke.impasto_flatten;
        let (grain_blend_mode, grain_penetration) = stroke
            .descriptor
            .as_ref()
            .map(|d| (d.grain_blend_mode, d.grain_penetration.clamp(0.0, 1.0)))
            .unwrap_or((0, 0.0));
        let bx0 = coverage.origin_x;
        let by0 = coverage.origin_y;
        let bx1 = bx0 + coverage.width as i32;
        let by1 = by0 + coverage.height as i32;
        let half_w = ((bx1 - bx0) as f32 * 0.5).max(1.0);
        let half_h = ((by1 - by0) as f32 * 0.5).max(1.0);
        let center_x = (bx0 + bx1) as f32 * 0.5;
        let center_y = (by0 + by1) as f32 * 0.5;

        let tx0 = bx0.div_euclid(TILE_SIZE_I32);
        let tx1 = (bx1 - 1).div_euclid(TILE_SIZE_I32);
        let ty0 = by0.div_euclid(TILE_SIZE_I32);
        let ty1 = (by1 - 1).div_euclid(TILE_SIZE_I32);

        let (before_layers, rest) = self.layers.split_at_mut(layer_index);
        let base_opt = clip_base.map(|bi| &before_layers[bi]);
        let layer = &mut rest[0];
        let tiles_map = &mut layer.tiles;
        let impasto_map = &mut layer.impasto_tiles;

        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let coord = TileCoord::new(tx, ty);
                let ox = tx * TILE_SIZE_I32;
                let oy = ty * TILE_SIZE_I32;
                let px0 = bx0.max(ox);
                let px1 = bx1.min(ox + TILE_SIZE_I32);
                let py0 = by0.max(oy);
                let py1 = by1.min(oy + TILE_SIZE_I32);
                if px0 >= px1 || py0 >= py1 {
                    continue;
                }
                let alpha_snapshot: Option<Arc<TileData>> = if alpha_locked {
                    tiles_map.get(&coord).cloned()
                } else {
                    None
                };
                let mut tile_ref: Option<&mut TileData> = None;
                for py in py0..py1 {
                    for px in px0..px1 {
                        let cov8 = coverage.get(px, py);
                        if cov8 == 0 {
                            continue;
                        }
                        let mut cov = cov8 as f32 / 255.0;
                        if let Some(base) = base_opt {
                            let clip = if base.is_background {
                                base_layer_alpha(base) * base.opacity.clamp(0.0, 1.0)
                            } else {
                                base_pixel_alpha(base, px, py) * base.opacity.clamp(0.0, 1.0)
                            };
                            cov *= clip;
                            if cov <= 1e-4 {
                                continue;
                            }
                        }
                        if !is_eraser {
                            if let Some(paper) = stroke.paper.as_ref() {
                                let mask = paper.grain_mask_at(
                                    px as f32 + 0.5,
                                    py as f32 + 0.5,
                                    pressure_avg,
                                );
                                if grain_blend_mode == 0 {
                                    cov *= mask;
                                } else {
                                    cov *= 1.0 - grain_penetration * (1.0 - mask);
                                }
                                if cov <= 1e-4 {
                                    continue;
                                }
                            }
                        }
                        let a = (cov * stroke_op).clamp(0.0, 1.0);
                        if a <= 0.001 {
                            continue;
                        }
                        let lx = (px - ox) as usize;
                        let ly = (py - oy) as usize;
                        let off = TileData::pixel_offset(lx, ly);
                        if alpha_locked {
                            let base_a = alpha_snapshot
                                .as_ref()
                                .map(|t| t.pixels[off + 3])
                                .unwrap_or(0);
                            if base_a == 0 {
                                continue;
                            }
                        }
                        if tile_ref.is_none() {
                            if !stroke.before.contains_key(&coord) {
                                let previous = tiles_map.get(&coord).cloned();
                                stroke.before.insert(coord, previous);
                                stroke.touched_order.push(coord);
                            }
                            let arc = tiles_map
                                .entry(coord)
                                .or_insert_with(|| Arc::new(TileData::new_transparent()));
                            let tile = Arc::make_mut(arc);
                            tile.is_dirty_gpu = true;
                            tile_ref = Some(tile);
                        }
                        let tile = tile_ref.as_deref_mut().unwrap();
                        {
                            let p = &mut tile.pixels[off..off + 4];
                            if is_eraser {
                                let inv = 1.0 - a;
                                p[0] = (p[0] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
                                p[1] = (p[1] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
                                p[2] = (p[2] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
                                p[3] = (p[3] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
                            } else if alpha_locked {
                                let base_a = alpha_snapshot
                                    .as_ref()
                                    .map(|t| t.pixels[off + 3])
                                    .unwrap_or(0) as f32
                                    / 255.0;
                                let sa = (a * base_a * color_a).clamp(0.0, 1.0);
                                let inv = 1.0 - sa;
                                p[0] = (cr as f32 * sa + p[0] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[1] = (cg as f32 * sa + p[1] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[2] = (cb as f32 * sa + p[2] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                            } else {
                                let sa = (a * color_a).clamp(0.0, 1.0);
                                let inv = 1.0 - sa;
                                p[0] = (cr as f32 * sa + p[0] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[1] = (cg as f32 * sa + p[1] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[2] = (cb as f32 * sa + p[2] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[3] = (255.0 * sa + p[3] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                            }
                            clamp_premul_pixel(p);
                        }
                        if impasto_depth > 0.0 {
                            if !stroke.impasto_before.contains_key(&coord) {
                                let previous = impasto_map.get(&coord).cloned();
                                stroke.impasto_before.insert(coord, previous);
                                stroke.impasto_touched.push(coord);
                            }
                            let arc = impasto_map.entry(coord).or_insert_with(|| {
                                Arc::new(ImpastoHeightTile::new_zeroed())
                            });
                            let height_tile = Arc::make_mut(arc);
                            height_tile.is_dirty_gpu = true;
                            let nx = ((px as f32 + 0.5 - center_x) / half_w).clamp(-1.0, 1.0);
                            let ny = ((py as f32 + 0.5 - center_y) / half_h).clamp(-1.0, 1.0);
                            apply_height_dab_pixel(
                                height_tile,
                                lx,
                                ly,
                                nx,
                                ny,
                                cov,
                                impasto_depth,
                                flatten,
                                0.0,
                            );
                        }
                    }
                }
            }
        }
        let mut out = stroke.touched_order.clone();
        out.sort();
        out
    }

    /// Finishes the active stroke and pushes one COW undo step. Returns the
    /// layer id when the stroke actually modified pixels.
    pub fn end_stroke(&mut self) -> Option<u32> {
        self.end_stroke_and_tiles().0
    }

    /// v1.0.2: same as end_stroke but also returns every touched tile so the
    /// Android engine can upload the final baked Willow tiles immediately.
    pub fn end_stroke_and_tiles(&mut self) -> (Option<u32>, Vec<TileCoord>) {
        let Some(mut stroke) = self.stroke.take() else {
            return (None, Vec::new());
        };
        self.willow_revision = self.willow_revision.wrapping_add(1);
        if stroke.willow.is_some() {
            let _ = self.bake_willow_stroke(&mut stroke);
        }
        if let Some(mut gen) = stroke.v07_gen.take() {
            let tail = gen.finish_dabs();
            if stroke.watercolor_brush.is_some() {
                for coord in self.stamp_watercolor_dabs(&mut stroke, &tail) {
                    if !stroke.touched_order.contains(&coord) {
                        stroke.touched_order.push(coord);
                        stroke.before.insert(coord, None);
                    }
                }
            } else {
                for dab in &tail {
                    let _ = stamp_v07_dab(
                        &mut self.layers,
                        self.width as i32,
                        self.height as i32,
                        &mut stroke,
                        dab,
                    );
                }
            }
        }
        if stroke.touched_order.is_empty() && stroke.impasto_touched.is_empty() {
            return (None, Vec::new());
        }
        let layer_id = stroke.layer_id;
        let mut touched_out = stroke.touched_order.clone();
        touched_out.sort();
        let mut modified_tiles = Vec::with_capacity(stroke.touched_order.len());
        for coord in &stroke.touched_order {
            let before = stroke.before.remove(coord).unwrap_or(None);
            modified_tiles.push((*coord, before));
        }
        let mut impasto_modified = Vec::with_capacity(stroke.impasto_touched.len());
        for coord in &stroke.impasto_touched {
            if let Some(before) = stroke.impasto_before.remove(coord) {
                impasto_modified.push((*coord, before));
            }
        }
        self.history.push(HistoryOp::Tiles(UndoStep {
            layer_id,
            modified_tiles,
            watercolor: stroke.watercolor_before.take(),
            impasto_modified,
        }));
        (Some(layer_id), touched_out)
    }

    /// Cancels the active stroke and rolls every touched tile back to its
    /// original Arc. Returns the tiles that must be re-synced to the GPU.
    pub fn cancel_stroke(&mut self) -> Vec<TileCoord> {
        let Some(mut stroke) = self.stroke.take() else {
            return Vec::new();
        };
        self.willow_revision = self.willow_revision.wrapping_add(1);
        if let Some(wc_before) = stroke.watercolor_before.take() {
            if let Some(index) = self.layer_index(stroke.layer_id) {
                self.layers[index].tiles = wc_before.layer_tiles;
            }
            match wc_before.state {
                Some(state) => {
                    self.watercolor.insert(stroke.layer_id, state);
                }
                None => {
                    self.watercolor.remove(&stroke.layer_id);
                }
            }
            return stroke.touched_order;
        }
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
            for coord in &stroke.impasto_touched {
                if let Some(before) = stroke.impasto_before.remove(coord) {
                    match before {
                        Some(arc) => {
                            layer.impasto_tiles.insert(*coord, arc);
                        }
                        None => {
                            layer.impasto_tiles.remove(coord);
                        }
                    }
                }
            }
        }
        stroke.touched_order
    }

    /// v0.5: feeds one sample with stylus tilt/orientation into the active
    /// stroke. Mirrors `stroke_to` but updates the interpolator's tilt first.
    pub fn stroke_to_stylus(
        &mut self,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> Vec<TileCoord> {
        if let Some(stroke) = self.stroke.as_mut() {
            stroke.interp.set_tilt(tilt_rad, orientation_rad);
        } else {
            return Vec::new();
        }
        self.stroke_to(p)
    }

    /// v0.5 FR-501: computes predicted preview dabs from a clone of the
    /// active stroke interpolator. Never touches layer tiles, history or the
    /// active stroke itself, so a predicted overshoot cannot leak into the
    /// committed canvas.
    pub fn predicted_dabs(&self, samples: &[(StrokePoint, f32, f32)]) -> Vec<Dab> {
        let Some(stroke) = self.stroke.as_ref() else {
            return Vec::new();
        };
        if stroke.willow.is_some() {
            return Vec::new();
        }
        if let Some(gen) = stroke.v07_gen.as_ref() {
            let mut gen = gen.clone();
            let mut out = Vec::new();
            for (p, tilt, orientation) in samples {
                for d in gen.push_point(*p, *tilt, *orientation, 8.0) {
                    out.push(Dab {
                        x: d.x,
                        y: d.y,
                        radius: d.radius,
                        pressure: d.pressure,
                        tilt_rad: d.tilt_rad,
                        orientation_rad: d.orientation_rad,
                    });
                }
            }
            return out;
        }
        let mut interp = stroke.interp.clone();
        let mut out = Vec::new();
        for (p, tilt, orientation) in samples {
            interp.set_tilt(*tilt, *orientation);
            out.extend(interp.push_point(*p, 0.0));
        }
        out
    }

    pub fn is_stroking(&self) -> bool {
        self.stroke.is_some()
    }

    // ----------------------------------------------------------------- history

    fn swap_tiles(&mut self, step: UndoStep) -> UndoStep {
        let layer_id = step.layer_id;
        if let Some(wc_swap) = step.watercolor {
            let mut reverse_tiles = HashMap::new();
            let mut reverse_state = None;
            if let Some(index) = self.layer_index(layer_id) {
                let layer = &mut self.layers[index];
                reverse_tiles = std::mem::replace(&mut layer.tiles, wc_swap.layer_tiles);
                reverse_state = match wc_swap.state {
                    Some(state) => self.watercolor.insert(layer_id, state),
                    None => self.watercolor.remove(&layer_id),
                };
            }
            return UndoStep {
                layer_id,
                modified_tiles: Vec::new(),
                watercolor: Some(WatercolorUndoData {
                    layer_tiles: reverse_tiles,
                    state: reverse_state,
                }),
                impasto_modified: Vec::new(),
            };
        }
        let mut reverse = Vec::with_capacity(step.modified_tiles.len());
        let mut reverse_impasto = Vec::with_capacity(step.impasto_modified.len());
        if let Some(index) = self.layer_index(layer_id) {
            let layer = &mut self.layers[index];
            for (coord, replacement) in step.modified_tiles {
                let current = match replacement {
                    Some(arc) => layer.tiles.insert(coord, arc),
                    None => layer.tiles.remove(&coord),
                };
                reverse.push((coord, current));
            }
            for (coord, replacement) in step.impasto_modified {
                let current = match replacement {
                    Some(arc) => layer.impasto_tiles.insert(coord, arc),
                    None => layer.impasto_tiles.remove(&coord),
                };
                reverse_impasto.push((coord, current));
            }
        }
        UndoStep {
            layer_id,
            modified_tiles: reverse,
            watercolor: None,
            impasto_modified: reverse_impasto,
        }
    }

    fn swap_flood_tiles(&mut self, step: FloodUndoStep) -> FloodUndoStep {
        let layer_id = step.layer_id;
        let mut reverse = Vec::with_capacity(step.modified_tiles.len());
        if let Some(index) = self.layer_index(layer_id) {
            let layer = &mut self.layers[index];
            for (coord, snapshot) in step.modified_tiles {
                let current = layer.tiles.get(&coord).cloned();
                let reverse_snapshot = TileSnapshot::from_optional(current);
                match snapshot.into_arc() {
                    Some(arc) => {
                        layer.tiles.insert(coord, arc);
                    }
                    None => {
                        layer.tiles.remove(&coord);
                    }
                }
                reverse.push((coord, reverse_snapshot));
            }
        }
        FloodUndoStep {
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
            HistoryOp::FloodFill(step) => {
                HistoryOp::FloodFill(self.swap_flood_tiles(step))
            }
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
            HistoryOp::LayerBlendMode {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].blend_mode = before;
                }
                HistoryOp::LayerBlendMode {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerAlphaLock {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].alpha_locked = before;
                }
                HistoryOp::LayerAlphaLock {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerClipped {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].is_clipped = before;
                }
                HistoryOp::LayerClipped {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::TreeSnapshot {
                before_layers,
                before_active_layer_id,
                after_layers,
                after_active_layer_id,
            } => {
                self.layers = before_layers.clone();
                self.active_layer_id = before_active_layer_id;
                HistoryOp::TreeSnapshot {
                    before_layers,
                    before_active_layer_id,
                    after_layers,
                    after_active_layer_id,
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
            HistoryOp::FloodFill(step) => {
                HistoryOp::FloodFill(self.swap_flood_tiles(step))
            }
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
            HistoryOp::LayerBlendMode {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].blend_mode = after;
                }
                HistoryOp::LayerBlendMode {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerAlphaLock {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].alpha_locked = after;
                }
                HistoryOp::LayerAlphaLock {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::LayerClipped {
                layer_id,
                before,
                after,
            } => {
                if let Some(pos) = self.layer_index(layer_id) {
                    self.layers[pos].is_clipped = after;
                }
                HistoryOp::LayerClipped {
                    layer_id,
                    before,
                    after,
                }
            }
            HistoryOp::TreeSnapshot {
                before_layers,
                before_active_layer_id,
                after_layers,
                after_active_layer_id,
            } => {
                self.layers = after_layers.clone();
                self.active_layer_id = after_active_layer_id;
                HistoryOp::TreeSnapshot {
                    before_layers,
                    before_active_layer_id,
                    after_layers,
                    after_active_layer_id,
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

    /// FR-1002: nearest non-clipped base layer for a clipped layer.
    fn clipping_base_index(layers: &[Layer], index: usize) -> Option<usize> {
        if index == 0 || !layers[index].is_clipped {
            return None;
        }
        let mut j = index;
        while j > 0 && layers[j].is_clipped {
            j -= 1;
        }
        if layers[j].is_clipped {
            None
        } else {
            Some(j)
        }
    }

    /// CPU composite of a single canvas pixel, returned as straight
    /// RGBA8888. Fallback for the GPU eyedropper (and used by unit tests).
    pub fn composite_pixel_rgba(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let mut out = [0f32; 4];
        for (idx, layer) in self.layers.iter().enumerate() {
            if !layer.is_visible {
                continue;
            }
            let lo = layer.opacity.clamp(0.0, 1.0);
            if lo <= 0.0 {
                continue;
            }
            // FR-1002: clipped layers lock to their base layer's alpha and
            // hide with the base. Each clipped layer keeps its own blend mode.
            let clip_mask = if layer.is_clipped {
                match Self::clipping_base_index(&self.layers, idx) {
                    Some(base_idx) => {
                        let base = &self.layers[base_idx];
                        if !base.is_visible {
                            continue;
                        }
                        let mut base_a = if base.is_background {
                            argb_to_rgba(base.solid_color)[3] as f32 / 255.0
                        } else {
                            let c = TileCoord::from_canvas_px(x, y);
                            match base.tiles.get(&c) {
                                Some(arc) => {
                                    let bx = (x - c.x * TILE_SIZE_I32) as usize;
                                    let by = (y - c.y * TILE_SIZE_I32) as usize;
                                    arc.pixels[TileData::pixel_offset(bx, by) + 3] as f32 / 255.0
                                }
                                None => 0.0,
                            }
                        };
                        base_a *= base.opacity.clamp(0.0, 1.0);
                        if base_a <= 0.0 {
                            continue;
                        }
                        base_a
                    }
                    None => continue,
                }
            } else {
                1.0
            };
            if layer.is_background {
                let [r, g, b, a] = argb_to_rgba(layer.solid_color);
                let sa = (a as f32 / 255.0) * lo;
                if sa <= 0.0 {
                    continue;
                }
                let src = [
                    r as f32 / 255.0 * sa,
                    g as f32 / 255.0 * sa,
                    b as f32 / 255.0 * sa,
                    sa,
                ];
                source_over_blend(&mut out, layer.blend_mode, src);
                continue;
            }
            let coord = TileCoord::from_canvas_px(x, y);
            let Some(arc) = layer.tiles.get(&coord) else {
                continue;
            };
            let lx = (x - coord.x * TILE_SIZE_I32) as usize;
            let ly = (y - coord.y * TILE_SIZE_I32) as usize;
            let off = TileData::pixel_offset(lx, ly);
            let a8 = arc.pixels[off + 3];
            if a8 == 0 {
                continue;
            }
            let sa = a8 as f32 / 255.0 * lo * clip_mask;
            let src = [
                arc.pixels[off] as f32 / 255.0 * lo * clip_mask,
                arc.pixels[off + 1] as f32 / 255.0 * lo * clip_mask,
                arc.pixels[off + 2] as f32 / 255.0 * lo * clip_mask,
                sa,
            ];
            source_over_blend(&mut out, layer.blend_mode, src);
        }
        let a = out[3].clamp(0.0, 1.0);
        let (r, g, b) = if a <= 1e-6 {
            (0.0, 0.0, 0.0)
        } else {
            (out[0] / a, out[1] / a, out[2] / a)
        };
        Some([
            (r * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
            (g * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
            (b * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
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

    // ----------------------------------------------------------------- flood fill

    /// v0.3 scanline flood fill on the active layer. Returns Err with the
    /// user-facing toast message when the active layer is locked or hidden.
    pub fn flood_fill(
        &mut self,
        canvas_x: f32,
        canvas_y: f32,
        color_argb: u32,
        tolerance: f32,
        sample_all_layers: bool,
    ) -> Result<FloodFillResult, String> {
        let started = std::time::Instant::now();
        let Some(index) = self.layer_index(self.active_layer_id) else {
            return Err("当前图层已锁定或隐藏".to_string());
        };
        {
            let layer = &self.layers[index];
            if layer.is_background || layer.is_locked || !layer.is_visible {
                return Err("当前图层已锁定或隐藏".to_string());
            }
        }
        let layer_id = self.layers[index].id;
        let _ = self.bake_watercolor_layer(layer_id);
        let Some((sx, sy)) = canvas_pixel_seed(canvas_x, canvas_y, self.width, self.height) else {
            return Ok(FloodFillResult {
                elapsed_ms: 0,
                touched_tiles: Vec::new(),
                layer_id,
                filled_pixels: 0,
            });
        };
        let w = self.width as usize;
        let h = self.height as usize;
        let tiles_x = self.tile_cols() as usize;
        let tiles_y = self.tile_rows() as usize;
        let ref_grid = if sample_all_layers {
            TileGridCache::composite_visible_layers(&self.layers, self.width, self.height, tiles_x, tiles_y)
        } else {
            TileGridCache::from_layer(&self.layers[index], tiles_x, tiles_y)
        };
        let mut fill = ScanlineFloodFill::new(w, h, tiles_x, tiles_y, ref_grid);
        if !fill.fill(sx, sy, tolerance) {
            return Ok(FloodFillResult {
                elapsed_ms: started.elapsed().as_millis() as u32,
                touched_tiles: Vec::new(),
                layer_id,
                filled_pixels: 0,
            });
        }
        let applied = apply_antialiased_fill(&mut self.layers[index], &fill, color_argb);
        let (touched_tiles, filled_pixels) = match applied {
            Some(applied) => {
                self.history.push(HistoryOp::FloodFill(FloodUndoStep {
                    layer_id: applied.layer_id,
                    modified_tiles: applied.modified,
                }));
                (applied.touched, applied.filled_pixels)
            }
            None => (Vec::new(), 0),
        };
        let elapsed_ms = started.elapsed().as_millis() as u32;
        Ok(FloodFillResult {
            elapsed_ms,
            touched_tiles,
            layer_id,
            filled_pixels,
        })
    }

    // ----------------------------------------------------------------- export

    /// Composites all visible layers bottom -> top into a straight-alpha
    /// RGBA8888 buffer of width * height * 4 bytes (for PNG encoding).
    pub fn composite_rgba(&self) -> Vec<u8> {
        composite_layers_rgba(&self.layers, self.width, self.height)
    }
}

/// v0.4 FR-404: content-adaptive layer thumbnail. Crops to the tight
/// non-transparent bounding box of the layer's own pixels, scales/centers it
/// into a size_px square and returns straight ARGB8888 values (0 outside the
/// content so the UI checkerboard shows through).
pub fn render_layer_thumbnail_argb(layer: &Layer, size_px: u32) -> Vec<u32> {
    let size = size_px.clamp(8, 256) as usize;
    let mut out = vec![0u32; size * size];
    if layer.is_background {
        let c = layer.solid_color;
        out.fill(c);
        return out;
    }
    if layer.tiles.is_empty() {
        return out;
    }
    // 1) Tight bounding box of non-transparent pixels (canvas coordinates).
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for (coord, arc) in &layer.tiles {
        let ox = coord.x * TILE_SIZE_I32;
        let oy = coord.y * TILE_SIZE_I32;
        let tile = &arc.pixels;
        for ly in 0..TILE_SIZE {
            let row = ly * TILE_SIZE;
            for lx in 0..TILE_SIZE {
                if tile[(row + lx) * 4 + 3] == 0 {
                    continue;
                }
                let px = ox + lx as i32;
                let py = oy + ly as i32;
                if px < min_x {
                    min_x = px;
                }
                if px > max_x {
                    max_x = px;
                }
                if py < min_y {
                    min_y = py;
                }
                if py > max_y {
                    max_y = py;
                }
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return out;
    }
    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    let s = size as f32;
    let scale = (s / bw).min(s / bh);
    let dw = ((bw * scale).round() as i32).clamp(1, size as i32);
    let dh = ((bh * scale).round() as i32).clamp(1, size as i32);
    let ox = (size as i32 - dw) / 2;
    let oy = (size as i32 - dh) / 2;

    // Supersample each output cell (4x4 stratified) and average in
    // premultiplied space so thin strokes survive heavy downscaling.
    const SUBS: usize = 4;
    let total = (SUBS * SUBS) as u64;
    for ty in 0..dh {
        for tx in 0..dw {
            let mut acc_a = 0u64;
            let mut acc_p = [0u64; 3];
            for j in 0..SUBS {
                let fy = (ty as f32 + (j as f32 + 0.5) / SUBS as f32) * bh / dh as f32;
                let sy = min_y + (fy.floor() as i32).clamp(0, max_y - min_y);
                for i in 0..SUBS {
                    let fx = (tx as f32 + (i as f32 + 0.5) / SUBS as f32) * bw / dw as f32;
                    let sx = min_x + (fx.floor() as i32).clamp(0, max_x - min_x);
                    let coord =
                        TileCoord::new(sx.div_euclid(TILE_SIZE_I32), sy.div_euclid(TILE_SIZE_I32));
                    let Some(arc) = layer.tiles.get(&coord) else {
                        continue;
                    };
                    let lx = (sx - coord.x * TILE_SIZE_I32) as usize;
                    let ly = (sy - coord.y * TILE_SIZE_I32) as usize;
                    let off = (ly * TILE_SIZE + lx) * 4;
                    let a = arc.pixels[off + 3] as u64;
                    if a == 0 {
                        continue;
                    }
                    acc_a += a;
                    acc_p[0] += arc.pixels[off] as u64;
                    acc_p[1] += arc.pixels[off + 1] as u64;
                    acc_p[2] += arc.pixels[off + 2] as u64;
                }
            }
            if acc_a == 0 {
                continue;
            }
            let a = ((acc_a + total / 2) / total).min(255);
            if a == 0 {
                continue;
            }
            // Tiles are premultiplied: straight channel = premul / avg alpha.
            let ch = |v: u64| -> u32 { ((v * 255 + acc_a / 2) / acc_a).min(255) as u32 };
            let r = ch(acc_p[0]);
            let g = ch(acc_p[1]);
            let b = ch(acc_p[2]);
            out[(oy + ty) as usize * size + (ox + tx) as usize] =
                ((a as u32) << 24) | (r << 16) | (g << 8) | b;
        }
    }
    out
}

/// Composites the given layer stack (bottom -> top) into a straight-alpha
/// RGBA8888 buffer. Shared by PNG export, the gallery thumbnail generator and
/// the CPU eyedropper fallback. v0.4 honors every layer's blend mode and
/// opacity in premultiplied float space for +/-1 parity with the GPU shader.
pub fn composite_layers_rgba(layers: &[Layer], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    // Premultiplied RGBA float (0.0..1.0).
    let mut out = vec![0f32; w * h * 4];

    for (idx, layer) in layers.iter().enumerate() {
        if !layer.is_visible {
            continue;
        }
        let layer_opacity = layer.opacity.clamp(0.0, 1.0);
        if layer_opacity <= 0.0 {
            continue;
        }
        let mode = layer.blend_mode;
        // FR-1002 clipping mask: lock to the nearest non-clipped base alpha.
        let clip_mask = if layer.is_clipped {
            match clip_base_index(layers, idx) {
                Some(base_idx) => {
                    let base = &layers[base_idx];
                    if !base.is_visible {
                        continue;
                    }
                    base_layer_alpha(base) * base.opacity.clamp(0.0, 1.0)
                }
                None => continue,
            }
        } else {
            1.0
        };
        if clip_mask <= 0.0 {
            continue;
        }
        if layer.is_background {
            let [r, g, b, a] = argb_to_rgba(layer.solid_color);
            let sa = (a as f32 / 255.0) * layer_opacity * clip_mask;
            if sa <= 0.0 {
                continue;
            }
            let src = [
                r as f32 / 255.0 * layer_opacity * clip_mask,
                g as f32 / 255.0 * layer_opacity * clip_mask,
                b as f32 / 255.0 * layer_opacity * clip_mask,
                sa,
            ];
            for px in out.chunks_exact_mut(4) {
                let dst: &mut [f32; 4] = px.try_into().unwrap();
                source_over_blend(dst, mode, src);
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
                    let a8 = tile[toff + 3];
                    if a8 == 0 {
                        continue;
                    }
                    let mask = if layer.is_clipped {
                        match clip_base_index(layers, idx) {
                            Some(base_idx) => base_pixel_alpha(&layers[base_idx], px_x, py)
                                * layers[base_idx].opacity.clamp(0.0, 1.0),
                            None => 0.0,
                        }
                    } else {
                        1.0
                    };
                    if mask <= 0.0 {
                        continue;
                    }
                    let sa = a8 as f32 / 255.0 * layer_opacity * mask;
                    let src = [
                        tile[toff] as f32 / 255.0 * layer_opacity * mask,
                        tile[toff + 1] as f32 / 255.0 * layer_opacity * mask,
                        tile[toff + 2] as f32 / 255.0 * layer_opacity * mask,
                        sa,
                    ];
                    let doff = row_dst + (px_x as usize) * 4;
                    {
                        let dst: &mut [f32; 4] =
                            (&mut out[doff..doff + 4]).try_into().unwrap();
                        source_over_blend(dst, mode, src);
                    }
                }
            }
        }
    }

    // Premultiplied float -> straight alpha RGBA8888.
    let mut bytes = vec![0u8; w * h * 4];
    for (i, px) in out.chunks_exact(4).enumerate() {
        let a = px[3].clamp(0.0, 1.0);
        let a8 = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        if a8 == 0 {
            continue;
        }
        let o = i * 4;
        let inv = 1.0 / a;
        bytes[o] = ((px[0] * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        bytes[o + 1] = ((px[1] * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        bytes[o + 2] = ((px[2] * inv) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        bytes[o + 3] = a8;
    }
    bytes
}

/// Nearest non-clipped base layer below `index` for a clipped layer.
fn clip_base_index(layers: &[Layer], index: usize) -> Option<usize> {
    if index == 0 || !layers[index].is_clipped {
        return None;
    }
    let mut j = index;
    while j > 0 && layers[j].is_clipped {
        j -= 1;
    }
    if layers[j].is_clipped {
        None
    } else {
        Some(j)
    }
}

fn base_layer_alpha(base: &Layer) -> f32 {
    if base.is_background {
        argb_to_rgba(base.solid_color)[3] as f32 / 255.0
    } else {
        1.0
    }
}

fn base_pixel_alpha(base: &Layer, x: i32, y: i32) -> f32 {
    if base.is_background {
        return argb_to_rgba(base.solid_color)[3] as f32 / 255.0;
    }
    let coord = TileCoord::new(x.div_euclid(TILE_SIZE_I32), y.div_euclid(TILE_SIZE_I32));
    let Some(arc) = base.tiles.get(&coord) else {
        return 0.0;
    };
    let lx = (x - coord.x * TILE_SIZE_I32) as usize;
    let ly = (y - coord.y * TILE_SIZE_I32) as usize;
    arc.pixels[TileData::pixel_offset(lx, ly) + 3] as f32 / 255.0
}

/// Bakes one tile region of the full layer stack (bottom -> top) into
/// premultiplied RGBA pixels for pixels where at least one content layer
/// (a layer whose id is in content_ids) has non-zero alpha. The result is the
/// exact visual composite over the backdrop so a Normal merged layer placed
/// above that backdrop reproduces the same colours. Clipping masks are
/// honoured identically to the full-canvas composite.
fn composite_tile_layer(
    layers: &[&Layer],
    content_ids: &HashSet<u32>,
    coord: TileCoord,
) -> Option<Arc<TileData>> {
    let mut pixels = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    let mut any = false;
    for i in 0..TILE_SIZE * TILE_SIZE {
        let off = i * 4;
        let lx = (i % TILE_SIZE) as i32;
        let ly = (i / TILE_SIZE) as i32;
        let px_x = coord.x * TILE_SIZE_I32 + lx;
        let py = coord.y * TILE_SIZE_I32 + ly;
        let mut acc = [0f32; 4];
        let mut has_content = false;
        for (idx, layer) in layers.iter().enumerate() {
            if !layer.is_visible {
                continue;
            }
            let lo = layer.opacity.clamp(0.0, 1.0);
            if lo <= 0.0 {
                continue;
            }
            let clip_mask = if layer.is_clipped {
                // Find base within the borrowed slice.
                let mut j = idx;
                while j > 0 && layers[j].is_clipped {
                    j -= 1;
                }
                if layers[j].is_clipped {
                    continue;
                }
                let base = layers[j];
                if !base.is_visible {
                    continue;
                }
                base_pixel_alpha(base, px_x, py) * base.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            if clip_mask <= 0.0 {
                continue;
            }
            if layer.is_background {
                let [r, g, b, a] = argb_to_rgba(layer.solid_color);
                let sa = a as f32 / 255.0 * lo * clip_mask;
                if sa <= 0.0 {
                    continue;
                }
                let src = [
                    r as f32 / 255.0 * lo * clip_mask,
                    g as f32 / 255.0 * lo * clip_mask,
                    b as f32 / 255.0 * lo * clip_mask,
                    sa,
                ];
                source_over_blend(&mut acc, layer.blend_mode, src);
                continue;
            }
            let Some(arc) = layer.tiles.get(&coord) else {
                continue;
            };
            let a8 = arc.pixels[off + 3];
            if a8 == 0 {
                continue;
            }
            if content_ids.contains(&layer.id) {
                has_content = true;
            }
            let sa = a8 as f32 / 255.0 * lo * clip_mask;
            let src = [
                arc.pixels[off] as f32 / 255.0 * lo * clip_mask,
                arc.pixels[off + 1] as f32 / 255.0 * lo * clip_mask,
                arc.pixels[off + 2] as f32 / 255.0 * lo * clip_mask,
                sa,
            ];
            source_over_blend(&mut acc, layer.blend_mode, src);
        }
        if !has_content {
            continue;
        }
        let a8 = (acc[3] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        if a8 == 0 {
            continue;
        }
        pixels[off] = (acc[0] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        pixels[off + 1] = (acc[1] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        pixels[off + 2] = (acc[2] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        pixels[off + 3] = a8;
        any = true;
    }
    if !any {
        return None;
    }
    TileData::from_pixels(pixels).map(Arc::new)
}

fn composite_region_tiles(
    layers: &[&Layer],
    content_ids: &HashSet<u32>,
    coords: &[TileCoord],
) -> HashMap<TileCoord, Arc<TileData>> {
    let mut out = HashMap::new();
    for &coord in coords {
        if let Some(tile) = composite_tile_layer(layers, content_ids, coord) {
            out.insert(coord, tile);
        }
    }
    out
}

#[inline]
fn grain_noise(px: i32, py: i32) -> f32 {
    let mut h = (px as u32).wrapping_mul(374_761_393) ^ (py as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Parameterized v0.3 dab rasterizer: hardness falloff, flow accumulation,
/// wet edge, procedural grain, pressure-driven radius, elliptical rotated tip
/// and DstOut eraser blending. Returns touched tile coordinates.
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

    let preset = stroke.preset;
    let is_eraser = stroke.tool == Tool::Eraser || preset.is_eraser;
    let alpha_locked = layer.alpha_locked;
    if alpha_locked && is_eraser {
        // FR-402: alpha lock makes the eraser a no-op (never allocates tiles).
        return Vec::new();
    }
    // v0.5 FR-502: tilt > 15 degrees on tilt-aware presets turns the tip into
    // a broader, softer side-shading ellipse. tilt == 0 / NaN falls back to
    // the preset's regular geometry without division by zero.
    let tilt_map = tilt_mapping(
        dab.tilt_rad,
        dab.orientation_rad,
        preset.aspect_ratio,
        preset.angle_deg.to_radians(),
        preset.id,
    );
    let radius = (dab.radius.max(0.05) * tilt_map.radius_scale).max(0.05);
    let aspect = tilt_map.aspect.clamp(0.05, 1.0);
    let angle = if tilt_map.angle_rad.is_finite() {
        tilt_map.angle_rad
    } else {
        0.0
    };
    let sin_a = angle.sin();
    let cos_a = angle.cos();
    let aa = 0.75_f32; // 1.5px antialiased edge ramp
    let outer = radius + aa;
    let outer2 = outer * outer;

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
    let [cr8, cg8, cb8, _] = argb_to_rgba(stroke.color_argb);
    let cr = cr8 as f32;
    let cg = cg8 as f32;
    let cb = cb8 as f32;

    let soft_gaussian = preset.id == BrushId::SoftAirbrush;
    let gaussian_edge = (-3.5_f32).exp();
    let effective_hardness = (preset.hardness - tilt_map.softness).clamp(0.0, 1.0);
    let hard_inner = (radius * effective_hardness).min(radius - aa).max(0.0);
    let edge_norm = (radius + aa - hard_inner).max(1e-4);
    let wet_edge = preset.wet_edge_strength.clamp(0.0, 1.0);
    let grain = preset.grain_amount.clamp(0.0, 1.0);
    let flow = preset.flow.clamp(0.05, 1.0);
    let accumulates = preset.accumulates_flow();

    let Some((tx0, ty0, tx1, ty1)) =
        tile_range_for_aabb(min_x, min_y, max_x - 1, max_y - 1)
    else {
        return Vec::new();
    };
    let mut touched = Vec::new();

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let ox = tx * TILE_SIZE_I32;
            let oy = ty * TILE_SIZE_I32;
            let px0 = min_x.max(ox);
            let px1 = max_x.min(ox + TILE_SIZE_I32);
            let py0 = min_y.max(oy);
            let py1 = max_y.min(oy + TILE_SIZE_I32);

            // Circle-vs-tile reject before allocating or cloning a tile. The
            // elliptical tip always fits inside this bounding circle.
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
            let base_tile: Option<Arc<TileData>> = stroke.before.get(&coord).and_then(|o| o.clone());
            let tile = layer.get_tile_mut(coord);
            let mask_tile = stroke
                .mask
                .entry(coord)
                .or_insert_with(|| vec![0u8; TILE_SIZE * TILE_SIZE]);

            for py in py0..py1 {
                let ly = (py - oy) as usize;
                let gy = global_pixel_center(ty, ly as i32);
                let dy = gy - dab.y;
                let dy2 = dy * dy;
                if dy2 >= outer2 {
                    continue;
                }
                for px in px0..px1 {
                    let lx = (px - ox) as usize;
                    let gx = global_pixel_center(tx, lx as i32);
                    let dx = gx - dab.x;
                    let d2 = dx * dx + dy2;
                    if d2 >= outer2 {
                        continue;
                    }
                    let dist = if aspect < 0.9999 || angle != 0.0 {
                        let u = dx * cos_a + dy * sin_a;
                        let v = (-dx * sin_a + dy * cos_a) / aspect;
                        (u * u + v * v).sqrt()
                    } else {
                        d2.sqrt()
                    };
                    let r = dist / radius;
                    let mut coverage = if soft_gaussian {
                        let g = (-3.5 * r * r).exp();
                        ((g - gaussian_edge) / (1.0 - gaussian_edge)).clamp(0.0, 1.0)
                    } else if dist <= hard_inner {
                        1.0
                    } else {
                        ((radius + aa - dist) / edge_norm).clamp(0.0, 1.0)
                    };
                    if coverage <= 0.0 {
                        continue;
                    }
                    if wet_edge > 0.0 && r > 0.8 && r < 1.0 {
                        let t = (r - 0.8) / 0.2;
                        let bump = (std::f32::consts::PI * t).sin();
                        coverage = (coverage * (1.0 + wet_edge * bump * 0.85)).min(1.0);
                    }
                    if grain > 0.0 {
                        let n = grain_noise(px, py);
                        let gate = grain * 0.45;
                        let gated = ((n - gate) / (1.0 - gate)).clamp(0.0, 1.0);
                        coverage *= 0.25 + 0.75 * gated;
                    }
                    // v0.6 FR-603: physical paper ink threshold. Light pressure
                    // only catches peaks (low mask), heavy pressure fills the
                    // valleys (high mask). Uses the per-stroke paper snapshot.
                    if !is_eraser {
                        if let Some(paper) = &stroke.paper {
                            let mask = paper.grain_mask_at(gx, gy, dab.pressure);
                            coverage *= mask;
                        }
                    }
                    if coverage <= 0.001 {
                        continue;
                    }
                    let off = TileData::pixel_offset(lx, ly);
                    if alpha_locked {
                        let base_alpha = match &base_tile {
                            Some(arc) => arc.pixels[off + 3],
                            None => 0,
                        };
                        if base_alpha == 0 {
                            continue;
                        }
                    }
                    let mi = ly * TILE_SIZE + lx;
                    let m = &mut mask_tile[mi];
                    if accumulates {
                        let delta = (coverage * flow * 255.0 + 0.5) as u32;
                        if delta == 0 {
                            continue;
                        }
                        let old = *m as u32;
                        let next = old + ((255 - old) * delta) / 255;
                        if next <= old {
                            continue;
                        }
                        *m = next.min(255) as u8;
                    } else {
                        let cov8 = (coverage * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        if cov8 <= *m {
                            continue;
                        }
                        *m = cov8;
                    }
                    let a = opacity * (*m as f32 / 255.0);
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
                    } else if alpha_locked {
                        // Preserve the original alpha and scale the paint term
                        // by it so AA edges keep their exact alpha curve.
                        let ao = base[3] as f32;
                        let t = ao / 255.0;
                        p[0] = (cr * a * t + base[0] as f32 * inv + 0.5)
                            .clamp(0.0, 255.0) as u8;
                        p[1] = (cg * a * t + base[1] as f32 * inv + 0.5)
                            .clamp(0.0, 255.0) as u8;
                        p[2] = (cb * a * t + base[2] as f32 * inv + 0.5)
                            .clamp(0.0, 255.0) as u8;
                        p[3] = base[3];
                    } else {
                        p[0] = (cr * a + base[0] as f32 * inv + 0.5).min(255.0) as u8;
                        p[1] = (cg * a + base[1] as f32 * inv + 0.5).min(255.0) as u8;
                        p[2] = (cb * a + base[2] as f32 * inv + 0.5).min(255.0) as u8;
                        p[3] = (255.0 * a + base[3] as f32 * inv + 0.5).min(255.0) as u8;
                    }
                    clamp_premul_pixel(p);
                }
            }

            touched.push(coord);
        }
    }

    touched
}


/// v0.7 FR-702 CPU tile rasterizer for BrushDescriptor dabs. Supports rotated
/// elliptical tips, procedural/custom texture alpha, wet edge, paper grain
/// (height clip / multiply), per-dab color jitter, eraser DstOut and alpha
/// lock. Keeps the same COW tile + undo snapshot contract as stamp_dab.
fn stamp_v07_dab(
    layers: &mut [Layer],
    canvas_w: i32,
    canvas_h: i32,
    stroke: &mut ActiveStroke,
    dab: &V07Dab,
) -> Vec<TileCoord> {
    let Some(layer_index) = layers.iter().position(|l| l.id == stroke.layer_id) else {
        return Vec::new();
    };
    let layer = &mut layers[layer_index];
    let is_eraser = stroke
        .descriptor
        .as_ref()
        .map(|d| d.is_eraser)
        .unwrap_or(stroke.tool == Tool::Eraser)
        || stroke.tool == Tool::Eraser;
    let alpha_locked = layer.alpha_locked;
    if alpha_locked && is_eraser {
        return Vec::new();
    }
    let rx = dab.radius.max(0.05);
    let ry = dab.radius_y.max(0.05);
    let outer = rx.max(ry) + 0.75;
    let min_x = ((dab.x - outer).floor() as i32).max(0);
    let max_x = ((dab.x + outer).ceil() as i32).min(canvas_w);
    let min_y = ((dab.y - outer).floor() as i32).max(0);
    let max_y = ((dab.y + outer).ceil() as i32).min(canvas_h);
    if min_x >= max_x || min_y >= max_y || stroke.opacity <= 0.0 {
        return Vec::new();
    }
    let cos_a = dab.rotation_rad.cos();
    let sin_a = dab.rotation_rad.sin();
    let outer2 = outer * outer;

    // v0.8 FR-801: sample the frozen canvas under this dab and advance the
    // pigment reservoir exactly once per dab. The returned colour is straight
    // (un-premultiplied) RGBA so the tile source-over path stays unchanged.
    let blend_stroke = stroke.blend.is_some() && !is_eraser;
    let blend_color: Option<[f32; 4]> = if blend_stroke {
        stroke.blend.as_mut().and_then(|b| {
            let picked = b.sample_and_step(
                dab.x,
                dab.y,
                (rx.max(ry) * 0.8).max(1.0),
                dab.pressure,
            );
            premul_to_straight_rgba(picked)
        })
    } else {
        None
    };
    // A pure smudge (resaturation 0) over an empty region carries no pigment;
    // painting the foreground colour instead would defeat the blender.
    if blend_stroke && blend_color.is_none() {
        return Vec::new();
    }

    let stroke_op = stroke.opacity.clamp(0.0, 1.0).max(1e-4);
    let op_m = (dab.opacity / stroke_op).clamp(0.0, 1.0);
    let flow = dab.flow.clamp(0.0, 1.0);
    let [cr8, cg8, cb8, ca8] = argb_to_rgba(dab.color_argb);
    // Blending strokes paint sequentially per dab (carried pigment changes
    // along the stroke), so they never accumulate the max-coverage mask.
    let direct = blend_color.is_some() || dab.color_argb != stroke.color_argb;
    let eraser_color = [cr8 as f32, cg8 as f32, cb8 as f32, ca8 as f32];
    let tex_arc = if dab.texture_id != 0 {
        dab_texture_pixels(dab.texture_id)
    } else {
        None
    };
    let tex_slice = tex_arc.as_ref().map(|v| v.as_slice());

    let Some((tx0, ty0, tx1, ty1)) =
        tile_range_for_aabb(min_x, min_y, max_x - 1, max_y - 1)
    else {
        return Vec::new();
    };
    let mut touched = Vec::new();

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let ox = tx * TILE_SIZE_I32;
            let oy = ty * TILE_SIZE_I32;
            let px0 = min_x.max(ox);
            let px1 = max_x.min(ox + TILE_SIZE_I32);
            let py0 = min_y.max(oy);
            let py1 = max_y.min(oy + TILE_SIZE_I32);
            let nx_cl = dab.x.clamp(px0 as f32, px1 as f32);
            let ny_cl = dab.y.clamp(py0 as f32, py1 as f32);
            let ddx = dab.x - nx_cl;
            let ddy = dab.y - ny_cl;
            if ddx * ddx + ddy * ddy >= outer2 {
                continue;
            }
            let coord = TileCoord::new(tx, ty);
            if !stroke.before.contains_key(&coord) {
                let previous = layer.tiles.get(&coord).cloned();
                stroke.before.insert(coord, previous);
                stroke.touched_order.push(coord);
            }
            let base_tile: Option<Arc<TileData>> =
                stroke.before.get(&coord).and_then(|o| o.clone());
            let tile = layer.get_tile_mut(coord);
            if !direct {
                let _ = stroke.mask.entry(coord).or_insert_with(|| vec![0u8; TILE_SIZE * TILE_SIZE]);
            }

            for py in py0..py1 {
                let ly = (py - oy) as usize;
                let gy = global_pixel_center(ty, ly as i32);
                let dy = gy - dab.y;
                let dy2 = dy * dy;
                if dy2 >= outer2 {
                    continue;
                }
                for px in px0..px1 {
                    let lx = (px - ox) as usize;
                    let gx = global_pixel_center(tx, lx as i32);
                    let dx = gx - dab.x;
                    let d2 = dx * dx + dy2;
                    if d2 >= outer2 {
                        continue;
                    }
                    let u = dx * cos_a + dy * sin_a;
                    let v = -dx * sin_a + dy * cos_a;
                    let nx = u / rx;
                    let ny = v / ry;
                    let r2 = nx * nx + ny * ny;
                    if r2 >= 1.0 {
                        continue;
                    }
                    let mut coverage =
                        dab_local_alpha_with(tex_slice, dab.texture_id, nx, ny);
                    if coverage <= 0.0 {
                        continue;
                    }
                    if dab.wet_edge_strength > 0.0 {
                        let rr = r2.sqrt();
                        let inner = 1.0 - dab.wet_edge_width.clamp(0.05, 0.40);
                        if rr > inner {
                            let w = ((rr - inner) / (1.0 - inner).max(0.001)).clamp(0.0, 1.0);
                            let bump = (std::f32::consts::PI * w).sin();
                            coverage =
                                (coverage * (1.0 + dab.wet_edge_strength * bump * 0.85)).min(1.0);
                        }
                    }
                    if dab.grain_enabled && !is_eraser {
                        if let Some(paper) = &stroke.paper {
                            let mask = paper.grain_mask_at(gx, gy, dab.pressure);
                            if dab.grain_blend_mode == 0 {
                                // Height clip: light pressure catches peaks only.
                                coverage *= mask;
                            } else {
                                // Multiply: pigment sink modulated by grain.
                                coverage *= 1.0 - dab.grain_penetration * (1.0 - mask);
                            }
                        } else {
                            let n = grain_noise(px, py);
                            let gate = dab.grain_penetration * 0.6;
                            let gated = ((n - gate) / (1.0 - gate).max(1e-4)).clamp(0.0, 1.0);
                            coverage *= 0.35 + 0.65 * gated;
                        }
                    }
                    let cov_eff = (coverage * flow * op_m).clamp(0.0, 1.0);
                    if cov_eff <= 0.001 {
                        continue;
                    }
                    let off = TileData::pixel_offset(lx, ly);
                    if alpha_locked {
                        let base_alpha = match &base_tile {
                            Some(arc) => arc.pixels[off + 3],
                            None => 0,
                        };
                        if base_alpha == 0 {
                            continue;
                        }
                    }
                    if direct {
                        let a = (cov_eff * stroke_op).clamp(0.0, 1.0);
                        let p = &mut tile.pixels[off..off + 4];
                        if let Some(c) = blend_color {
                            let ca = (c[3] / 255.0).clamp(0.0, 1.0);
                            if alpha_locked {
                                // Alpha lock keeps the original transparency
                                // curve; only RGB pigment is pushed around.
                                let t = p[3] as f32 / 255.0;
                                let aa = (a * ca * t).clamp(0.0, 1.0);
                                let inv = 1.0 - aa;
                                p[0] = (c[0] * aa + p[0] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[1] = (c[1] * aa + p[1] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[2] = (c[2] * aa + p[2] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                            } else {
                                // Premultiplied source-over: tile RGB is stored
                                // premultiplied by alpha, which prevents dark
                                // halos on transparent edges.
                                let sa = (a * ca).clamp(0.0, 1.0);
                                let inv = 1.0 - sa;
                                p[0] = (c[0] * sa + p[0] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[1] = (c[1] * sa + p[1] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[2] = (c[2] * sa + p[2] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                                p[3] = (c[3] * a + p[3] as f32 * inv + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                            }
                            clamp_premul_pixel(p);
                            continue;
                        }
                        let inv = 1.0 - a;
                        if is_eraser {
                            p[0] = (p[0] as f32 * inv + 0.5) as u8;
                            p[1] = (p[1] as f32 * inv + 0.5) as u8;
                            p[2] = (p[2] as f32 * inv + 0.5) as u8;
                            p[3] = (p[3] as f32 * inv + 0.5) as u8;
                        } else if alpha_locked {
                            let ao = p[3] as f32;
                            let t = ao / 255.0;
                            p[0] = (eraser_color[0] * a * t + p[0] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[1] = (eraser_color[1] * a * t + p[1] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[2] = (eraser_color[2] * a * t + p[2] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                        } else {
                            p[0] = (eraser_color[0] * a + p[0] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[1] = (eraser_color[1] * a + p[1] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[2] = (eraser_color[2] * a + p[2] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[3] = (255.0 * a + p[3] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
                        }
                        clamp_premul_pixel(p);
                    } else {
                        let mask_tile = stroke
                            .mask
                            .get_mut(&coord)
                            .expect("mask tile allocated");
                        let mi = ly * TILE_SIZE + lx;
                        let cov8 = (cov_eff * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        if cov8 <= mask_tile[mi] {
                            continue;
                        }
                        mask_tile[mi] = cov8;
                        let a = stroke_op * (mask_tile[mi] as f32 / 255.0);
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
                        } else if alpha_locked {
                            let ao = base[3] as f32;
                            let t = ao / 255.0;
                            p[0] = (cr8 as f32 * a * t + base[0] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[1] = (cg8 as f32 * a * t + base[1] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[2] = (cb8 as f32 * a * t + base[2] as f32 * inv + 0.5)
                                .clamp(0.0, 255.0) as u8;
                            p[3] = base[3];
                        } else {
                            p[0] = (cr8 as f32 * a + base[0] as f32 * inv + 0.5).min(255.0) as u8;
                            p[1] = (cg8 as f32 * a + base[1] as f32 * inv + 0.5).min(255.0) as u8;
                            p[2] = (cb8 as f32 * a + base[2] as f32 * inv + 0.5).min(255.0) as u8;
                            p[3] = (255.0 * a + base[3] as f32 * inv + 0.5).min(255.0) as u8;
                        }
                        clamp_premul_pixel(p);
                    }
                }
            }
            // FR-1001: independent impasto height channel, lazily allocated
            // only for impasto brushes (oil/pastel impasto + palette knife).
            if stroke.impasto_depth > 0.0 && !is_eraser {
                let depth = stroke.impasto_depth
                    * flow
                    * op_m
                    * (0.35 + 0.65 * dab.pressure.clamp(0.0, 1.0))
                    * 0.5;
                let flatten = stroke.impasto_flatten;
                let mut snapped = false;
                for py in py0..py1 {
                    let ly = (py - oy) as usize;
                    let gy = global_pixel_center(ty, ly as i32);
                    let dy = gy - dab.y;
                    let dy2 = dy * dy;
                    if dy2 >= outer2 {
                        continue;
                    }
                    for px in px0..px1 {
                        let lx = (px - ox) as usize;
                        let gx = global_pixel_center(tx, lx as i32);
                        let dx = gx - dab.x;
                        let d2 = dx * dx + dy2;
                        if d2 >= outer2 {
                            continue;
                        }
                        let u = dx * cos_a + dy * sin_a;
                        let v = -dx * sin_a + dy * cos_a;
                        let nx = u / rx;
                        let ny = v / ry;
                        let r2 = nx * nx + ny * ny;
                        if r2 >= 1.0 {
                            continue;
                        }
                        let coverage = dab_local_alpha_with(tex_slice, dab.texture_id, nx, ny);
                        if coverage <= 0.0 {
                            continue;
                        }
                        let cov_eff = (coverage * flow * op_m).clamp(0.0, 1.0);
                        if cov_eff <= 0.001 {
                            continue;
                        }
                        if !snapped {
                            if !stroke.impasto_before.contains_key(&coord) {
                                let prev = layer.impasto_tiles.get(&coord).cloned();
                                stroke.impasto_before.insert(coord, prev);
                                stroke.impasto_touched.push(coord);
                            }
                            snapped = true;
                        }
                        let height_tile = layer.get_impasto_mut(coord);
                        apply_height_dab_pixel(
                            height_tile,
                            lx,
                            ly,
                            nx,
                            ny,
                            cov_eff,
                            depth,
                            flatten,
                            dab.rotation_rad,
                        );
                    }
                }
            }
            touched.push(coord);
        }
    }
    touched
}
