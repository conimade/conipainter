//! v0.3 tile-spanning scanline flood fill (FR-303 / FR-304).
//!
//! Builds a flattened O(1) tile-pointer grid (TileGridCache) using compact
//! uniform-tile references, runs a scanline seed fill over the whole canvas,
//! then writes the mask back with 3x3 boundary antialias feathering. Undo
//! snapshots use uniform-tile compression so repeated full-canvas fills stay
//! within the native memory budget.

use crate::history::TileSnapshot;
use crate::layer::{argb_to_rgba, Layer};
use crate::tile::{
    tile_uniform_color, TileCoord, TileData, TILE_BYTE_SIZE, TILE_SIZE, TILE_SIZE_I32,
};
use std::sync::Arc;

/// Compact reference tile for reads during a fill. Uniform tiles avoid
/// keeping/allocating a 256 KB pixel buffer in the all-layers snapshot.
#[derive(Clone)]
pub enum RefTile {
    Missing,
    Uniform([u8; 4]),
    Pixels(Arc<TileData>),
}

impl RefTile {
    fn from_arc(arc: Arc<TileData>) -> Self {
        match tile_uniform_color(&arc.pixels) {
            Some(c) => RefTile::Uniform(c),
            None => RefTile::Pixels(arc),
        }
    }
}

/// Flattened tile grid used during one fill: pixel reads are a single vector
/// index plus a fixed offset, never a HashMap lookup.
pub struct TileGridCache {
    pub tiles_x: usize,
    pub tiles_y: usize,
    pub grid: Vec<RefTile>,
}

enum Acc {
    Missing,
    Uniform([u8; 4]),
    Buf(Vec<u8>),
}

#[inline]
fn blend_premul_uniform(dst: [u8; 4], src: [u8; 4], lo: f32) -> [u8; 4] {
    let sa = (src[3] as f32 / 255.0) * lo;
    if sa <= 0.0 {
        return dst;
    }
    let inv = 1.0 - sa;
    let sr = src[0] as f32 * lo;
    let sg = src[1] as f32 * lo;
    let sb = src[2] as f32 * lo;
    [
        (sr + dst[0] as f32 * inv + 0.5).min(255.0) as u8,
        (sg + dst[1] as f32 * inv + 0.5).min(255.0) as u8,
        (sb + dst[2] as f32 * inv + 0.5).min(255.0) as u8,
        (sa * 255.0 + dst[3] as f32 * inv + 0.5).min(255.0) as u8,
    ]
}

#[inline]
fn blend_background_uniform(dst: [u8; 4], solid_argb: u32, lo: f32) -> [u8; 4] {
    let [r, g, b, a] = argb_to_rgba(solid_argb);
    let sa = (a as f32 / 255.0) * lo;
    if sa <= 0.0 {
        return dst;
    }
    let inv = 1.0 - sa;
    let sr = r as f32 * sa;
    let sg = g as f32 * sa;
    let sb = b as f32 * sa;
    [
        (sr + dst[0] as f32 * inv + 0.5).min(255.0) as u8,
        (sg + dst[1] as f32 * inv + 0.5).min(255.0) as u8,
        (sb + dst[2] as f32 * inv + 0.5).min(255.0) as u8,
        (sa * 255.0 + dst[3] as f32 * inv + 0.5).min(255.0) as u8,
    ]
}

fn blend_uniform_into_buf(buf: &mut [u8], src: [u8; 4], lo: f32) {
    let sa = (src[3] as f32 / 255.0) * lo;
    if sa <= 0.0 {
        return;
    }
    let inv = 1.0 - sa;
    let sr = src[0] as f32 * lo;
    let sg = src[1] as f32 * lo;
    let sb = src[2] as f32 * lo;
    for px in buf.chunks_exact_mut(4) {
        px[0] = (sr + px[0] as f32 * inv + 0.5).min(255.0) as u8;
        px[1] = (sg + px[1] as f32 * inv + 0.5).min(255.0) as u8;
        px[2] = (sb + px[2] as f32 * inv + 0.5).min(255.0) as u8;
        px[3] = (sa * 255.0 + px[3] as f32 * inv + 0.5).min(255.0) as u8;
    }
}

fn blend_background_into_buf(buf: &mut [u8], solid_argb: u32, lo: f32) {
    let [r, g, b, a] = argb_to_rgba(solid_argb);
    let sa = (a as f32 / 255.0) * lo;
    if sa <= 0.0 {
        return;
    }
    let inv = 1.0 - sa;
    let sr = r as f32 * sa;
    let sg = g as f32 * sa;
    let sb = b as f32 * sa;
    for px in buf.chunks_exact_mut(4) {
        px[0] = (sr + px[0] as f32 * inv + 0.5).min(255.0) as u8;
        px[1] = (sg + px[1] as f32 * inv + 0.5).min(255.0) as u8;
        px[2] = (sb + px[2] as f32 * inv + 0.5).min(255.0) as u8;
        px[3] = (sa * 255.0 + px[3] as f32 * inv + 0.5).min(255.0) as u8;
    }
}

fn blend_tile_into_buf(buf: &mut [u8], src: &[u8], lo: f32) {
    for (dst_px, src_px) in buf.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let sa8 = src_px[3];
        if sa8 == 0 {
            continue;
        }
        let sa = (sa8 as f32 / 255.0) * lo;
        let inv = 1.0 - sa;
        let sr = src_px[0] as f32 * lo;
        let sg = src_px[1] as f32 * lo;
        let sb = src_px[2] as f32 * lo;
        dst_px[0] = (sr + dst_px[0] as f32 * inv + 0.5).min(255.0) as u8;
        dst_px[1] = (sg + dst_px[1] as f32 * inv + 0.5).min(255.0) as u8;
        dst_px[2] = (sb + dst_px[2] as f32 * inv + 0.5).min(255.0) as u8;
        dst_px[3] = (sa * 255.0 + dst_px[3] as f32 * inv + 0.5).min(255.0) as u8;
    }
}

fn filled_buf(color: [u8; 4]) -> Vec<u8> {
    let mut buf = vec![0u8; TILE_BYTE_SIZE];
    if color != [0, 0, 0, 0] {
        for px in buf.chunks_exact_mut(4) {
            px[0] = color[0];
            px[1] = color[1];
            px[2] = color[2];
            px[3] = color[3];
        }
    }
    buf
}

