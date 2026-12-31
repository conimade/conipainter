//! v0.9 Real Watercolor Engine (FR-901..FR-903).
//!
//! Sparse dual-channel wet/dry paint storage:
//! - dry pigment lives in `WatercolorLayerData::dry_tiles` and is mirrored
//!   into the owning Layer's tile table so existing compositing/export/GPU
//!   paths see the exact visual result;
//! - active moisture and suspended pigment live in `wet_tiles` only while it
//!   is still wet. Water evaporates over 12..25 s, diffuses through the active
//!   512x512 seamless paper height map (preferring valleys) and deposits a
//!   darker fringe on wet boundaries. When dry (or when the user dries the
//!   canvas) wet pigment is glazed (premultiplied source-over) over the dry
//!   base and the wet fluid memory is released.

use crate::layer::Layer;
use crate::paper::{PaperConfig, PaperTexture};
use serde::{Deserialize, Serialize};
use crate::brush::clamp_premul_pixel;
use crate::tile::{global_pixel_center, TileCoord, TileData, TILE_SIZE, TILE_SIZE_I32};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const MAX_ACTIVE_WET_TILES: usize = 24;
pub const WATER_PIXEL_THRESHOLD: f32 = 0.01;
pub const FRINGE_WET_THRESHOLD: f32 = 0.05;
pub const FRINGE_DRY_THRESHOLD: f32 = 0.02;
const TILE_PIXELS: usize = TILE_SIZE * TILE_SIZE;
const TILE_BYTES: usize = TILE_PIXELS * 4;
const VALLEY_BIAS: f32 = 0.14;

/// FR-902 watercolor parameter block. Every value is clamped to the ranges
/// specified by the v0.9 PRD before it is used by the simulation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatercolorBrushParams {
    /// 含水量: 0.05 (枯笔) .. 1.00 (饱水湿画)
    pub wetness: f32,
    /// 颜料扩散速度: 0.0 .. 1.0
    pub diffusion_speed: f32,
    /// 水痕边缘沉淀深度 (Backrun): 0.0 .. 1.0
    pub fringe_intensity: f32,
    /// 纸张吸水性: 0.1 .. 1.0 (maps natural dry time to 12..25 s)
    pub paper_absorbency: f32,
    /// 颜料浓度/透明度权重: 0.1 .. 1.0
    pub pigment_density: f32,
}

pub type WatercolorParams = WatercolorBrushParams;

impl Default for WatercolorBrushParams {
    fn default() -> Self {
        Self {
            wetness: 0.75,
            diffusion_speed: 0.55,
            fringe_intensity: 0.60,
            paper_absorbency: 0.50,
            pigment_density: 0.75,
        }
    }
}

#[inline]
fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

impl WatercolorBrushParams {
    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    pub fn sanitize(&mut self) {
        self.wetness = finite(self.wetness, 0.75).clamp(0.05, 1.0);
        self.diffusion_speed = finite(self.diffusion_speed, 0.55).clamp(0.0, 1.0);
        self.fringe_intensity = finite(self.fringe_intensity, 0.60).clamp(0.0, 1.0);
        self.paper_absorbency = finite(self.paper_absorbency, 0.50).clamp(0.1, 1.0);
        self.pigment_density = finite(self.pigment_density, 0.75).clamp(0.1, 1.0);
    }
}

/// Natural evaporation lifetime from paper absorbency: 12 s at 0.1 .. 25 s at 1.0.
pub fn natural_dry_seconds(params: &WatercolorBrushParams) -> f32 {
    let p = params.sanitized();
    12.0 + 13.0 * ((p.paper_absorbency - 0.1) / 0.9).clamp(0.0, 1.0)
}

/// The five built-in Real Watercolor brushes (FR-901).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatercolorBrushId {
    WetWash = 0,
    FringeBrush = 1,
    SaltTexture = 2,
    DryBrush = 3,
    ClearWater = 4,
}

impl WatercolorBrushId {
    pub const ALL: [WatercolorBrushId; 5] = [
        WatercolorBrushId::WetWash,
        WatercolorBrushId::FringeBrush,
        WatercolorBrushId::SaltTexture,
        WatercolorBrushId::DryBrush,
        WatercolorBrushId::ClearWater,
    ];

    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn from_u32(v: u32) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::WetWash => "wet_wash",
            Self::FringeBrush => "fringe",
            Self::SaltTexture => "salt",
            Self::DryBrush => "dry_brush",
            Self::ClearWater => "clear_water",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::WetWash => "湿润晕染",
            Self::FringeBrush => "水痕洗染",
            Self::SaltTexture => "盐粒结晶",
            Self::DryBrush => "干刷飞白",
            Self::ClearWater => "清水稀释",
        }
    }

    pub fn name_en(self) -> &'static str {
        match self {
            Self::WetWash => "Wet Wash",
            Self::FringeBrush => "Fringe Brush",
            Self::SaltTexture => "Salt Texture",
            Self::DryBrush => "Dry Brush",
            Self::ClearWater => "Clear Water",
        }
    }

    /// Built-in brush-library UUID (existing v0.7 watercolor category slots,
    /// upgraded in place to the v0.9 real physical watercolor brushes).
    pub fn builtin_uuid(self) -> &'static str {
        match self {
            Self::WetWash => "builtin-wc-11",
            Self::FringeBrush => "builtin-wc-12",
            Self::SaltTexture => "builtin-wc-13",
            Self::DryBrush => "builtin-wc-14",
            Self::ClearWater => "builtin-wc-15",
        }
    }

    pub fn from_builtin_uuid(uuid: &str) -> Option<Self> {
        match uuid {
            "builtin-wc-11" => Some(Self::WetWash),
            "builtin-wc-12" => Some(Self::FringeBrush),
            "builtin-wc-13" => Some(Self::SaltTexture),
            "builtin-wc-14" => Some(Self::DryBrush),
            "builtin-wc-15" => Some(Self::ClearWater),
            _ => None,
        }
    }

    pub fn deposits_pigment(self) -> bool {
        !matches!(self, Self::ClearWater)
    }

    /// Per-brush default physical parameters.
    pub fn default_params(self) -> WatercolorBrushParams {
        match self {
            Self::WetWash => WatercolorBrushParams {
                wetness: 0.78,
                diffusion_speed: 0.62,
                fringe_intensity: 0.40,
                paper_absorbency: 0.50,
                pigment_density: 0.72,
            },
            Self::FringeBrush => WatercolorBrushParams {
                wetness: 0.85,
                diffusion_speed: 0.55,
                fringe_intensity: 0.95,
                paper_absorbency: 0.50,
                pigment_density: 0.80,
            },
            Self::SaltTexture => WatercolorBrushParams {
                wetness: 0.70,
                diffusion_speed: 0.32,
                fringe_intensity: 0.68,
                paper_absorbency: 0.50,
                pigment_density: 0.66,
            },
            Self::DryBrush => WatercolorBrushParams {
                wetness: 0.22,
                diffusion_speed: 0.12,
                fringe_intensity: 0.32,
                paper_absorbency: 0.50,
                pigment_density: 0.82,
            },
            Self::ClearWater => WatercolorBrushParams {
                wetness: 0.95,
                diffusion_speed: 0.72,
                fringe_intensity: 0.15,
                paper_absorbency: 0.50,
                pigment_density: 0.10,
            },
        }
        .sanitized()
    }
}

