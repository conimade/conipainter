use serde::{Deserialize, Serialize};
use std::fmt;

pub const TILE_SIZE: usize = 256;
pub const TILE_SIZE_I32: i32 = TILE_SIZE as i32;
pub const BYTES_PER_PIXEL: usize = 4; // RGBA8888 (Premultiplied Alpha)
pub const TILE_BYTE_SIZE: usize = TILE_SIZE * TILE_SIZE * BYTES_PER_PIXEL; // 256 KB

/// Dense index of a 256x256 tile inside the canvas tile grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

impl TileCoord {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Tile coordinate containing the given canvas pixel (non-negative coords).
    pub fn from_canvas_px(px: i32, py: i32) -> Self {
        Self {
            x: px.div_euclid(TILE_SIZE_I32),
            y: py.div_euclid(TILE_SIZE_I32),
        }
    }

    pub fn pixel_origin(&self) -> (i32, i32) {
        (self.x * TILE_SIZE_I32, self.y * TILE_SIZE_I32)
    }
}

impl fmt::Display for TileCoord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// Single tile payload. Implements Clone so Arc::make_mut performs copy-on-write
/// whenever the tile is still referenced by an undo/redo snapshot.
#[derive(Debug)]
pub struct TileData {
    /// Heap-allocated premultiplied RGBA8888 buffer, row-major from top-left.
    pub pixels: Box<[u8]>,
    /// GPU texture cache id. Never shared across COW clones.
    pub gl_texture_id: u32,
    pub is_dirty_gpu: bool,
}

impl Clone for TileData {
    fn clone(&self) -> Self {
        Self {
            pixels: self.pixels.clone(),
            gl_texture_id: 0,
            is_dirty_gpu: true,
        }
    }
}

impl Default for TileData {
    fn default() -> Self {
        Self::new_transparent()
    }
}

impl TileData {
    pub fn new_transparent() -> Self {
        Self {
            pixels: vec![0u8; TILE_BYTE_SIZE].into_boxed_slice(),
            gl_texture_id: 0,
            is_dirty_gpu: true,
        }
    }

    pub fn from_pixels(pixels: Vec<u8>) -> Option<Self> {
        if pixels.len() != TILE_BYTE_SIZE {
            return None;
        }
        Some(Self {
            pixels: pixels.into_boxed_slice(),
            gl_texture_id: 0,
            is_dirty_gpu: true,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.pixels.iter().all(|&b| b == 0)
    }

    #[inline]
    pub fn pixel_offset(lx: usize, ly: usize) -> usize {
        (ly * TILE_SIZE + lx) * BYTES_PER_PIXEL
    }
}
