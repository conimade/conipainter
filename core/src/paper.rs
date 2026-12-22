//! v0.6 Paper Grain System (FR-601..FR-604).
//!
//! - 15 lazily generated 512x512 single-channel seamless height maps
//! - world-space paper UV mapping shared by the CPU dab rasterizer, the
//!   background relief shader and the live preview/thumbnail renderers
//! - physical ink threshold (\`PaperGrainBrush\` model): light pressure only
//!   catches paper peaks, heavy pressure fills the valleys
//! - custom photo -> grayscale high-pass -> mirror-blended seamless height map
//! - atomic standalone custom-paper cache (project embedding lives in
//!   project_v2 v3)

use crate::brush_preset::BrushId;
use glam::{Mat2, Vec2};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::fs;
use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

pub const PAPER_SIZE: usize = 512;
pub const PAPER_PIXELS: usize = PAPER_SIZE * PAPER_SIZE;
pub const PAPER_CACHE_FILE: &str = "custom_paper_v1.raw";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum PaperId {
    ColdPressWatercolor = 0,
    HotPressWatercolor = 1,
    FineSketchPaper = 2,
    RoughCharcoal = 3,
    LinenCanvas = 4,
    JapaneseWashi = 5,
    CottonRag = 6,
    PastelTooth = 7,
    Parchment = 8,
    SandpaperFine = 9,
    RibbedLaid = 10,
    RecycledKraft = 11,
    CanvasHeavy = 12,
    BristolVellum = 13,
    Stonehenge = 14,
    CustomImported = 100,
}

impl PaperId {
    pub const BUILTIN: [PaperId; 15] = [
        PaperId::ColdPressWatercolor,
        PaperId::HotPressWatercolor,
        PaperId::FineSketchPaper,
        PaperId::RoughCharcoal,
        PaperId::LinenCanvas,
        PaperId::JapaneseWashi,
        PaperId::CottonRag,
        PaperId::PastelTooth,
        PaperId::Parchment,
        PaperId::SandpaperFine,
        PaperId::RibbedLaid,
        PaperId::RecycledKraft,
        PaperId::CanvasHeavy,
        PaperId::BristolVellum,
        PaperId::Stonehenge,
    ];

    pub const ALL: [PaperId; 16] = [
        PaperId::ColdPressWatercolor,
        PaperId::HotPressWatercolor,
        PaperId::FineSketchPaper,
        PaperId::RoughCharcoal,
        PaperId::LinenCanvas,
        PaperId::JapaneseWashi,
        PaperId::CottonRag,
        PaperId::PastelTooth,
        PaperId::Parchment,
        PaperId::SandpaperFine,
        PaperId::RibbedLaid,
        PaperId::RecycledKraft,
        PaperId::CanvasHeavy,
        PaperId::BristolVellum,
        PaperId::Stonehenge,
        PaperId::CustomImported,
    ];

    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(PaperId::ColdPressWatercolor),
            1 => Some(PaperId::HotPressWatercolor),
            2 => Some(PaperId::FineSketchPaper),
            3 => Some(PaperId::RoughCharcoal),
            4 => Some(PaperId::LinenCanvas),
            5 => Some(PaperId::JapaneseWashi),
            6 => Some(PaperId::CottonRag),
            7 => Some(PaperId::PastelTooth),
            8 => Some(PaperId::Parchment),
            9 => Some(PaperId::SandpaperFine),
            10 => Some(PaperId::RibbedLaid),
            11 => Some(PaperId::RecycledKraft),
            12 => Some(PaperId::CanvasHeavy),
            13 => Some(PaperId::BristolVellum),
            14 => Some(PaperId::Stonehenge),
            100 => Some(PaperId::CustomImported),
            _ => None,
        }
    }

    #[inline]
    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn name(self) -> &'static str {
        match self {
            PaperId::ColdPressWatercolor => "冷压水彩纸",
            PaperId::HotPressWatercolor => "热压水彩纸",
            PaperId::FineSketchPaper => "细纹素描纸",
            PaperId::RoughCharcoal => "粗纹炭笔画纸",
            PaperId::LinenCanvas => "亚麻油画布",
            PaperId::JapaneseWashi => "日本和纸",
            PaperId::CottonRag => "纯棉手工纸",
            PaperId::PastelTooth => "粉彩高齿纹纸",
            PaperId::Parchment => "羊皮纸肌理",
            PaperId::SandpaperFine => "细砂纸颗粒",
            PaperId::RibbedLaid => "竖纹卡纸",
            PaperId::RecycledKraft => "再生牛皮纸",
            PaperId::CanvasHeavy => "重磅粗麻布",
            PaperId::BristolVellum => "泛黄布里斯托纸",
            PaperId::Stonehenge => "巨石阵版画纸",
            PaperId::CustomImported => "自定义纸纹",
        }
    }
}

impl Serialize for PaperId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.as_u32())
    }
}

