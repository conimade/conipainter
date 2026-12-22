use crate::impasto::ImpastoHeightTile;
use crate::tile::{TileCoord, TileData};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// v0.4 layer blend mode (FR-401). Discriminants are persisted in .coniproj
/// v2 metadata, so never renumber existing variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum BlendMode {
    Normal = 0,
    Multiply = 1,
    Screen = 2,
    Overlay = 3,
    SoftLight = 4,
    HardLight = 5,
    Darken = 6,
    Lighten = 7,
    ColorDodge = 8,
    ColorBurn = 9,
    Difference = 10,
    Hue = 11,
    Saturation = 12,
}

impl BlendMode {
    pub const ALL: [BlendMode; 13] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::Difference,
        BlendMode::Hue,
        BlendMode::Saturation,
    ];

    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => BlendMode::Multiply,
            2 => BlendMode::Screen,
            3 => BlendMode::Overlay,
            4 => BlendMode::SoftLight,
            5 => BlendMode::HardLight,
            6 => BlendMode::Darken,
            7 => BlendMode::Lighten,
            8 => BlendMode::ColorDodge,
            9 => BlendMode::ColorBurn,
            10 => BlendMode::Difference,
            11 => BlendMode::Hue,
            12 => BlendMode::Saturation,
            _ => BlendMode::Normal,
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            BlendMode::Normal => "正常",
            BlendMode::Multiply => "正片叠底",
            BlendMode::Screen => "滤色",
            BlendMode::Overlay => "叠加",
            BlendMode::SoftLight => "柔光",
            BlendMode::HardLight => "强光",
            BlendMode::Darken => "变暗",
            BlendMode::Lighten => "变亮",
            BlendMode::ColorDodge => "颜色减淡",
            BlendMode::ColorBurn => "颜色加深",
            BlendMode::Difference => "差值",
            BlendMode::Hue => "色相",
            BlendMode::Saturation => "饱和度",
        }
    }
}

/// Single layer. Regular paint layers own a sparse tile table; the paper
/// background layer stores only a solid ARGB color and never allocates tiles.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    pub is_visible: bool,
    pub is_locked: bool,
    /// v0.4 FR-402: alpha lock (protect transparent pixels).
    pub alpha_locked: bool,
    /// v0.4 FR-401: blend mode used when compositing this layer.
    pub blend_mode: BlendMode,
    pub opacity: f32,       // 0.0 ~ 1.0
    pub solid_color: u32,   // 0xAARRGGBB, used by background layer
    pub is_background: bool,
    /// FR-1002 clipping mask: clips to the alpha of the nearest non-clipped
    /// base layer below it.
    #[serde(default)]
    pub is_clipped: bool,
    /// Sparse tile table: untouched regions allocate nothing; Arc enables
    /// zero-copy snapshots for the undo history.
    pub tiles: HashMap<TileCoord, Arc<TileData>>,
    /// FR-1001 independent impasto height channel, allocated lazily only
    /// when an impasto brush touches the tile.
    #[serde(default)]
    pub impasto_tiles: HashMap<TileCoord, Arc<ImpastoHeightTile>>,
}

impl Layer {
    pub fn new_background(id: u32, solid_color: u32) -> Self {
        Self {
            id,
            name: "背景纸层".to_string(),
            is_visible: true,
            is_locked: true,
            alpha_locked: false,
            blend_mode: BlendMode::Normal,
            opacity: 1.0,
            solid_color,
            is_background: true,
            is_clipped: false,
            tiles: HashMap::new(),
            impasto_tiles: HashMap::new(),
        }
    }

    pub fn new_paint_layer(id: u32, name: String) -> Self {
        Self {
            id,
            name,
            is_visible: true,
            is_locked: false,
            alpha_locked: false,
            blend_mode: BlendMode::Normal,
            opacity: 1.0,
            solid_color: 0,
            is_background: false,
            is_clipped: false,
            tiles: HashMap::new(),
            impasto_tiles: HashMap::new(),
        }
    }

    /// v0.4 FR-403 zero-copy duplicate: only Arc handles are cloned, so the
    /// new layer shares every tile buffer with the source until COW splits it.
    pub fn duplicate(&self, new_id: u32, new_name: String) -> Self {
        Self {
            id: new_id,
            name: new_name,
            is_visible: self.is_visible,
            is_locked: false,
            alpha_locked: self.alpha_locked,
            blend_mode: self.blend_mode,
            opacity: self.opacity,
            solid_color: self.solid_color,
            is_background: false,
            is_clipped: self.is_clipped,
            tiles: self.tiles.clone(),
            impasto_tiles: self.impasto_tiles.clone(),
        }
    }

    /// Mutable impasto height tile access; lazily allocates on first touch.
    pub fn get_impasto_mut(&mut self, coord: TileCoord) -> &mut ImpastoHeightTile {
        let arc = self
            .impasto_tiles
            .entry(coord)
            .or_insert_with(|| Arc::new(ImpastoHeightTile::new_zeroed()));
        let tile = Arc::make_mut(arc);
        tile.is_dirty_gpu = true;
        tile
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

/// Parse 0xAARRGGBB into (r, g, b, a).
#[inline]
pub fn argb_to_rgba(color: u32) -> [u8; 4] {
    [
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
        ((color >> 24) & 0xff) as u8,
    ]
}
