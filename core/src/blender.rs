//! v0.8 Pigment Pickup & Blending engine (FR-801..FR-803).
//!
//! Implements the Corel Painter style blender model:
//! - 6 classic blender presets
//! - per-stroke BrushReservoir pigment carry state
//! - premultiplied cross-tile bilinear region sampling (works across 256x256
//!   tile boundaries and clamps at canvas edges to avoid dark edge halos)
//! - lossless multi-layer sampling via a frozen visible-layer snapshot pool

use crate::brush_studio::{BrushDescriptor, DynamicMapping};
use crate::layer::{argb_to_rgba, BlendMode, Layer};
use crate::tile::{TileCoord, TileData, TILE_SIZE, TILE_SIZE_I32};
use glam::Vec4;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// Six Corel Painter style blenders. Numeric values are part of the JNI
/// contract and must stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BlenderPresetId {
    JustAddWater = 0,
    SoftBlender = 1,
    BristleBlender = 2,
    GrainyBlender = 3,
    PaletteKnife = 4,
    SmudgeFinger = 5,
}

impl BlenderPresetId {
    pub const ALL: [BlenderPresetId; 6] = [
        BlenderPresetId::JustAddWater,
        BlenderPresetId::SoftBlender,
        BlenderPresetId::BristleBlender,
        BlenderPresetId::GrainyBlender,
        BlenderPresetId::PaletteKnife,
        BlenderPresetId::SmudgeFinger,
    ];

    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(BlenderPresetId::JustAddWater),
            1 => Some(BlenderPresetId::SoftBlender),
            2 => Some(BlenderPresetId::BristleBlender),
            3 => Some(BlenderPresetId::GrainyBlender),
            4 => Some(BlenderPresetId::PaletteKnife),
            5 => Some(BlenderPresetId::SmudgeFinger),
            _ => None,
        }
    }

    #[inline]
    pub fn as_u32(self) -> u32 {
        self as u32
    }

    pub fn name(self) -> &'static str {
        match self {
            BlenderPresetId::JustAddWater => "只加水",
            BlenderPresetId::SoftBlender => "柔和涂抹",
            BlenderPresetId::BristleBlender => "粗毛刷推色",
            BlenderPresetId::GrainyBlender => "颗粒融合",
            BlenderPresetId::PaletteKnife => "刮刀涂抹",
            BlenderPresetId::SmudgeFinger => "手指晕染",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            BlenderPresetId::JustAddWater => "柔和扩散融合，不破坏颗粒",
            BlenderPresetId::SoftBlender => "丝滑空气感过渡，适合皮肤与天空",
            BlenderPresetId::BristleBlender => "带硬毛刷丝纹理的方向性推色",
            BlenderPresetId::GrainyBlender => "保留并强化纸张纤维的干擦混色",
            BlenderPresetId::PaletteKnife => "高拖尾长距离刮擦，锐利边缘",
            BlenderPresetId::SmudgeFinger => "高粘滞度短距离指腹揉擦",
        }
    }

    pub fn params(self) -> BrushBlendParams {
        match self {
            BlenderPresetId::JustAddWater => BrushBlendParams {
                resaturation: 0.0,
                bleed: 0.55,
                pickup_drag: 0.92,
                sample_all_layers: false,
            },
            BlenderPresetId::SoftBlender => BrushBlendParams {
                resaturation: 0.0,
                bleed: 0.75,
                pickup_drag: 0.90,
                sample_all_layers: false,
            },
            BlenderPresetId::BristleBlender => BrushBlendParams {
                resaturation: 0.02,
                bleed: 0.62,
                pickup_drag: 0.80,
                sample_all_layers: false,
            },
            BlenderPresetId::GrainyBlender => BrushBlendParams {
                resaturation: 0.0,
                bleed: 0.50,
                pickup_drag: 0.86,
                sample_all_layers: false,
            },
            BlenderPresetId::PaletteKnife => BrushBlendParams {
                resaturation: 0.0,
                bleed: 0.68,
                pickup_drag: 0.95,
                sample_all_layers: false,
            },
            BlenderPresetId::SmudgeFinger => BrushBlendParams {
                resaturation: 0.0,
                bleed: 0.85,
                pickup_drag: 0.75,
                sample_all_layers: false,
            },
        }
    }

    pub fn default_size(self) -> f32 {
        match self {
            BlenderPresetId::JustAddWater => 56.0,
            BlenderPresetId::SoftBlender => 64.0,
            BlenderPresetId::BristleBlender => 48.0,
            BlenderPresetId::GrainyBlender => 52.0,
            BlenderPresetId::PaletteKnife => 40.0,
            BlenderPresetId::SmudgeFinger => 72.0,
        }
    }
}