impl TileGridCache {
    pub fn empty(tiles_x: usize, tiles_y: usize) -> Self {
        Self {
            tiles_x,
            tiles_y,
            grid: vec![RefTile::Missing; tiles_x * tiles_y],
        }
    }

    pub fn from_layer(layer: &Layer, tiles_x: usize, tiles_y: usize) -> Self {
        let mut grid = Vec::with_capacity(tiles_x * tiles_y);
        for ty in 0..tiles_y {
            for tx in 0..tiles_x {
                let coord = TileCoord::new(tx as i32, ty as i32);
                match layer.tiles.get(&coord) {
                    Some(arc) => grid.push(RefTile::from_arc(arc.clone())),
                    None => grid.push(RefTile::Missing),
                }
            }
        }
        Self {
            tiles_x,
            tiles_y,
            grid,
        }
    }

    /// Composites all visible layers (bottom -> top) into a fresh tile grid
    /// snapshot used as the "sample all layers" fill reference. Uniform
    /// results stay as 4-byte RefTile::Uniform entries, so full-canvas fills
    /// on a solid/flat layer allocate no 64 MB snapshot buffer.
    pub fn composite_visible_layers(
        layers: &[Layer],
        _width: u32,
        _height: u32,
        tiles_x: usize,
        tiles_y: usize,
    ) -> Self {
        let mut grid = Vec::with_capacity(tiles_x * tiles_y);
        for ty in 0..tiles_y {
            for tx in 0..tiles_x {
                let coord = TileCoord::new(tx as i32, ty as i32);
                let mut acc = Acc::Missing;
                for layer in layers {
                    if !layer.is_visible {
                        continue;
                    }
                    let lo = layer.opacity.clamp(0.0, 1.0);
                    if lo <= 0.0 {
                        continue;
                    }
                    if layer.is_background {
                        acc = match acc {
                            Acc::Missing => Acc::Uniform(blend_background_uniform([0; 4], layer.solid_color, lo)),
                            Acc::Uniform(c) => Acc::Uniform(blend_background_uniform(c, layer.solid_color, lo)),
                            Acc::Buf(mut buf) => {
                                blend_background_into_buf(&mut buf, layer.solid_color, lo);
                                Acc::Buf(buf)
                            }
                        };
                        continue;
                    }
                    let Some(arc) = layer.tiles.get(&coord).cloned() else {
                        continue;
                    };
                    if let Some(c) = tile_uniform_color(&arc.pixels) {
                        acc = match acc {
                            Acc::Missing => Acc::Uniform(blend_premul_uniform([0; 4], c, lo)),
                            Acc::Uniform(dst) => Acc::Uniform(blend_premul_uniform(dst, c, lo)),
                            Acc::Buf(mut buf) => {
                                blend_uniform_into_buf(&mut buf, c, lo);
                                Acc::Buf(buf)
                            }
                        };
                    } else {
                        let mut buf = match acc {
                            Acc::Missing => vec![0u8; TILE_BYTE_SIZE],
                            Acc::Uniform(c) => filled_buf(c),
                            Acc::Buf(buf) => buf,
                        };
                        blend_tile_into_buf(&mut buf, &arc.pixels, lo);
                        acc = Acc::Buf(buf);
                    }
                }
                grid.push(match acc {
                    Acc::Missing => RefTile::Missing,
                    Acc::Uniform(c) => RefTile::Uniform(c),
                    Acc::Buf(buf) => match tile_uniform_color(&buf) {
                        Some(c) => RefTile::Uniform(c),
                        None => RefTile::Pixels(Arc::new(TileData {
                            pixels: buf.into_boxed_slice(),
                            gl_texture_id: 0,
                            is_dirty_gpu: true,
                        })),
                    },
                });
            }
        }
        Self {
            tiles_x,
            tiles_y,
            grid,
        }
    }

    /// Returns Some(colour) when the entire reference snapshot is one uniform
    /// colour (including all-missing transparent), enabling an O(mask) fill.
    pub fn uniform_color(&self) -> Option<[u8; 4]> {
        let mut first: Option<[u8; 4]> = None;
        for tile in &self.grid {
            let c = match tile {
                RefTile::Missing => [0, 0, 0, 0],
                RefTile::Uniform(c) => *c,
                RefTile::Pixels(_) => return None,
            };
            match first {
                None => first = Some(c),
                Some(f) if f != c => return None,
                _ => {}
            }
        }
        first
    }

    #[inline(always)]
    pub fn read_pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let tx = x >> 8;
        let ty = y >> 8;
        match &self.grid[ty * self.tiles_x + tx] {
            RefTile::Pixels(tile) => {
                let off = ((y & 255) << 8 | (x & 255)) << 2;
                let p = &tile.pixels;
                [p[off], p[off + 1], p[off + 2], p[off + 3]]
            }
            RefTile::Uniform(c) => *c,
            RefTile::Missing => [0, 0, 0, 0],
        }
    }
}

/// Scanline flood fill state over the flattened reference grid and a
/// canvas-sized mask. mask values: 0 = unfilled, 1 = selected, 2 = queued.
pub struct ScanlineFloodFill {
    pub canvas_w: usize,
    pub canvas_h: usize,
    pub tiles_x: usize,
    pub tiles_y: usize,
    pub ref_grid: TileGridCache,
    pub fill_mask: Vec<u8>,
    pub min_x: usize,
    pub max_x: usize,
    pub min_y: usize,
    pub max_y: usize,
    pub filled_count: usize,
    pub full_canvas: bool,
}

impl ScanlineFloodFill {
    pub fn new(
        canvas_w: usize,
        canvas_h: usize,
        tiles_x: usize,
        tiles_y: usize,
        ref_grid: TileGridCache,
    ) -> Self {
        Self {
            canvas_w,
            canvas_h,
            tiles_x,
            tiles_y,
            ref_grid,
            fill_mask: vec![0u8; canvas_w * canvas_h],
            min_x: canvas_w,
            max_x: 0,
            min_y: canvas_h,
            max_y: 0,
            filled_count: 0,
            full_canvas: false,
        }
    }

