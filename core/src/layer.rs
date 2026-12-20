use crate::tile::{TileCoord, TileData};
use std::collections::HashMap;
use std::sync::Arc;

/// Single layer. Regular paint layers own a sparse tile table; the paper
/// background layer stores only a solid ARGB color and never allocates tiles.
#[derive(Clone, Debug)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    pub is_visible: bool,
    pub is_locked: bool,
    pub opacity: f32,       // 0.0 ~ 1.0
    pub solid_color: u32,   // 0xAARRGGBB, used by background layer
    pub is_background: bool,
    /// Sparse tile table: untouched regions allocate nothing; Arc enables
    /// zero-copy snapshots for the 20-step undo history.
    pub tiles: HashMap<TileCoord, Arc<TileData>>,
}

impl Layer {
    pub fn new_background(id: u32, solid_color: u32) -> Self {
        Self {
            id,
            name: "背景纸层".to_string(),
            is_visible: true,
            is_locked: true,
            opacity: 1.0,
            solid_color,
            is_background: true,
            tiles: HashMap::new(),
        }
    }

    pub fn new_paint_layer(id: u32, name: String) -> Self {
        Self {
            id,
            name,
            is_visible: true,
            is_locked: false,
            opacity: 1.0,
            solid_color: 0,
            is_background: false,
            tiles: HashMap::new(),
        }
    }

    /// Mutable access to a tile's pixels. If the tile is still shared with a
    /// history snapshot (strong_count > 1), Arc::make_mut deep-clones it first.
    pub fn get_tile_mut(&mut self, coord: TileCoord) -> &mut TileData {
        let arc = self
            .tiles
            .entry(coord)
            .or_insert_with(|| Arc::new(TileData::new_transparent()));
        let tile = Arc::make_mut(arc);
        tile.is_dirty_gpu = true;
        tile
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }
}

/// Parse 0xAARRGGBB into (a, r, g, b).
#[inline]
pub fn argb_to_rgba(color: u32) -> [u8; 4] {
    [
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
        ((color >> 24) & 0xff) as u8,
    ]
}