impl<'de> Deserialize<'de> for PaperId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u32::deserialize(deserializer)?;
        Ok(PaperId::from_u32(raw).unwrap_or(PaperId::FineSketchPaper))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaperConfig {
    pub active_paper: PaperId,
    /// Paper scale 0.25..4.0, default 1.0.
    pub scale: f32,
    /// Roughness/contrast 0.10..2.0, default 1.0.
    pub contrast: f32,
    /// Height offset -0.50..0.50, default 0.0.
    pub brightness: f32,
    /// Rotation 0..360 degrees, default 0.
    pub angle_deg: f32,
    /// Invert peaks and valleys.
    pub invert: bool,
    /// Background paper micro-relief (~3% intensity).
    pub show_paper_relief: bool,
}

impl Default for PaperConfig {
    fn default() -> Self {
        Self {
            active_paper: PaperId::FineSketchPaper,
            scale: 1.0,
            contrast: 1.0,
            brightness: 0.0,
            angle_deg: 0.0,
            invert: false,
            show_paper_relief: true,
        }
    }
}

impl PaperConfig {
    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    pub fn sanitize(&mut self) {
        self.scale = finite_clamp(self.scale, 0.25, 4.0, 1.0);
        self.contrast = finite_clamp(self.contrast, 0.1, 2.0, 1.0);
        self.brightness = finite_clamp(self.brightness, -0.5, 0.5, 0.0);
        self.angle_deg = if self.angle_deg.is_finite() {
            self.angle_deg.rem_euclid(360.0)
        } else {
            0.0
        };
    }