/// Active wet fluid tile (256x256). Only alive while moisture > 0.01.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WetFluidTile {
    /// 水膜高度场 [0.0, 1.0]
    pub water_map: Box<[f32]>,
    /// 悬浮未沉积颜料 (premultiplied RGBA8888)
    pub wet_pigment: Box<[u8]>,
    /// Sub-byte fractional remainder (1/256 units) for the premultiplied
    /// pigment channels. Keeps diffusion free of cumulative quantization
    /// loss while still exposing the spec's u8 RGBA field.
    pub(crate) pigment_frac: Box<[u8]>,
    /// Inclusive-exclusive pixel bounds of non-zero fluid/pigment in this
    /// tile: [min_x, min_y, max_x, max_y). Empty when min >= max.
    pub(crate) bounds: [u16; 4],
    #[serde(skip, default)]
    pub gl_water_tex: u32,
    #[serde(skip, default)]
    pub gl_pigment_tex: u32,
    #[serde(default)]
    pub is_evaporated: bool,
}

impl Default for WetFluidTile {
    fn default() -> Self {
        Self::new()
    }
}

impl WetFluidTile {
    #[inline]
    pub(crate) fn include_pixel(&mut self, px: usize, py: usize) {
        let x = px as u16;
        let y = py as u16;
        if x < self.bounds[0] {
            self.bounds[0] = x;
        }
        if y < self.bounds[1] {
            self.bounds[1] = y;
        }
        if x + 1 > self.bounds[2] {
            self.bounds[2] = x + 1;
        }
        if y + 1 > self.bounds[3] {
            self.bounds[3] = y + 1;
        }
    }

    #[inline]
    pub(crate) fn bounds_empty(&self) -> bool {
        self.bounds[0] >= self.bounds[2] || self.bounds[1] >= self.bounds[3]
    }

    pub fn new() -> Self {
        Self {
            water_map: vec![0.0f32; TILE_PIXELS].into_boxed_slice(),
            wet_pigment: vec![0u8; TILE_BYTES].into_boxed_slice(),
            pigment_frac: vec![0u8; TILE_BYTES].into_boxed_slice(),
            bounds: [TILE_SIZE as u16, TILE_SIZE as u16, 0, 0],
            gl_water_tex: 0,
            gl_pigment_tex: 0,
            is_evaporated: false,
        }
    }
}

/// Sparse watercolor layer payload stored on a Layer. `dry_tiles` matches the
/// owning Layer's tile table; `wet_tiles` holds only currently active fluid.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatercolorLayerData {
    /// 已固化的静态水彩像素
    pub dry_tiles: HashMap<TileCoord, Arc<TileData>>,
    /// 当前仍在流动扩散的湿润流体图块
    pub wet_tiles: HashMap<TileCoord, WetFluidTile>,
    /// 当前帧需要执行扩散迭代的活跃坐标集合
    pub active_coords: HashSet<TileCoord>,
    /// Cached paper height map per wet tile (Arc keeps history cheap).
    pub paper_heights: HashMap<TileCoord, Arc<[f32]>>,
    /// Creation order used to accelerate evaporation of the oldest tiles.
    pub tile_birth: HashMap<TileCoord, u64>,
    #[serde(default = "default_next_birth")]
    pub next_birth: u64,
}

fn default_next_birth() -> u64 {
    1
}

impl Default for WatercolorLayerData {
    fn default() -> Self {
        Self::new()
    }
}

impl WatercolorLayerData {
    pub fn new() -> Self {
        Self {
            dry_tiles: HashMap::new(),
            wet_tiles: HashMap::new(),
            active_coords: HashSet::new(),
            paper_heights: HashMap::new(),
            tile_birth: HashMap::new(),
            next_birth: 1,
        }
    }

    pub fn has_wet(&self) -> bool {
        self.wet_tiles.values().any(|t| {
            !t.is_evaporated
                && t.water_map.iter().any(|&w| w > WATER_PIXEL_THRESHOLD)
        })
    }

    pub fn wet_tile_count(&self) -> usize {
        self.wet_tiles.len()
    }

    /// FR-903: bakes all wet pigment into dry_tiles using transparent
    /// glazing (premultiplied source-over) and releases all fluid tiles.
    pub fn bake_all_wet_to_dry(&mut self) {
        let coords: Vec<TileCoord> = self.wet_tiles.keys().copied().collect();
        for coord in coords {
            self.bake_tile(coord);
        }
        self.wet_tiles.clear();
        self.active_coords.clear();
        self.paper_heights.clear();
        self.tile_birth.clear();
    }

    /// Bakes one wet tile into its dry base. Returns true when a tile was baked.
    pub fn bake_tile(&mut self, coord: TileCoord) -> bool {
        let Some(wet) = self.wet_tiles.remove(&coord) else {
            return false;
        };
        self.active_coords.remove(&coord);
        self.paper_heights.remove(&coord);
        self.tile_birth.remove(&coord);
        if wet.wet_pigment.iter().any(|&b| b != 0)
            || wet.pigment_frac.iter().any(|&b| b != 0)
        {
            let entry = self
                .dry_tiles
                .entry(coord)
                .or_insert_with(|| Arc::new(TileData::new_transparent()));
            let dry = Arc::make_mut(entry);
            composite_wet_over_dry(&wet.wet_pigment, &mut dry.pixels);
            dry.is_dirty_gpu = true;
            if dry.is_empty() {
                self.dry_tiles.remove(&coord);
            }
        }
        true
    }