/// Physical mixing parameters attached to every brush descriptor. Missing
/// fields in older v0.7 brush_library.json files fall back to Default.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushBlendParams {
    /// 0.0 = pure smudge (no fresh pigment) .. 1.0 = regular opaque brush.
    pub resaturation: f32,
    /// 0.0 = never pick up canvas .. 1.0 = blend strongly with canvas.
    pub bleed: f32,
    /// Trail length / pigment retention (0.50 .. 0.99).
    pub pickup_drag: f32,
    /// Sample the frozen visible-layer composite instead of only the active layer.
    pub sample_all_layers: bool,
}

impl Default for BrushBlendParams {
    fn default() -> Self {
        Self {
            resaturation: 0.35,
            bleed: 0.70,
            pickup_drag: 0.85,
            sample_all_layers: false,
        }
    }
}

impl BrushBlendParams {
    pub fn sanitize(&mut self) {
        self.resaturation = finite_or(self.resaturation, 0.35).clamp(0.0, 1.0);
        self.bleed = finite_or(self.bleed, 0.70).clamp(0.0, 1.0);
        self.pickup_drag = finite_or(self.pickup_drag, 0.85).clamp(0.50, 0.99);
    }

    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Premultiplied RGBA pigment mixing that preserves hue when alpha differs
/// (avoids the dark halos produced by naive component-wise lerp on premul).
pub fn mix_premul(a: Vec4, b: Vec4, t: f32) -> Vec4 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    // Linear interpolation in premultiplied space is the physically stable
    // blend: transparent pixels contribute zero pigment and never darken the
    // carried colour (no black halos).
    a * (1.0 - t) + b * t
}

#[inline]
pub fn premul_from_argb(argb: u32) -> Vec4 {
    let [r, g, b, a] = argb_to_rgba(argb);
    let af = a as f32 / 255.0;
    Vec4::new(
        (r as f32 / 255.0) * af,
        (g as f32 / 255.0) * af,
        (b as f32 / 255.0) * af,
        af,
    )
}

/// Runtime pigment reservoir carried by the brush tip along one stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushReservoir {
    /// Current carried pigment in premultiplied RGBA.
    pub carried_color: Vec4,
    /// Artist-selected foreground colour in premultiplied RGBA.
    pub primary_color: Vec4,
    pub is_initialized: bool,
}

impl BrushReservoir {
    pub fn new(primary_premul: Vec4) -> Self {
        let mut r = Self {
            carried_color: primary_premul,
            primary_color: primary_premul,
            is_initialized: false,
        };
        r.reset(primary_premul);
        r
    }

    pub fn reset(&mut self, primary_premul: Vec4) {
        self.primary_color = primary_premul;
        self.carried_color = primary_premul;
        self.is_initialized = false;
    }

    /// Advances the reservoir by one dab. `canvas_picked` is the averaged
    /// colour under the dab. Mirrors the v0.8 specification equation while
    /// using premultiplied-safe mixing.
    pub fn step_mix(
        &mut self,
        canvas_picked: Vec4,
        params: &BrushBlendParams,
        pressure: f32,
    ) -> Vec4 {
        self.step_mix_with_strength(canvas_picked, params, pressure, 1.0)
    }

