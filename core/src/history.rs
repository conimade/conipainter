use crate::layer::{BlendMode, Layer};
use crate::tile::{tile_uniform_color, TileCoord, TileData, TILE_BYTE_SIZE};
use crate::watercolor::WatercolorLayerData;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

pub const MAX_UNDO_STEPS: usize = 20;
pub const TRIM_UNDO_STEPS: usize = 10;

/// One undoable stroke. Records only the Arc references of the tiles touched
/// by the stroke before it was painted; swapping pointers (< 0.5 ms) restores
/// the previous state without copying pixels.
/// In-memory pre/post snapshot for a watercolor stroke (never serialized).
/// Restores the owning layer's visual tiles together with the full sparse
/// wet/dry field state so undo during active wet diffusion cancels the
/// simulation with zero residual spread.
#[derive(Debug, Clone)]
pub struct WatercolorUndoData {
    pub layer_tiles: HashMap<TileCoord, Arc<TileData>>,
    pub state: Option<WatercolorLayerData>,
}

#[derive(Debug)]
pub struct UndoStep {
    pub layer_id: u32,
    pub modified_tiles: Vec<(TileCoord, Option<Arc<TileData>>)>,
    /// Some(..) for watercolor strokes; swaps the whole layer snapshot.
    pub watercolor: Option<WatercolorUndoData>,
}

/// Compact snapshot of one tile for flood-fill history. Uniform tiles (the
/// common case for full-canvas fills) collapse to 4 bytes instead of 256 KB,
/// keeping 20 full-canvas fills far below the 65 MB memory budget.
#[derive(Debug)]
pub enum TileSnapshot {
    Missing,
    Uniform([u8; 4]),
    Full(Arc<TileData>),
}

impl TileSnapshot {
    pub fn from_optional(arc: Option<Arc<TileData>>) -> Self {
        match arc {
            None => TileSnapshot::Missing,
            Some(arc) => match tile_uniform_color(&arc.pixels) {
                Some(c) => TileSnapshot::Uniform(c),
                None => TileSnapshot::Full(arc),
            },
        }
    }

    /// Non-consuming conversion used to restore tiles when a fill was a no-op.
    pub fn to_arc(&self) -> Option<Arc<TileData>> {
        match self {
            TileSnapshot::Missing => None,
            TileSnapshot::Full(arc) => Some(arc.clone()),
            TileSnapshot::Uniform(c) => {
                let mut buf = vec![0u8; TILE_BYTE_SIZE].into_boxed_slice();
                if *c != [0, 0, 0, 0] {
                    for px in buf.chunks_exact_mut(4) {
                        px[0] = c[0];
                        px[1] = c[1];
                        px[2] = c[2];
                        px[3] = c[3];
                    }
                }
                Some(Arc::new(TileData {
                    pixels: buf,
                    gl_texture_id: 0,
                    is_dirty_gpu: true,
                }))
            }
        }
    }

    pub fn into_arc(self) -> Option<Arc<TileData>> {
        match self {
            TileSnapshot::Missing => None,
            TileSnapshot::Full(arc) => Some(arc),
            TileSnapshot::Uniform(c) => {
                let mut buf = vec![0u8; TILE_BYTE_SIZE].into_boxed_slice();
                if c != [0, 0, 0, 0] {
                    for px in buf.chunks_exact_mut(4) {
                        px[0] = c[0];
                        px[1] = c[1];
                        px[2] = c[2];
                        px[3] = c[3];
                    }
                }
                Some(Arc::new(TileData {
                    pixels: buf,
                    gl_texture_id: 0,
                    is_dirty_gpu: true,
                }))
            }
        }
    }
}

/// Undo step for a flood fill; swaps compact tile snapshots on undo/redo.
#[derive(Debug)]
pub struct FloodUndoStep {
    pub layer_id: u32,
    pub modified_tiles: Vec<(TileCoord, TileSnapshot)>,
}

/// Every operation that participates in undo/redo. v0.4 unifies pixel
/// changes (strokes + flood fill) and layer-tree structural operations
/// (reorder, duplicate, merge, clear, blend mode, alpha lock) on one shared
/// 20-step stack.
#[derive(Debug)]
pub enum HistoryOp {
    Tiles(UndoStep),
    FloodFill(FloodUndoStep),
    LayerAdded { layer: Layer, index: usize },
    LayerDeleted { layer: Layer, index: usize },
    LayerOpacity { layer_id: u32, before: f32, after: f32 },
    LayerVisibility { layer_id: u32, before: bool, after: bool },
    LayerBlendMode { layer_id: u32, before: BlendMode, after: BlendMode },
    LayerAlphaLock { layer_id: u32, before: bool, after: bool },
    /// Structural transaction: full layer-tree snapshots before/after the
    /// operation. Each snapshot only clones metadata + Arc tile pointers, so
    /// undo/redo of reorder/duplicate/merge/clear stays cheap.
    TreeSnapshot {
        before_layers: Vec<Layer>,
        before_active_layer_id: u32,
        after_layers: Vec<Layer>,
        after_active_layer_id: u32,
    },
}

/// Alias matching the v0.4 design document terminology.
pub type HistoryEntry = HistoryOp;

pub struct History {
    pub undo: VecDeque<HistoryOp>,
    pub redo: Vec<HistoryOp>,
    pub max_steps: usize,
}

impl History {
    pub fn new(max_steps: usize) -> Self {
        Self {
            undo: VecDeque::with_capacity(max_steps),
            redo: Vec::new(),
            max_steps,
        }
    }

    pub fn push(&mut self, op: HistoryOp) {
        self.redo.clear();
        self.undo.push_back(op);
        while self.undo.len() > self.max_steps {
            self.undo.pop_front();
        }
    }

    pub fn pop_undo(&mut self) -> Option<HistoryOp> {
        self.undo.pop_back()
    }

    pub fn push_redo(&mut self, op: HistoryOp) {
        self.redo.push(op);
    }

    pub fn pop_redo(&mut self) -> Option<HistoryOp> {
        self.redo.pop()
    }

    /// Pushes an undo entry while redoing (keeps the redo stack intact).
    pub fn push_undo_keep_redo(&mut self, op: HistoryOp) {
        self.undo.push_back(op);
        while self.undo.len() > self.max_steps {
            self.undo.pop_front();
        }
    }

    pub fn trim_to(&mut self, max_steps: usize) {
        self.max_steps = max_steps;
        while self.undo.len() > max_steps {
            self.undo.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