    /// Computes the visible tile = dry base + wet pigment glaze.
    pub fn visual_tile(&self, coord: TileCoord) -> Option<Arc<TileData>> {
        let dry = self.dry_tiles.get(&coord).cloned();
        let wet = self.wet_tiles.get(&coord);
        match (dry, wet) {
            (None, None) => None,
            (Some(d), None) => Some(d),
            (Some(d), Some(w)) => {
                if !w.wet_pigment.iter().any(|&b| b != 0) {
                    return Some(d);
                }
                let mut out = (*d).clone();
                composite_wet_over_dry(&w.wet_pigment, &mut out.pixels);
                out.is_dirty_gpu = true;
                Some(Arc::new(out))
            }
            (None, Some(w)) => {
                if !w.wet_pigment.iter().any(|&b| b != 0) {
                    return None;
                }
                let mut pixels = vec![0u8; TILE_BYTES].into_boxed_slice();
                composite_wet_over_dry(&w.wet_pigment, &mut pixels);
                if pixels.iter().all(|&b| b == 0) {
                    return None;
                }
                Some(Arc::new(TileData {
                    pixels,
                    gl_texture_id: 0,
                    is_dirty_gpu: true,
                }))
            }
        }
    }

    /// Materializes the complete visible tile map for a watercolor layer.
    pub fn visual_tiles(&self) -> HashMap<TileCoord, Arc<TileData>> {
        let mut coords: HashSet<TileCoord> = HashSet::new();
        coords.extend(self.dry_tiles.keys().copied());
        coords.extend(self.wet_tiles.keys().copied());
        let mut out = HashMap::with_capacity(coords.len());
        for c in coords {
            if let Some(t) = self.visual_tile(c) {
                out.insert(c, t);
            }
        }
        out
    }

    /// Removes empty/dry fluid entries below the simulation threshold.
    pub fn prune_evaporated(&mut self) -> Vec<TileCoord> {
        let mut coords: Vec<TileCoord> = self
            .wet_tiles
            .iter()
            .filter(|(_, t)| {
                t.is_evaporated
                    || !t.water_map.iter().any(|&w| w > WATER_PIXEL_THRESHOLD)
            })
            .map(|(c, _)| *c)
            .collect();
        coords.sort();
        for c in &coords {
            self.bake_tile(*c);
        }
        coords
    }
}

/// Premultiplied source-over glazing: wet suspended pigment over dry paint.
#[inline]
pub fn composite_pixel_premul(dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
    let sa = src[3] as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let inv = 255 - sa;
    let r = src[0] as u32 + (dst[0] as u32 * inv + 127) / 255;
    let g = src[1] as u32 + (dst[1] as u32 * inv + 127) / 255;
    let b = src[2] as u32 + (dst[2] as u32 * inv + 127) / 255;
    let a = sa + (dst[3] as u32 * inv + 127) / 255;
    let mut out = [
        r.min(255) as u8,
        g.min(255) as u8,
        b.min(255) as u8,
        a.min(255) as u8,
    ];
    clamp_premul_pixel(&mut out);
    out
}

/// Composites a premultiplied wet RGBA buffer over a premultiplied dry buffer.
/// Tight chunk loops keep the full-screen bake path well under the 30 ms budget.
pub fn composite_wet_over_dry(wet: &[u8], dry: &mut [u8]) {
    let n = wet.len().min(dry.len()) / 4;
    let wet = &wet[..n * 4];
    let dry = &mut dry[..n * 4];
    for (w, d) in wet.chunks_exact(4).zip(dry.chunks_exact_mut(4)) {
        let sa = w[3] as u32;
        if sa == 0 {
            continue;
        }
        if sa == 255 {
            d.copy_from_slice(w);
            continue;
        }
        let inv = 255 - sa;
        d[0] = (w[0] as u32 + (d[0] as u32 * inv + 127) / 255).min(255) as u8;
        d[1] = (w[1] as u32 + (d[1] as u32 * inv + 127) / 255).min(255) as u8;
        d[2] = (w[2] as u32 + (d[2] as u32 * inv + 127) / 255).min(255) as u8;
        d[3] = (sa + (d[3] as u32 * inv + 127) / 255).min(255) as u8;
        clamp_premul_pixel(d);
    }
}

/// Samples the currently active paper height map into a tile-sized cache.
/// Uses the same rotation/scale/contrast/invert transform as the GPU paper
/// shader and the v0.6 brush grain sampler.
pub fn sample_paper_heights(
    texture: &PaperTexture,
    config: &PaperConfig,
    coord: TileCoord,
) -> Arc<[f32]> {
    let cfg = config.sanitized();
    let inv = 1.0 / (512.0 * cfg.scale.clamp(0.25, 4.0));
    let rad = -cfg.angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let ox = (coord.x * TILE_SIZE_I32) as f32;
    let oy = (coord.y * TILE_SIZE_I32) as f32;
    // Precompute world -> uv vector for pixel (0,0) and increments.
    let x0 = ox + 0.5;
    let y0 = oy + 0.5;
    let mut u = (x0 * cos_a - y0 * sin_a) * inv;
    let mut v = (x0 * sin_a + y0 * cos_a) * inv;
    let du = cos_a * inv;
    let dv = sin_a * inv;
    let mut out = vec![0.0f32; TILE_PIXELS];
    for ly in 0..TILE_SIZE {
        let mut ux = u;
        let mut vx = v;
        let row = ly * TILE_SIZE;
        for lx in 0..TILE_SIZE {
            out[row + lx] =
                texture.sample_adjusted_uv(glam::Vec2::new(ux, vx), &cfg);
            ux += du;
            vx += dv;
        }
        u -= sin_a * inv;
        v += cos_a * inv;
    }
    out.into_boxed_slice().into()
}

/// Returns the oldest wet tile coordinate (by creation order).
pub fn oldest_wet_coord(wc: &WatercolorLayerData) -> Option<TileCoord> {
    wc.wet_tiles
        .keys()
        .min_by_key(|c| wc.tile_birth.get(c).copied().unwrap_or(0))
        .copied()
}