    #[inline(always)]
    pub fn read_ref_pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let tx = x >> 8;
        let ty = y >> 8;
        match &self.ref_grid.grid[ty * self.tiles_x + tx] {
            RefTile::Pixels(tile) => {
                let off = (((y & 255) << 8) | (x & 255)) << 2;
                let p = &tile.pixels;
                [p[off], p[off + 1], p[off + 2], p[off + 3]]
            }
            RefTile::Uniform(c) => *c,
            RefTile::Missing => [0, 0, 0, 0],
        }
    }

    /// Premultiplied RGBA squared Euclidean distance comparison.
    #[inline(always)]
    pub fn is_color_match(c1: [u8; 4], c2: [u8; 4], tolerance_sq: i32) -> bool {
        let dr = c1[0] as i32 - c2[0] as i32;
        let dg = c1[1] as i32 - c2[1] as i32;
        let db = c1[2] as i32 - c2[2] as i32;
        let da = c1[3] as i32 - c2[3] as i32;
        (dr * dr + dg * dg + db * db + da * da) <= tolerance_sq
    }

    /// Maps 0.0..1.0 tolerance to squared max distance. 0 is exact RGBA,
    /// 1.0 matches every colour (distance 0..sqrt(4*255^2) = 510).
    pub fn tolerance_sq(tolerance: f32) -> i32 {
        let t = if tolerance.is_finite() {
            tolerance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if t >= 1.0 {
            return i32::MAX;
        }
        let max_d = t * 510.0;
        let sq = max_d * max_d;
        if sq >= i32::MAX as f32 {
            i32::MAX
        } else {
            sq as i32
        }
    }

    #[inline(always)]
    fn matches_fast(
        &self,
        match_kind: &[u8],
        x: usize,
        y: usize,
        target: [u8; 4],
        tol_sq: i32,
    ) -> bool {
        let idx = (y >> 8) * self.tiles_x + (x >> 8);
        match match_kind[idx] {
            0 => false,
            1 => true,
            _ => match &self.ref_grid.grid[idx] {
                RefTile::Pixels(tile) => {
                    let off = (((y & 255) << 8) | (x & 255)) << 2;
                    let p = &tile.pixels;
                    Self::is_color_match([p[off], p[off + 1], p[off + 2], p[off + 3]], target, tol_sq)
                }
                RefTile::Uniform(c) => Self::is_color_match(*c, target, tol_sq),
                RefTile::Missing => Self::is_color_match([0, 0, 0, 0], target, tol_sq),
            },
        }
    }

    /// Runs the scanline fill from a canvas pixel. Returns true when at least
    /// one pixel was selected.
    pub fn fill(&mut self, seed_x: usize, seed_y: usize, tolerance: f32) -> bool {
        if seed_x >= self.canvas_w || seed_y >= self.canvas_h {
            return false;
        }
        if self.ref_grid.uniform_color().is_some() {
            // Uniform reference canvas: seed matches itself, so every pixel
            // in the active layer region is filled.
            self.fill_mask.fill(1);
            self.min_x = 0;
            self.max_x = self.canvas_w - 1;
            self.min_y = 0;
            self.max_y = self.canvas_h - 1;
            self.filled_count = self.canvas_w * self.canvas_h;
            self.full_canvas = true;
            return true;
        }
        let tol_sq = Self::tolerance_sq(tolerance);
        if tol_sq == i32::MAX {
            self.fill_mask.fill(1);
            self.min_x = 0;
            self.max_x = self.canvas_w - 1;
            self.min_y = 0;
            self.max_y = self.canvas_h - 1;
            self.filled_count = self.canvas_w * self.canvas_h;
            self.full_canvas = true;
            return true;
        }
        let w = self.canvas_w;
        let h = self.canvas_h;
        let target = self.read_ref_pixel(seed_x, seed_y);
        let mut match_kind = vec![0u8; self.tiles_x * self.tiles_y];
        let mut kind2_count = 0usize;
        for (i, tile) in self.ref_grid.grid.iter().enumerate() {
            match_kind[i] = match tile {
                RefTile::Uniform(c) => {
                    if Self::is_color_match(*c, target, tol_sq) { 1 } else { 0 }
                }
                RefTile::Missing => {
                    if Self::is_color_match([0, 0, 0, 0], target, tol_sq) { 1 } else { 0 }
                }
                RefTile::Pixels(_) => {
                    kind2_count += 1;
                    2
                }
            };
        }
        let tiles_x = self.tiles_x;
        let tiles_y = self.tiles_y;

        // Fast path: the reference grid is almost entirely uniform tiles
        // (typical 2-layer lineart + paper canvas). Flood-fill uniform match
        // tiles at tile granularity and only run the per-pixel scanline in
        // the partial pixel tiles.
        let use_tile_fast = kind2_count * 4 < tiles_x * tiles_y
            && !matches!(match_kind[(seed_y >> 8) * tiles_x + (seed_x >> 8)], 0);
        if use_tile_fast {
            let mut reached = vec![false; tiles_x * tiles_y];
            let mut tile_stack: Vec<usize> = Vec::new();
            let mut pixel_kind = vec![0u8; tiles_x * tiles_y];
            for (i, &k) in match_kind.iter().enumerate() {
                if k == 2 {
                    pixel_kind[i] = 2;
                }
            }
            let mut pixel_stack: Vec<(usize, usize, usize)> = Vec::with_capacity(512);
            let mut touched_kind2: Vec<usize> = Vec::new();
            let mut touched_flag = vec![false; tiles_x * tiles_y];

            let seed_tile = (seed_y >> 8) * tiles_x + (seed_x >> 8);
            if match_kind[seed_tile] == 1 {
                tile_stack.push(seed_tile);
            } else {
                pixel_stack.push((seed_x, seed_x, seed_y));
            }

            loop {
                while !tile_stack.is_empty() || !pixel_stack.is_empty() {
                    // 1) Expand uniform-match tiles at tile granularity.
                    while let Some(idx) = tile_stack.pop() {
                        if reached[idx] {
                            continue;
                        }
                        reached[idx] = true;
                        let tx = idx % tiles_x;
                        let ty = idx / tiles_x;
                        let x0 = tx << 8;
                        let y0 = ty << 8;
                        if x0 >= w || y0 >= h {
                            continue;
                        }
                        let x1 = (x0 + 256).min(w);
                        let y1 = (y0 + 256).min(h);
                        let row_w = x1 - x0;
                        for y in y0..y1 {
                            let start = y * w + x0;
                            self.fill_mask[start..start + row_w].fill(1);
                        }
                        self.filled_count += row_w * (y1 - y0);
                        if x0 < self.min_x { self.min_x = x0; }
                        if x1 - 1 > self.max_x { self.max_x = x1 - 1; }
                        if y0 < self.min_y { self.min_y = y0; }
                        if y1 - 1 > self.max_y { self.max_y = y1 - 1; }

                        // Neighbouring tiles: connected uniform tiles join the
                        // BFS; partial tiles get matching boundary seeds.
                        // Up (ny = ty - 1)
                        if ty > 0 {
                            let nidx = idx - tiles_x;
                            match match_kind[nidx] {
                                1 => {
                                    if !reached[nidx] { tile_stack.push(nidx); }
                                }
                                2 => {
                                    let ey = y0 - 1;
                                    let mut x = x0;
                                    while x < x1 {
                                        let p = ey * w + x;
                                        if self.fill_mask[p] == 0
                                            && self.matches_fast(&pixel_kind, x, ey, target, tol_sq)
                                        {
                                            let rs = x;
                                            while x < x1
                                                && self.fill_mask[ey * w + x] == 0
                                                && self.matches_fast(&pixel_kind, x, ey, target, tol_sq)
                                            {
                                                x += 1;
                                            }
                                            pixel_stack.push((rs, x - 1, ey));
                                        } else {
                                            x += 1;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        // Down (ny = ty + 1)
                        if ty + 1 < tiles_y {
                            let nidx = idx + tiles_x;
                            match match_kind[nidx] {
                                1 => {
                                    if !reached[nidx] { tile_stack.push(nidx); }
                                }
                                2 => {
                                    let ey = y1;
                                    if ey < h {
                                        let mut x = x0;
                                        while x < x1 {
                                            let p = ey * w + x;
                                            if self.fill_mask[p] == 0
                                                && self.matches_fast(&pixel_kind, x, ey, target, tol_sq)
                                            {
                                                let rs = x;
                                                while x < x1
                                                    && self.fill_mask[ey * w + x] == 0
                                                    && self.matches_fast(&pixel_kind, x, ey, target, tol_sq)
                                                {
                                                    x += 1;
                                                }
                                                pixel_stack.push((rs, x - 1, ey));
                                            } else {
                                                x += 1;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        // Left (nx = tx - 1)
                        if tx > 0 {
                            let nidx = idx - 1;
                            if match_kind[nidx] == 1 {
                                if !reached[nidx] { tile_stack.push(nidx); }
                            } else if match_kind[nidx] == 2 {
                                let ex = x0 - 1;
                                for ey in y0..y1 {
                                    if self.fill_mask[ey * w + ex] == 0
                                        && self.matches_fast(&pixel_kind, ex, ey, target, tol_sq)
                                    {
                                        pixel_stack.push((ex, ex, ey));
                                    }
                                }
                            }
                        }
                        // Right (nx = tx + 1)
                        if tx + 1 < tiles_x {
                            let nidx = idx + 1;
                            if match_kind[nidx] == 1 {
                                if !reached[nidx] { tile_stack.push(nidx); }
                            } else if match_kind[nidx] == 2 {
                                let ex = x1;
                                if ex < w {
                                    for ey in y0..y1 {
                                        if self.fill_mask[ey * w + ex] == 0
                                            && self.matches_fast(&pixel_kind, ex, ey, target, tol_sq)
                                        {
                                            pixel_stack.push((ex, ex, ey));
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 2) Per-pixel scanline fill restricted to partial tiles.
                    while let Some((hint_l, hint_r, y)) = pixel_stack.pop() {
                        if y >= h || hint_l >= w {
                            continue;
                        }
                        let row = y * w;
                        let idx = row + hint_l;
                        if self.fill_mask[idx] == 1 {
                            continue;
                        }
                        if self.fill_mask[idx] == 0
                            && !self.matches_fast(&pixel_kind, hint_l, y, target, tol_sq)
                        {
                            continue;
                        }
                        let mut xl = hint_l;
                        let mut xr = hint_r.min(w - 1);
                        while xl > 0
                            && self.fill_mask[row + xl - 1] == 0
                            && self.matches_fast(&pixel_kind, xl - 1, y, target, tol_sq)
                        {
                            xl -= 1;
                        }
                        while xr + 1 < w
                            && self.fill_mask[row + xr + 1] == 0
                            && self.matches_fast(&pixel_kind, xr + 1, y, target, tol_sq)
                        {
                            xr += 1;
                        }
                        let mut any = false;
                        for x in xl..=xr {
                            let i = row + x;
                            if self.fill_mask[i] != 1 {
                                self.fill_mask[i] = 1;
                                self.filled_count += 1;
                                any = true;
                            }
                        }
                        if !any {
                            continue;
                        }
                        let ty = y >> 8;
                        let tile_row = ty * tiles_x;
                        for tx in (xl >> 8)..=(xr >> 8) {
                            let tidx = tile_row + tx;
                            if !touched_flag[tidx] {
                                touched_flag[tidx] = true;
                                touched_kind2.push(tidx);
                            }
                        }
                        if xl < self.min_x { self.min_x = xl; }
                        if xr > self.max_x { self.max_x = xr; }
                        if y < self.min_y { self.min_y = y; }
                        if y > self.max_y { self.max_y = y; }

                        for ny in [y.wrapping_sub(1), y + 1] {
                            if ny >= h {
                                continue;
                            }
                            let nrow = ny * w;
                            let ny_tile_row = (ny >> 8) * tiles_x;
                            let mut x = xl;
                            while x <= xr {
                                let i = nrow + x;
                                if self.fill_mask[i] != 0 {
                                    x += 1;
                                    continue;
                                }
                                let tile_x = x >> 8;
                                if pixel_kind[ny_tile_row + tile_x] == 0 {
                                    x = ((tile_x + 1) << 8).min(xr + 1).min(w).max(x + 1);
                                    continue;
                                }
                                let seg_end = ((tile_x + 1) << 8).min(xr + 1).min(w);
                                let tile = match &self.ref_grid.grid[ny_tile_row + tile_x] {
                                    RefTile::Pixels(tile) => tile,
                                    _ => {
                                        x = seg_end;
                                        continue;
                                    }
                                };
                                let run_start = x;
                                let mut p = x;
                                while p < seg_end && self.fill_mask[nrow + p] == 0 {
                                    let off = (((ny & 255) << 8) | (p & 255)) << 2;
                                    let pix = &tile.pixels;
                                    let c = [pix[off], pix[off + 1], pix[off + 2], pix[off + 3]];
                                    if !Self::is_color_match(c, target, tol_sq) {
                                        break;
                                    }
                                    self.fill_mask[nrow + p] = 2;
                                    p += 1;
                                }
                                if p > run_start {
                                    pixel_stack.push((run_start, p - 1, ny));
                                    x = p;
                                } else {
                                    x += 1;
                                }
                            }
                        }
                    }

                    // 3) A partial tile touching a uniform tile wakes it up,
                    // but only when a filled pixel actually reaches the shared
                    // edge (prevents diagonal leaks across lineart tiles).
                    for tidx in touched_kind2.drain(..) {
                        touched_flag[tidx] = false;
                        let tx = tidx % tiles_x;
                        let ty = tidx / tiles_x;
                        let x0 = tx << 8;
                        let y0 = ty << 8;
                        if x0 >= w || y0 >= h {
                            continue;
                        }
                        let x1 = (x0 + 256).min(w);
                        let y1 = (y0 + 256).min(h);
                        if ty > 0 {
                            let n = tidx - tiles_x;
                            if match_kind[n] == 1 && !reached[n] {
                                let row = y0 * w;
                                if self.fill_mask[row + x0..row + x1].iter().any(|&m| m == 1) {
                                    tile_stack.push(n);
                                }
                            }
                        }
                        if ty + 1 < tiles_y {
                            let n = tidx + tiles_x;
                            if match_kind[n] == 1 && !reached[n] {
                                let row = (y1 - 1) * w;
                                if self.fill_mask[row + x0..row + x1].iter().any(|&m| m == 1) {
                                    tile_stack.push(n);
                                }
                            }
                        }
                        if tx > 0 {
                            let n = tidx - 1;
                            if match_kind[n] == 1 && !reached[n] {
                                let mut hit = false;
                                for y in y0..y1 {
                                    if self.fill_mask[y * w + x0] == 1 {
                                        hit = true;
                                        break;
                                    }
                                }
                                if hit {
                                    tile_stack.push(n);
                                }
                            }
                        }
                        if tx + 1 < tiles_x {
                            let n = tidx + 1;
                            if match_kind[n] == 1 && !reached[n] {
                                let mut hit = false;
                                for y in y0..y1 {
                                    if self.fill_mask[y * w + (x1 - 1)] == 1 {
                                        hit = true;
                                        break;
                                    }
                                }
                                if hit {
                                    tile_stack.push(n);
                                }
                            }
                        }
                    }
                }
                break;
            }
            return self.filled_count > 0;
        }

        // General path: arbitrary mixed reference grids.
        let mut stack: Vec<(usize, usize, usize)> = Vec::with_capacity(256);
        stack.push((seed_x, seed_x, seed_y));

        while let Some((hint_l, hint_r, y)) = stack.pop() {
            if y >= h || hint_l >= w {
                continue;
            }
            let row = y * w;
            let idx = row + hint_l;
            if self.fill_mask[idx] == 1 {
                continue;
            }
            if self.fill_mask[idx] == 0
                && !self.matches_fast(&match_kind, hint_l, y, target, tol_sq)
            {
                continue;
            }
            let mut xl = hint_l;
            let mut xr = hint_r.min(w - 1);
            while xl > 0
                && self.fill_mask[row + xl - 1] == 0
                && self.matches_fast(&match_kind, xl - 1, y, target, tol_sq)
            {
                xl -= 1;
            }
            while xr + 1 < w
                && self.fill_mask[row + xr + 1] == 0
                && self.matches_fast(&match_kind, xr + 1, y, target, tol_sq)
            {
                xr += 1;
            }

            let mut any = false;
            for x in xl..=xr {
                let i = row + x;
                if self.fill_mask[i] != 1 {
                    self.fill_mask[i] = 1;
                    self.filled_count += 1;
                    any = true;
                }
            }
            if !any {
                continue;
            }
            if xl < self.min_x { self.min_x = xl; }
            if xr > self.max_x { self.max_x = xr; }
            if y < self.min_y { self.min_y = y; }
            if y > self.max_y { self.max_y = y; }

            for ny in [y.wrapping_sub(1), y + 1] {
                if ny >= h {
                    continue;
                }
                let nrow = ny * w;
                let ny_tile_row = (ny >> 8) * self.tiles_x;
                let mut x = xl;
                while x <= xr {
                    let i = nrow + x;
                    if self.fill_mask[i] != 0 {
                        x += 1;
                        continue;
                    }
                    let tile_x = x >> 8;
                    let mk = match_kind[ny_tile_row + tile_x];
                    if mk == 0 {
                        let next = ((tile_x + 1) << 8).min(xr + 1).min(w);
                        x = next.max(x + 1);
                        continue;
                    }
                    if mk == 1 {
                        let mut end_tile = tile_x + 1;
                        while end_tile < self.tiles_x
                            && (end_tile << 8) <= xr
                            && match_kind[ny_tile_row + end_tile] == 1
                        {
                            end_tile += 1;
                        }
                        let seg_end = (end_tile << 8).min(xr + 1).min(w);
                        let run_start = x;
                        let mut p = x;
                        while p < seg_end && self.fill_mask[nrow + p] == 0 {
                            self.fill_mask[nrow + p] = 2;
                            p += 1;
                        }
                        if p > run_start {
                            stack.push((run_start, p - 1, ny));
                            x = p;
                        } else {
                            x += 1;
                        }
                        continue;
                    }
                    let seg_end = ((tile_x + 1) << 8).min(xr + 1).min(w);
                    let tile = match &self.ref_grid.grid[ny_tile_row + tile_x] {
                        RefTile::Pixels(tile) => tile,
                        _ => {
                            x = seg_end;
                            continue;
                        }
                    };
                    let mut p = x;
                    let run_start = x;
                    while p < seg_end && self.fill_mask[nrow + p] == 0 {
                        let off = (((ny & 255) << 8) | (p & 255)) << 2;
                        let pix = &tile.pixels;
                        let c = [pix[off], pix[off + 1], pix[off + 2], pix[off + 3]];
                        if !Self::is_color_match(c, target, tol_sq) {
                            break;
                        }
                        self.fill_mask[nrow + p] = 2;
                        p += 1;
                    }
                    if p > run_start {
                        stack.push((run_start, p - 1, ny));
                        x = p;
                    } else {
                        x += 1;
                    }
                }
            }
        }
        self.filled_count > 0
    }

    /// 3x3 neighborhood antialias coverage for an unfilled boundary pixel.
    #[inline]
    pub fn edge_coverage(&self, x: usize, y: usize) -> u8 {
        let mut count = 0u8;
        let x0 = x.saturating_sub(1);
        let x1 = (x + 1).min(self.canvas_w - 1);
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(self.canvas_h - 1);
        for ny in y0..=y1 {
            let row = ny * self.canvas_w;
            let same_row = ny == y;
            for nx in x0..=x1 {
                if (nx != x || !same_row) && self.fill_mask[row + nx] == 1 {
                    count += 1;
                }
            }
        }
        count
    }
}

pub struct AppliedFill {
    pub layer_id: u32,
    pub modified: Vec<(TileCoord, TileSnapshot)>,
    pub touched: Vec<TileCoord>,
    pub filled_pixels: usize,
}

/// Builds a 256x256 tile buffer pre-filled with one premultiplied colour
/// using a single pass over the memory (no zero-init + rewrite).
fn filled_tile_pixels(fill_px: [u8; 4]) -> Box<[u8]> {
    if fill_px == [0, 0, 0, 0] {
        return vec![0u8; TILE_BYTE_SIZE].into_boxed_slice();
    }
    let mut row = [0u8; TILE_SIZE * 4];
    for px in row.chunks_exact_mut(4) {
        px[0] = fill_px[0];
        px[1] = fill_px[1];
        px[2] = fill_px[2];
        px[3] = fill_px[3];
    }
    let mut buf = Vec::with_capacity(TILE_BYTE_SIZE);
    for _ in 0..TILE_SIZE {
        buf.extend_from_slice(&row);
    }
    buf.into_boxed_slice()
}

#[inline]
fn filled_tile_arc(fill_px: [u8; 4]) -> Arc<TileData> {
    Arc::new(TileData {
        pixels: filled_tile_pixels(fill_px),
        gl_texture_id: 0,
        is_dirty_gpu: true,
    })
}

#[inline]
fn write_fill_bytes(dst: &mut [u8], fill_px: [u8; 4]) {
    if fill_px == [0, 0, 0, 0] {
        dst.fill(0);
        return;
    }
    for p in dst.chunks_exact_mut(4) {
        p[0] = fill_px[0];
        p[1] = fill_px[1];
        p[2] = fill_px[2];
        p[3] = fill_px[3];
    }
}

fn snapshot_before(layer: &Layer, coord: TileCoord) -> TileSnapshot {
    match layer.tiles.get(&coord) {
        Some(arc) => match tile_uniform_color(&arc.pixels) {
            Some(c) => TileSnapshot::Uniform(c),
            None => TileSnapshot::Full(arc.clone()),
        },
        None => TileSnapshot::Missing,
    }
}

#[inline]
fn paint_normal(p: &mut [u8], fr: f32, fg: f32, fb: f32, fa: f32, cov: f32) -> bool {
    let sa = fa * cov;
    let inv = 1.0 - sa;
    let nr = (fr * cov + p[0] as f32 * inv + 0.5).min(255.0) as u8;
    let ng = (fg * cov + p[1] as f32 * inv + 0.5).min(255.0) as u8;
    let nb = (fb * cov + p[2] as f32 * inv + 0.5).min(255.0) as u8;
    let na = (fa * cov * 255.0 + p[3] as f32 * inv + 0.5).min(255.0) as u8;
    if nr != p[0] || ng != p[1] || nb != p[2] || na != p[3] {
        p[0] = nr;
        p[1] = ng;
        p[2] = nb;
        p[3] = na;
        true
    } else {
        false
    }
}

/// v0.4 FR-402: paints RGB only on pixels that already carry alpha > 0 and
/// forces the original alpha back (transparent pixels stay alpha == 0).
#[inline]
fn paint_alpha_locked(p: &mut [u8], fr: f32, fg: f32, fb: f32, fa: f32, cov: f32) -> bool {
    let ao = p[3];
    if ao == 0 {
        return false;
    }
    let t = ao as f32 / 255.0;
    let sa = fa * cov;
    let inv = 1.0 - sa;
    let nr = (fr * cov * t + p[0] as f32 * inv + 0.5).min(255.0) as u8;
    let ng = (fg * cov * t + p[1] as f32 * inv + 0.5).min(255.0) as u8;
    let nb = (fb * cov * t + p[2] as f32 * inv + 0.5).min(255.0) as u8;
    if nr != p[0] || ng != p[1] || nb != p[2] {
        p[0] = nr;
        p[1] = ng;
        p[2] = nb;
        true
    } else {
        false
    }
}

/// Writes the fill mask into layer using Arc::make_mut COW and returns the
/// recorded before-snapshots for one HistoryOp::FloodFill step.
pub fn apply_antialiased_fill(
    layer: &mut Layer,
    fill: &ScanlineFloodFill,
    fill_argb: u32,
) -> Option<AppliedFill> {
    if fill.filled_count == 0 {
        return None;
    }
    let alpha_locked = layer.alpha_locked;
    let [r, g, b, a] = argb_to_rgba(fill_argb);
    let af = a as f32 / 255.0;
    let fr = r as f32 * af;
    let fg = g as f32 * af;
    let fb = b as f32 * af;
    let fa = af;
    let fill_px = [
        (fr + 0.5).min(255.0) as u8,
        (fg + 0.5).min(255.0) as u8,
        (fb + 0.5).min(255.0) as u8,
        a,
    ];

    let w = fill.canvas_w;
    let h = fill.canvas_h;
    let min_x = fill.min_x.saturating_sub(1);
    let max_x = (fill.max_x + 1).min(w - 1);
    let min_y = fill.min_y.saturating_sub(1);
    let max_y = (fill.max_y + 1).min(h - 1);

    let tx0 = min_x / TILE_SIZE;
    let tx1 = max_x / TILE_SIZE;
    let ty0 = min_y / TILE_SIZE;
    let ty1 = max_y / TILE_SIZE;

    let mut modified = Vec::new();
    let mut touched = Vec::new();

    // Alpha lock: a fill seeded on a fully transparent region has no
    // paintable pixel in its mask, so it must be a complete no-op.
    if alpha_locked {
        let fx0 = fill.min_x as i32;
        let fx1 = fill.max_x as i32;
        let fy0 = fill.min_y as i32;
        let fy1 = fill.max_y as i32;
        let mut any_target = false;
        'target: for (coord, arc) in &layer.tiles {
            let ox = coord.x * TILE_SIZE_I32;
            let oy = coord.y * TILE_SIZE_I32;
            let x0 = ox.max(fx0);
            let x1 = (ox + TILE_SIZE_I32 - 1).min(fx1);
            let y0 = oy.max(fy0);
            let y1 = (oy + TILE_SIZE_I32 - 1).min(fy1);
            if x0 > x1 || y0 > y1 {
                continue;
            }
            for py in y0..=y1 {
                let row = py as usize * w;
                for px in x0..=x1 {
                    if fill.fill_mask[row + px as usize] == 0 {
                        continue;
                    }
                    let lx = (px - ox) as usize;
                    let ly = (py - oy) as usize;
                    if arc.pixels[(ly * TILE_SIZE + lx) * 4 + 3] != 0 {
                        any_target = true;
                        break 'target;
                    }
                }
            }
        }
        if !any_target {
            return None;
        }
    }

    // Whole-canvas flat fill fast path: skip per-tile mask scans and insert
    // freshly built uniform tiles in one pass per tile.
    if !alpha_locked
        && fill.full_canvas
        && w == fill.tiles_x * TILE_SIZE
        && h == fill.tiles_y * TILE_SIZE
    {
        for ty in 0..fill.tiles_y {
            for tx in 0..fill.tiles_x {
                let coord = TileCoord::new(tx as i32, ty as i32);
                let before = match layer.tiles.get(&coord) {
                    Some(arc) => match tile_uniform_color(&arc.pixels) {
                        Some(c) => {
                            if c == fill_px {
                                continue;
                            }
                            TileSnapshot::Uniform(c)
                        }
                        None => TileSnapshot::Full(arc.clone()),
                    },
                    None => TileSnapshot::Missing,
                };
                layer.tiles.insert(coord, filled_tile_arc(fill_px));
                modified.push((coord, before));
                touched.push(coord);
            }
        }
        if touched.is_empty() {
            return None;
        }
        return Some(AppliedFill {
            layer_id: layer.id,
            modified,
            touched,
            filled_pixels: fill.filled_count,
        });
    }

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let ox = tx * TILE_SIZE;
            let oy = ty * TILE_SIZE;
            let px0 = ox.max(min_x);
            let px1 = (ox + TILE_SIZE - 1).min(max_x);
            let py0 = oy.max(min_y);
            let py1 = (oy + TILE_SIZE - 1).min(max_y);
            if px0 > px1 || py0 > py1 {
                continue;
            }
            let full_tile = px0 == ox
                && px1 == ox + TILE_SIZE - 1
                && py0 == oy
                && py1 == oy + TILE_SIZE - 1;
            let row_len = px1 - px0 + 1;
            let coord = TileCoord::new(tx as i32, ty as i32);

            if full_tile {
                let mut all_one = true;
                'chk: for py in py0..=py1 {
                    let start = py * w + px0;
                    let row = &fill.fill_mask[start..start + row_len];
                    if !row.iter().all(|&m| m == 1) {
                        all_one = false;
                        break 'chk;
                    }
                }
                if !alpha_locked && all_one {
                    let before = match layer.tiles.get(&coord) {
                        Some(arc) => match tile_uniform_color(&arc.pixels) {
                            Some(c) => {
                                if c == fill_px {
                                    continue;
                                }
                                TileSnapshot::Uniform(c)
                            }
                            None => TileSnapshot::Full(arc.clone()),
                        },
                        None => TileSnapshot::Missing,
                    };
                    layer.tiles.insert(coord, filled_tile_arc(fill_px));
                    modified.push((coord, before));
                    touched.push(coord);
                    continue;
                }
            }

            // Check whether this partial tile contains any filled pixel.
            let mut has_any = false;
            'any: for py in py0..=py1 {
                let start = py * w + px0;
                let row = &fill.fill_mask[start..start + row_len];
                if row.iter().any(|&m| m != 0) {
                    has_any = true;
                    break 'any;
                }
            }
            let mut has_edge = false;
            if !has_any {
                // Unfilled tile: only boundary pixels touching a filled
                // neighbor tile need feather blending.
                'edge_rows: for px in px0..=px1 {
                    if fill.edge_coverage(px, py0) > 0
                        || (py1 != py0 && fill.edge_coverage(px, py1) > 0)
                    {
                        has_edge = true;
                        break 'edge_rows;
                    }
                }
                if !has_edge {
                    'edge_cols: for py in py0..=py1 {
                        if fill.edge_coverage(px0, py) > 0
                            || (px1 != px0 && fill.edge_coverage(px1, py) > 0)
                        {
                            has_edge = true;
                            break 'edge_cols;
                        }
                    }
                }
                if !has_edge {
                    continue;
                }
            }

            let before = snapshot_before(layer, coord);
            let mut changed = false;
            {
                let tile = layer.get_tile_mut(coord);
                if has_any {
                    for py in py0..=py1 {
                        let ly = py - oy;
                        let row = py * w;
                        let mask_start = row + px0;
                        let row_slice = &fill.fill_mask[mask_start..mask_start + row_len];
                        if !alpha_locked && row_slice.iter().all(|&m| m == 1) {
                            // Fast row fill: entire row uniform fill colour.
                            let start = (ly * TILE_SIZE + (px0 - ox)) * 4;
                            let end = start + row_len * 4;
                            write_fill_bytes(&mut tile.pixels[start..end], fill_px);
                            changed = true;
                            continue;
                        }
                        let cur_first = match row_slice.iter().position(|&m| m != 0) {
                            Some(v) => v,
                            None => {
                                // Empty row: only feather pixels touching a filled
                                // pixel in the previous/next row or neighbour tile.
                                let mut e_lo = px1 + 1usize;
                                let mut e_hi = px0;
                                if px0 > 0 && fill.fill_mask[row + px0 - 1] == 1 {
                                    e_lo = e_lo.min(px0);
                                    e_hi = e_hi.max(px0);
                                }
                                if px1 + 1 < w && fill.fill_mask[row + px1 + 1] == 1 {
                                    e_lo = e_lo.min(px1);
                                    e_hi = e_hi.max(px1);
                                }
                                for ny in [py.wrapping_sub(1), py + 1] {
                                    if ny >= h {
                                        continue;
                                    }
                                    let nstart = ny * w + px0;
                                    let nslice = &fill.fill_mask[nstart..nstart + row_len];
                                    if let Some(f) = nslice.iter().position(|&m| m != 0) {
                                        let l = nslice.iter().rposition(|&m| m != 0).unwrap();
                                        e_lo = e_lo.min(px0 + f);
                                        e_hi = e_hi.max(px0 + l);
                                    }
                                }
                                if e_lo > e_hi {
                                    continue;
                                }
                                let lo = e_lo.saturating_sub(1).max(px0);
                                let hi = (e_hi + 1).min(px1);
                                for px in lo..=hi {
                                    let c = fill.edge_coverage(px, py);
                                    if c == 0 {
                                        continue;
                                    }
                                    let coverage = ((c as u32 * 255) / 8) as u8;
                                    let lx = px - ox;
                                    let off = (ly * TILE_SIZE + lx) * 4;
                                    let p = &mut tile.pixels[off..off + 4];
                                    let cov = coverage as f32 / 255.0;
                                    let did = if alpha_locked {
                                        paint_alpha_locked(p, fr, fg, fb, fa, cov)
                                    } else {
                                        paint_normal(p, fr, fg, fb, fa, cov)
                                    };
                                    if did {
                                        changed = true;
                                    }
                                }
                                continue;
                            }
                        };
                        let cur_last = row_slice.iter().rposition(|&m| m != 0).unwrap();
                        let mut edge_lo = px0 + cur_first;
                        let mut edge_hi = px0 + cur_last;
                        if px0 > 0 && fill.fill_mask[row + px0 - 1] == 1 {
                            edge_lo = edge_lo.min(px0);
                            edge_hi = edge_hi.max(px0);
                        }
                        if px1 + 1 < w && fill.fill_mask[row + px1 + 1] == 1 {
                            edge_lo = edge_lo.min(px1);
                            edge_hi = edge_hi.max(px1);
                        }
                        for ny in [py.wrapping_sub(1), py + 1] {
                            if ny >= h {
                                continue;
                            }
                            let nstart = ny * w + px0;
                            let nslice = &fill.fill_mask[nstart..nstart + row_len];
                            if let Some(f) = nslice.iter().position(|&m| m != 0) {
                                let l = nslice.iter().rposition(|&m| m != 0).unwrap();
                                edge_lo = edge_lo.min(px0 + f);
                                edge_hi = edge_hi.max(px0 + l);
                            }
                        }
                        let edge_lo = edge_lo.saturating_sub(1).max(px0);
                        let edge_hi = (edge_hi + 1).min(px1);
                        let mut ix = 0usize;
                        while ix < row_len {
                            if row_slice[ix] == 1 {
                                if alpha_locked {
                                    let px = px0 + ix;
                                    let lx = px - ox;
                                    let off = (ly * TILE_SIZE + lx) * 4;
                                    if paint_alpha_locked(
                                        &mut tile.pixels[off..off + 4],
                                        fr,
                                        fg,
                                        fb,
                                        fa,
                                        1.0,
                                    ) {
                                        changed = true;
                                    }
                                    ix += 1;
                                } else {
                                    let run_start = ix;
                                    while ix < row_len && row_slice[ix] == 1 {
                                        ix += 1;
                                    }
                                    let start = (ly * TILE_SIZE + (px0 - ox) + run_start) * 4;
                                    let end = (ly * TILE_SIZE + (px0 - ox) + ix) * 4;
                                    write_fill_bytes(&mut tile.pixels[start..end], fill_px);
                                    changed = true;
                                }
                            } else {
                                let px = px0 + ix;
                                if px >= edge_lo && px <= edge_hi {
                                    let c = fill.edge_coverage(px, py);
                                    if c > 0 {
                                        let coverage = ((c as u32 * 255) / 8) as u8;
                                        let lx = px - ox;
                                        let off = (ly * TILE_SIZE + lx) * 4;
                                        let p = &mut tile.pixels[off..off + 4];
                                        let cov = coverage as f32 / 255.0;
                                        let did = if alpha_locked {
                                            paint_alpha_locked(p, fr, fg, fb, fa, cov)
                                        } else {
                                            paint_normal(p, fr, fg, fb, fa, cov)
                                        };
                                        if did {
                                            changed = true;
                                        }
                                    }
                                }
                                ix += 1;
                            }
                        }
                    }
                } else {
                    // Border-only feather for an otherwise unfilled tile.
                    for py in py0..=py1 {
                        let ly = py - oy;
                        let row_edge = py == py0 || py == py1;
                        for px in px0..=px1 {
                            if !row_edge && px != px0 && px != px1 {
                                continue;
                            }
                            let c = fill.edge_coverage(px, py);
                            if c == 0 {
                                continue;
                            }
                            let coverage = ((c as u32 * 255) / 8) as u8;
                            let lx = px - ox;
                            let off = (ly * TILE_SIZE + lx) * 4;
                            let p = &mut tile.pixels[off..off + 4];
                            let cov = coverage as f32 / 255.0;
                            let did = if alpha_locked {
                                paint_alpha_locked(p, fr, fg, fb, fa, cov)
                            } else {
                                paint_normal(p, fr, fg, fb, fa, cov)
                            };
                            if did {
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    tile.is_dirty_gpu = true;
                }
            }
            if changed {
                modified.push((coord, before));
                touched.push(coord);
            } else {
                match before.to_arc() {
                    Some(arc) => {
                        layer.tiles.insert(coord, arc);
                    }
                    None => {
                        layer.tiles.remove(&coord);
                    }
                }
            }
        }
    }

    if touched.is_empty() {
        return None;
    }
    Some(AppliedFill {
        layer_id: layer.id,
        modified,
        touched,
        filled_pixels: fill.filled_count,
    })
}

/// Clamp a canvas pixel seed to valid coordinates.
pub fn canvas_pixel_seed(
    canvas_x: f32,
    canvas_y: f32,
    width: u32,
    height: u32,
) -> Option<(usize, usize)> {
    if !canvas_x.is_finite() || !canvas_y.is_finite() {
        return None;
    }
    let x = canvas_x.floor() as i64;
    let y = canvas_y.floor() as i64;
    if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
        return None;
    }
    Some((x as usize, y as usize))
}

#[allow(dead_code)]
fn _tile_size_check() -> i32 {
    TILE_SIZE_I32
}