    pub fn step_mix_with_strength(
        &mut self,
        canvas_picked: Vec4,
        params: &BrushBlendParams,
        pressure: f32,
        strength: f32,
    ) -> Vec4 {
        let params = params.sanitized();
        let pressure = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if !self.is_initialized {
            if params.resaturation <= 0.001 {
                self.carried_color = canvas_picked;
            } else {
                self.carried_color =
                    mix_premul(self.primary_color, canvas_picked, params.bleed * 0.5);
            }
            self.is_initialized = true;
            return self.carried_color;
        }
        // Higher pickup_drag retains the carried pigment longer, producing a
        // longer smeared trail. Strength scales single-step fusion intensity.
        let drag_retention = 1.0 - (params.pickup_drag - 0.5) * 0.6;
        let strength_scale = 0.35 + 0.65 * strength;
        let effective_bleed =
            (params.bleed * drag_retention * strength_scale * (0.4 + 0.6 * pressure))
                .clamp(0.0, 0.98);
        let mixed_with_canvas = mix_premul(self.carried_color, canvas_picked, effective_bleed);
        self.carried_color = mix_premul(mixed_with_canvas, self.primary_color, params.resaturation);
        self.carried_color
    }
}

// ---------------------------------------------------------------------------
// Cross-tile sampling
// ---------------------------------------------------------------------------

#[inline]
fn clamp_pixel(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    (x.clamp(0, w - 1), y.clamp(0, h - 1))
}

#[inline]
fn tile_premul(
    tiles: &HashMap<TileCoord, Arc<TileData>>,
    px: i32,
    py: i32,
    w: i32,
    h: i32,
) -> Vec4 {
    let (px, py) = clamp_pixel(px, py, w, h);
    let coord = TileCoord::new(px.div_euclid(TILE_SIZE_I32), py.div_euclid(TILE_SIZE_I32));
    let Some(arc) = tiles.get(&coord) else {
        return Vec4::ZERO;
    };
    let lx = px.rem_euclid(TILE_SIZE_I32) as usize;
    let ly = py.rem_euclid(TILE_SIZE_I32) as usize;
    let off = TileData::pixel_offset(lx, ly);
    Vec4::new(
        arc.pixels[off] as f32 / 255.0,
        arc.pixels[off + 1] as f32 / 255.0,
        arc.pixels[off + 2] as f32 / 255.0,
        arc.pixels[off + 3] as f32 / 255.0,
    )
}