    /// Canvas world pixels -> seamless paper UV (FR-603).
    pub fn world_to_paper_uv(&self, canvas_px: Vec2) -> Vec2 {
        let base_tile_px = 512.0 * self.scale.clamp(0.25, 4.0);
        let rot = Mat2::from_angle(-self.angle_deg.to_radians());
        (rot * canvas_px) / base_tile_px
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BrushGrainParams {
    pub grain_enabled: bool,
    /// Pigment penetration 0.0 (peaks only) .. 1.0 (fills valleys).
    pub grain_penetration: f32,
    /// Pressure influence on penetration 0.0 .. 1.0.
    pub pressure_to_grain: f32,
}

impl Default for BrushGrainParams {
    fn default() -> Self {
        Self {
            grain_enabled: false,
            grain_penetration: 0.55,
            pressure_to_grain: 0.6,
        }
    }
}

impl BrushGrainParams {
    pub fn sanitized(mut self) -> Self {
        self.grain_penetration = finite_clamp(self.grain_penetration, 0.0, 1.0, 0.55);
        self.pressure_to_grain = finite_clamp(self.pressure_to_grain, 0.0, 1.0, 0.6);
        self
    }

    pub fn disabled() -> Self {
        Self {
            grain_enabled: false,
            grain_penetration: 0.0,
            pressure_to_grain: 0.0,
        }
    }
}

/// Built-in per-brush defaults (FR-602 linkage): 2B pencil and watercolor wash
/// enable grain at 55% penetration; G-pen keeps pure sharp black ink.
pub fn default_brush_grain(id: BrushId) -> BrushGrainParams {
    match id {
        BrushId::Pencil2B | BrushId::WatercolorWash => BrushGrainParams {
            grain_enabled: true,
            grain_penetration: 0.55,
            pressure_to_grain: 0.65,
        },
        BrushId::GPen => BrushGrainParams {
            grain_enabled: false,
            grain_penetration: 0.0,
            pressure_to_grain: 0.0,
        },
        _ => BrushGrainParams {
            grain_enabled: false,
            grain_penetration: 0.55,
            pressure_to_grain: 0.5,
        },
    }
}

/// Physical ink threshold shared by CPU dabs and the live preview.
#[inline]
pub fn grain_mask(height: f32, pressure: f32, params: &BrushGrainParams) -> f32 {
    if !params.grain_enabled {
        return 1.0;
    }
    let p = if pressure.is_finite() {
        pressure.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let penetration = if params.grain_penetration.is_finite() {
        params.grain_penetration.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let weight = if params.pressure_to_grain.is_finite() {
        params.pressure_to_grain.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let effective = (penetration * (1.0 - weight + weight * p)).clamp(0.02, 1.0);
    let threshold = 1.0 - effective;
    smoothstep(threshold - 0.15, threshold + 0.15, height)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 - edge0 <= 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn finite_clamp(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

pub struct PaperTexture {
    pub pixels: Vec<u8>,
}

impl PaperTexture {
    pub fn from_pixels(pixels: Vec<u8>) -> Option<Arc<Self>> {
        if pixels.len() != PAPER_PIXELS {
            return None;
        }
        Some(Arc::new(Self { pixels }))
    }

    #[inline]
    pub fn height_at_texel(&self, x: usize, y: usize) -> f32 {
        self.pixels[(y & (PAPER_SIZE - 1)) * PAPER_SIZE + (x & (PAPER_SIZE - 1))] as f32 / 255.0
    }

    /// Bilinear repeated sampling in paper UV space.
    #[inline]
    pub fn sample_uv(&self, uv: Vec2) -> f32 {
        let fx = uv.x * PAPER_SIZE as f32;
        let fy = uv.y * PAPER_SIZE as f32;
        let x0 = fx.floor();
        let y0 = fy.floor();
        let tx = fx - x0;
        let ty = fy - y0;
        let ix0 = (x0 as i32).rem_euclid(PAPER_SIZE as i32) as usize;
        let iy0 = (y0 as i32).rem_euclid(PAPER_SIZE as i32) as usize;
        let ix1 = (ix0 + 1) & (PAPER_SIZE - 1);
        let iy1 = (iy0 + 1) & (PAPER_SIZE - 1);
        let h00 = self.height_at_texel(ix0, iy0);
        let h10 = self.height_at_texel(ix1, iy0);
        let h01 = self.height_at_texel(ix0, iy1);
        let h11 = self.height_at_texel(ix1, iy1);
        let top = h00 + (h10 - h00) * tx;
        let bot = h01 + (h11 - h01) * tx;
        top + (bot - top) * ty
    }

    /// Samples height with invert/contrast/brightness applied exactly as the
    /// GPU PaperGrainBrush fragment shader does.
    #[inline]
    pub fn sample_adjusted_uv(&self, uv: Vec2, config: &PaperConfig) -> f32 {
        let mut h = self.sample_uv(uv);
        if config.invert {
            h = 1.0 - h;
        }
        let contrast = if config.contrast.is_finite() {
            config.contrast.clamp(0.1, 2.0)
        } else {
            1.0
        };
        let brightness = if config.brightness.is_finite() {
            config.brightness.clamp(-0.5, 0.5)
        } else {
            0.0
        };
        ((h - 0.5) * contrast + 0.5 + brightness).clamp(0.0, 1.0)
    }
}

/// Cloned per stroke so historical strokes keep the paper snapshot they were
/// painted with; later paper switches never alter already-dried pixels.
#[derive(Clone)]
pub struct PaperStroke {
    pub texture: Arc<PaperTexture>,
    pub config: PaperConfig,
    pub grain: BrushGrainParams,
    cos_a: f32,
    sin_a: f32,
    inv_tile: f32,
}

impl PaperStroke {
    pub fn new(
        texture: Arc<PaperTexture>,
        mut config: PaperConfig,
        mut grain: BrushGrainParams,
    ) -> Self {
        config.sanitize();
        grain = grain.sanitized();
        let rad = -config.angle_deg.to_radians();
        Self {
            texture,
            cos_a: rad.cos(),
            sin_a: rad.sin(),
            inv_tile: 1.0 / (512.0 * config.scale.clamp(0.25, 4.0)),
            config,
            grain,
        }
    }

    #[inline]
    pub fn height_at(&self, canvas_x: f32, canvas_y: f32) -> f32 {
        let rx = canvas_x * self.cos_a - canvas_y * self.sin_a;
        let ry = canvas_x * self.sin_a + canvas_y * self.cos_a;
        let uv = Vec2::new(rx * self.inv_tile, ry * self.inv_tile);
        self.texture.sample_adjusted_uv(uv, &self.config)
    }

    #[inline]
    pub fn grain_mask_at(&self, canvas_x: f32, canvas_y: f32, pressure: f32) -> f32 {
        if !self.grain.grain_enabled {
            return 1.0;
        }
        let h = self.height_at(canvas_x, canvas_y);
        grain_mask(h, pressure, &self.grain)
    }
}

static BUILTIN_CACHE: OnceLock<Mutex<HashMap<u32, Arc<PaperTexture>>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<u32, Arc<PaperTexture>>> {
    BUILTIN_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lazily generates (and caches) one built-in 512x512 GL_R8 height map.
pub fn builtin_texture(id: PaperId) -> Option<Arc<PaperTexture>> {
    if id == PaperId::CustomImported || id.as_u32() > PaperId::Stonehenge.as_u32() {
        return None;
    }
    let key = id.as_u32();
    if let Some(found) = cache().lock().ok().and_then(|m| m.get(&key).cloned()) {
        return Some(found);
    }
    let generated = Arc::new(generate_builtin(id));
    if let Ok(mut map) = cache().lock() {
        map.insert(key, generated.clone());
    }
    Some(generated)
}

/// Resolves the height map for the active paper, falling back to FineSketch if
/// a custom paper is selected before one was imported.
pub fn texture_for(
    paper: PaperId,
    custom: Option<&Arc<PaperTexture>>,
) -> Option<Arc<PaperTexture>> {
    if paper == PaperId::CustomImported {
        if let Some(c) = custom {
            return Some(c.clone());
        }
        return builtin_texture(PaperId::FineSketchPaper);
    }
    builtin_texture(paper)
}

// ---------------------------------------------------------------- procedural height maps

#[inline]
fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d)
        ^ (y as u32).wrapping_mul(0x1656_67b1)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Periodic value noise on a torus defined by integer cell counts.
#[inline]
fn periodic_noise(u: f32, v: f32, cells_x: i32, cells_y: i32, seed: u32) -> f32 {
    let fx = u * cells_x as f32;
    let fy = v * cells_y as f32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let wx0 = x0.rem_euclid(cells_x);
    let wy0 = y0.rem_euclid(cells_y);
    let wx1 = (wx0 + 1).rem_euclid(cells_x);
    let wy1 = (wy0 + 1).rem_euclid(cells_y);
    let a = hash2(wx0, wy0, seed);
    let b = hash2(wx1, wy0, seed);
    let c = hash2(wx0, wy1, seed);
    let d = hash2(wx1, wy1, seed);
    let top = a + (b - a) * sx;
    let bot = c + (d - c) * sx;
    top + (bot - top) * sy
}

fn fbm(u: f32, v: f32, mut cells: i32, octaves: u32, seed: u32, gain: f32) -> f32 {
    let mut amp = 1.0;
    let mut sum = 0.0;
    let mut norm = 0.0;
    for o in 0..octaves {
        let cx = cells.min(256);
        let cy = cells.min(256);
        sum += periodic_noise(u, v, cx, cy, seed.wrapping_add(o * 1013)) * amp;
        norm += amp;
        amp *= gain;
        cells = (cells * 2).min(256);
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

fn fbm_aniso(
    u: f32,
    v: f32,
    cells_x: i32,
    cells_y: i32,
    octaves: u32,
    seed: u32,
    gain: f32,
) -> f32 {
    let mut amp = 1.0;
    let mut sum = 0.0;
    let mut norm = 0.0;
    let mut cx = cells_x;
    let mut cy = cells_y;
    for o in 0..octaves {
        let cxx = cx.min(256).max(1);
        let cyy = cy.min(256).max(1);
        sum += periodic_noise(u, v, cxx, cyy, seed.wrapping_add(o * 977)) * amp;
        norm += amp;
        amp *= gain;
        cx *= 2;
        cy *= 2;
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

#[inline]
fn wave(coord: f32, cycles: i32, phase: f32) -> f32 {
    (coord * cycles as f32 * std::f32::consts::TAU + phase).sin()
}

fn generate_builtin(id: PaperId) -> PaperTexture {
    let mut vals = vec![0f32; PAPER_PIXELS];
    let seed = 0x51A7_0000u32 ^ id.as_u32().wrapping_mul(0x9e37_79b9);
    for y in 0..PAPER_SIZE {
        let v = y as f32 / PAPER_SIZE as f32;
        for x in 0..PAPER_SIZE {
            let u = x as f32 / PAPER_SIZE as f32;
            let val = match id {
                PaperId::ColdPressWatercolor => {
                    let broad = fbm(u, v, 16, 4, seed, 0.55);
                    let bumps = (fbm(u, v, 48, 2, seed ^ 0xAAAA, 0.5) - 0.5).abs();
                    broad * 0.72 + (0.5 - bumps) * 0.28
                }
                PaperId::HotPressWatercolor => {
                    let fine = fbm(u, v, 64, 3, seed, 0.5);
                    let soft = fbm(u, v, 8, 2, seed ^ 0x5555, 0.5);
                    fine * 0.62 + soft * 0.38
                }
                PaperId::FineSketchPaper => {
                    let tooth = periodic_noise(u, v, 180, 180, seed);
                    let micro = periodic_noise(u, v, 96, 96, seed ^ 0x1234);
                    let clump = fbm(u, v, 24, 2, seed ^ 0xBEEF, 0.5);
                    tooth * 0.42 + micro * 0.38 + clump * 0.20
                }
                PaperId::RoughCharcoal => {
                    let chunky = fbm(u, v, 12, 4, seed, 0.62);
                    let ridge = (fbm(u, v, 28, 3, seed ^ 0x7777, 0.55) - 0.5).abs() * 2.0;
                    chunky * 0.58 + (1.0 - ridge) * 0.42
                }
                PaperId::LinenCanvas => {
                    let wx = wave(u, 32, 0.0) * 0.5 + 0.5;
                    let wy = wave(v, 28, 0.0) * 0.5 + 0.5;
                    let weave = wx * 0.45 + wy * 0.45 + (wx * wy) * 0.10;
                    let thread = fbm_aniso(u, v, 64, 6, 3, seed, 0.55) * 0.32
                        + fbm_aniso(u, v, 6, 64, 2, seed ^ 0xCAFE, 0.55) * 0.22;
                    weave * 0.50 + thread * 0.50
                }
                PaperId::JapaneseWashi => {
                    let long_x = fbm_aniso(u, v, 3, 72, 3, seed, 0.58);
                    let long_y = fbm_aniso(u, v, 72, 3, 3, seed ^ 0x1357, 0.58);
                    let cloud = fbm(u, v, 10, 3, seed ^ 0x2468, 0.5);
                    let fibers = long_x * 0.55 + long_y * 0.45;
                    (fibers * 0.7 + cloud * 0.3).clamp(0.0, 1.0)
                }
                PaperId::CottonRag => {
                    let mottled = fbm(u, v, 14, 4, seed, 0.52);
                    let fiber = fbm_aniso(u, v, 40, 40, 2, seed ^ 0x4444, 0.55);
                    mottled * 0.68 + fiber * 0.32
                }
                PaperId::PastelTooth => {
                    let tooth = periodic_noise(u, v, 140, 140, seed);
                    let chunks = periodic_noise(u, v, 70, 70, seed ^ 0x9876);
                    let swell = fbm(u, v, 20, 2, seed ^ 0x1111, 0.5);
                    let grit = if tooth > 0.52 { 0.72 + tooth * 0.28 } else { tooth * 0.85 };
                    grit * 0.55 + chunks * 0.30 + swell * 0.15
                }
                PaperId::Parchment => {
                    let clouds = fbm(u, v, 6, 4, seed, 0.55);
                    let creases = (fbm(u, v, 14, 3, seed ^ 0x3141, 0.6) - 0.5).abs() * 2.0;
                    let pores = periodic_noise(u, v, 80, 80, seed ^ 0x2718);
                    clouds * 0.52 + (1.0 - creases) * 0.30 + pores * 0.18
                }
                PaperId::SandpaperFine => {
                    let grit = periodic_noise(u, v, 200, 200, seed);
                    let grain = periodic_noise(u, v, 110, 110, seed ^ 0x1122);
                    let low = fbm(u, v, 18, 2, seed ^ 0x3344, 0.5);
                    grit * 0.55 + grain * 0.30 + low * 0.15
                }
                PaperId::RibbedLaid => {
                    let ribs = wave(u, 64, 0.0) * 0.5 + 0.5;
                    let chains = wave(v, 8, 0.0) * 0.5 + 0.5;
                    let base = fbm(u, v, 20, 3, seed, 0.5);
                    base * 0.35 + ribs * 0.45 + chains * 0.20
                }
                PaperId::RecycledKraft => {
                    let pulp = fbm(u, v, 16, 4, seed, 0.58);
                    let speck = periodic_noise(u, v, 150, 150, seed ^ 0x7777);
                    let fibers = fbm_aniso(u, v, 5, 60, 2, seed ^ 0x8888, 0.55);
                    let fleck = if speck > 0.86 { 0.15 } else { 1.0 };
                    (pulp * 0.55 + fibers * 0.30 + speck * 0.15) * fleck
                }
                PaperId::CanvasHeavy => {
                    let wx = wave(u, 22, 0.0) * 0.5 + 0.5;
                    let wy = wave(v, 20, 0.7) * 0.5 + 0.5;
                    let weave = (wx * wy) * 0.55 + wx * 0.25 + wy * 0.20;
                    let uneven = fbm(u, v, 10, 3, seed, 0.55);
                    weave * 0.62 + uneven * 0.38
                }
                PaperId::BristolVellum => {
                    let fine = periodic_noise(u, v, 128, 128, seed);
                    let ultra = periodic_noise(u, v, 210, 210, seed ^ 0x9999);
                    let soft = fbm(u, v, 12, 2, seed ^ 0xABCD, 0.5);
                    fine * 0.40 + ultra * 0.32 + soft * 0.28
                }
                PaperId::Stonehenge => {
                    let mottled = fbm(u, v, 10, 4, seed, 0.55);
                    let tooth = periodic_noise(u, v, 96, 96, seed ^ 0x5555);
                    let fine = periodic_noise(u, v, 180, 180, seed ^ 0x6666);
                    mottled * 0.50 + tooth * 0.32 + fine * 0.18
                }
                PaperId::CustomImported => 0.5,
            };
            vals[y * PAPER_SIZE + x] = val;
        }
    }
    PaperTexture {
        pixels: normalize_to_u8(&vals),
    }
}

fn normalize_to_u8(vals: &[f32]) -> Vec<u8> {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in vals {
        if v < lo { lo = v; }
        if v > hi { hi = v; }
    }
    let span = (hi - lo).max(1e-5);
    let mut out = Vec::with_capacity(vals.len());
    for &v in vals {
        let t = ((v - lo) / span).clamp(0.0, 1.0);
        out.push((t * 255.0 + 0.5) as u8);
    }
    out
}

// ---------------------------------------------------------------- custom paper import

/// Decodes a PNG photo, center-crops to 1:1, downsamples to 512x512 grayscale,
/// removes uneven lighting with a high-pass filter and mirror-blends the
/// borders into a seamless repeated height map.
pub fn generate_custom_paper_from_png(path: &Path) -> Result<Arc<PaperTexture>, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开图片失败: {}", e))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("解析图片失败: {}", e))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码图片失败: {}", e))?;
    let width = info.width as usize;
    let height = info.height as usize;
    if width == 0 || height == 0 || width > 16000 || height > 16000 {
        return Err("图片尺寸非法".to_string());
    }
    let color = info.color_type;
    let bpp = match color {
        png::ColorType::Grayscale => 1usize,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err("不支持的图片格式".to_string()),
    };
    let data = &buf[..width * height * bpp];
    let mut luma = vec![0u8; width * height];
    for i in 0..width * height {
        luma[i] = match color {
            png::ColorType::Grayscale => data[i],
            png::ColorType::GrayscaleAlpha => data[i * 2],
            png::ColorType::Rgb => {
                let r = data[i * 3] as u32;
                let g = data[i * 3 + 1] as u32;
                let b = data[i * 3 + 2] as u32;
                ((r * 77 + g * 150 + b * 29) >> 8) as u8
            }
            png::ColorType::Rgba => {
                let r = data[i * 4] as u32;
                let g = data[i * 4 + 1] as u32;
                let b = data[i * 4 + 2] as u32;
                ((r * 77 + g * 150 + b * 29) >> 8) as u8
            }
            _ => 0,
        };
    }
    generate_custom_paper_from_luma(&luma, width, height)
}

pub fn generate_custom_paper_from_luma(
    luma: &[u8],
    width: usize,
    height: usize,
) -> Result<Arc<PaperTexture>, String> {
    if width == 0 || height == 0 || luma.len() < width * height {
        return Err("灰度数据长度非法".to_string());
    }
    let base = downsample_to_512_centered_crop(luma, width, height);
    let blurred = box_blur(&base, PAPER_SIZE, PAPER_SIZE, 32);
    let mut residual = vec![0f32; PAPER_PIXELS];
    let mut sum_sq = 0f32;
    for i in 0..PAPER_PIXELS {
        let d = base[i] - blurred[i];
        residual[i] = d;
        sum_sq += d * d;
    }
    let std = (sum_sq / PAPER_PIXELS as f32).sqrt();
    // Amplify the high-pass residual so subtle paper photos become a usable
    // 0..1 height map; cap gain so near-flat images stay calm.
    let gain = if std > 1e-4 {
        (0.20 / std).clamp(1.0, 12.0)
    } else {
        1.0
    };
    let mut hp = vec![0f32; PAPER_PIXELS];
    for i in 0..PAPER_PIXELS {
        hp[i] = (0.5 + residual[i] * gain).clamp(0.0, 1.0);
    }
    // Seamless 64px mirror-gradient blend: build a 1024x1024 mirrored tile
    // (continuous across both seams) then area-average down to 512x512.
    const W: usize = PAPER_SIZE;
    const M: usize = W * 2;
    let mut mirror = vec![0f32; M * M];
    for y in 0..M {
        let sy = if y < W { y } else { 2 * W - 1 - y };
        for x in 0..M {
            let sx = if x < W { x } else { 2 * W - 1 - x };
            mirror[y * M + x] = hp[sy * W + sx];
        }
    }
    let mut seamless = vec![0f32; PAPER_PIXELS];
    for y in 0..W {
        for x in 0..W {
            let a = mirror[(y * 2) * M + (x * 2)];
            let b = mirror[(y * 2) * M + (x * 2 + 1)];
            let c = mirror[(y * 2 + 1) * M + (x * 2)];
            let d = mirror[(y * 2 + 1) * M + (x * 2 + 1)];
            seamless[y * W + x] = (a + b + c + d) * 0.25;
        }
    }
    // Soft 64px border ease towards the wrapped neighborhood removes any
    // residual seam from the source photo itself.
    let ease = 64usize;
    let eased = border_crossfade(&seamless, W, ease);
    Ok(Arc::new(PaperTexture {
        pixels: normalize_to_u8(&eased),
    }))
}

fn border_crossfade(src: &[f32], w: usize, band: usize) -> Vec<f32> {
    let h = w;
    let mut out = src.to_vec();
    let band = band.min(w / 2);
    if band == 0 || band == w {
        return out;
    }
    // Symmetric crossfade: at the seam (i == 0) both sides converge to the
    // same average so wrapped sampling is continuous; the blend decays
    // smoothly back to the original texels across the 64px band.
    for y in 0..h {
        let row = y * w;
        for i in 0..band {
            let t = (i as f32 + 1.0) / (band as f32 + 1.0);
            let left = row + i;
            let right = row + (w - 1 - i);
            let avg = 0.5 * (src[left] + src[right]);
            out[left] = avg + (src[left] - avg) * t;
            out[right] = avg + (src[right] - avg) * t;
        }
    }
    let after_h = out;
    let mut out = after_h.clone();
    for x in 0..w {
        for i in 0..band {
            let t = (i as f32 + 1.0) / (band as f32 + 1.0);
            let top = i * w + x;
            let bottom = (h - 1 - i) * w + x;
            let avg = 0.5 * (after_h[top] + after_h[bottom]);
            out[top] = avg + (after_h[top] - avg) * t;
            out[bottom] = avg + (after_h[bottom] - avg) * t;
        }
    }
    out
}

fn downsample_to_512_centered_crop(luma: &[u8], width: usize, height: usize) -> Vec<f32> {
    // Center crop to square so imported paper is never stretched.
    let crop = width.min(height);
    let ox = (width - crop) / 2;
    let oy = (height - crop) / 2;
    let mut out = vec![0f32; PAPER_PIXELS];
    if crop >= PAPER_SIZE {
        // 2x2 tap box filter inside each destination cell: keeps fine grain
        // (anti-aliased) while staying fast for 4000x3000 phone photos.
        for y in 0..PAPER_SIZE {
            let sy0 = oy + y * crop / PAPER_SIZE;
            let sy1 = (oy + (y + 1) * crop / PAPER_SIZE).max(sy0 + 1).min(oy + crop);
            let sy_a = sy0;
            let sy_b = sy1 - 1;
            for x in 0..PAPER_SIZE {
                let sx0 = ox + x * crop / PAPER_SIZE;
                let sx1 = (ox + (x + 1) * crop / PAPER_SIZE).max(sx0 + 1).min(ox + crop);
                let sx_a = sx0;
                let sx_b = sx1 - 1;
                let sum = luma[sy_a * width + sx_a] as u32
                    + luma[sy_a * width + sx_b] as u32
                    + luma[sy_b * width + sx_a] as u32
                    + luma[sy_b * width + sx_b] as u32;
                out[y * PAPER_SIZE + x] = sum as f32 / (4.0 * 255.0);
            }
        }
    } else {
        for y in 0..PAPER_SIZE {
            let fy = oy as f32 + (y as f32 + 0.5) * crop as f32 / PAPER_SIZE as f32 - 0.5;
            let y0 = fy.floor() as i32;
            let ty = fy - y0 as f32;
            let yy0 = y0.clamp(oy as i32, (oy + crop - 1) as i32) as usize;
            let yy1 = (y0 + 1).clamp(oy as i32, (oy + crop - 1) as i32) as usize;
            for x in 0..PAPER_SIZE {
                let fx = ox as f32 + (x as f32 + 0.5) * crop as f32 / PAPER_SIZE as f32 - 0.5;
                let x0 = fx.floor() as i32;
                let tx = fx - x0 as f32;
                let xx0 = x0.clamp(ox as i32, (ox + crop - 1) as i32) as usize;
                let xx1 = (x0 + 1).clamp(ox as i32, (ox + crop - 1) as i32) as usize;
                let a = luma[yy0 * width + xx0] as f32;
                let b = luma[yy0 * width + xx1] as f32;
                let c = luma[yy1 * width + xx0] as f32;
                let d = luma[yy1 * width + xx1] as f32;
                let top = a + (b - a) * tx;
                let bot = c + (d - c) * tx;
                out[y * PAPER_SIZE + x] = (top + (bot - top) * ty) / 255.0;
            }
        }
    }
    out
}

fn box_blur(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    // Sliding-window separable box blur: O(w*h) regardless of radius so a
    // 4000x3000 photo import stays well under the 400ms generation budget.
    let mut tmp = vec![0f32; w * h];
    let mut out = vec![0f32; w * h];
    let win = (radius * 2 + 1) as f32;
    let r = radius as i32;
    let wl = w as i32;
    let hl = h as i32;
    for y in 0..h {
        let row = y * w;
        let mut sum = 0f32;
        for k in -r..=r {
            let sx = k.clamp(0, wl - 1) as usize;
            sum += src[row + sx];
        }
        tmp[row] = sum / win;
        for x in 1..w {
            let out_idx = (x as i32 - 1 - r).clamp(0, wl - 1) as usize;
            let in_idx = (x as i32 + r).clamp(0, wl - 1) as usize;
            sum += src[row + in_idx] - src[row + out_idx];
            tmp[row + x] = sum / win;
        }
    }
    for x in 0..w {
        let mut sum = 0f32;
        for k in -r..=r {
            let sy = k.clamp(0, hl - 1) as usize;
            sum += tmp[sy * w + x];
        }
        out[x] = sum / win;
        for y in 1..h {
            let out_idx = (y as i32 - 1 - r).clamp(0, hl - 1) as usize;
            let in_idx = (y as i32 + r).clamp(0, hl - 1) as usize;
            sum += tmp[in_idx * w + x] - tmp[out_idx * w + x];
            out[y * w + x] = sum / win;
        }
    }
    out
}

// ---------------------------------------------------------------- standalone cache

pub fn save_custom_paper_cache_atomic(dir: &Path, texture: &PaperTexture) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let path = dir.join(PAPER_CACHE_FILE);
    let tmp = dir.join(format!("{}.tmp", PAPER_CACHE_FILE));
    {
        let Ok(mut f) = fs::File::create(&tmp) else { return false };
        if f.write_all(&texture.pixels).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        if f.sync_all().is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
    }
    if let Err(first) = fs::rename(&tmp, &path) {
        #[cfg(target_os = "windows")]
        {
            if path.exists() {
                let _ = fs::remove_file(&path);
                if fs::rename(&tmp, &path).is_ok() {
                    return true;
                }
            }
        }
        let _ = first;
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

pub fn load_custom_paper_cache(dir: &Path) -> Option<Arc<PaperTexture>> {
    let path = dir.join(PAPER_CACHE_FILE);
    let mut f = fs::File::open(path).ok()?;
    let mut pixels = vec![0u8; PAPER_PIXELS];
    f.read_exact(&mut pixels).ok()?;
    PaperTexture::from_pixels(pixels)
}

// ---------------------------------------------------------------- thumbnails & preview

/// Grayscale relief thumbnail for the paper library grid.
pub fn render_paper_thumbnail(
    paper: PaperId,
    custom: Option<&Arc<PaperTexture>>,
    size_px: u32,
) -> Vec<u32> {
    let size = size_px.clamp(16, 128) as usize;
    let Some(tex) = texture_for(paper, custom) else {
        return Vec::new();
    };
    let config = PaperConfig {
        active_paper: paper,
        ..PaperConfig::default()
    };
    let mut out = vec![0u32; size * size];
    for y in 0..size {
        let v = (y as f32 + 0.5) / size as f32;
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            // Show two paper tiles across the thumbnail so the repeat reads.
            let uv = Vec2::new(u * 2.0, v * 2.0);
            let h = tex.sample_adjusted_uv(uv, &config);
            let hx = tex.sample_adjusted_uv(uv + Vec2::new(1.0 / 512.0, 0.0), &config);
            let hy = tex.sample_adjusted_uv(uv + Vec2::new(0.0, 1.0 / 512.0), &config);
            let relief = (h - hx) * 0.6 + (h - hy) * 0.6;
            let shade = (0.18 + 0.74 * h + relief * 0.5).clamp(0.0, 1.0);
            let r = (255.0 * (shade * 0.98 + 0.02)) as u32;
            let g = (255.0 * (shade * 0.96 + 0.02)) as u32;
            let b = (255.0 * (shade * 0.90 + 0.02)) as u32;
            out[y * size + x] =
                0xFF00_0000 | (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
        }
    }
    out
}

/// 120dp-wide live macro preview: three horizontal strokes at 25%, 55%, 90%
/// pressure rendered through the same physical paper grain threshold as the
/// real brush rasterizer.
pub fn render_paper_preview(
    config: &PaperConfig,
    texture: &PaperTexture,
    grain: &BrushGrainParams,
    width_px: u32,
    height_px: u32,
) -> Vec<u32> {
    let w = width_px.clamp(64, 1024) as usize;
    let h = height_px.clamp(48, 512) as usize;
    let mut cfg = *config;
    cfg.sanitize();
    let grain = grain.sanitized();
    let mut out = vec![0u32; w * h];
    let base_rgb = [0.957f32, 0.941, 0.910];

    // Paper background with subtle micro-relief shading.
    for y in 0..h {
        for x in 0..w {
            let cx = x as f32 + 0.5;
            let cy = y as f32 + 0.5;
            let uv = cfg.world_to_paper_uv(Vec2::new(cx, cy));
            let h0 = texture.sample_adjusted_uv(uv, &cfg);
            let hx = texture.sample_adjusted_uv(
                cfg.world_to_paper_uv(Vec2::new(cx + 1.0, cy)),
                &cfg,
            );
            let hy = texture.sample_adjusted_uv(
                cfg.world_to_paper_uv(Vec2::new(cx, cy + 1.0)),
                &cfg,
            );
            let relief = if cfg.show_paper_relief {
                1.0 + 0.03 * ((h0 - hx) + (h0 - hy))
            } else {
                1.0
            };
            let r = (base_rgb[0] * relief * 0.99 + 0.01).clamp(0.0, 1.0);
            let g = (base_rgb[1] * relief * 0.99 + 0.01).clamp(0.0, 1.0);
            let b = (base_rgb[2] * relief * 0.99 + 0.01).clamp(0.0, 1.0);
            out[y * w + x] = pack_argb((r * 255.0) as u32, (g * 255.0) as u32, (b * 255.0) as u32);
        }
    }

    let pressures = [0.25f32, 0.55, 0.90];
    let radius_base = (h as f32 * 0.062).clamp(2.2, 9.0);
    let x0 = w as f32 * 0.09;
    let x1 = w as f32 * 0.91;
    let ink = [0.118f32, 0.118, 0.141];
    for (idx, &pressure) in pressures.iter().enumerate() {
        let cy = h as f32 * (0.22 + idx as f32 * 0.28);
        let radius = radius_base * (0.58 + 0.42 * pressure);
        let outer = radius + 1.0;
        let y_min = ((cy - outer).floor() as i32).max(0) as usize;
        let y_max = ((cy + outer).ceil() as i32).min(h as i32) as usize;
        for y in y_min..y_max {
            let dy = y as f32 + 0.5 - cy;
            if dy.abs() > outer {
                continue;
            }
            for x in 0..w {
                let px = x as f32 + 0.5;
                let dx = if px < x0 {
                    x0 - px
                } else if px > x1 {
                    px - x1
                } else {
                    0.0
                };
                let dist = (dx * dx + dy * dy).sqrt();
                if dist >= outer {
                    continue;
                }
                // Soft pressure-shaped pencil/wash dab profile.
                let edge = radius * 0.82;
                let mut coverage = if dist <= edge {
                    1.0
                } else {
                    ((outer - dist) / (outer - edge).max(1e-4)).clamp(0.0, 1.0)
                };
                if coverage <= 0.0 {
                    continue;
                }
                // Slightly irregular pressure taper toward stroke ends.
                let end_fade = ((px - x0).max(0.0) / (radius * 2.0))
                    .min((x1 - px).max(0.0) / (radius * 2.0))
                    .clamp(0.0, 1.0);
                coverage *= 0.35 + 0.65 * end_fade;
                if grain.grain_enabled {
                    let uv = cfg.world_to_paper_uv(Vec2::new(px, y as f32 + 0.5));
                    let height = texture.sample_adjusted_uv(uv, &cfg);
                    coverage *= grain_mask(height, pressure, &grain);
                }
                if coverage <= 0.002 {
                    continue;
                }
                let alpha = (coverage * (0.55 + 0.40 * pressure) * 0.92).clamp(0.0, 0.95);
                let di = y * w + x;
                let bg = out[di];
                let br = ((bg >> 16) & 0xFF) as f32 / 255.0;
                let bgc = ((bg >> 8) & 0xFF) as f32 / 255.0;
                let bb = (bg & 0xFF) as f32 / 255.0;
                let r = ink[0] * alpha + br * (1.0 - alpha);
                let g = ink[1] * alpha + bgc * (1.0 - alpha);
                let b = ink[2] * alpha + bb * (1.0 - alpha);
                out[di] = pack_argb(
                    (r * 255.0) as u32,
                    (g * 255.0) as u32,
                    (b * 255.0) as u32,
                );
            }
        }
    }
    out
}

#[inline]
fn pack_argb(r: u32, g: u32, b: u32) -> u32 {
    0xFF00_0000 | ((r.min(255)) << 16) | ((g.min(255)) << 8) | b.min(255)
}