#[inline]
fn hash_noise(px: i32, py: i32, seed: u32) -> f32 {
    let mut h = (px as u32).wrapping_mul(374_761_393)
        ^ (py as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Brush-specific pigment modulation (salt granulation / dry-brush breakup).
#[inline]
pub fn brush_pigment_modulation(
    brush: WatercolorBrushId,
    px: i32,
    py: i32,
    seed: u32,
) -> f32 {
    match brush {
        WatercolorBrushId::SaltTexture => {
            let n = hash_noise(px, py, seed ^ 0x51A7);
            let coarse = hash_noise(px / 3, py / 3, seed.wrapping_add(17));
            if n > 0.72 || coarse > 0.80 {
                1.0
            } else {
                0.42
            }
        }
        WatercolorBrushId::DryBrush => {
            let n = hash_noise(px, py, seed.wrapping_mul(3).wrapping_add(11));
            let gate = ((n - 0.22) / 0.78).clamp(0.0, 1.0);
            gate
        }
        _ => 1.0,
    }
}

/// Mirrors dry + wet watercolor state into the owning Layer's tile map.
pub fn sync_visual_coords(
    wc: &WatercolorLayerData,
    layer_tiles: &mut HashMap<TileCoord, Arc<TileData>>,
    coords: &[TileCoord],
) {
    for &c in coords {
        match wc.visual_tile(c) {
            Some(t) => {
                layer_tiles.insert(c, t);
            }
            None => {
                layer_tiles.remove(&c);
            }
        }
    }
}

/// Lightweight dab consumed by the watercolor injector.
#[derive(Debug, Clone, Copy)]
pub struct WatercolorDab {
    pub x: f32,
    pub y: f32,
    pub radius_x: f32,
    pub radius_y: f32,
    pub rotation_rad: f32,
    pub pressure: f32,
    pub flow: f32,
}

/// Applies a watercolor dab directly into wet fields and mirrors the visual
/// pixel updates into the owning layer tile map.
pub fn stamp_watercolor_pixels(
    brush: WatercolorBrushId,
    params: &WatercolorBrushParams,
    color_argb: u32,
    opacity: f32,
    seed: u32,
    dab: &WatercolorDab,
    wc: &mut WatercolorLayerData,
    layer_tiles: &mut HashMap<TileCoord, Arc<TileData>>,
    canvas_w: i32,
    canvas_h: i32,
) -> Vec<TileCoord> {
    let params = params.sanitized();
    let radius_x = dab.radius_x.max(0.5);
    let radius_y = dab.radius_y.max(0.5);
    let outer = radius_x.max(radius_y) + 0.75;
    let min_x = ((dab.x - outer).floor() as i32).max(0);
    let max_x = ((dab.x + outer).ceil() as i32).min(canvas_w);
    let min_y = ((dab.y - outer).floor() as i32).max(0);
    let max_y = ((dab.y + outer).ceil() as i32).min(canvas_h);
    if min_x >= max_x || min_y >= max_y || opacity <= 0.0 {
        return Vec::new();
    }
    let cos_a = dab.rotation_rad.cos();
    let sin_a = dab.rotation_rad.sin();
    let [cr, cg, cb, _] = crate::layer::argb_to_rgba(color_argb);
    let flow = dab.flow.clamp(0.05, 1.0);
    let pressure = dab.pressure.clamp(0.0, 1.0);
    let opacity = opacity.clamp(0.0, 1.0);
    let tx0 = min_x.div_euclid(TILE_SIZE_I32);
    let tx1 = (max_x - 1).div_euclid(TILE_SIZE_I32);
    let ty0 = min_y.div_euclid(TILE_SIZE_I32);
    let ty1 = (max_y - 1).div_euclid(TILE_SIZE_I32);
    let mut touched: Vec<TileCoord> = Vec::new();

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let ox = tx * TILE_SIZE_I32;
            let oy = ty * TILE_SIZE_I32;
            let px0 = min_x.max(ox);
            let px1 = max_x.min(ox + TILE_SIZE_I32);
            let py0 = min_y.max(oy);
            let py1 = max_y.min(oy + TILE_SIZE_I32);
            let coord = TileCoord::new(tx, ty);
            if !wc.wet_tiles.contains_key(&coord) {
                while wc.wet_tiles.len() >= MAX_ACTIVE_WET_TILES {
                    if let Some(oldest) = oldest_wet_coord(wc) {
                        wc.bake_tile(oldest);
                    } else {
                        break;
                    }
                }
                if !wc.dry_tiles.contains_key(&coord) {
                    if let Some(base) = layer_tiles.get(&coord) {
                        wc.dry_tiles.insert(coord, base.clone());
                    }
                }
                wc.wet_tiles.insert(coord, WetFluidTile::new());
                let birth = wc.next_birth;
                wc.next_birth = wc.next_birth.wrapping_add(1).max(1);
                wc.tile_birth.insert(coord, birth);
            }
            wc.active_coords.insert(coord);
            let wet = match wc.wet_tiles.get_mut(&coord) {
                Some(w) => w,
                None => continue,
            };
            let mut any = false;
            for py in py0..py1 {
                let ly_local = (py - oy) as usize;
                let gy = global_pixel_center(ty, ly_local as i32);
                let dy = gy - dab.y;
                if dy.abs() > outer {
                    continue;
                }
                for px in px0..px1 {
                    let lx_local = (px - ox) as usize;
                    let gx = global_pixel_center(tx, lx_local as i32);
                    let dx = gx - dab.x;
                    let u = dx * cos_a + dy * sin_a;
                    let v = -dx * sin_a + dy * cos_a;
                    let nx = u / radius_x;
                    let ny = v / radius_y;
                    let r2 = nx * nx + ny * ny;
                    if r2 >= 1.0 {
                        continue;
                    }
                    let radial = (1.0 - r2).sqrt();
                    let edge = (radial / 0.28).clamp(0.0, 1.0);
                    let shape = edge.sqrt();
                    // Water film height is driven by wetness, not pigment
                    // flow: Clear Water must lay down a full pure-water film.
                    let wet_cov = (shape * (0.60 + 0.40 * pressure)).clamp(0.0, 1.0);
                    let mut cov =
                        shape * (0.55 + 0.45 * pressure) * flow * opacity;
                    cov *= brush_pigment_modulation(brush, px, py, seed);
                    let cov = cov.clamp(0.0, 1.0);
                    if wet_cov <= 0.002 && cov <= 0.002 {
                        continue;
                    }
                    let lx = lx_local;
                    let ly = ly_local;
                    let i = ly * TILE_SIZE + lx;
                    wet.include_pixel(lx, ly);
                    let water_add = params.wetness * wet_cov;
                    if water_add > 0.0 {
                        let w = wet.water_map[i] + water_add;
                        wet.water_map[i] = w.min(1.0);
                    }
                    let off = i * 4;
                    if brush == WatercolorBrushId::ClearWater {
                        // Pure water film: never adds pigment; gently dilutes
                        // any suspended wet pigment already in the puddle.
                        let keep = 1.0 - 0.15 * wet_cov;
                        for ch in 0..4 {
                            wet.wet_pigment[off + ch] =
                                (wet.wet_pigment[off + ch] as f32 * keep).round() as u8;
                            wet.pigment_frac[off + ch] = 0;
                        }
                    } else if brush.deposits_pigment() && cov > 0.002 {
                        let sa = (cov * params.pigment_density).clamp(0.0, 1.0);
                        if sa > 0.0 {
                            let inv = 1.0 - sa;
                            let src = [
                                cr as f32 * sa,
                                cg as f32 * sa,
                                cb as f32 * sa,
                                255.0 * sa,
                            ];
                            let mut new_ch = [0.0f32; 4];
                            for ch in 0..4 {
                                let old = wet.wet_pigment[off + ch] as f32;
                                new_ch[ch] =
                                    (src[ch] + old * inv).clamp(0.0, 255.0);
                            }
                            let a = new_ch[3];
                            for ch in 0..3 {
                                new_ch[ch] = new_ch[ch].min(a);
                            }
                            for ch in 0..4 {
                                wet.wet_pigment[off + ch] =
                                    new_ch[ch].round().min(255.0) as u8;
                                wet.pigment_frac[off + ch] = 0;
                            }
                        }
                    }
                    any = true;
                }
            }
            if any {
                touched.push(coord);
            }
        }
    }
    if !touched.is_empty() {
        sync_visual_coords(wc, layer_tiles, &touched);
    }
    touched
}

