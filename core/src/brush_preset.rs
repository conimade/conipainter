//! v0.3 parametric brush presets (FR-301).
//!
//! Each of the eight built-in presets drives the CPU dab rasterizer in
//! `document.rs` with its own pressure curve, edge hardness, spacing,
//! elliptical tip aspect/angle, wet-edge profile and grain amount. The UI
//! additionally keeps a per-preset (size, opacity) pair so switching brushes
//! never overwrites another brush's settings.

use crate::paper::{default_brush_grain, BrushGrainParams};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum BrushId {
    HardRound = 0,
    Pencil2B = 1,
    GPen = 2,
    SoftAirbrush = 3,
    FlatMarker = 4,
    WatercolorWash = 5,
    HardEraser = 6,
    SoftEraser = 7,
}

impl BrushId {
    pub const ALL: [BrushId; 8] = [
        BrushId::HardRound,
        BrushId::Pencil2B,
        BrushId::GPen,
        BrushId::SoftAirbrush,
        BrushId::FlatMarker,
        BrushId::WatercolorWash,
        BrushId::HardEraser,
        BrushId::SoftEraser,
    ];

    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(BrushId::HardRound),
            1 => Some(BrushId::Pencil2B),
            2 => Some(BrushId::GPen),
            3 => Some(BrushId::SoftAirbrush),
            4 => Some(BrushId::FlatMarker),
            5 => Some(BrushId::WatercolorWash),
            6 => Some(BrushId::HardEraser),
            7 => Some(BrushId::SoftEraser),
            _ => None,
        }
    }

    #[inline]
    pub fn as_u32(self) -> u32 {
        self as u32
    }

    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub fn preset(self) -> &'static BrushPreset {
        &PRESETS[self as usize]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BrushPreset {
    pub id: BrushId,
    pub name: &'static str,
    pub is_eraser: bool,
    pub default_size: f32,
    pub default_opacity: f32,
    pub spacing_ratio: f32,
    pub hardness: f32,
    pub flow: f32,
    pub wet_edge_strength: f32,
    pub grain_amount: f32,
    pub pressure_size_min: f32,
    pub aspect_ratio: f32,
    pub angle_deg: f32,
}

impl BrushPreset {
    /// Pressure -> diameter factor. G-pen uses a steep exponential curve so a
    /// light touch gives a hairline and heavy pressure snaps to full width.
    #[inline]
    pub fn pressure_factor(&self, pressure: f32) -> f32 {
        let p = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let shaped = match self.id {
            BrushId::GPen => p.powf(2.2),
            BrushId::Pencil2B => p.powf(1.25),
            _ => p,
        };
        let lo = self.pressure_size_min.clamp(0.01, 1.0);
        lo + (1.0 - lo) * shaped
    }

    #[inline]
    pub fn diameter_for(&self, base_size: f32, pressure: f32) -> f32 {
        base_size.clamp(1.0, 200.0) * self.pressure_factor(pressure)
    }

    #[inline]
    pub fn accumulates_flow(&self) -> bool {
        matches!(self.id, BrushId::SoftAirbrush)
    }
}