/// Bilinear sample from a sparse tile map. Because every corner is resolved
/// independently through `tile_premul`, sampling is seamless across 256x256
/// tile boundaries. Coordinates clamp to the canvas edge, so dragging a
/// blender outside the canvas never mixes transparent black into the edge.
pub fn sample_tiles_bilinear(
    tiles: &HashMap<TileCoord, Arc<TileData>>,
    x: f32,
    y: f32,
    w: i32,
    h: i32,
) -> Vec4 {
    if w <= 0 || h <= 0 {
        return Vec4::ZERO;
    }
    let fx = (x - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (y - 0.5).clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let c00 = tile_premul(tiles, x0, y0, w, h);
    let c10 = tile_premul(tiles, x1, y0, w, h);
    let c01 = tile_premul(tiles, x0, y1, w, h);
    let c11 = tile_premul(tiles, x1, y1, w, h);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Samples the average premultiplied colour inside a circular region using a
/// deterministic grid. Tile lookups happen per sample, so regions straddling
/// multiple tiles are handled naturally.
pub fn sample_layer_region(
    tiles: &HashMap<TileCoord, Arc<TileData>>,
    cx: f32,
    cy: f32,
    radius: f32,
    w: i32,
    h: i32,
) -> Vec4 {
    if w <= 0 || h <= 0 {
        return Vec4::ZERO;
    }
    let r = if radius.is_finite() {
        radius.max(1.0)
    } else {
        1.0
    };
    if r <= 1.5 {
        return sample_tiles_bilinear(tiles, cx, cy, w, h);
    }
    let n = ((r.sqrt() * 1.5).round() as i32).clamp(2, 7);
    let mut acc = Vec4::ZERO;
    let mut count = 0.0f32;
    for iy in 0..n {
        for ix in 0..n {
            let ox = ((ix as f32 + 0.5) / n as f32 * 2.0 - 1.0) * r;
            let oy = ((iy as f32 + 0.5) / n as f32 * 2.0 - 1.0) * r;
            if ox * ox + oy * oy > r * r {
                continue;
            }
            acc += sample_tiles_bilinear(tiles, cx + ox, cy + oy, w, h);
            count += 1.0;
        }
    }
    if count > 0.0 {
        acc / count
    } else {
        sample_tiles_bilinear(tiles, cx, cy, w, h)
    }
}

#[derive(Clone)]
struct FrozenLayer {
    opacity: f32,
    blend_mode: BlendMode,
    tiles: HashMap<TileCoord, Arc<TileData>>,
}

/// Read-only composite snapshot pool used when `sample_all_layers` is on.
/// Layer tiles are frozen by cloning Arc handles at stroke start (zero-copy);
/// composite tiles are built lazily and cached for the duration of the stroke.
pub struct SampleAllLayersCache {
    width: u32,
    height: u32,
    background: [f32; 4],
    layers: Vec<FrozenLayer>,
    composite: RefCell<HashMap<TileCoord, Arc<Vec<u8>>>>,
}

impl SampleAllLayersCache {
    pub fn capture(layers: &[Layer], width: u32, height: u32) -> Self {
        let mut background = [0.0f32; 4];
        if let Some(bg) = layers.iter().find(|l| l.is_background) {
            if bg.is_visible && bg.opacity > 0.0 {
                let [r, g, b, a] = argb_to_rgba(bg.solid_color);
                let af = (a as f32 / 255.0) * bg.opacity;
                background = [
                    (r as f32 / 255.0) * af,
                    (g as f32 / 255.0) * af,
                    (b as f32 / 255.0) * af,
                    af,
                ];
            }
        }
        let mut frozen = Vec::new();
        for layer in layers {
            if layer.is_background || !layer.is_visible || layer.opacity <= 0.0 {
                continue;
            }
            frozen.push(FrozenLayer {
                opacity: layer.opacity,
                blend_mode: layer.blend_mode,
                tiles: layer.tiles.clone(),
            });
        }
        Self {
            width,
            height,
            background,
            layers: frozen,
            composite: RefCell::new(HashMap::new()),
        }
    }

    fn composite_tile(&self, coord: TileCoord) -> Arc<Vec<u8>> {
        if let Some(existing) = self.composite.borrow().get(&coord) {
            return existing.clone();
        }
        let mut pixels = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
        let bg = self.background;
        let mut dst = vec![[0.0f32; 4]; TILE_SIZE * TILE_SIZE];
        for px in dst.iter_mut() {
            px[0] = bg[0];
            px[1] = bg[1];
            px[2] = bg[2];
            px[3] = bg[3];
        }
        for layer in &self.layers {
            let Some(arc) = layer.tiles.get(&coord) else {
                continue;
            };
            for i in 0..TILE_SIZE * TILE_SIZE {
                let off = i * 4;
                let a = arc.pixels[off + 3] as f32 / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let src = [
                    (arc.pixels[off] as f32 / 255.0) * layer.opacity,
                    (arc.pixels[off + 1] as f32 / 255.0) * layer.opacity,
                    (arc.pixels[off + 2] as f32 / 255.0) * layer.opacity,
                    a * layer.opacity,
                ];
                crate::blend::source_over_blend(&mut dst[i], layer.blend_mode, src);
            }
        }
        for (i, px) in dst.iter().enumerate() {
            let off = i * 4;
            pixels[off] = (px[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            pixels[off + 1] = (px[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            pixels[off + 2] = (px[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            pixels[off + 3] = (px[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        let arc = Arc::new(pixels);
        self.composite.borrow_mut().insert(coord, arc.clone());
        arc
    }

    fn pixel(&self, px: i32, py: i32) -> Vec4 {
        let w = self.width as i32;
        let h = self.height as i32;
        if w <= 0 || h <= 0 {
            return Vec4::ZERO;
        }
        let (px, py) = clamp_pixel(px, py, w, h);
        let coord = TileCoord::new(px.div_euclid(TILE_SIZE_I32), py.div_euclid(TILE_SIZE_I32));
        let arc = self.composite_tile(coord);
        let lx = px.rem_euclid(TILE_SIZE_I32) as usize;
        let ly = py.rem_euclid(TILE_SIZE_I32) as usize;
        let off = (ly * TILE_SIZE + lx) * 4;
        Vec4::new(
            arc[off] as f32 / 255.0,
            arc[off + 1] as f32 / 255.0,
            arc[off + 2] as f32 / 255.0,
            arc[off + 3] as f32 / 255.0,
        )
    }

    pub fn sample_bilinear(&self, x: f32, y: f32) -> Vec4 {
        let w = self.width as i32;
        let h = self.height as i32;
        if w <= 0 || h <= 0 {
            return Vec4::ZERO;
        }
        let fx = (x - 0.5).clamp(0.0, (w - 1) as f32);
        let fy = (y - 0.5).clamp(0.0, (h - 1) as f32);
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let c00 = self.pixel(x0, y0);
        let c10 = self.pixel(x1, y0);
        let c01 = self.pixel(x0, y1);
        let c11 = self.pixel(x1, y1);
        let top = c00 * (1.0 - tx) + c10 * tx;
        let bottom = c01 * (1.0 - tx) + c11 * tx;
        top * (1.0 - ty) + bottom * ty
    }

    pub fn sample_region(&self, cx: f32, cy: f32, radius: f32) -> Vec4 {
        let r = if radius.is_finite() {
            radius.max(1.0)
        } else {
            1.0
        };
        if r <= 1.5 {
            return self.sample_bilinear(cx, cy);
        }
        let n = ((r.sqrt() * 1.5).round() as i32).clamp(2, 7);
        let mut acc = Vec4::ZERO;
        let mut count = 0.0f32;
        for iy in 0..n {
            for ix in 0..n {
                let ox = ((ix as f32 + 0.5) / n as f32 * 2.0 - 1.0) * r;
                let oy = ((iy as f32 + 0.5) / n as f32 * 2.0 - 1.0) * r;
                if ox * ox + oy * oy > r * r {
                    continue;
                }
                acc += self.sample_bilinear(cx + ox, cy + oy);
                count += 1.0;
            }
        }
        if count > 0.0 {
            acc / count
        } else {
            self.sample_bilinear(cx, cy)
        }
    }
}

/// Builds a transient BrushDescriptor describing one of the 6 blender tools.
/// The engine feeds this through the v0.7 stroke generator/rasterizer, which
/// keeps deterministic dabs, COW undo tiles and paper grain integration.
pub fn blender_descriptor(
    preset: BlenderPresetId,
    sample_all_layers: bool,
) -> BrushDescriptor {
    let mut params = preset.params();
    params.sample_all_layers = sample_all_layers;
    let (
        roundness,
        angle,
        texture,
        spacing,
        grain_enabled,
        grain_penetration,
        grain_blend_mode,
        wet_edge,
        angle_jitter,
        follow,
    ) = match preset {
        BlenderPresetId::JustAddWater => (1.0, 0.0, 0, 0.06, false, 0.0, 0, 0.18, 0.0, false),
        BlenderPresetId::SoftBlender => (1.0, 0.0, 0, 0.05, false, 0.0, 0, 0.0, 0.0, false),
        BlenderPresetId::BristleBlender => (0.42, 30.0, 101, 0.05, true, 0.45, 0, 0.0, 6.0, true),
        BlenderPresetId::GrainyBlender => (0.90, 0.0, 0, 0.07, true, 0.70, 0, 0.0, 0.0, false),
        BlenderPresetId::PaletteKnife => (0.26, 25.0, 0, 0.04, false, 0.0, 0, 0.0, 0.0, false),
        BlenderPresetId::SmudgeFinger => (1.0, 0.0, 0, 0.05, false, 0.0, 0, 0.0, 0.0, false),
    };
    BrushDescriptor {
        uuid: format!("blender-{:02}", preset.as_u32()),
        name: preset.name().to_string(),
        category: "油画".to_string(),
        is_built_in: false,
        is_eraser: false,
        dab_texture_id: texture,
        roundness,
        base_angle_deg: angle,
        follow_stroke_dir: follow,
        default_size: preset.default_size(),
        spacing_ratio: spacing,
        scatter_radius: 0.0,
        count_per_step: 1,
        taper_start: 0.04,
        taper_end: 0.06,
        size_dynamics: DynamicMapping::pressure(0.25, 0.65),
        opacity_dynamics: DynamicMapping::fixed(1.0),
        flow_dynamics: DynamicMapping::fixed(1.0),
        angle_jitter,
        grain_enabled,
        grain_penetration,
        grain_blend_mode,
        wet_edge_strength: wet_edge,
        wet_edge_width: 0.15,
        hue_jitter: 0.0,
        saturation_jitter: 0.0,
        brightness_jitter: 0.0,
        blend_enabled: true,
        blend: params,
        impasto_depth: 0.0,
        willow: Default::default(),
    }
}

/// Snapshot source used while a blending stroke is in flight. Both variants
/// are frozen at stroke start, which is the CPU equivalent of the v0.8
/// ping-pong buffer: reads never observe the pixels this same stroke is
/// writing, so pigment cannot feed back and explode.
pub enum BlendSampleSource {
    ActiveLayer(HashMap<TileCoord, Arc<TileData>>),
    AllLayers(SampleAllLayersCache),
}

/// Per-stroke blending state carried by `ActiveStroke`.
pub struct BlendStrokeState {
    pub params: BrushBlendParams,
    pub reservoir: BrushReservoir,
    pub source: BlendSampleSource,
    /// Toolbar "混色力度" 0.0 ~ 1.0 (UI exposes 1% ~ 100%).
    pub strength: f32,
    /// Canvas size used to clamp out-of-canvas sampling.
    pub canvas_w: i32,
    pub canvas_h: i32,
}

impl BlendStrokeState {
    pub fn new(
        params: BrushBlendParams,
        primary_premul: Vec4,
        source: BlendSampleSource,
        strength: f32,
        canvas_w: i32,
        canvas_h: i32,
    ) -> Self {
        Self {
            params: params.sanitized(),
            reservoir: BrushReservoir::new(primary_premul),
            source,
            strength: if strength.is_finite() {
                strength.clamp(0.0, 1.0)
            } else {
                1.0
            },
            canvas_w,
            canvas_h,
        }
    }

    /// Samples the frozen snapshot under the dab and advances the reservoir.
    /// Returns the new carried pigment in premultiplied RGBA.
    pub fn sample_and_step(
        &mut self,
        x: f32,
        y: f32,
        radius: f32,
        pressure: f32,
    ) -> Vec4 {
        let picked = match &self.source {
            BlendSampleSource::ActiveLayer(tiles) => {
                // `usize` canvas bounds are irrelevant here: sampling clamps to
                // the tile map's canvas size passed in at capture time.
                sample_layer_region(tiles, x, y, radius, self.canvas_w, self.canvas_h)
            }
            BlendSampleSource::AllLayers(cache) => cache.sample_region(x, y, radius),
        };
        self.reservoir
            .step_mix_with_strength(picked, &self.params, pressure, self.strength)
    }
}

/// Converts a premultiplied RGBA pigment value into straight (un-premultiplied)
/// 8-bit components for the tile source-over path. Fully transparent pigment
/// returns None so the rasterizer can skip the pixel entirely.
pub fn premul_to_straight_rgba(c: Vec4) -> Option<[f32; 4]> {
    let a = c.w.clamp(0.0, 1.0);
    if a <= 1.0 / 512.0 {
        return None;
    }
    Some([
        (c.x / a).clamp(0.0, 1.0) * 255.0,
        (c.y / a).clamp(0.0, 1.0) * 255.0,
        (c.z / a).clamp(0.0, 1.0) * 255.0,
        a * 255.0,
    ])
}
/// JSON table for the Android blender drawer.
pub fn blender_presets_json() -> String {
    let items: Vec<serde_json::Value> = BlenderPresetId::ALL
        .iter()
        .map(|p| {
            let params = p.params();
            serde_json::json!({
                "id": p.as_u32(),
                "name": p.name(),
                "description": p.description(),
                "defaultSize": p.default_size(),
                "resaturation": params.resaturation,
                "bleed": params.bleed,
                "pickupDrag": params.pickup_drag,
            })
        })
        .collect();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string())
}