#[inline]
fn pigment_value(bytes: &[u8], frac: &[u8], idx: usize) -> f32 {
    bytes[idx] as f32 + (frac[idx] as f32) * (1.0 / 256.0)
}

#[inline]
fn edge_transfer(
    wa: f32,
    ha: f32,
    pa: &[u8],
    fa: &[u8],
    wb: f32,
    hb: f32,
    pb: &[u8],
    fb: &[u8],
    k: f32,
    dw_a: &mut f32,
    dw_b: &mut f32,
    dp_a: &mut [f32; 4],
    dp_b: &mut [f32; 4],
) {
    let wmax = wa.max(wb);
    if wmax <= 1e-6 {
        return;
    }
    let pot = (wa - wb) + VALLEY_BIAS * (ha - hb) * wmax;
    if pot.abs() <= 1e-6 {
        return;
    }
    // Valleys (low h) have higher capillary conductance.
    let cond = 0.55 + 0.9 * (1.0 - 0.5 * (ha + hb)).clamp(0.0, 1.0);
    let donor_w = if pot > 0.0 { wa } else { wb };
    let amount = (k * pot.abs() * cond).min(donor_w * 0.18);
    if amount <= 1e-7 {
        return;
    }
    let frac = (amount / (donor_w + 1e-6)).clamp(0.0, 0.35);
    if pot > 0.0 {
        *dw_a -= amount;
        *dw_b += amount;
        for ch in 0..4 {
            let moved = pigment_value(pa, fa, ch) * frac;
            dp_a[ch] -= moved;
            dp_b[ch] += moved;
        }
    } else {
        *dw_b -= amount;
        *dw_a += amount;
        for ch in 0..4 {
            let moved = pigment_value(pb, fb, ch) * frac;
            dp_b[ch] -= moved;
            dp_a[ch] += moved;
        }
    }
}

#[inline]
fn water_at_neighbor(
    wet: &HashMap<TileCoord, WetFluidTile>,
    coord: TileCoord,
    lx: i32,
    ly: i32,
) -> f32 {
    if lx >= 0 && lx < TILE_SIZE_I32 && ly >= 0 && ly < TILE_SIZE_I32 {
        return wet
            .get(&coord)
            .map(|t| t.water_map[ly as usize * TILE_SIZE + lx as usize])
            .unwrap_or(0.0);
    }
    let dx = lx.div_euclid(TILE_SIZE_I32);
    let dy = ly.div_euclid(TILE_SIZE_I32);
    let nx = lx.rem_euclid(TILE_SIZE_I32) as usize;
    let ny = ly.rem_euclid(TILE_SIZE_I32) as usize;
    wet.get(&TileCoord::new(coord.x + dx, coord.y + dy))
        .map(|t| t.water_map[ny * TILE_SIZE + nx])
        .unwrap_or(0.0)
}

/// One capillary diffusion + evaporation pass for all active wet tiles in a
/// layer. Returns the tile coordinates whose visual/dry data changed.
///
/// Water flows preferentially into low paper valleys (h < 0.5) through both
/// intra-tile and cross-tile edges. Wet boundary pixels (water > 0.05 next to
/// a neighbour with water < 0.02) evaporate faster and pull suspended pigment
/// from interior neighbours into the edge (+20%..45% at high fringe).
#[inline]
fn tile_bounds(tile: &WetFluidTile) -> (usize, usize, usize, usize) {
    if tile.bounds_empty() {
        (0, 0, TILE_SIZE, TILE_SIZE)
    } else {
        (
            tile.bounds[0] as usize,
            tile.bounds[1] as usize,
            tile.bounds[2] as usize,
            tile.bounds[3] as usize,
        )
    }
}

#[inline]
fn expanded_bounds(tile: &WetFluidTile) -> (usize, usize, usize, usize) {
    if tile.bounds_empty() {
        (0, 0, TILE_SIZE, TILE_SIZE)
    } else {
        (
            (tile.bounds[0] as usize).saturating_sub(1),
            (tile.bounds[1] as usize).saturating_sub(1),
            (tile.bounds[2] as usize + 1).min(TILE_SIZE),
            (tile.bounds[3] as usize + 1).min(TILE_SIZE),
        )
    }
}