/// Built-in parameter matrix from the v0.3 technical spec (table 1.2).
pub const PRESETS: [BrushPreset; 8] = [
    BrushPreset {
        id: BrushId::HardRound,
        name: "圆头硬边笔",
        is_eraser: false,
        default_size: 16.0,
        default_opacity: 1.0,
        spacing_ratio: 0.10,
        hardness: 0.92,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.25,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
    BrushPreset {
        id: BrushId::Pencil2B,
        name: "2B 素描铅笔",
        is_eraser: false,
        default_size: 8.0,
        default_opacity: 0.85,
        spacing_ratio: 0.08,
        hardness: 0.75,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.65,
        pressure_size_min: 0.30,
        aspect_ratio: 0.88,
        angle_deg: 28.0,
    },
    BrushPreset {
        id: BrushId::GPen,
        name: "漫画 G 笔尖",
        is_eraser: false,
        default_size: 12.0,
        default_opacity: 1.0,
        spacing_ratio: 0.06,
        hardness: 0.98,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.05,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
    BrushPreset {
        id: BrushId::SoftAirbrush,
        name: "柔边喷枪",
        is_eraser: false,
        default_size: 64.0,
        default_opacity: 0.70,
        spacing_ratio: 0.12,
        hardness: 0.05,
        flow: 0.18,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.60,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
    BrushPreset {
        id: BrushId::FlatMarker,
        name: "平头马克笔",
        is_eraser: false,
        default_size: 32.0,
        default_opacity: 0.80,
        spacing_ratio: 0.08,
        hardness: 0.88,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.75,
        aspect_ratio: 0.35,
        angle_deg: 35.0,
    },
    BrushPreset {
        id: BrushId::WatercolorWash,
        name: "水彩晕染笔",
        is_eraser: false,
        default_size: 40.0,
        default_opacity: 0.65,
        spacing_ratio: 0.12,
        hardness: 0.35,
        flow: 1.0,
        wet_edge_strength: 0.55,
        grain_amount: 0.0,
        pressure_size_min: 0.40,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
    BrushPreset {
        id: BrushId::HardEraser,
        name: "硬边橡皮",
        is_eraser: true,
        default_size: 24.0,
        default_opacity: 1.0,
        spacing_ratio: 0.10,
        hardness: 0.95,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.40,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
    BrushPreset {
        id: BrushId::SoftEraser,
        name: "柔边橡皮",
        is_eraser: true,
        default_size: 24.0,
        default_opacity: 1.0,
        spacing_ratio: 0.10,
        hardness: 0.10,
        flow: 1.0,
        wet_edge_strength: 0.0,
        grain_amount: 0.0,
        pressure_size_min: 0.40,
        aspect_ratio: 1.0,
        angle_deg: 0.0,
    },
];

impl BrushId {
    pub fn from_i32(value: i32) -> Option<Self> {
        if value < 0 {
            return None;
        }
        BrushId::from_u32(value as u32)
    }
}

/// Non-linear size-slider mapping (FR-302): 0%..50% travel maps to 1..30 px,
/// 50%..100% travel maps to 30..200 px.
#[inline]
pub fn slider_t_to_size(t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    if t <= 0.5 {
        1.0 + (t / 0.5) * 29.0
    } else {
        30.0 + ((t - 0.5) / 0.5) * 170.0
    }
}

#[inline]
pub fn size_to_slider_t(size: f32) -> f32 {
    let s = if size.is_finite() { size.clamp(1.0, 200.0) } else { 1.0 };
    if s <= 30.0 {
        ((s - 1.0) / 29.0) * 0.5
    } else {
        0.5 + ((s - 30.0) / 170.0) * 0.5
    }
}

/// v0.5 keyboard [ / ] shortcut: increments brush size by 10% per step
/// (at least 1 px) and clamps to the valid 1..200 px brush range.
#[inline]
pub fn adjust_size_by_step(size: f32, delta_step: f32) -> f32 {
    let s = if size.is_finite() { size.clamp(1.0, 200.0) } else { 1.0 };
    let delta = if delta_step.is_finite() { delta_step } else { 0.0 };
    let step = (s * 0.10).max(1.0);
    (s + step * delta).clamp(1.0, 200.0)
}

/// Per-brush memory of user-adjusted (size, opacity) plus the current
/// selection. Stored in a standalone non-destructive JSON settings file so
/// the v0.2 project format stays byte-compatible.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrushRegistryData {
    #[serde(default = "default_sizes")]
    pub sizes: [f32; 8],
    #[serde(default = "default_opacities")]
    pub opacities: [f32; 8],
    #[serde(default)]
    pub selected_brush: u32,
    #[serde(default = "default_last_brush")]
    pub last_brush: u32,
    #[serde(default = "default_eraser_brush")]
    pub last_eraser: u32,
    /// v0.6 FR-602 per-brush paper grain linkage. Missing in older v0.5
    /// settings files, in which case built-in defaults are used.
    #[serde(default = "default_grains")]
    pub grains: [BrushGrainParams; 8],
}

fn default_grains() -> [BrushGrainParams; 8] {
    let mut out = [BrushGrainParams::disabled(); 8];
    for (i, p) in PRESETS.iter().enumerate() {
        out[i] = default_brush_grain(p.id);
    }
    out
}

fn default_sizes() -> [f32; 8] {
    let mut out = [16.0; 8];
    for (i, p) in PRESETS.iter().enumerate() {
        out[i] = p.default_size;
    }
    out
}

fn default_opacities() -> [f32; 8] {
    let mut out = [1.0; 8];
    for (i, p) in PRESETS.iter().enumerate() {
        out[i] = p.default_opacity;
    }
    out
}

fn default_last_brush() -> u32 {
    BrushId::HardRound as u32
}

fn default_eraser_brush() -> u32 {
    BrushId::HardEraser as u32
}

impl Default for BrushRegistryData {
    fn default() -> Self {
        Self {
            sizes: default_sizes(),
            opacities: default_opacities(),
            selected_brush: default_last_brush(),
            last_brush: default_last_brush(),
            last_eraser: default_eraser_brush(),
            grains: default_grains(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BrushPresetRegistry {
    sizes: [f32; 8],
    opacities: [f32; 8],
    grains: [BrushGrainParams; 8],
    selected: BrushId,
    last_brush: BrushId,
    last_eraser: BrushId,
}

impl Default for BrushPresetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl BrushPresetRegistry {
    pub fn new() -> Self {
        let data = BrushRegistryData::default();
        Self {
            sizes: data.sizes,
            opacities: data.opacities,
            grains: data.grains,
            selected: BrushId::HardRound,
            last_brush: BrushId::HardRound,
            last_eraser: BrushId::HardEraser,
        }
    }

    pub fn from_data(data: BrushRegistryData) -> Self {
        let mut reg = Self::new();
        for (i, preset) in PRESETS.iter().enumerate() {
            let s = data.sizes[i];
            reg.sizes[i] = if s.is_finite() { s.clamp(1.0, 200.0) } else { preset.default_size };
            let o = data.opacities[i];
            reg.opacities[i] = if o.is_finite() { o.clamp(0.0, 1.0) } else { preset.default_opacity };
            reg.grains[i] = data.grains[i].sanitized();
        }
        reg.selected = BrushId::from_u32(data.selected_brush).unwrap_or(BrushId::HardRound);
        reg.last_brush = BrushId::from_u32(data.last_brush)
            .filter(|b| !b.preset().is_eraser)
            .unwrap_or(BrushId::HardRound);
        reg.last_eraser = BrushId::from_u32(data.last_eraser)
            .filter(|b| b.preset().is_eraser)
            .unwrap_or(BrushId::HardEraser);
        reg
    }

    pub fn to_data(&self) -> BrushRegistryData {
        BrushRegistryData {
            sizes: self.sizes,
            opacities: self.opacities,
            selected_brush: self.selected.as_u32(),
            last_brush: self.last_brush.as_u32(),
            last_eraser: self.last_eraser.as_u32(),
            grains: self.grains,
        }
    }

    pub fn selected(&self) -> BrushId {
        self.selected
    }

    pub fn last_brush(&self) -> BrushId {
        self.last_brush
    }

    pub fn last_eraser(&self) -> BrushId {
        self.last_eraser
    }

    pub fn select(&mut self, id: BrushId) {
        self.selected = id;
        if id.preset().is_eraser {
            self.last_eraser = id;
        } else {
            self.last_brush = id;
        }
    }

    pub fn select_u32(&mut self, value: u32) -> Option<BrushId> {
        let id = BrushId::from_u32(value)?;
        self.select(id);
        Some(id)
    }

    pub fn size(&self, id: BrushId) -> f32 {
        self.sizes[id.index()]
    }

    pub fn opacity(&self, id: BrushId) -> f32 {
        self.opacities[id.index()]
    }

    pub fn params(&self, id: BrushId) -> (f32, f32) {
        (self.size(id), self.opacity(id))
    }

    pub fn active_params(&self) -> (f32, f32) {
        self.params(self.selected)
    }

    pub fn set_params(&mut self, id: BrushId, size: f32, opacity: f32) {
        if size.is_finite() {
            self.sizes[id.index()] = size.clamp(1.0, 200.0);
        }
        if opacity.is_finite() {
            self.opacities[id.index()] = opacity.clamp(0.0, 1.0);
        }
    }

    pub fn grain(&self, id: BrushId) -> BrushGrainParams {
        self.grains[id.index()]
    }

    pub fn set_grain(&mut self, id: BrushId, params: BrushGrainParams) {
        self.grains[id.index()] = params.sanitized();
    }

    /// Restores factory defaults for one preset.
    pub fn reset(&mut self, id: BrushId) {
        let preset = id.preset();
        self.sizes[id.index()] = preset.default_size;
        self.opacities[id.index()] = preset.default_opacity;
        self.grains[id.index()] = default_brush_grain(id);
    }

    pub fn reset_all(&mut self) {
        for id in BrushId::ALL {
            self.reset(id);
        }
    }
}