pub fn simulate_layer_watercolor(
    wc: &mut WatercolorLayerData,
    layer_tiles: &mut HashMap<TileCoord, Arc<TileData>>,
    params: &WatercolorBrushParams,
    paper_texture: Option<&PaperTexture>,
    paper_config: &PaperConfig,
    dt: f32,
) -> Vec<TileCoord> {
    let params = params.sanitized();
    let dt = if dt.is_finite() {
        dt.clamp(0.0, 0.25)
    } else {
        0.0
    };
    if dt <= 0.0 || wc.wet_tiles.is_empty() {
        return Vec::new();
    }
    let mut changed: Vec<TileCoord> = Vec::new();
    let mut changed_set: HashSet<TileCoord> = HashSet::new();
    let mark = |c: TileCoord, changed: &mut Vec<TileCoord>, set: &mut HashSet<TileCoord>| {
        if set.insert(c) {
            changed.push(c);
        }
    };

    let mut active: Vec<TileCoord> = wc
        .wet_tiles
        .iter()
        .filter(|(_, t)| {
            !t.is_evaporated
                && t.water_map.iter().any(|&w| w > WATER_PIXEL_THRESHOLD)
        })
        .map(|(c, _)| *c)
        .collect();

    // Hard cap: accelerate/bake the oldest active tiles when > 24.
    if active.len() > MAX_ACTIVE_WET_TILES {
        active.sort_by_key(|c| wc.tile_birth.get(c).copied().unwrap_or(0));
        let excess: Vec<TileCoord> =
            active.drain(0..active.len() - MAX_ACTIVE_WET_TILES).collect();
        for c in &excess {
            wc.bake_tile(*c);
            mark(*c, &mut changed, &mut changed_set);
        }
        sync_visual_coords(wc, layer_tiles, &excess);
    }
    if active.is_empty() {
        wc.active_coords.clear();
        return changed;
    }
    active.sort();
    wc.active_coords = active.iter().copied().collect();

    // Cache paper height fields for all active tiles.
    if let Some(tex) = paper_texture {
        for &c in &active {
            if !wc.paper_heights.contains_key(&c) {
                let heights = sample_paper_heights(tex, paper_config, c);
                wc.paper_heights.insert(c, heights);
            }
        }
    }

    // Read-only prepass: boundary masks against current old water values.
    let mut masks: HashMap<TileCoord, Box<[u8]>> = HashMap::with_capacity(active.len());
    for &c in &active {
        let Some(tile) = wc.wet_tiles.get(&c) else {
            continue;
        };
        let (x0, y0, x1, y1) = expanded_bounds(tile);
        let mut mask = vec![0u8; TILE_PIXELS];
        for ly in y0..y1 {
            let row = ly * TILE_SIZE;
            for lx in x0..x1 {
                let i = row + lx;
                let w = tile.water_map[i];
                if w <= FRINGE_WET_THRESHOLD {
                    continue;
                }
                let l = if lx > 0 {
                    tile.water_map[i - 1]
                } else {
                    water_at_neighbor(&wc.wet_tiles, c, -1, ly as i32)
                };
                let r = if lx + 1 < TILE_SIZE {
                    tile.water_map[i + 1]
                } else {
                    water_at_neighbor(&wc.wet_tiles, c, TILE_SIZE_I32, ly as i32)
                };
                let u = if ly > 0 {
                    tile.water_map[i - TILE_SIZE]
                } else {
                    water_at_neighbor(&wc.wet_tiles, c, lx as i32, -1)
                };
                let d = if ly + 1 < TILE_SIZE {
                    tile.water_map[i + TILE_SIZE]
                } else {
                    water_at_neighbor(&wc.wet_tiles, c, lx as i32, TILE_SIZE_I32)
                };
                if l < FRINGE_DRY_THRESHOLD
                    || r < FRINGE_DRY_THRESHOLD
                    || u < FRINGE_DRY_THRESHOLD
                    || d < FRINGE_DRY_THRESHOLD
                {
                    mask[i] = 1;
                }
            }
        }
        masks.insert(c, mask.into_boxed_slice());
    }

    let dry_seconds = natural_dry_seconds(&params);
    // Exponential moisture decay: EVAP_RATE / dry_seconds per second, with
    // boundary pixels decaying 1.8x faster (backrun edge acceleration).
    const EVAP_RATE: f32 = 2.2;
    let rate = EVAP_RATE / dry_seconds.max(0.1);
    let evap_decay_normal = (-rate * dt).exp();
    let evap_decay_boundary = (-rate * 1.8 * dt).exp();
    // k is calibrated for a 30 Hz step; scaled with dt for stability.
    let k = 0.17 * params.diffusion_speed * (dt * 30.0).clamp(0.0, 2.0);

    // Cross-tile flux prepass (read-only over old fields).
    let mut cross: HashMap<TileCoord, Vec<(usize, [f32; 5])>> = HashMap::new();
    if k > 0.0 && active.len() > 1 {
        for &c in &active {
            let tile_a = match wc.wet_tiles.get(&c) {
                Some(t) => t,
                None => continue,
            };
            let heights_a = match wc.paper_heights.get(&c) {
                Some(h) => h.clone(),
                None => continue,
            };
            for dir in 0..2 {
                let nc = if dir == 0 {
                    TileCoord::new(c.x + 1, c.y)
                } else {
                    TileCoord::new(c.x, c.y + 1)
                };
                if !active.contains(&nc) {
                    continue;
                }
                let tile_b = match wc.wet_tiles.get(&nc) {
                    Some(t) => t,
                    None => continue,
                };
                let heights_b = match wc.paper_heights.get(&nc) {
                    Some(h) => h.clone(),
                    None => continue,
                };
                let (ab, bb) = (tile_bounds(tile_a), tile_bounds(tile_b));
                let (t0, t1) = if dir == 0 {
                    (ab.1.min(bb.1), ab.3.max(bb.3))
                } else {
                    (ab.0.min(bb.0), ab.2.max(bb.2))
                };
                for t in t0..t1 {
                    let (ia, ib) = if dir == 0 {
                        (t * TILE_SIZE + (TILE_SIZE - 1), t * TILE_SIZE)
                    } else {
                        ((TILE_SIZE - 1) * TILE_SIZE + t, t)
                    };
                    let wa = tile_a.water_map[ia];
                    let wb = tile_b.water_map[ib];
                    if wa.max(wb) <= 1e-6 {
                        continue;
                    }
                    let mut dwa = 0.0f32;
                    let mut dwb = 0.0f32;
                    let mut dpa = [0.0f32; 4];
                    let mut dpb = [0.0f32; 4];
                    edge_transfer(
                        wa,
                        heights_a[ia],
                        &tile_a.wet_pigment[ia * 4..ia * 4 + 4],
                        &tile_a.pigment_frac[ia * 4..ia * 4 + 4],
                        wb,
                        heights_b[ib],
                        &tile_b.wet_pigment[ib * 4..ib * 4 + 4],
                        &tile_b.pigment_frac[ib * 4..ib * 4 + 4],
                        k,
                        &mut dwa,
                        &mut dwb,
                        &mut dpa,
                        &mut dpb,
                    );
                    if dwa != 0.0 || dwb != 0.0 {
                        let ea = cross.entry(c).or_default();
                        ea.push((ia, [dwa, dpa[0], dpa[1], dpa[2], dpa[3]]));
                        let eb = cross.entry(nc).or_default();
                        eb.push((ib, [dwb, dpb[0], dpb[1], dpb[2], dpb[3]]));
                    }
                }
            }
        }
    }

    let mut delta_w = vec![0.0f32; TILE_PIXELS];
    let mut delta_p = vec![0.0f32; TILE_PIXELS * 4];
    let mut new_w = vec![0.0f32; TILE_PIXELS];
    let mut new_p = vec![0.0f32; TILE_PIXELS * 4];
    let mut snap_p = vec![0.0f32; TILE_PIXELS * 4];
    let mut evaporated: Vec<TileCoord> = Vec::new();
    let fringe_step = (0.20 + 0.25 * params.fringe_intensity) * (dt * 30.0).clamp(0.0, 1.0);

    for &c in &active {
        let Some(mut tile) = wc.wet_tiles.remove(&c) else {
            continue;
        };
        let (x0, y0, x1, y1) = expanded_bounds(&tile);
        let heights = wc.paper_heights.get(&c).cloned();
        let mask = masks.remove(&c);
        let cross_list = cross.remove(&c).unwrap_or_default();
        delta_w.fill(0.0);
        delta_p.fill(0.0);

        // Intra-tile undirected edges (right and down).
        if k > 0.0 {
            for ly in y0..y1 {
                let row = ly * TILE_SIZE;
                for lx in x0..x1 {
                    let i = row + lx;
                    let wa = tile.water_map[i];
                    let ha = heights.as_ref().map(|h| h[i]).unwrap_or(0.5);
                    if lx + 1 < x1 {
                        let j = i + 1;
                        let wb = tile.water_map[j];
                        if wa.max(wb) > 1e-6 {
                            let hb = heights.as_ref().map(|h| h[j]).unwrap_or(0.5);
                            let pa = &tile.wet_pigment[i * 4..i * 4 + 4];
                            let fa = &tile.pigment_frac[i * 4..i * 4 + 4];
                            let pb = &tile.wet_pigment[j * 4..j * 4 + 4];
                            let fb = &tile.pigment_frac[j * 4..j * 4 + 4];
                            let mut dwa = 0.0;
                            let mut dwb = 0.0;
                            let mut dpa = [0.0f32; 4];
                            let mut dpb = [0.0f32; 4];
                            edge_transfer(
                                wa, ha, pa, fa, wb, hb, pb, fb, k, &mut dwa, &mut dwb, &mut dpa,
                                &mut dpb,
                            );
                            delta_w[i] += dwa;
                            delta_w[j] += dwb;
                            for ch in 0..4 {
                                delta_p[i * 4 + ch] += dpa[ch];
                                delta_p[j * 4 + ch] += dpb[ch];
                            }
                        }
                    }
                    if ly + 1 < y1 {
                        let j = i + TILE_SIZE;
                        let wb = tile.water_map[j];
                        if wa.max(wb) > 1e-6 {
                            let hb = heights.as_ref().map(|h| h[j]).unwrap_or(0.5);
                            let pa = &tile.wet_pigment[i * 4..i * 4 + 4];
                            let fa = &tile.pigment_frac[i * 4..i * 4 + 4];
                            let pb = &tile.wet_pigment[j * 4..j * 4 + 4];
                            let fb = &tile.pigment_frac[j * 4..j * 4 + 4];
                            let mut dwa = 0.0;
                            let mut dwb = 0.0;
                            let mut dpa = [0.0f32; 4];
                            let mut dpb = [0.0f32; 4];
                            edge_transfer(
                                wa, ha, pa, fa, wb, hb, pb, fb, k, &mut dwa, &mut dwb, &mut dpa,
                                &mut dpb,
                            );
                            delta_w[i] += dwa;
                            delta_w[j] += dwb;
                            for ch in 0..4 {
                                delta_p[i * 4 + ch] += dpa[ch];
                                delta_p[j * 4 + ch] += dpb[ch];
                            }
                        }
                    }
                }
            }
        }
        for &(idx, d) in &cross_list {
            delta_w[idx] += d[0];
            for ch in 0..4 {
                delta_p[idx * 4 + ch] += d[1 + ch];
            }
        }

        for ly in y0..y1 {
            let row = ly * TILE_SIZE;
            for lx in x0..x1 {
                let i = row + lx;
                new_w[i] = (tile.water_map[i] + delta_w[i]).max(0.0);
                for ch in 0..4 {
                    let idx = i * 4 + ch;
                    new_p[idx] = (pigment_value(&tile.wet_pigment, &tile.pigment_frac, idx)
                        + delta_p[idx])
                        .max(0.0)
                        .min(255.0);
                }
            }
        }

        // Fringe: pull suspended pigment from interior 4-neighbours into the
        // wet boundary pixels so evaporation leaves a darker backrun edge.
        if fringe_step > 0.0 {
            if let Some(mask) = mask.as_ref() {
                for ly in y0..y1 {
                    let a = ly * TILE_SIZE * 4;
                    let b = a + TILE_SIZE * 4;
                    snap_p[a..b].copy_from_slice(&new_p[a..b]);
                }
                for ly in y0..y1 {
                    let row = ly * TILE_SIZE;
                    for lx in x0..x1 {
                        let i = row + lx;
                        if mask[i] == 0 || new_w[i] <= FRINGE_WET_THRESHOLD {
                            continue;
                        }
                        let mut nbrs = [usize::MAX; 4];
                        let mut n = 0usize;
                        if lx > x0 && mask[i - 1] == 0 {
                            nbrs[n] = i - 1;
                            n += 1;
                        }
                        if lx + 1 < x1 && mask[i + 1] == 0 {
                            nbrs[n] = i + 1;
                            n += 1;
                        }
                        if ly > y0 && mask[i - TILE_SIZE] == 0 {
                            nbrs[n] = i - TILE_SIZE;
                            n += 1;
                        }
                        if ly + 1 < y1 && mask[i + TILE_SIZE] == 0 {
                            nbrs[n] = i + TILE_SIZE;
                            n += 1;
                        }
                        if n == 0 {
                            continue;
                        }
                        let share = fringe_step / n as f32;
                        for &ni in &nbrs[..n] {
                            for ch in 0..4 {
                                let avail = snap_p[ni * 4 + ch];
                                let take = (avail * share).max(0.0);
                                if take > 1e-6 {
                                    new_p[ni * 4 + ch] =
                                        (new_p[ni * 4 + ch] - take).max(0.0);
                                    new_p[i * 4 + ch] =
                                        (new_p[i * 4 + ch] + take).min(255.0);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Evaporation (wet boundary dries 1.8x faster). An exponential
        // film decay keeps the tail stable regardless of diffusion-driven
        // peak height while preserving the 12..25 s absorbency window.
        let mut any_water = false;
        for ly in y0..y1 {
            let row = ly * TILE_SIZE;
            for lx in x0..x1 {
                let i = row + lx;
                let boundary = mask.as_ref().map(|m| m[i] != 0).unwrap_or(false);
                let decay = if boundary {
                    evap_decay_boundary
                } else {
                    evap_decay_normal
                };
                let w = (new_w[i] * decay).clamp(0.0, 1.0);
                new_w[i] = if w > 1e-6 { w } else { 0.0 };
                if w > WATER_PIXEL_THRESHOLD {
                    any_water = true;
                }
            }
        }

        let mut next_bounds = [TILE_SIZE as u16, TILE_SIZE as u16, 0u16, 0u16];
        for ly in y0..y1 {
            let row = ly * TILE_SIZE;
            for lx in x0..x1 {
                let i = row + lx;
                let w = new_w[i];
                tile.water_map[i] = w;
                let mut nonzero = w > 0.0;
                for ch in 0..4 {
                    let idx = i * 4 + ch;
                    let fixed = (new_p[idx].clamp(0.0, 255.0) * 256.0 + 0.5) as u32;
                    let byte = (fixed >> 8).min(255) as u8;
                    let rem = if byte == 255 { 0 } else { (fixed & 0xFF) as u8 };
                    tile.wet_pigment[idx] = byte;
                    tile.pigment_frac[idx] = rem;
                }
                let a = tile.wet_pigment[i * 4 + 3];
                for ch in 0..3 {
                    if tile.wet_pigment[i * 4 + ch] > a {
                        tile.wet_pigment[i * 4 + ch] = a;
                        tile.pigment_frac[i * 4 + ch] = 0;
                    }
                }
                if tile.wet_pigment[i * 4..i * 4 + 4].iter().any(|&b| b != 0)
                    || tile.pigment_frac[i * 4..i * 4 + 4].iter().any(|&b| b != 0)
                {
                    nonzero = true;
                }
                if nonzero {
                    let x = lx as u16;
                    let y = ly as u16;
                    if x < next_bounds[0] {
                        next_bounds[0] = x;
                    }
                    if y < next_bounds[1] {
                        next_bounds[1] = y;
                    }
                    if x + 1 > next_bounds[2] {
                        next_bounds[2] = x + 1;
                    }
                    if y + 1 > next_bounds[3] {
                        next_bounds[3] = y + 1;
                    }
                }
            }
        }
        tile.bounds = next_bounds;
        if !any_water {
            tile.is_evaporated = true;
            evaporated.push(c);
        }
        wc.wet_tiles.insert(c, tile);
        mark(c, &mut changed, &mut changed_set);
    }

    for c in evaporated {
        wc.bake_tile(c);
        mark(c, &mut changed, &mut changed_set);
    }
    wc.active_coords = wc
        .wet_tiles
        .keys()
        .copied()
        .filter(|c| {
            wc.wet_tiles
                .get(c)
                .map(|t| !t.is_evaporated)
                .unwrap_or(false)
        })
        .collect();
    sync_visual_coords(wc, layer_tiles, &changed);
    changed
}

/// Ensures a watercolor layer's dry_tiles mirror its owning Layer tiles.
pub fn prepare_layer_for_wet(wc: &mut WatercolorLayerData, layer: &Layer) {
    if wc.wet_tiles.is_empty() {
        wc.dry_tiles = layer.tiles.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_dry_time_maps_absorbency_to_12_25_seconds() {
        let mut p = WatercolorBrushParams::default();
        p.paper_absorbency = 0.1;
        assert!((natural_dry_seconds(&p) - 12.0).abs() < 0.01);
        p.paper_absorbency = 1.0;
        assert!((natural_dry_seconds(&p) - 25.0).abs() < 0.01);
        let mut mid = WatercolorBrushParams::default();
        mid.paper_absorbency = 0.55;
        let s = natural_dry_seconds(&mid);
        assert!(s >= 12.0 && s <= 25.0);
    }

    #[test]
    fn params_are_clamped_to_spec_ranges() {
        let p = WatercolorBrushParams {
            wetness: 5.0,
            diffusion_speed: -1.0,
            fringe_intensity: 2.0,
            paper_absorbency: 0.0,
            pigment_density: 99.0,
        }
        .sanitized();
        assert_eq!(p.wetness, 1.0);
        assert_eq!(p.diffusion_speed, 0.0);
        assert_eq!(p.fringe_intensity, 1.0);
        assert_eq!(p.paper_absorbency, 0.1);
        assert_eq!(p.pigment_density, 1.0);
    }

    #[test]
    fn glazing_composites_wet_over_dry_premultiplied() {
        let mut dry = vec![100u8, 0, 0, 200];
        let wet = [0u8, 0, 100, 128];
        composite_wet_over_dry(&wet, &mut dry);
        assert!((dry[0] as i32 - 50).abs() <= 1);
        assert_eq!(dry[1], 0);
        assert!(dry[2] >= 100);
        assert!(dry[3] > 200);
    }
}
