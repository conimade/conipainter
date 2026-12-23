//! v0.7 Brush Studio: 35 built-in professional brushes, 6-dimension parameter
//! model, deterministic Xoshiro256++ dab generation, procedural/custom dab
//! textures, waveform thumbnails, brush library persistence and .conibrush
//! pack codec (FR-701..FR-704).

#![allow(clippy::too_many_arguments)]

use crate::blender::BrushBlendParams;
use crate::brush::StrokePoint;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const LIBRARY_FILE: &str = "brush_library.json";
pub const LIBRARY_SCHEMA_VERSION: u32 = 1;
pub const CUSTOM_TEXTURE_SIZE: usize = 256;
pub const CUSTOM_TEXTURE_PIXELS: usize = CUSTOM_TEXTURE_SIZE * CUSTOM_TEXTURE_SIZE;
pub const THUMB_SIZE: usize = 128;
pub const PACK_MAGIC: &[u8; 8] = b"CONIBRSH";
pub const PACK_VERSION: u16 = 4;
/// v0.7 packs predate the blending fields; they are still importable.
const PACK_VERSION_V07: u16 = 1;
const PACK_VERSION_V08: u16 = 2;
/// v1.0.1 packs predate the Willow Leaf brush fields; still importable.
const PACK_VERSION_V10: u16 = 3;
pub const MAX_PACK_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_DAB_INSTANCES_PER_FRAME: usize = 1500;
pub const FIRST_CUSTOM_TEXTURE_ID: u32 = 1000;
pub const CATEGORIES: [&str; 8] = ["素描", "水墨", "水彩", "油画", "粉彩", "喷枪", "特效", "橡皮"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DynamicMapping {
    pub pressure_weight: f32, // 压感影响权重 (-1.0 ~ 1.0)
    pub speed_weight: f32,    // 运笔速度影响权重 (-1.0 ~ 1.0, 如飞白效果)
    pub tilt_weight: f32,     // 倾角影响权重 (0.0 ~ 1.0)
    pub random_jitter: f32,   // 随机抖动幅度 (0.0 ~ 1.0)
    pub min_value: f32,       // 下限钳制 [0.0, 1.0]
}

impl DynamicMapping {
    pub const fn fixed(min_value: f32) -> Self {
        Self {
            pressure_weight: 0.0,
            speed_weight: 0.0,
            tilt_weight: 0.0,
            random_jitter: 0.0,
            min_value,
        }
    }

    pub const fn pressure(weight: f32, min_value: f32) -> Self {
        Self {
            pressure_weight: weight,
            speed_weight: 0.0,
            tilt_weight: 0.0,
            random_jitter: 0.0,
            min_value,
        }
    }
}

/// v1.0.2 FR-WL03: Willow Leaf (lasso fill) exclusive parameters persisted
/// with each Brush Studio descriptor. Missing blocks on old brush JSON /
/// custom brushes safely default to disabled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WillowBrushSettings {
    pub enabled: bool,
    pub fill_mode: u32,
    pub winding_rule: u32,
    pub max_width_px: f32,
    pub taper_sharpness: f32,
    pub contour_smooth: f32,
    pub edge_feather_px: f32,
}

impl Default for WillowBrushSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            fill_mode: 0,
            winding_rule: 0,
            max_width_px: 48.0,
            taper_sharpness: 0.60,
            contour_smooth: 0.50,
            edge_feather_px: 0.0,
        }
    }
}

impl WillowBrushSettings {
    pub fn sanitized(mut self) -> Self {
        self.fill_mode = self.fill_mode.min(1);
        self.winding_rule = self.winding_rule.min(1);
        self.max_width_px = if self.max_width_px.is_finite() {
            self.max_width_px.clamp(1.0, 300.0)
        } else {
            48.0
        };
        self.taper_sharpness = if self.taper_sharpness.is_finite() {
            self.taper_sharpness.clamp(0.0, 1.0)
        } else {
            0.60
        };
        self.contour_smooth = if self.contour_smooth.is_finite() {
            self.contour_smooth.clamp(0.0, 1.0)
        } else {
            0.50
        };
        self.edge_feather_px = if self.edge_feather_px.is_finite() {
            self.edge_feather_px.clamp(0.0, 20.0)
        } else {
            0.0
        };
        self
    }

    pub fn to_params(&self, is_eraser: bool) -> crate::willow_brush::WillowBrushParams {
        let s = self.clone().sanitized();
        crate::willow_brush::WillowBrushParams {
            mode: crate::willow_brush::WillowFillMode::from_u32(s.fill_mode),
            winding_rule: crate::willow_brush::WindingRule::from_u32(s.winding_rule),
            max_width_px: s.max_width_px,
            taper_sharpness: s.taper_sharpness,
            contour_smooth: s.contour_smooth,
            edge_feather_px: s.edge_feather_px,
            is_eraser,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushDescriptor {
    pub uuid: String,
    pub name: String,
    pub category: String,          // "素描" | "水墨" | "水彩" | "油画" | "粉彩" | "喷枪" | "特效" | "橡皮"
    pub is_built_in: bool,
    pub is_eraser: bool,

    // 1. 笔尖维度 (Dab Shape)
    pub dab_texture_id: u32,       // 0=程序化圆头, >0=内置/自定义纹理索引
    pub roundness: f32,            // 圆形度: 0.05 (扁平刮刀) ~ 1.0 (正圆)
    pub base_angle_deg: f32,       // 固定基础角度: 0.0 ~ 360.0
    pub follow_stroke_dir: bool,   // 是否随运笔切线方向自动旋转笔尖

    // 2. 路径维度 (Stroke Path)
    pub default_size: f32,         // 1.0 ~ 300.0 px
    pub spacing_ratio: f32,        // 间距占直径比例: 0.02 ~ 2.00
    pub scatter_radius: f32,       // 垂直路径散布半径比例: 0.0 ~ 3.0
    pub count_per_step: u32,       // 单步喷射粒子数: 1 ~ 16
    pub taper_start: f32,          // 起笔渐尖长度 (0.0 ~ 1.0)
    pub taper_end: f32,            // 收笔渐尖长度 (0.0 ~ 1.0)

    // 3. 动态映射维度 (Dynamics)
    pub size_dynamics: DynamicMapping,
    pub opacity_dynamics: DynamicMapping,
    pub flow_dynamics: DynamicMapping,
    pub angle_jitter: f32,         // 每次 Dab 随机旋转抖动 (0.0 ~ 360.0°)

    // 4. 纸纹维度 (Paper Grain)
    pub grain_enabled: bool,
    pub grain_penetration: f32,    // 0.0 ~ 1.0
    pub grain_blend_mode: u8,      // 0=高度裁剪(Height Clip), 1=正片叠底(Multiply)

    // 5. 湿边维度 (Wet Edge)
    pub wet_edge_strength: f32,    // 0.0 ~ 1.0
    pub wet_edge_width: f32,       // 0.05 ~ 0.40

    // 6. 色彩抖动维度 (Color Jitter)
    pub hue_jitter: f32,           // 色相随机偏移 (0.0 ~ 0.5)
    pub saturation_jitter: f32,    // 饱和度随机偏移 (0.0 ~ 0.5)
    pub brightness_jitter: f32,    // 明度随机偏移 (0.0 ~ 0.5)

    // 7. v0.8 混色物理维度 (Pigment Pickup & Blending)
    /// 开启后该画笔边画边沾染画布底色并混色。
    #[serde(default)]
    pub blend_enabled: bool,
    /// 颜料补充量 / 混色率 / 拖尾长度 / 采样所有图层。旧 v0.7
    /// brush_library.json 缺失此块时自动使用默认值，实现无损迁移。
    #[serde(default)]
    pub blend: BrushBlendParams,
    /// FR-1001 impasto height gain. 0 = regular brush (never allocates
    /// height tiles); oil/pastel impasto brushes use 0.45..1.0.
    #[serde(default)]
    pub impasto_depth: f32,
    /// v1.0.2 FR-WL03: Willow Leaf parameters (disabled for regular brushes).
    #[serde(default)]
    pub willow: WillowBrushSettings,
}

/// 生成 ConiPainter v0.7 出厂内置 35 款专业笔刷初始化表
pub fn builtin_brushes() -> Vec<BrushDescriptor> {
    vec![
        // ==================== 一、素描类 (5款) ====================
        BrushDescriptor {
            uuid: "builtin-sketch-01".into(),
            name: "HB 自动铅笔".into(),
            category: "素描".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 3.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.15,
            size_dynamics: DynamicMapping::pressure(0.35, 0.50),
            opacity_dynamics: DynamicMapping::pressure(0.55, 0.25),
            flow_dynamics: DynamicMapping::fixed(0.90),
            angle_jitter: 0.0,
            grain_enabled: true,
            grain_penetration: 0.25,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-sketch-02".into(),
            name: "2B 素描铅笔".into(),
            category: "素描".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 101,
            roundness: 0.85,
            base_angle_deg: 30.0,
            follow_stroke_dir: false,
            default_size: 8.0,
            spacing_ratio: 0.08,
            scatter_radius: 0.02,
            count_per_step: 1,
            taper_start: 0.15,
            taper_end: 0.20,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.50,
                speed_weight: -0.10,
                tilt_weight: 0.30,
                random_jitter: 0.05,
                min_value: 0.35,
            },
            opacity_dynamics: DynamicMapping::pressure(0.70, 0.15),
            flow_dynamics: DynamicMapping::fixed(0.85),
            angle_jitter: 15.0,
            grain_enabled: true,
            grain_penetration: 0.55,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-sketch-03".into(),
            name: "6B 软芯铅笔".into(),
            category: "素描".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 102,
            roundness: 0.78,
            base_angle_deg: 45.0,
            follow_stroke_dir: false,
            default_size: 16.0,
            spacing_ratio: 0.07,
            scatter_radius: 0.05,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.15,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.65,
                speed_weight: 0.0,
                tilt_weight: 0.45,
                random_jitter: 0.08,
                min_value: 0.30,
            },
            opacity_dynamics: DynamicMapping::pressure(0.80, 0.20),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 25.0,
            grain_enabled: true,
            grain_penetration: 0.80,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-sketch-04".into(),
            name: "倾角侧锋铅笔".into(),
            category: "素描".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 103,
            roundness: 0.35,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 24.0,
            spacing_ratio: 0.06,
            scatter_radius: 0.03,
            count_per_step: 1,
            taper_start: 0.05,
            taper_end: 0.05,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.30,
                speed_weight: 0.0,
                tilt_weight: 0.85,
                random_jitter: 0.05,
                min_value: 0.20,
            },
            opacity_dynamics: DynamicMapping::pressure(0.75, 0.10),
            flow_dynamics: DynamicMapping::fixed(0.75),
            angle_jitter: 8.0,
            grain_enabled: true,
            grain_penetration: 0.70,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-sketch-05".into(),
            name: "硬质石墨棒".into(),
            category: "素描".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 104,
            roundness: 0.28,
            base_angle_deg: 20.0,
            follow_stroke_dir: true,
            default_size: 32.0,
            spacing_ratio: 0.09,
            scatter_radius: 0.04,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.40, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.65, 0.25),
            flow_dynamics: DynamicMapping::fixed(0.88),
            angle_jitter: 12.0,
            grain_enabled: true,
            grain_penetration: 0.65,
            grain_blend_mode: 1,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 二、水墨勾线类 (5款) ====================
        BrushDescriptor {
            uuid: "builtin-ink-06".into(),
            name: "G 笔尖（漫画主笔）".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 10.0,
            spacing_ratio: 0.03,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.35,
            taper_end: 0.40,
            size_dynamics: DynamicMapping::pressure(0.95, 0.08),
            opacity_dynamics: DynamicMapping::fixed(1.0),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-ink-07".into(),
            name: "圆笔尖（细节勾线）".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 4.5,
            spacing_ratio: 0.03,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.25,
            taper_end: 0.25,
            size_dynamics: DynamicMapping::pressure(0.45, 0.40),
            opacity_dynamics: DynamicMapping::fixed(1.0),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-ink-08".into(),
            name: "兼毫书法毛笔".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 201,
            roundness: 0.85,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 28.0,
            spacing_ratio: 0.04,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.20,
            taper_end: 0.45,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.90,
                speed_weight: -0.35,
                tilt_weight: 0.25,
                random_jitter: 0.0,
                min_value: 0.10,
            },
            opacity_dynamics: DynamicMapping {
                pressure_weight: 0.20,
                speed_weight: -0.55,
                tilt_weight: 0.0,
                random_jitter: 0.05,
                min_value: 0.30,
            },
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 5.0,
            grain_enabled: true,
            grain_penetration: 0.45,
            grain_blend_mode: 0,
            wet_edge_strength: 0.15,
            wet_edge_width: 0.12,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-ink-09".into(),
            name: "硬毫工笔勾线笔".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 3.5,
            spacing_ratio: 0.03,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.30,
            taper_end: 0.30,
            size_dynamics: DynamicMapping::pressure(0.55, 0.35),
            opacity_dynamics: DynamicMapping::pressure(0.25, 0.75),
            flow_dynamics: DynamicMapping::fixed(0.92),
            angle_jitter: 0.0,
            grain_enabled: true,
            grain_penetration: 0.15,
            grain_blend_mode: 1,
            wet_edge_strength: 0.20,
            wet_edge_width: 0.15,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-ink-10".into(),
            name: "枯墨飞白刷".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 202,
            roundness: 0.40,
            base_angle_deg: 15.0,
            follow_stroke_dir: true,
            default_size: 42.0,
            spacing_ratio: 0.12,
            scatter_radius: 0.04,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.35,
            size_dynamics: DynamicMapping::pressure(0.60, 0.30),
            opacity_dynamics: DynamicMapping {
                pressure_weight: 0.50,
                speed_weight: -0.65,
                tilt_weight: 0.0,
                random_jitter: 0.15,
                min_value: 0.15,
            },
            flow_dynamics: DynamicMapping::fixed(0.80),
            angle_jitter: 18.0,
            grain_enabled: true,
            grain_penetration: 0.85,
            grain_blend_mode: 1,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 三、水彩类 (5款) ====================
        BrushDescriptor {
            uuid: "builtin-wc-11".into(),
            name: "湿润晕染".into(),
            category: "水彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 301,
            roundness: 0.92,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 36.0,
            spacing_ratio: 0.06,
            scatter_radius: 0.02,
            count_per_step: 1,
            taper_start: 0.15,
            taper_end: 0.20,
            size_dynamics: DynamicMapping::pressure(0.70, 0.25),
            opacity_dynamics: DynamicMapping::pressure(0.60, 0.20),
            flow_dynamics: DynamicMapping::fixed(0.45),
            angle_jitter: 45.0,
            grain_enabled: true,
            grain_penetration: 0.40,
            grain_blend_mode: 1,
            wet_edge_strength: 0.50,
            wet_edge_width: 0.22,
            hue_jitter: 0.01,
            saturation_jitter: 0.03,
            brightness_jitter: 0.03,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-wc-12".into(),
            name: "水痕洗染".into(),
            category: "水彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 302,
            roundness: 0.20,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 64.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.35, 0.65),
            opacity_dynamics: DynamicMapping::pressure(0.50, 0.30),
            flow_dynamics: DynamicMapping::fixed(0.50),
            angle_jitter: 3.0,
            grain_enabled: true,
            grain_penetration: 0.35,
            grain_blend_mode: 1,
            wet_edge_strength: 0.45,
            wet_edge_width: 0.18,
            hue_jitter: 0.01,
            saturation_jitter: 0.02,
            brightness_jitter: 0.02,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-wc-13".into(),
            name: "盐粒结晶".into(),
            category: "水彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 303,
            roundness: 0.88,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 40.0,
            spacing_ratio: 0.07,
            scatter_radius: 0.04,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.10,
            size_dynamics: DynamicMapping::pressure(0.65, 0.30),
            opacity_dynamics: DynamicMapping::pressure(0.55, 0.25),
            flow_dynamics: DynamicMapping::fixed(0.40),
            angle_jitter: 180.0,
            grain_enabled: true,
            grain_penetration: 0.50,
            grain_blend_mode: 1,
            wet_edge_strength: 0.85,
            wet_edge_width: 0.30,
            hue_jitter: 0.02,
            saturation_jitter: 0.04,
            brightness_jitter: 0.05,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-wc-14".into(),
            name: "干刷飞白".into(),
            category: "水彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 304,
            roundness: 0.45,
            base_angle_deg: 25.0,
            follow_stroke_dir: true,
            default_size: 48.0,
            spacing_ratio: 0.08,
            scatter_radius: 0.02,
            count_per_step: 1,
            taper_start: 0.05,
            taper_end: 0.15,
            size_dynamics: DynamicMapping::pressure(0.50, 0.45),
            opacity_dynamics: DynamicMapping::pressure(0.60, 0.30),
            flow_dynamics: DynamicMapping::fixed(0.90),
            angle_jitter: 10.0,
            grain_enabled: true,
            grain_penetration: 0.82,
            grain_blend_mode: 0,
            wet_edge_strength: 0.25,
            wet_edge_width: 0.15,
            hue_jitter: 0.0,
            saturation_jitter: 0.02,
            brightness_jitter: 0.03,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-wc-15".into(),
            name: "清水稀释".into(),
            category: "水彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 50.0,
            spacing_ratio: 0.06,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.50, 0.45),
            opacity_dynamics: DynamicMapping::pressure(0.40, 0.05),
            flow_dynamics: DynamicMapping::fixed(0.12),
            angle_jitter: 0.0,
            grain_enabled: true,
            grain_penetration: 0.30,
            grain_blend_mode: 1,
            wet_edge_strength: 0.35,
            wet_edge_width: 0.25,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 四、油画厚刷类 (5款) ====================
        BrushDescriptor {
            uuid: "builtin-oil-16".into(),
            name: "厚涂猪鬃刷".into(),
            category: "油画".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 401,
            roundness: 0.25,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 44.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.05,
            size_dynamics: DynamicMapping::pressure(0.45, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.35, 0.65),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 4.0,
            grain_enabled: true,
            grain_penetration: 0.30,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.01,
            saturation_jitter: 0.02,
            brightness_jitter: 0.03,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 1.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-oil-17".into(),
            name: "扇形油画刷".into(),
            category: "油画".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 402,
            roundness: 0.55,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 56.0,
            spacing_ratio: 0.10,
            scatter_radius: 0.08,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.55, 0.40),
            opacity_dynamics: DynamicMapping::pressure(0.50, 0.40),
            flow_dynamics: DynamicMapping::fixed(0.85),
            angle_jitter: 22.0,
            grain_enabled: true,
            grain_penetration: 0.35,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.015,
            saturation_jitter: 0.03,
            brightness_jitter: 0.04,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.75,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-oil-18".into(),
            name: "圆头古典油画笔".into(),
            category: "油画".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 403,
            roundness: 0.90,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 32.0,
            spacing_ratio: 0.04,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.15,
            size_dynamics: DynamicMapping::pressure(0.65, 0.30),
            opacity_dynamics: DynamicMapping::pressure(0.45, 0.55),
            flow_dynamics: DynamicMapping::fixed(0.92),
            angle_jitter: 8.0,
            grain_enabled: true,
            grain_penetration: 0.25,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.01,
            saturation_jitter: 0.02,
            brightness_jitter: 0.02,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.55,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-oil-19".into(),
            name: "金属画刀（Palette Knife）".into(),
            category: "油画".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 404,
            roundness: 0.08,
            base_angle_deg: 35.0,
            follow_stroke_dir: false,
            default_size: 54.0,
            spacing_ratio: 0.03,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.50,
                speed_weight: 0.0,
                tilt_weight: 0.65,
                random_jitter: 0.0,
                min_value: 0.40,
            },
            opacity_dynamics: DynamicMapping::pressure(0.30, 0.70),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 2.0,
            grain_enabled: true,
            grain_penetration: 0.45,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.01,
            brightness_jitter: 0.02,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 1.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-oil-20".into(),
            name: "干刷油画扫笔".into(),
            category: "油画".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 405,
            roundness: 0.35,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 46.0,
            spacing_ratio: 0.09,
            scatter_radius: 0.03,
            count_per_step: 1,
            taper_start: 0.05,
            taper_end: 0.10,
            size_dynamics: DynamicMapping::pressure(0.45, 0.50),
            opacity_dynamics: DynamicMapping::pressure(0.65, 0.25),
            flow_dynamics: DynamicMapping::fixed(0.75),
            angle_jitter: 12.0,
            grain_enabled: true,
            grain_penetration: 0.85,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.01,
            saturation_jitter: 0.02,
            brightness_jitter: 0.03,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.45,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 五、粉彩炭笔类 (5款) ====================
        BrushDescriptor {
            uuid: "builtin-pastel-21".into(),
            name: "柳条木炭笔".into(),
            category: "粉彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 501,
            roundness: 0.65,
            base_angle_deg: 15.0,
            follow_stroke_dir: false,
            default_size: 26.0,
            spacing_ratio: 0.08,
            scatter_radius: 0.06,
            count_per_step: 1,
            taper_start: 0.10,
            taper_end: 0.15,
            size_dynamics: DynamicMapping::pressure(0.60, 0.35),
            opacity_dynamics: DynamicMapping::pressure(0.75, 0.15),
            flow_dynamics: DynamicMapping::fixed(0.80),
            angle_jitter: 35.0,
            grain_enabled: true,
            grain_penetration: 0.78,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.02,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-pastel-22".into(),
            name: "软质色粉笔".into(),
            category: "粉彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 502,
            roundness: 0.80,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 30.0,
            spacing_ratio: 0.07,
            scatter_radius: 0.12,
            count_per_step: 2,
            taper_start: 0.05,
            taper_end: 0.05,
            size_dynamics: DynamicMapping::pressure(0.55, 0.40),
            opacity_dynamics: DynamicMapping::pressure(0.70, 0.25),
            flow_dynamics: DynamicMapping::fixed(0.88),
            angle_jitter: 90.0,
            grain_enabled: true,
            grain_penetration: 0.72,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.02,
            saturation_jitter: 0.08,
            brightness_jitter: 0.04,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-pastel-23".into(),
            name: "硬质油画棒".into(),
            category: "粉彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 503,
            roundness: 0.75,
            base_angle_deg: 25.0,
            follow_stroke_dir: true,
            default_size: 28.0,
            spacing_ratio: 0.06,
            scatter_radius: 0.03,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.40, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.45, 0.55),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 20.0,
            grain_enabled: true,
            grain_penetration: 0.65,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.01,
            saturation_jitter: 0.04,
            brightness_jitter: 0.03,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.80,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-pastel-24".into(),
            name: "孔泰蜡笔（Conté）".into(),
            category: "粉彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 504,
            roundness: 0.30,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 22.0,
            spacing_ratio: 0.06,
            scatter_radius: 0.02,
            count_per_step: 1,
            taper_start: 0.05,
            taper_end: 0.05,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.45,
                speed_weight: 0.0,
                tilt_weight: 0.75,
                random_jitter: 0.0,
                min_value: 0.30,
            },
            opacity_dynamics: DynamicMapping::pressure(0.65, 0.30),
            flow_dynamics: DynamicMapping::fixed(0.90),
            angle_jitter: 6.0,
            grain_enabled: true,
            grain_penetration: 0.68,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.02,
            brightness_jitter: 0.02,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-pastel-25".into(),
            name: "炭精条擦笔".into(),
            category: "粉彩".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 505,
            roundness: 0.60,
            base_angle_deg: 40.0,
            follow_stroke_dir: false,
            default_size: 48.0,
            spacing_ratio: 0.10,
            scatter_radius: 0.08,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.50, 0.45),
            opacity_dynamics: DynamicMapping::pressure(0.60, 0.15),
            flow_dynamics: DynamicMapping::fixed(0.25),
            angle_jitter: 60.0,
            grain_enabled: true,
            grain_penetration: 0.85,
            grain_blend_mode: 1,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 六、喷枪类 (4款) ====================
        BrushDescriptor {
            uuid: "builtin-air-26".into(),
            name: "超柔边喷枪".into(),
            category: "喷枪".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 601,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 80.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.40, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.75, 0.05),
            flow_dynamics: DynamicMapping::fixed(0.18),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-air-27".into(),
            name: "中等硬度喷枪".into(),
            category: "喷枪".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 602,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 45.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.55, 0.40),
            opacity_dynamics: DynamicMapping::pressure(0.70, 0.15),
            flow_dynamics: DynamicMapping::fixed(0.45),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-air-28".into(),
            name: "颗粒噪点喷枪".into(),
            category: "喷枪".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 603,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 60.0,
            spacing_ratio: 0.12,
            scatter_radius: 0.65,
            count_per_step: 6,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.35,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.40,
                min_value: 0.25,
            },
            opacity_dynamics: DynamicMapping::pressure(0.65, 0.15),
            flow_dynamics: DynamicMapping::fixed(0.35),
            angle_jitter: 360.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.01,
            saturation_jitter: 0.03,
            brightness_jitter: 0.05,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-air-29".into(),
            name: "硬边遮罩喷枪".into(),
            category: "喷枪".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 35.0,
            spacing_ratio: 0.04,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.50, 0.45),
            opacity_dynamics: DynamicMapping::fixed(1.0),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 七、纹理特效类 (4款) ====================
        BrushDescriptor {
            uuid: "builtin-fx-30".into(),
            name: "水彩飞溅点（Splatter）".into(),
            category: "特效".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 701,
            roundness: 0.70,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 45.0,
            spacing_ratio: 0.35,
            scatter_radius: 1.60,
            count_per_step: 10,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.40,
                speed_weight: 0.20,
                tilt_weight: 0.0,
                random_jitter: 0.75,
                min_value: 0.15,
            },
            opacity_dynamics: DynamicMapping {
                pressure_weight: 0.50,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.45,
                min_value: 0.25,
            },
            flow_dynamics: DynamicMapping::fixed(0.85),
            angle_jitter: 360.0,
            grain_enabled: true,
            grain_penetration: 0.35,
            grain_blend_mode: 1,
            wet_edge_strength: 0.45,
            wet_edge_width: 0.20,
            hue_jitter: 0.03,
            saturation_jitter: 0.08,
            brightness_jitter: 0.08,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-fx-31".into(),
            name: "星尘光斑粒子".into(),
            category: "特效".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 702,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 38.0,
            spacing_ratio: 0.40,
            scatter_radius: 1.80,
            count_per_step: 8,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.30,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.80,
                min_value: 0.10,
            },
            opacity_dynamics: DynamicMapping {
                pressure_weight: 0.40,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.65,
                min_value: 0.20,
            },
            flow_dynamics: DynamicMapping::fixed(0.90),
            angle_jitter: 360.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.08,
            saturation_jitter: 0.12,
            brightness_jitter: 0.15,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-fx-32".into(),
            name: "斑驳旧纸肌理刷".into(),
            category: "特效".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 703,
            roundness: 0.95,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 110.0,
            spacing_ratio: 0.25,
            scatter_radius: 0.50,
            count_per_step: 2,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.25,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.30,
                min_value: 0.60,
            },
            opacity_dynamics: DynamicMapping::pressure(0.55, 0.10),
            flow_dynamics: DynamicMapping::fixed(0.28),
            angle_jitter: 360.0,
            grain_enabled: true,
            grain_penetration: 0.60,
            grain_blend_mode: 1,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.02,
            saturation_jitter: 0.05,
            brightness_jitter: 0.06,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-fx-33".into(),
            name: "植被草叶散布笔".into(),
            category: "特效".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 704,
            roundness: 0.45,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 42.0,
            spacing_ratio: 0.22,
            scatter_radius: 0.85,
            count_per_step: 5,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping {
                pressure_weight: 0.45,
                speed_weight: 0.0,
                tilt_weight: 0.0,
                random_jitter: 0.45,
                min_value: 0.35,
            },
            opacity_dynamics: DynamicMapping::fixed(0.95),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 65.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.05,
            saturation_jitter: 0.10,
            brightness_jitter: 0.12,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== 八、橡皮类 (2款) ====================
        BrushDescriptor {
            uuid: "builtin-eraser-34".into(),
            name: "硬边精准橡皮擦".into(),
            category: "橡皮".into(),
            is_built_in: true,
            is_eraser: true,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 24.0,
            spacing_ratio: 0.04,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.45, 0.50),
            opacity_dynamics: DynamicMapping::fixed(1.0),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },
        BrushDescriptor {
            uuid: "builtin-eraser-35".into(),
            name: "柔边减淡橡皮擦".into(),
            category: "橡皮".into(),
            is_built_in: true,
            is_eraser: true,
            dab_texture_id: 601,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: false,
            default_size: 55.0,
            spacing_ratio: 0.05,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.50, 0.45),
            opacity_dynamics: DynamicMapping::pressure(0.80, 0.10),
            flow_dynamics: DynamicMapping::fixed(0.35),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        },

        // ==================== v1.0.2 柳叶笔 (3款 + 柳叶橡皮) ====================
        BrushDescriptor {
            uuid: "builtin-willow-36".into(),
            name: "经典柳叶剪影笔".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 64.0,
            spacing_ratio: 0.10,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.08,
            taper_end: 0.10,
            size_dynamics: DynamicMapping::pressure(0.35, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.45, 0.35),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.35,
            willow: WillowBrushSettings {
                enabled: true,
                fill_mode: 0,
                winding_rule: 0,
                max_width_px: 64.0,
                taper_sharpness: 0.65,
                contour_smooth: 0.55,
                edge_feather_px: 0.0,
            },
        },
        BrushDescriptor {
            uuid: "builtin-willow-37".into(),
            name: "发丝精细柳叶笔".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 14.0,
            spacing_ratio: 0.08,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.02,
            taper_end: 0.02,
            size_dynamics: DynamicMapping::pressure(0.85, 0.30),
            opacity_dynamics: DynamicMapping::pressure(0.35, 0.55),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings {
                enabled: true,
                fill_mode: 1,
                winding_rule: 0,
                max_width_px: 14.0,
                taper_sharpness: 0.85,
                contour_smooth: 0.35,
                edge_feather_px: 0.0,
            },
        },
        BrushDescriptor {
            uuid: "builtin-willow-38".into(),
            name: "水墨飞白柳叶笔".into(),
            category: "水墨".into(),
            is_built_in: true,
            is_eraser: false,
            dab_texture_id: 101,
            roundness: 0.85,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 48.0,
            spacing_ratio: 0.12,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.12,
            taper_end: 0.16,
            size_dynamics: DynamicMapping::pressure(0.55, 0.40),
            opacity_dynamics: DynamicMapping::pressure(0.50, 0.30),
            flow_dynamics: DynamicMapping::fixed(0.95),
            angle_jitter: 0.0,
            grain_enabled: true,
            grain_penetration: 0.55,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.25,
            willow: WillowBrushSettings {
                enabled: true,
                fill_mode: 1,
                winding_rule: 1,
                max_width_px: 48.0,
                taper_sharpness: 0.55,
                contour_smooth: 0.50,
                edge_feather_px: 2.5,
            },
        },
        BrushDescriptor {
            uuid: "builtin-willow-39".into(),
            name: "柳叶橡皮".into(),
            category: "橡皮".into(),
            is_built_in: true,
            is_eraser: true,
            dab_texture_id: 0,
            roundness: 1.0,
            base_angle_deg: 0.0,
            follow_stroke_dir: true,
            default_size: 36.0,
            spacing_ratio: 0.10,
            scatter_radius: 0.0,
            count_per_step: 1,
            taper_start: 0.0,
            taper_end: 0.0,
            size_dynamics: DynamicMapping::pressure(0.45, 0.55),
            opacity_dynamics: DynamicMapping::pressure(0.45, 0.45),
            flow_dynamics: DynamicMapping::fixed(1.0),
            angle_jitter: 0.0,
            grain_enabled: false,
            grain_penetration: 0.0,
            grain_blend_mode: 0,
            wet_edge_strength: 0.0,
            wet_edge_width: 0.10,
            hue_jitter: 0.0,
            saturation_jitter: 0.0,
            brightness_jitter: 0.0,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings {
                enabled: true,
                fill_mode: 0,
                winding_rule: 0,
                max_width_px: 36.0,
                taper_sharpness: 0.60,
                contour_smooth: 0.50,
                edge_feather_px: 0.0,
            },
        },
    ]
}

// ============================================================================
// Parameter validation & dynamic mapping
// ============================================================================

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

impl DynamicMapping {
    /// Evaluates a 4-dimensional mapping (pressure / speed / tilt / random)
    /// into a clamped [min_value, 1.0] multiplier. A mapping with all zero
    /// weights is a constant equal to min_value (DynamicMapping::fixed).
    pub fn evaluate(&self, pressure: f32, speed: f32, tilt: f32, random: f32) -> f32 {
        let p = finite_or(pressure, 1.0).clamp(0.0, 1.0);
        let sp = finite_or(speed, 0.0).clamp(0.0, 1.0);
        let tl = finite_or(tilt, 0.0).clamp(0.0, 1.0);
        let rn = finite_or(random, 0.5).clamp(0.0, 1.0);
        let min_v = finite_or(self.min_value, 0.0).clamp(0.0, 1.0);
        let pw = finite_or(self.pressure_weight, 0.0).clamp(-1.0, 1.0);
        let sw = finite_or(self.speed_weight, 0.0).clamp(-1.0, 1.0);
        let tw = finite_or(self.tilt_weight, 0.0).clamp(0.0, 1.0);
        let rj = finite_or(self.random_jitter, 0.0).clamp(0.0, 1.0);
        if pw == 0.0 && sw == 0.0 && tw == 0.0 && rj == 0.0 {
            return min_v;
        }
        let raw = 1.0 + pw * (p - 1.0) + sw * sp + tw * tl + rj * (rn * 2.0 - 1.0);
        raw.clamp(min_v, 1.0)
    }

    pub fn is_fixed(&self) -> bool {
        self.pressure_weight == 0.0
            && self.speed_weight == 0.0
            && self.tilt_weight == 0.0
            && self.random_jitter == 0.0
    }

    pub fn sanitize(&mut self) {
        self.pressure_weight = finite_or(self.pressure_weight, 0.0).clamp(-1.0, 1.0);
        self.speed_weight = finite_or(self.speed_weight, 0.0).clamp(-1.0, 1.0);
        self.tilt_weight = finite_or(self.tilt_weight, 0.0).clamp(0.0, 1.0);
        self.random_jitter = finite_or(self.random_jitter, 0.0).clamp(0.0, 1.0);
        self.min_value = finite_or(self.min_value, 0.0).clamp(0.0, 1.0);
    }
}

impl BrushDescriptor {
    /// Clamps every parameter into the documented v0.7 FR-702 ranges and
    /// repairs non-finite values coming from hand-edited JSON or corrupted
    /// brush packs. Never panics.
    pub fn sanitize(&mut self) {
        if self.uuid.trim().is_empty() {
            self.uuid = "custom-unnamed".to_string();
        }
        self.uuid = self.uuid.trim().to_string();
        if self.name.trim().is_empty() {
            self.name = "未命名笔刷".to_string();
        }
        self.name = self.name.trim().to_string();
        if !CATEGORIES.contains(&self.category.as_str()) {
            self.category = "素描".to_string();
        }
        self.roundness = finite_or(self.roundness, 1.0).clamp(0.05, 1.0);
        self.base_angle_deg = finite_or(self.base_angle_deg, 0.0).rem_euclid(360.0);
        self.default_size = finite_or(self.default_size, 16.0).clamp(1.0, 300.0);
        self.spacing_ratio = finite_or(self.spacing_ratio, 0.10).clamp(0.02, 2.0);
        self.scatter_radius = finite_or(self.scatter_radius, 0.0).clamp(0.0, 3.0);
        self.count_per_step = self.count_per_step.clamp(1, 16);
        self.taper_start = finite_or(self.taper_start, 0.0).clamp(0.0, 1.0);
        self.taper_end = finite_or(self.taper_end, 0.0).clamp(0.0, 1.0);
        self.size_dynamics.sanitize();
        self.opacity_dynamics.sanitize();
        self.flow_dynamics.sanitize();
        self.angle_jitter = finite_or(self.angle_jitter, 0.0).clamp(0.0, 360.0);
        self.grain_penetration = finite_or(self.grain_penetration, 0.0).clamp(0.0, 1.0);
        self.grain_blend_mode = self.grain_blend_mode.min(1);
        self.wet_edge_strength = finite_or(self.wet_edge_strength, 0.0).clamp(0.0, 1.0);
        self.wet_edge_width = finite_or(self.wet_edge_width, 0.10).clamp(0.05, 0.40);
        self.hue_jitter = finite_or(self.hue_jitter, 0.0).clamp(0.0, 0.5);
        self.saturation_jitter = finite_or(self.saturation_jitter, 0.0).clamp(0.0, 0.5);
        self.brightness_jitter = finite_or(self.brightness_jitter, 0.0).clamp(0.0, 0.5);
        self.blend.sanitize();
        self.impasto_depth = finite_or(self.impasto_depth, 0.0);
        if !self.impasto_depth.is_finite() || self.impasto_depth < 0.0 {
            self.impasto_depth = 0.0;
        }
        self.impasto_depth = self.impasto_depth.clamp(0.0, 2.0);
        self.willow = self.willow.clone().sanitized();
    }

    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut desc: BrushDescriptor =
            serde_json::from_str(text).map_err(|e| format!("笔刷参数解析失败: {}", e))?;
        desc.sanitize();
        Ok(desc)
    }

    pub fn category_index(&self) -> usize {
        CATEGORIES
            .iter()
            .position(|c| *c == self.category)
            .unwrap_or(0)
    }

    pub fn is_soft_round(&self) -> bool {
        self.dab_texture_id == 0
    }
}

// ============================================================================
// Deterministic Xoshiro256++ PRNG & color jitter
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xoshiro256PlusPlus {
    s: [u64; 4],
}

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Xoshiro256PlusPlus {
    pub fn new(seed: u64) -> Self {
        let mut st = seed;
        let s = [
            splitmix64(&mut st),
            splitmix64(&mut st),
            splitmix64(&mut st),
            splitmix64(&mut st),
        ];
        Self { s }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[0]
            .wrapping_add(self.s[3])
            .rotate_left(23)
            .wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform float in [0, 1).
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / 16_777_216.0
    }

    #[inline]
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

#[inline]
fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 { t += 1.0; }
    if t > 1.0 { t -= 1.0; }
    if t < 1.0 / 6.0 { return p + (q - p) * 6.0 * t; }
    if t < 0.5 { return q; }
    if t < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - t) * 6.0; }
    p
}

pub fn argb_to_hsb(argb: u32) -> (f32, f32, f32) {
    let r = ((argb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((argb >> 8) & 0xFF) as f32 / 255.0;
    let b = (argb & 0xFF) as f32 / 255.0;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let mut h = if d <= 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    if h < 0.0 { h += 1.0; }
    let s = if mx <= 1e-6 { 0.0 } else { d / mx };
    (h, s, mx)
}

pub fn hsb_to_argb(h: f32, s: f32, b: f32) -> u32 {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let v = b.clamp(0.0, 1.0);
    let (r, g, bl) = if s <= 1e-6 {
        (v, v, v)
    } else {
        let q = if v < 0.5 { v * (1.0 + s) } else { v + s - v * s };
        let p = 2.0 * v - q;
        (
            hue_to_rgb(p, q, h + 1.0 / 3.0),
            hue_to_rgb(p, q, h),
            hue_to_rgb(p, q, h - 1.0 / 3.0),
        )
    };
    let to8 = |x: f32| -> u32 { (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32 };
    0xFF00_0000 | (to8(r) << 16) | (to8(g) << 8) | to8(bl)
}

pub fn jitter_color_argb(
    argb: u32,
    hue_jitter: f32,
    sat_jitter: f32,
    bright_jitter: f32,
    r1: f32,
    r2: f32,
    r3: f32,
) -> u32 {
    if argb == 0 {
        return 0xFF1E1E24;
    }
    let (mut h, mut s, mut b) = argb_to_hsb(argb);
    h = (h + (r1 * 2.0 - 1.0) * hue_jitter).rem_euclid(1.0);
    s = (s + (r2 * 2.0 - 1.0) * sat_jitter).clamp(0.0, 1.0);
    b = (b + (r3 * 2.0 - 1.0) * bright_jitter).clamp(0.0, 1.0);
    let alpha = (argb >> 24) & 0xFF;
    (hsb_to_argb(h, s, b) & 0x00FF_FFFF) | ((if alpha == 0 { 0xFF } else { alpha }) << 24)
}

#[inline]
fn normalize_tilt(tilt_rad: f32) -> f32 {
    if tilt_rad.is_finite() {
        tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2) / std::f32::consts::FRAC_PI_2
    } else {
        0.0
    }
}

/// Fully parameterized v0.7 dab consumed by the CPU tile rasterizer and the
/// GPU instanced dab batcher (36-byte instance layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct V07Dab {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    pub orientation_rad: f32,
    pub radius_y: f32,
    pub rotation_rad: f32,
    pub flow: f32,
    pub opacity: f32,
    pub wet_edge_strength: f32,
    pub wet_edge_width: f32,
    pub color_argb: u32,
    pub texture_id: u32,
    pub grain_enabled: bool,
    pub grain_penetration: f32,
    pub grain_blend_mode: u8,
    pub is_v07: bool,
}

impl V07Dab {
    /// Per-instance GPU batch layout: [center_x, center_y, radius_x,
    /// radius_y, rotation_rad, premul_r, premul_g, premul_b, premul_a]
    /// (9 x f32 = 36 bytes).
    pub fn instance_data(&self) -> [f32; 9] {
        let [r, g, b, a] = crate::layer::argb_to_rgba(self.color_argb);
        let alpha = (a as f32 / 255.0) * self.opacity.clamp(0.0, 1.0);
        [
            self.x,
            self.y,
            self.radius.max(0.05),
            self.radius_y.max(0.05),
            self.rotation_rad,
            (r as f32 / 255.0) * alpha,
            (g as f32 / 255.0) * alpha,
            (b as f32 / 255.0) * alpha,
            alpha,
        ]
    }
}

/// Deterministic per-stroke dab generator for v0.7 BrushDescriptor strokes.
#[derive(Debug, Clone)]
pub struct V07StrokeGenerator {
    pub desc: BrushDescriptor,
    pub base_size: f32,
    pub stroke_opacity: f32,
    pub color_argb: u32,
    pub rng: Xoshiro256PlusPlus,
    pub last_x: f32,
    pub last_y: f32,
    pub carry: f32,
    pub dist: f32,
    pub pressure: f32,
    pub speed: f32,
    pub tilt: f32,
    pub direction: f32,
    pub started: bool,
    pub moved: bool,
    last_size_factor: f32,
    last_pressure: f32,
    pub total_dabs: usize,
}

impl V07StrokeGenerator {
    pub fn new(
        desc: &BrushDescriptor,
        base_size: f32,
        stroke_opacity: f32,
        color_argb: u32,
        seed: u64,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> Self {
        let mut d = desc.clone();
        d.sanitize();
        let base = if base_size.is_finite() && base_size > 0.0 {
            base_size.clamp(1.0, 300.0)
        } else {
            d.default_size
        };
        Self {
            desc: d,
            base_size: base,
            stroke_opacity: finite_or(stroke_opacity, 1.0).clamp(0.0, 1.0),
            color_argb,
            rng: Xoshiro256PlusPlus::new(seed),
            last_x: p.x,
            last_y: p.y,
            carry: 0.0,
            dist: 0.0,
            pressure: finite_or(p.pressure, 1.0).clamp(0.0, 1.0),
            speed: 0.0,
            tilt: normalize_tilt(tilt_rad),
            direction: if orientation_rad.is_finite() { orientation_rad } else { 0.0 },
            started: false,
            moved: false,
            last_size_factor: 1.0,
            last_pressure: finite_or(p.pressure, 1.0).clamp(0.0, 1.0),
            total_dabs: 0,
        }
    }

    pub fn initial_dabs(
        &mut self,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
    ) -> Vec<V07Dab> {
        if self.started {
            return Vec::new();
        }
        self.started = true;
        self.last_x = p.x;
        self.last_y = p.y;
        self.dist = 0.0;
        self.pressure = finite_or(p.pressure, 1.0).clamp(0.0, 1.0);
        self.tilt = normalize_tilt(tilt_rad);
        self.direction = if orientation_rad.is_finite() { orientation_rad } else { 0.0 };
        let taper = if self.desc.taper_start > 0.0 { 0.20 } else { 1.0 };
        self.last_size_factor = taper;
        self.last_pressure = self.pressure;
        let out = self.emit_at(p.x, p.y, self.direction, taper, true);
        self.total_dabs += out.len();
        out
    }

    /// Feeds one stroke sample. Speed is derived from the sample chord and
    /// dt_ms; residual arc length keeps dab spacing even across events.
    pub fn push_point(
        &mut self,
        p: StrokePoint,
        tilt_rad: f32,
        orientation_rad: f32,
        dt_ms: f32,
    ) -> Vec<V07Dab> {
        if !self.started {
            return self.initial_dabs(p, tilt_rad, orientation_rad);
        }
        let dx = finite_or(p.x, self.last_x) - self.last_x;
        let dy = finite_or(p.y, self.last_y) - self.last_y;
        let chord = (dx * dx + dy * dy).sqrt();
        if !chord.is_finite() || chord < 0.02 {
            self.pressure = finite_or(p.pressure, self.pressure).clamp(0.0, 1.0);
            self.tilt = normalize_tilt(tilt_rad);
            return Vec::new();
        }
        self.moved = true;
        self.direction = dy.atan2(dx);
        let dt = if dt_ms.is_finite() && dt_ms > 0.0 { dt_ms.max(1.0) } else { 8.0 };
        self.speed = ((chord / dt) * 0.5).clamp(0.0, 1.0);
        let p0_pressure = self.pressure;
        let p1_pressure = finite_or(p.pressure, 1.0).clamp(0.0, 1.0);
        let p0_tilt = self.tilt;
        let p1_tilt = normalize_tilt(tilt_rad);
        let start_x = self.last_x;
        let start_y = self.last_y;
        let max_step = (self.base_size * 0.035).clamp(0.35, 3.0);
        let steps = ((chord / max_step).ceil() as usize).clamp(1, 1024);
        let mut out: Vec<V07Dab> = Vec::new();
        let mut prev_x = start_x;
        let mut prev_y = start_y;
        for i in 1..=steps {
            if out.len() >= MAX_DAB_INSTANCES_PER_FRAME {
                break;
            }
            let t = i as f32 / steps as f32;
            let x = start_x + dx * t;
            let y = start_y + dy * t;
            let seg = ((x - prev_x).powi(2) + (y - prev_y).powi(2)).sqrt();
            self.carry += seg;
            self.dist += seg;
            prev_x = x;
            prev_y = y;
            let pressure = p0_pressure + (p1_pressure - p0_pressure) * t;
            let tilt = p0_tilt + (p1_tilt - p0_tilt) * t;
            self.pressure = pressure;
            self.tilt = tilt;
            let mut guard = 0;
            loop {
                let size_factor = self
                    .desc
                    .size_dynamics
                    .evaluate(pressure, self.speed, tilt, 0.5)
                    .clamp(0.05, 1.5);
                let diameter = (self.base_size * size_factor).clamp(0.5, 300.0);
                let spacing = (diameter * self.desc.spacing_ratio).max(0.30);
                if self.carry < spacing || guard >= 256 || out.len() >= MAX_DAB_INSTANCES_PER_FRAME {
                    break;
                }
                self.carry -= spacing;
                guard += 1;
                let start_len = (self.desc.taper_start * self.base_size * 4.0).max(0.001);
                let taper = if self.desc.taper_start > 0.0 {
                    (0.20 + 0.80 * (self.dist / start_len).min(1.0)).clamp(0.05, 1.0)
                } else {
                    1.0
                };
                let dabs = self.emit_at(x, y, self.direction, taper, true);
                for d in &dabs {
                    self.last_size_factor = (d.radius * 2.0 / self.base_size.max(0.001)).clamp(0.05, 2.0);
                }
                self.total_dabs += dabs.len();
                out.extend(dabs);
            }
        }
        self.last_x = start_x + dx;
        self.last_y = start_y + dy;
        self.last_pressure = p1_pressure;
        self.pressure = p1_pressure;
        self.tilt = p1_tilt;
        if out.len() > MAX_DAB_INSTANCES_PER_FRAME {
            out.truncate(MAX_DAB_INSTANCES_PER_FRAME);
        }
        out
    }

    /// Emits a tapered trailing run of dabs when the stroke ends so that
    /// taper_end works even though input events stop before the stroke does.
    pub fn finish_dabs(&mut self) -> Vec<V07Dab> {
        if !self.started || self.desc.taper_end <= 0.0 {
            return Vec::new();
        }
        let tail_len = self.desc.taper_end * self.base_size * 4.0;
        if tail_len < 0.5 {
            return Vec::new();
        }
        let count = ((tail_len / (self.base_size * 0.25).max(0.8)).ceil() as usize).clamp(2, 16);
        let dir = self.direction;
        let sx = self.last_x;
        let sy = self.last_y;
        let size0 = self.last_size_factor.clamp(0.20, 1.5);
        let mut out = Vec::new();
        for i in 1..=count {
            let t = i as f32 / count as f32;
            let x = sx + dir.cos() * tail_len * t;
            let y = sy + dir.sin() * tail_len * t;
            self.pressure = (self.last_pressure * (1.0 - 0.7 * t)).clamp(0.05, 1.0);
            let taper = (size0 * (1.0 - 0.85 * t)).clamp(0.03, 1.0);
            let dabs = self.emit_at(x, y, dir, taper, false);
            self.total_dabs += dabs.len();
            out.extend(dabs);
        }
        if out.len() > MAX_DAB_INSTANCES_PER_FRAME {
            out.truncate(MAX_DAB_INSTANCES_PER_FRAME);
        }
        out
    }

    fn emit_at(&mut self, x: f32, y: f32, dir: f32, taper: f32, allow_scatter: bool) -> Vec<V07Dab> {
        let d = self.desc.clone();
        let count = d.count_per_step.clamp(1, 16) as usize;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let rnd_size = self.rng.next_f32();
            let rnd_op = self.rng.next_f32();
            let rnd_flow = self.rng.next_f32();
            let rnd_angle = self.rng.next_f32();
            let rnd_scatter = self.rng.next_f32();
            let rnd_scatter_dir = self.rng.next_f32();
            let rnd_h = self.rng.next_f32();
            let rnd_s = self.rng.next_f32();
            let rnd_b = self.rng.next_f32();

            let size_m = d.size_dynamics.evaluate(self.pressure, self.speed, self.tilt, rnd_size);
            let op_m = d.opacity_dynamics.evaluate(self.pressure, self.speed, self.tilt, rnd_op);
            let flow_m = d.flow_dynamics.evaluate(self.pressure, self.speed, self.tilt, rnd_flow);

            let mut px = x;
            let mut py = y;
            if allow_scatter && d.scatter_radius > 0.0 {
                let scatter_r = d.scatter_radius * self.base_size;
                if count > 1 {
                    // multi-particle brushes scatter inside a disk (splatter, foliage)
                    let ang = rnd_scatter_dir * std::f32::consts::TAU;
                    let rad = rnd_scatter.sqrt() * scatter_r;
                    px += ang.cos() * rad;
                    py += ang.sin() * rad;
                } else {
                    let perp = dir + std::f32::consts::FRAC_PI_2;
                    let off = (rnd_scatter * 2.0 - 1.0) * scatter_r;
                    px += perp.cos() * off;
                    py += perp.sin() * off;
                }
            }

            let diameter = (self.base_size * size_m * taper).clamp(0.5, 300.0);
            let radius = (diameter * 0.5).max(0.05);
            let radius_y = (radius * d.roundness.clamp(0.05, 1.0)).max(0.05);
            let base_angle = d.base_angle_deg.to_radians();
            let follow = if d.follow_stroke_dir { dir } else { 0.0 };
            let jitter = (rnd_angle * 2.0 - 1.0) * d.angle_jitter.to_radians() * 0.5;
            let rotation = base_angle + follow + jitter;
            let color = if d.hue_jitter > 0.0 || d.saturation_jitter > 0.0 || d.brightness_jitter > 0.0 {
                jitter_color_argb(
                    self.color_argb,
                    d.hue_jitter,
                    d.saturation_jitter,
                    d.brightness_jitter,
                    rnd_h,
                    rnd_s,
                    rnd_b,
                )
            } else {
                self.color_argb
            };
            out.push(V07Dab {
                x: px,
                y: py,
                radius,
                pressure: self.pressure,
                tilt_rad: self.tilt * std::f32::consts::FRAC_PI_2,
                orientation_rad: dir,
                radius_y,
                rotation_rad: rotation,
                flow: flow_m,
                opacity: op_m * self.stroke_opacity,
                wet_edge_strength: d.wet_edge_strength,
                wet_edge_width: d.wet_edge_width,
                color_argb: color,
                texture_id: d.dab_texture_id,
                grain_enabled: d.grain_enabled,
                grain_penetration: d.grain_penetration,
                grain_blend_mode: d.grain_blend_mode,
                is_v07: true,
            });
        }
        out
    }
}

/// Caps a batch of dabs to the QA particle budget (1500 instances/frame).
pub fn clamp_dab_budget(dabs: &mut Vec<V07Dab>, max_instances: usize) {
    if dabs.len() > max_instances {
        dabs.truncate(max_instances);
    }
}

// ============================================================================
// Dab texture registry (procedural built-ins + imported custom 256x256 maps)
// ============================================================================

static DAB_TEXTURES: OnceLock<Mutex<HashMap<u32, Arc<Vec<u8>>>>> = OnceLock::new();

fn texture_registry() -> &'static Mutex<HashMap<u32, Arc<Vec<u8>>>> {
    DAB_TEXTURES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_ignore_poison<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn register_dab_texture(texture_id: u32, pixels: Vec<u8>) {
    if pixels.len() != CUSTOM_TEXTURE_PIXELS {
        return;
    }
    texture_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(texture_id, Arc::new(pixels));
}

pub fn unregister_dab_texture(texture_id: u32) {
    lock_ignore_poison(texture_registry()).remove(&texture_id);
}

/// Looks up a texture in the global registry, synthesizing deterministic
/// procedural built-in dab maps (IDs 101..704) on first access. Texture ID 0
/// is the analytic Gaussian round tip and returns None here.
pub fn dab_texture_pixels(texture_id: u32) -> Option<Arc<Vec<u8>>> {
    if texture_id == 0 {
        return None;
    }
    if let Some(found) = lock_ignore_poison(texture_registry()).get(&texture_id).cloned() {
        return Some(found);
    }
    if texture_id >= FIRST_CUSTOM_TEXTURE_ID {
        return None;
    }
    let generated = Arc::new(generate_procedural_dab_texture(texture_id));
    texture_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(texture_id, generated.clone());
    Some(generated)
}

#[inline]
fn hash2(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let xi = x.floor();
    let yi = y.floor();
    let tx = x - xi;
    let ty = y - yi;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let x0 = xi as i32;
    let y0 = yi as i32;
    let n00 = hash2(x0 as u32, y0 as u32, seed);
    let n10 = hash2((x0 + 1) as u32, y0 as u32, seed);
    let n01 = hash2(x0 as u32, (y0 + 1) as u32, seed);
    let n11 = hash2((x0 + 1) as u32, (y0 + 1) as u32, seed);
    let a = n00 + (n10 - n00) * sx;
    let b = n01 + (n11 - n01) * sx;
    a + (b - a) * sy
}

/// Deterministic procedural 256x256 single-channel dab alpha map for the
/// built-in texture IDs. Category (hundreds digit) selects the micro pattern:
/// 1 pencil graphite grain, 2 ink fiber/hair tip, 3 watercolor blotch,
/// 4 oil bristle streaks, 5 pastel tooth, 6 airbrush soft falloff, 7 FX noise.
pub fn generate_procedural_dab_texture(texture_id: u32) -> Vec<u8> {
    // Generate at 128x128 then bilinear upsample to 256x256: visually identical
    // micro-patterns with 4x less procedural noise work at startup.
    const SRC: usize = 64;
    const DST: usize = CUSTOM_TEXTURE_SIZE;
    let category = texture_id / 100;
    let seed = texture_id.wrapping_mul(2654435761);
    let mut small = vec![0u8; SRC * SRC];
    for sy in 0..SRC {
        let ny = ((sy as f32 + 0.5) / SRC as f32) * 2.0 - 1.0;
        for sx in 0..SRC {
            let nx = ((sx as f32 + 0.5) / SRC as f32) * 2.0 - 1.0;
            let r2 = nx * nx + ny * ny;
            if r2 >= 1.0 {
                continue;
            }
            let r = r2.sqrt();
            let radial = (1.0 - r * r).clamp(0.0, 1.0).sqrt();
            let pattern = match category {
                1 => {
                    let a = value_noise(nx * 28.0, ny * 28.0, seed);
                    let b = value_noise(nx * 70.0, ny * 70.0, seed.wrapping_add(7));
                    0.35 + 0.65 * (a * 0.65 + b * 0.35)
                }
                2 => {
                    let ang = ny.atan2(nx);
                    let bristle = value_noise(ang * 8.0, r * 5.0, seed);
                    let core = (1.0 - (r * 0.9).min(1.0)).powf(0.35);
                    (0.55 + 0.45 * bristle) * core
                }
                3 => {
                    let n1 = value_noise(nx * 5.0, ny * 5.0, seed);
                    let n2 = value_noise(nx * 12.0, ny * 12.0, seed.wrapping_add(11));
                    0.45 + 0.55 * (n1 * 0.7 + n2 * 0.3)
                }
                4 => {
                    let streak = value_noise(nx * 22.0, ny * 4.0, seed);
                    let fine = value_noise(nx * 48.0, ny * 6.0, seed.wrapping_add(3));
                    0.5 + 0.5 * (streak * 0.6 + fine * 0.4)
                }
                5 => {
                    let a = value_noise(nx * 18.0, ny * 18.0, seed);
                    let gate = ((a - 0.35) / 0.65).clamp(0.0, 1.0);
                    0.2 + 0.8 * gate
                }
                6 => (1.0 - r2).clamp(0.0, 1.0).powf(1.4),
                7 => {
                    let n1 = value_noise(nx * 10.0, ny * 10.0, seed);
                    let n2 = value_noise(nx * 32.0, ny * 32.0, seed.wrapping_add(5));
                    (0.25 + 0.75 * n1 * n2).clamp(0.0, 1.0)
                }
                _ => 0.85,
            };
            let edge = if category == 6 {
                radial.powf(0.5)
            } else {
                (1.0 - (r * 0.96).powf(8.0)).clamp(0.0, 1.0)
            };
            small[sy * SRC + sx] = (pattern * edge * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    let mut out = vec![0u8; CUSTOM_TEXTURE_PIXELS];
    let scale = SRC as f32 / DST as f32;
    for y in 0..DST {
        let fy = ((y as f32 + 0.5) * scale - 0.5).max(0.0);
        let y0 = (fy.floor() as usize).min(SRC - 1);
        let y1 = (y0 + 1).min(SRC - 1);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..DST {
            let fx = ((x as f32 + 0.5) * scale - 0.5).max(0.0);
            let x0 = (fx.floor() as usize).min(SRC - 1);
            let x1 = (x0 + 1).min(SRC - 1);
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            let p00 = small[y0 * SRC + x0] as f32;
            let p10 = small[y0 * SRC + x1] as f32;
            let p01 = small[y1 * SRC + x0] as f32;
            let p11 = small[y1 * SRC + x1] as f32;
            let a = p00 + (p10 - p00) * tx;
            let b = p01 + (p11 - p01) * tx;
            out[y * DST + x] = (a + (b - a) * ty + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Samples a registered dab texture at unit coordinates u,v in [0,1].
pub fn sample_dab_texture_unit(texture_id: u32, u: f32, v: f32) -> f32 {
    let Some(tex) = dab_texture_pixels(texture_id) else {
        return 0.0;
    };
    let n = CUSTOM_TEXTURE_SIZE as f32;
    let fx = (u.clamp(0.0, 1.0) * (n - 1.0));
    let fy = (v.clamp(0.0, 1.0) * (n - 1.0));
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(CUSTOM_TEXTURE_SIZE - 1);
    let y1 = (y0 + 1).min(CUSTOM_TEXTURE_SIZE - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let p00 = tex[y0 * CUSTOM_TEXTURE_SIZE + x0] as f32;
    let p10 = tex[y0 * CUSTOM_TEXTURE_SIZE + x1] as f32;
    let p01 = tex[y1 * CUSTOM_TEXTURE_SIZE + x0] as f32;
    let p11 = tex[y1 * CUSTOM_TEXTURE_SIZE + x1] as f32;
    let a = p00 + (p10 - p00) * tx;
    let b = p01 + (p11 - p01) * tx;
    ((a + (b - a) * ty) / 255.0).clamp(0.0, 1.0)
}

#[inline]
fn sample_texture_pixels(tex: &[u8], u: f32, v: f32) -> f32 {
    let n = CUSTOM_TEXTURE_SIZE as f32;
    let fx = u.clamp(0.0, 1.0) * (n - 1.0);
    let fy = v.clamp(0.0, 1.0) * (n - 1.0);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(CUSTOM_TEXTURE_SIZE - 1);
    let y1 = (y0 + 1).min(CUSTOM_TEXTURE_SIZE - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let p00 = tex[y0 * CUSTOM_TEXTURE_SIZE + x0] as f32;
    let p10 = tex[y0 * CUSTOM_TEXTURE_SIZE + x1] as f32;
    let p01 = tex[y1 * CUSTOM_TEXTURE_SIZE + x0] as f32;
    let p11 = tex[y1 * CUSTOM_TEXTURE_SIZE + x1] as f32;
    let a = p00 + (p10 - p00) * tx;
    let b = p01 + (p11 - p01) * tx;
    ((a + (b - a) * ty) / 255.0).clamp(0.0, 1.0)
}

/// Fast local alpha with the texture pixels already resolved (no lock per pixel).
#[inline]
pub fn dab_local_alpha_with(
    tex: Option<&[u8]>,
    texture_id: u32,
    nx: f32,
    ny: f32,
) -> f32 {
    let r2 = nx * nx + ny * ny;
    if r2 >= 1.0 {
        return 0.0;
    }
    if texture_id == 0 {
        let gaussian_edge = (-3.5_f32).exp();
        let g = (-3.5 * r2).exp();
        return ((g - gaussian_edge) / (1.0 - gaussian_edge)).clamp(0.0, 1.0);
    }
    let Some(tex) = tex else {
        return 0.0;
    };
    let edge = (1.0 - r2).clamp(0.0, 1.0).sqrt();
    let u = nx * 0.5 + 0.5;
    let v = ny * 0.5 + 0.5;
    sample_texture_pixels(tex, u, v) * edge
}

/// Local dab alpha at normalized tip coordinates nx,ny in [-1,1]. Texture ID
/// 0 uses the analytic Gaussian round tip (matches FR-701 texture 0).
pub fn dab_local_alpha(texture_id: u32, nx: f32, ny: f32) -> f32 {
    let r2 = nx * nx + ny * ny;
    if r2 >= 1.0 {
        return 0.0;
    }
    if texture_id == 0 {
        let gaussian_edge = (-3.5_f32).exp();
        let g = (-3.5 * r2).exp();
        return ((g - gaussian_edge) / (1.0 - gaussian_edge)).clamp(0.0, 1.0);
    }
    let edge = (1.0 - r2).clamp(0.0, 1.0).sqrt();
    let u = nx * 0.5 + 0.5;
    let v = ny * 0.5 + 0.5;
    sample_dab_texture_unit(texture_id, u, v) * edge
}

// ============================================================================
// Custom dab PNG import: luminosity, invert, edge softening, 256x256 resize
// ============================================================================

pub fn decode_image_rgba(path: &Path) -> Result<(usize, usize, Vec<u8>), String> {
    let file = fs::File::open(path).map_err(|e| format!("打开图片失败: {}", e))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("解析图片失败: {}", e))?;
    let buf_len = reader.output_buffer_size();
    let mut buf = vec![0u8; buf_len];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码图片失败: {}", e))?;
    let w = info.width as usize;
    let h = info.height as usize;
    let data = &buf[..info.buffer_size()];
    let mut rgba = vec![0u8; w * h * 4];
    let bpp = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err("不支持的索引色 PNG".to_string());
        }
    };
    for i in 0..w * h {
        let p = &data[i * bpp..i * bpp + bpp];
        let (r, g, b, a) = match bpp {
            1 => (p[0], p[0], p[0], 255),
            2 => (p[0], p[0], p[0], p[1]),
            3 => (p[0], p[1], p[2], 255),
            _ => (p[0], p[1], p[2], p[3]),
        };
        rgba[i * 4] = r;
        rgba[i * 4 + 1] = g;
        rgba[i * 4 + 2] = b;
        rgba[i * 4 + 3] = a;
    }
    Ok((w, h, rgba))
}

fn bilinear_resize_rgba(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * sh as f32 / dh as f32 - 0.5).max(0.0);
        let y0 = (fy.floor() as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5).max(0.0);
            let x0 = (fx.floor() as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            for c in 0..4 {
                let p00 = src[(y0 * sw + x0) * 4 + c] as f32;
                let p10 = src[(y0 * sw + x1) * 4 + c] as f32;
                let p01 = src[(y1 * sw + x0) * 4 + c] as f32;
                let p11 = src[(y1 * sw + x1) * 4 + c] as f32;
                let a = p00 + (p10 - p00) * tx;
                let b = p01 + (p11 - p01) * tx;
                out[(y * dw + x) * 4 + c] =
                    (a + (b - a) * ty + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Converts an arbitrary RGBA image into the 256x256 single-channel alpha
/// dab map. Luminosity rule: white = ink (255), black = transparent (0);
/// the invert toggle flips this mapping. Edge softening runs a 3x3 binomial
/// blur over the resized map.
pub fn process_custom_dab_rgba(rgba: &[u8], w: usize, h: usize, invert: bool) -> Vec<u8> {
    let resized = bilinear_resize_rgba(rgba, w, h, CUSTOM_TEXTURE_SIZE, CUSTOM_TEXTURE_SIZE);
    let n = CUSTOM_TEXTURE_SIZE;
    let mut gray = vec![0f32; CUSTOM_TEXTURE_PIXELS];
    for i in 0..CUSTOM_TEXTURE_PIXELS {
        let r = resized[i * 4] as f32;
        let g = resized[i * 4 + 1] as f32;
        let b = resized[i * 4 + 2] as f32;
        let a = resized[i * 4 + 3] as f32 / 255.0;
        let mut lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        if invert {
            lum = 1.0 - lum;
        }
        gray[i] = (lum * a).clamp(0.0, 1.0);
    }
    // Light edge softening: separable 1-2-1 blur.
    let mut tmp = vec![0f32; CUSTOM_TEXTURE_PIXELS];
    let mut out = vec![0u8; CUSTOM_TEXTURE_PIXELS];
    for y in 0..n {
        for x in 0..n {
            let xl = x.saturating_sub(1);
            let xr = (x + 1).min(n - 1);
            tmp[y * n + x] = 0.25 * gray[y * n + xl]
                + 0.5 * gray[y * n + x]
                + 0.25 * gray[y * n + xr];
        }
    }
    for y in 0..n {
        let yu = y.saturating_sub(1);
        let yd = (y + 1).min(n - 1);
        for x in 0..n {
            let v = 0.25 * tmp[yu * n + x] + 0.5 * tmp[y * n + x] + 0.25 * tmp[yd * n + x];
            out[y * n + x] = (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

pub fn encode_gray_png(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG 编码失败: {}", e))?;
        writer
            .write_image_data(data)
            .map_err(|e| format!("PNG 写入失败: {}", e))?;
    }
    Ok(buf)
}

pub fn encode_rgba_png(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG 编码失败: {}", e))?;
        writer
            .write_image_data(data)
            .map_err(|e| format!("PNG 写入失败: {}", e))?;
    }
    Ok(buf)
}

fn encode_indexed_png(width: u32, height: u32, palette: &[u8], indices: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(palette.to_vec());
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG 编码失败: {}", e))?;
        writer
            .write_image_data(indices)
            .map_err(|e| format!("PNG 写入失败: {}", e))?;
    }
    Ok(buf)
}

fn decode_gray_png_bytes(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("解析笔尖纹理失败: {}", e))?;
    let buf_len = reader.output_buffer_size();
    let mut buf = vec![0u8; buf_len];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码笔尖纹理失败: {}", e))?;
    let w = info.width as usize;
    let h = info.height as usize;
    if w != CUSTOM_TEXTURE_SIZE || h != CUSTOM_TEXTURE_SIZE {
        return Err("笔尖纹理尺寸必须为 256x256".to_string());
    }
    let data = &buf[..info.buffer_size()];
    let mut out = vec![0u8; CUSTOM_TEXTURE_PIXELS];
    match info.color_type {
        png::ColorType::Grayscale => out.copy_from_slice(&data[..CUSTOM_TEXTURE_PIXELS]),
        png::ColorType::GrayscaleAlpha => {
            for i in 0..CUSTOM_TEXTURE_PIXELS {
                out[i] = data[i * 2];
            }
        }
        png::ColorType::Rgb => {
            for i in 0..CUSTOM_TEXTURE_PIXELS {
                out[i] = ((data[i * 3] as u32 * 30 + data[i * 3 + 1] as u32 * 59 + data[i * 3 + 2] as u32 * 11) / 100) as u8;
            }
        }
        png::ColorType::Rgba => {
            for i in 0..CUSTOM_TEXTURE_PIXELS {
                out[i] = ((data[i * 4] as u32 * 30 + data[i * 4 + 1] as u32 * 59 + data[i * 4 + 2] as u32 * 11) / 100) as u8;
            }
        }
        png::ColorType::Indexed => return Err("不支持的索引色笔尖纹理".to_string()),
    }
    Ok(out)
}

fn decode_gray_png_file(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取笔尖纹理失败: {}", e))?;
    decode_gray_png_bytes(&bytes)
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i] as u32;
        let b1 = if i + 1 < data.len() { data[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { TABLE[(n & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

// ============================================================================
// Waveform thumbnails (128x128 PNG)
// ============================================================================

fn uuid_seed(uuid: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in uuid.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Renders a deterministic 128x128 RGBA waveform preview for a brush.
fn render_waveform_alpha_buffer(desc: &BrushDescriptor) -> (Vec<f32>, [f32; 3]) {
    let n = THUMB_SIZE;
    let mut d = desc.clone();
    d.sanitize();
    let mut rng =
        Xoshiro256PlusPlus::new((d.dab_texture_id as u64).wrapping_mul(0x9E37_79B9) ^ (d.default_size.to_bits() as u64));
    let base_radius = (d.default_size / 11.0).clamp(1.4, 9.0);
    let ink = if d.is_eraser {
        [0.30f32, 0.34, 0.42]
    } else if d.hue_jitter > 0.0 {
        [0.16f32, 0.20, 0.34]
    } else {
        [0.12f32, 0.12, 0.16]
    };
    let x0 = 10.0f32;
    let x1 = (n as f32) - 10.0;
    let samples = 28usize;
    let count = d.count_per_step.clamp(1, 2) as usize;
    let mut alpha_buf = vec![0f32; n * n];
    let tex_arc = if d.dab_texture_id != 0 {
        dab_texture_pixels(d.dab_texture_id)
    } else {
        None
    };
    let tex_slice = tex_arc.as_ref().map(|v| v.as_slice());
    for i in 0..samples {
        let t = i as f32 / (samples - 1) as f32;
        let cx = x0 + (x1 - x0) * t;
        let cy = n as f32 * 0.5
            + (t * std::f32::consts::PI * 1.35).sin() * (n as f32 * 0.16);
        let tap = {
            let ts = if d.taper_start > 0.0 {
                (0.25 + 0.75 * (t / d.taper_start.max(0.05)).min(1.0))
            } else {
                1.0
            };
            let te = if d.taper_end > 0.0 {
                (0.25 + 0.75 * ((1.0 - t) / d.taper_end.max(0.05)).min(1.0))
            } else {
                1.0
            };
            ts.min(te)
        };
        let dyn_size = 0.85 + 0.15 * (t * std::f32::consts::PI * 2.0).sin();
        let r = (base_radius * tap * dyn_size).clamp(0.7, 22.0);
        for _ in 0..count {
            let scat = if d.scatter_radius > 0.0 {
                (rng.next_f32() * 2.0 - 1.0) * d.scatter_radius * base_radius * 1.6
            } else {
                0.0
            };
            let ry = (r * d.roundness.clamp(0.15, 1.0)).max(0.6);
            let ang = d.base_angle_deg.to_radians()
                + if d.follow_stroke_dir {
                    (cy - n as f32 * 0.5) * 0.004 + t * 0.6
                } else {
                    0.0
                };
            let ca = ang.cos();
            let sa = ang.sin();
            let outer = r.max(ry) + 1.0;
            let px0 = ((cx - outer).floor() as i32).max(0) as usize;
            let px1 = ((cx + outer).ceil() as i32).min(n as i32) as usize;
            let py0 = ((cy + scat - outer).floor() as i32).max(0) as usize;
            let py1 = ((cy + scat + outer).ceil() as i32).min(n as i32) as usize;
            for py in py0..py1 {
                let dy = py as f32 + 0.5 - (cy + scat);
                for px in px0..px1 {
                    let dx = px as f32 + 0.5 - cx;
                    let u = dx * ca + dy * sa;
                    let v = -dx * sa + dy * ca;
                    let nx = u / r.max(0.05);
                    let ny = v / ry.max(0.05);
                    if nx * nx + ny * ny >= 1.0 {
                        continue;
                    }
                    let mut a =
                        dab_local_alpha_with(tex_slice, d.dab_texture_id, nx, ny);
                    if d.wet_edge_strength > 0.0 {
                        let rr = (nx * nx + ny * ny).sqrt();
                        let inner = 1.0 - d.wet_edge_width.clamp(0.05, 0.4);
                        if rr > inner {
                            let w = (rr - inner) / (1.0 - inner).max(0.001);
                            a = (a * (1.0 + d.wet_edge_strength * (std::f32::consts::PI * w).sin() * 0.7)).min(1.0);
                        }
                    }
                    let idx = py * n + px;
                    if a > alpha_buf[idx] {
                        alpha_buf[idx] = a;
                    }
                }
            }
        }
    }
    (alpha_buf, ink)
}

pub fn render_waveform_thumbnail_rgba(desc: &BrushDescriptor) -> Vec<u8> {
    let n = THUMB_SIZE;
    let (alpha_buf, ink) = render_waveform_alpha_buffer(desc);
    let mut buf = vec![0u8; n * n * 4];
    for i in 0..n * n {
        buf[i * 4] = 0xF6;
        buf[i * 4 + 1] = 0xF2;
        buf[i * 4 + 2] = 0xEA;
        buf[i * 4 + 3] = 0xFF;
    }
    for i in 0..n * n {
        let a = (alpha_buf[i] * 0.92).clamp(0.0, 1.0);
        if a <= 0.002 {
            continue;
        }
        let r = ink[0] * a + (buf[i * 4] as f32 / 255.0) * (1.0 - a);
        let g = ink[1] * a + (buf[i * 4 + 1] as f32 / 255.0) * (1.0 - a);
        let b = ink[2] * a + (buf[i * 4 + 2] as f32 / 255.0) * (1.0 - a);
        buf[i * 4] = (r * 255.0 + 0.5) as u8;
        buf[i * 4 + 1] = (g * 255.0 + 0.5) as u8;
        buf[i * 4 + 2] = (b * 255.0 + 0.5) as u8;
        buf[i * 4 + 3] = 0xFF;
    }
    buf
}

fn render_waveform_thumbnail_png(desc: &BrushDescriptor) -> Vec<u8> {
    let n = THUMB_SIZE;
    let (alpha_buf, ink) = render_waveform_alpha_buffer(desc);
    let bg = [0xF6u8, 0xF2, 0xEA];
    let mut palette = vec![0u8; 256 * 3];
    for idx in 0..256usize {
        let a = (idx as f32 / 255.0) * 0.92;
        for c in 0..3 {
            let bgc = bg[c] as f32 / 255.0;
            let v = ink[c] * a + bgc * (1.0 - a);
            palette[idx * 3 + c] = (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    let mut indices = vec![0u8; n * n];
    for i in 0..n * n {
        let a = (alpha_buf[i] * 0.92).clamp(0.0, 1.0);
        indices[i] = (a * 255.0 + 0.5) as u8;
    }
    encode_indexed_png(n as u32, n as u32, &palette, &indices).unwrap_or_default()
}

static THUMB_CACHE: OnceLock<Mutex<HashMap<Vec<u8>, Arc<String>>>> = OnceLock::new();

fn thumbnail_key(desc: &BrushDescriptor) -> Vec<u8> {
    let mut key = Vec::with_capacity(64);
    key.extend_from_slice(&desc.dab_texture_id.to_le_bytes());
    key.extend_from_slice(&(desc.is_eraser as u8).to_le_bytes());
    for v in [
        desc.roundness,
        desc.base_angle_deg,
        desc.default_size,
        desc.scatter_radius,
        desc.taper_start,
        desc.taper_end,
        desc.hue_jitter,
        desc.wet_edge_strength,
        desc.wet_edge_width,
    ] {
        key.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    key.push(desc.follow_stroke_dir as u8);
    key.extend_from_slice(&(desc.count_per_step as u32).to_le_bytes());
    key
}

/// 128x128 waveform PNG, cached per rendering-relevant descriptor fields.
pub fn brush_thumbnail_png(desc: &BrushDescriptor) -> Vec<u8> {
    render_waveform_thumbnail_png(desc)
}

pub fn brush_thumbnail_base64(desc: &BrushDescriptor) -> String {
    let key = thumbnail_key(desc);
    if let Some(cached) = lock_ignore_poison(THUMB_CACHE.get_or_init(|| Mutex::new(HashMap::new())))
        .get(&key)
        .cloned()
    {
        return cached.as_str().to_string();
    }
    let png = brush_thumbnail_png(desc);
    let b64 = base64_encode(&png);
    lock_ignore_poison(THUMB_CACHE.get_or_init(|| Mutex::new(HashMap::new())))
        .insert(key, Arc::new(b64.clone()));
    b64
}

// ============================================================================
// Brush library persistence (brush_library.json, lossesless migrations)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushGroup {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushLibraryData {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub builtin_overrides: HashMap<String, BrushDescriptor>,
    #[serde(default)]
    pub custom_brushes: Vec<BrushDescriptor>,
    #[serde(default)]
    pub custom_groups: Vec<BrushGroup>,
    #[serde(default)]
    pub group_assignments: HashMap<String, String>,
    #[serde(default)]
    pub selected_uuid: Option<String>,
    #[serde(default = "default_next_texture_id")]
    pub next_texture_id: u32,
    #[serde(default)]
    pub custom_textures: Vec<u32>,
}

fn default_schema_version() -> u32 {
    LIBRARY_SCHEMA_VERSION
}

fn default_next_texture_id() -> u32 {
    FIRST_CUSTOM_TEXTURE_ID
}

impl Default for BrushLibraryData {
    fn default() -> Self {
        Self {
            schema_version: LIBRARY_SCHEMA_VERSION,
            builtin_overrides: HashMap::new(),
            custom_brushes: Vec::new(),
            custom_groups: Vec::new(),
            group_assignments: HashMap::new(),
            selected_uuid: None,
            next_texture_id: FIRST_CUSTOM_TEXTURE_ID,
            custom_textures: Vec::new(),
        }
    }
}

pub struct BrushLibrary {
    pub data: BrushLibraryData,
    pub dir: Option<PathBuf>,
    pub load_error: bool,
    pub version: u64,
    /// True when brush_library.json existed on disk and was loaded cleanly.
    pub loaded_from_disk: bool,
    json_cache: Mutex<Option<(u64, String)>>,
}

fn atomic_replace_file(tmp: &Path, path: &Path) -> bool {
    match fs::rename(tmp, path) {
        Ok(()) => true,
        Err(_) => {
            #[cfg(target_os = "windows")]
            {
                if path.exists() {
                    let _ = fs::remove_file(path);
                    if fs::rename(tmp, path).is_ok() {
                        return true;
                    }
                }
            }
            let _ = fs::remove_file(tmp);
            false
        }
    }
}

/// FR-701/702: renders missing waveform thumbnails in parallel so loading a
/// large library (100+ brushes) stays under the 180 ms budget. Textures are
/// pre-generated concurrently before rasterizing waveforms.
fn prewarm_thumbnails(brushes: &[BrushDescriptor]) {
    let cache = THUMB_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut missing: Vec<(Vec<u8>, BrushDescriptor)> = Vec::new();
    {
        let guard = lock_ignore_poison(cache);
        for b in brushes {
            let key = thumbnail_key(b);
            if !guard.contains_key(&key) {
                missing.push((key, b.clone()));
            }
        }
    }
    if missing.is_empty() {
        return;
    }
    // Deduplicate keys within this batch.
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut work: Vec<(Vec<u8>, BrushDescriptor)> = Vec::new();
    for (key, desc) in missing {
        if seen.insert(key.clone()) {
            work.push((key, desc));
        }
    }
    let mut tex_ids: Vec<u32> = work
        .iter()
        .filter_map(|(_, d)| {
            if d.dab_texture_id != 0 && d.dab_texture_id < FIRST_CUSTOM_TEXTURE_ID {
                Some(d.dab_texture_id)
            } else {
                None
            }
        })
        .collect();
    tex_ids.sort_unstable();
    tex_ids.dedup();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8)
        .max(1);
    // Phase 1: pre-generate procedural textures in parallel.
    if threads > 1 && tex_ids.len() > 1 {
        let chunk = tex_ids.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for part in tex_ids.chunks(chunk) {
                scope.spawn(move || {
                    for &id in part {
                        let _ = dab_texture_pixels(id);
                    }
                });
            }
        });
    } else {
        for &id in &tex_ids {
            let _ = dab_texture_pixels(id);
        }
    }
    // Phase 2: render waveforms + encode PNG + base64 in parallel.
    let rendered: Vec<(Vec<u8>, String)> = if threads > 1 && work.len() > 1 {
        let chunk = work.len().div_ceil(threads);
        let results: Vec<Vec<(Vec<u8>, String)>> = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for part in work.chunks(chunk) {
                handles.push(scope.spawn(move || {
                    let mut local = Vec::with_capacity(part.len());
                    for (key, desc) in part {
                        let png = brush_thumbnail_png(desc);
                        local.push((key.clone(), base64_encode(&png)));
                    }
                    local
                }));
            }
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        results.into_iter().flatten().collect()
    } else {
        work.iter()
            .map(|(key, desc)| {
                let png = brush_thumbnail_png(desc);
                (key.clone(), base64_encode(&png))
            })
            .collect()
    };
    let mut guard = lock_ignore_poison(cache);
    for (key, b64) in rendered {
        guard.insert(key, Arc::new(b64));
    }
}

fn push_json_string(out: &mut String, s: &str) {
    if let Ok(escaped) = serde_json::to_string(s) {
        out.push_str(&escaped);
    } else {
        out.push_str("\"\"");
    }
}

fn write_atomic_with_backup(path: &Path, bytes: &[u8], backup: bool) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data");
    let tmp = parent.join(format!("{}.tmp", file_name));
    {
        let Ok(mut f) = fs::File::create(&tmp) else {
            return false;
        };
        if f.write_all(bytes).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        if f.sync_all().is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
    }
    if backup && path.exists() {
        let bak = parent.join(format!("{}.bak", file_name));
        let _ = fs::copy(path, bak);
    }
    atomic_replace_file(&tmp, path)
}

impl BrushLibrary {
    pub fn new_in_memory() -> Self {
        let mut lib = Self {
            data: BrushLibraryData::default(),
            dir: None,
            load_error: false,
            version: 1,
            loaded_from_disk: false,
            json_cache: Mutex::new(None),
        };
        lib.normalize();
        lib
    }

    pub fn textures_dir(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("brushes").join("textures"))
    }

    pub fn load(dir: Option<&Path>) -> Self {
        let mut lib = Self {
            data: BrushLibraryData::default(),
            dir: dir.map(|d| d.to_path_buf()),
            load_error: false,
            version: 1,
            loaded_from_disk: false,
            json_cache: Mutex::new(None),
        };
        if let Some(dir) = dir {
            let path = dir.join(LIBRARY_FILE);
            match fs::read_to_string(&path) {
                Ok(text) => match serde_json::from_str::<BrushLibraryData>(&text) {
                    Ok(data) => {
                        lib.data = data;
                        lib.loaded_from_disk = true;
                    }
                    Err(_) => {
                        // Keep 35 factory brushes in memory; never overwrite the
                        // corrupt file until the user explicitly saves.
                        lib.load_error = true;
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    lib.load_error = true;
                }
            }
            lib.load_custom_textures_from_disk();
        }
        lib.normalize();
        lib
    }

    fn load_custom_textures_from_disk(&self) {
        let Some(dir) = self.textures_dir() else {
            return;
        };
        for &id in &self.data.custom_textures {
            let path = dir.join(format!("{}.png", id));
            if let Ok(pixels) = decode_gray_png_file(&path) {
                register_dab_texture(id, pixels);
            }
        }
    }

    pub fn normalize(&mut self) {
        self.data.schema_version = LIBRARY_SCHEMA_VERSION;
        let factory: HashSet<String> = builtin_brushes().into_iter().map(|b| b.uuid).collect();
        // Validate builtin overrides: only factory UUIDs may override, and they
        // stay as built-in descriptors.
        let override_keys: Vec<String> = self.data.builtin_overrides.keys().cloned().collect();
        for key in override_keys {
            let mut remove = false;
            if !factory.contains(&key) {
                remove = true;
            } else if let Some(desc) = self.data.builtin_overrides.get_mut(&key) {
                desc.uuid = key.clone();
                desc.is_built_in = true;
                desc.sanitize();
            }
            if remove {
                self.data.builtin_overrides.remove(&key);
            }
        }
        // Deduplicate custom UUIDs and sanitize.
        let mut seen: HashSet<String> = factory;
        let mut deduped = Vec::with_capacity(self.data.custom_brushes.len());
        for mut b in std::mem::take(&mut self.data.custom_brushes) {
            b.is_built_in = false;
            b.sanitize();
            if seen.contains(&b.uuid) {
                let mut n = 1u32;
                loop {
                    let candidate = format!("{}-{}", b.uuid, n);
                    if !seen.contains(&candidate) {
                        b.uuid = candidate;
                        break;
                    }
                    n += 1;
                }
            }
            seen.insert(b.uuid.clone());
            deduped.push(b);
        }
        self.data.custom_brushes = deduped;
        // Drop assignments for unknown brushes/groups.
        let group_ids: HashSet<String> = self.data.custom_groups.iter().map(|g| g.id.clone()).collect();
        for g in &mut self.data.custom_groups {
            if g.id.trim().is_empty() {
                g.id = format!("group-{}", g.name.len());
            }
            if g.name.trim().is_empty() {
                g.name = "新分组".to_string();
            }
        }
        // Keep unique group ids.
        let mut seen_groups: HashSet<String> = HashSet::new();
        self.data.custom_groups.retain(|g| seen_groups.insert(g.id.clone()));
        self.data
            .group_assignments
            .retain(|uuid, gid| seen.contains(uuid) && group_ids.contains(gid));
        let used: HashSet<String> = self.data.group_assignments.keys().cloned().collect();
        let _ = used;
        // Texture ids and counters.
        let mut max_tex = FIRST_CUSTOM_TEXTURE_ID.saturating_sub(1);
        for &id in &self.data.custom_textures {
            max_tex = max_tex.max(id);
        }
        for b in self.data.custom_brushes.iter().chain(self.data.builtin_overrides.values()) {
            if b.dab_texture_id >= FIRST_CUSTOM_TEXTURE_ID {
                max_tex = max_tex.max(b.dab_texture_id);
            }
        }
        self.data.custom_textures.sort_unstable();
        self.data.custom_textures.dedup();
        self.data.next_texture_id = self
            .data
            .next_texture_id
            .max(FIRST_CUSTOM_TEXTURE_ID)
            .max(max_tex.saturating_add(1));
        let all = self.all_brushes();
        let valid_selected = self
            .data
            .selected_uuid
            .as_ref()
            .map(|u| all.iter().any(|b| &b.uuid == u))
            .unwrap_or(false);
        if !valid_selected {
            self.data.selected_uuid = all.first().map(|b| b.uuid.clone());
        }
        self.version = self.version.wrapping_add(1);
    }

    pub fn save(&mut self) -> bool {
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        let Ok(json) = serde_json::to_string_pretty(&self.data) else {
            return false;
        };
        let path = dir.join(LIBRARY_FILE);
        let ok = write_atomic_with_backup(&path, json.as_bytes(), true);
        if ok {
            self.load_error = false;
            self.version += 1;
        }
        ok
    }

    pub fn all_brushes(&self) -> Vec<BrushDescriptor> {
        let mut out = Vec::with_capacity(35 + self.data.custom_brushes.len());
        for b in builtin_brushes() {
            let desc = self
                .data
                .builtin_overrides
                .get(&b.uuid)
                .cloned()
                .unwrap_or(b);
            out.push(desc);
        }
        out.extend(self.data.custom_brushes.iter().cloned());
        out
    }

    pub fn get(&self, uuid: &str) -> Option<BrushDescriptor> {
        self.all_brushes().into_iter().find(|b| b.uuid == uuid)
    }

    pub fn is_builtin_uuid(&self, uuid: &str) -> bool {
        builtin_brushes().iter().any(|b| b.uuid == uuid)
    }

    pub fn is_modified(&self, uuid: &str) -> bool {
        if let Some(ov) = self.data.builtin_overrides.get(uuid) {
            let factory = builtin_brushes().into_iter().find(|b| b.uuid == uuid);
            return factory.map(|f| &f != ov).unwrap_or(false);
        }
        false
    }

    pub fn select(&mut self, uuid: &str) -> bool {
        if self.get(uuid).is_some() {
            self.data.selected_uuid = Some(uuid.to_string());
            true
        } else {
            false
        }
    }

    pub fn selected(&self) -> BrushDescriptor {
        let uuid = self
            .data
            .selected_uuid
            .clone()
            .unwrap_or_else(|| "builtin-sketch-01".to_string());
        self.get(&uuid)
            .unwrap_or_else(|| builtin_brushes().remove(0))
    }

    pub fn update(&mut self, mut desc: BrushDescriptor) -> Result<BrushDescriptor, String> {
        desc.sanitize();
        let uuid = desc.uuid.clone();
        if self.is_builtin_uuid(&uuid) {
            desc.is_built_in = true;
            let factory = builtin_brushes()
                .into_iter()
                .find(|b| b.uuid == uuid)
                .ok_or_else(|| "未找到内置笔刷".to_string())?;
            if factory == desc {
                self.data.builtin_overrides.remove(&uuid);
            } else {
                self.data.builtin_overrides.insert(uuid.clone(), desc.clone());
            }
            self.version += 1;
            return Ok(desc);
        }
        let Some(slot) = self.data.custom_brushes.iter_mut().find(|b| b.uuid == uuid) else {
            return Err("未找到自定义笔刷".to_string());
        };
        desc.is_built_in = false;
        *slot = desc.clone();
        self.version += 1;
        Ok(desc)
    }

    fn next_custom_uuid(&self) -> String {
        let mut n = self.data.custom_brushes.len() as u32 + 1;
        loop {
            let candidate = format!("custom-{:04}", n);
            let exists = self
                .data
                .custom_brushes
                .iter()
                .any(|b| b.uuid == candidate)
                || self.is_builtin_uuid(&candidate);
            if !exists {
                return candidate;
            }
            n += 1;
        }
    }

    pub fn duplicate(&mut self, uuid: &str) -> Result<BrushDescriptor, String> {
        let Some(mut copy) = self.get(uuid) else {
            return Err("未找到要复制的笔刷".to_string());
        };
        copy.uuid = self.next_custom_uuid();
        copy.name = format!("{} 副本", copy.name);
        copy.is_built_in = false;
        copy.sanitize();
        self.data.custom_brushes.push(copy.clone());
        self.version += 1;
        Ok(copy)
    }

    pub fn reset_builtin(&mut self, uuid: &str) -> bool {
        if self.data.builtin_overrides.remove(uuid).is_some() {
            self.version += 1;
            true
        } else {
            self.is_builtin_uuid(uuid)
        }
    }

    pub fn delete_custom(&mut self, uuid: &str) -> bool {
        let Some(pos) = self.data.custom_brushes.iter().position(|b| b.uuid == uuid) else {
            return false;
        };
        let removed = self.data.custom_brushes.remove(pos);
        self.data.group_assignments.remove(uuid);
        if self.data.selected_uuid.as_deref() == Some(uuid) {
            self.data.selected_uuid = builtin_brushes().first().map(|b| b.uuid.clone());
        }
        if removed.dab_texture_id >= FIRST_CUSTOM_TEXTURE_ID {
            let still_used = self
                .all_brushes()
                .iter()
                .any(|b| b.dab_texture_id == removed.dab_texture_id);
            if !still_used {
                self.data.custom_textures.retain(|id| *id != removed.dab_texture_id);
                unregister_dab_texture(removed.dab_texture_id);
                if let Some(dir) = self.textures_dir() {
                    let _ = fs::remove_file(dir.join(format!("{}.png", removed.dab_texture_id)));
                }
            }
        }
        self.version += 1;
        true
    }

    fn allocate_texture_id(&mut self) -> u32 {
        let id = self.data.next_texture_id.max(FIRST_CUSTOM_TEXTURE_ID);
        self.data.next_texture_id = id.saturating_add(1);
        id
    }

    /// FR-703: imports a PNG from gallery/canvas into a 256x256 single-channel
    /// custom dab texture, registers it, and links the brush to it.
    pub fn import_custom_dab_shape(
        &mut self,
        brush_uuid: &str,
        image_path: &Path,
        invert: bool,
    ) -> Result<u32, String> {
        let Some(mut desc) = self.get(brush_uuid) else {
            return Err("未找到目标笔刷".to_string());
        };
        let (w, h, rgba) = decode_image_rgba(image_path)?;
        if w == 0 || h == 0 {
            return Err("图片尺寸无效".to_string());
        }
        let pixels = process_custom_dab_rgba(&rgba, w, h, invert);
        let id = self.allocate_texture_id();
        register_dab_texture(id, pixels.clone());
        if let Some(dir) = self.textures_dir() {
            if let Ok(png) = encode_gray_png(
                CUSTOM_TEXTURE_SIZE as u32,
                CUSTOM_TEXTURE_SIZE as u32,
                &pixels,
            ) {
                let path = dir.join(format!("{}.png", id));
                write_atomic_with_backup(&path, &png, false);
            }
        }
        self.data.custom_textures.push(id);
        desc.dab_texture_id = id;
        self.update(desc)?;
        Ok(id)
    }

    pub fn custom_texture_pixels(&self, texture_id: u32) -> Option<Arc<Vec<u8>>> {
        if texture_id < FIRST_CUSTOM_TEXTURE_ID {
            return None;
        }
        dab_texture_pixels(texture_id)
    }

    pub fn create_group(&mut self, name: &str) -> BrushGroup {
        let base = if name.trim().is_empty() {
            "新分组"
        } else {
            name.trim()
        };
        let mut id = format!("group-{}", self.data.custom_groups.len() + 1);
        let mut n = self.data.custom_groups.len() + 1;
        while self.data.custom_groups.iter().any(|g| g.id == id) {
            n += 1;
            id = format!("group-{}", n);
        }
        let group = BrushGroup {
            id,
            name: base.to_string(),
        };
        self.data.custom_groups.push(group.clone());
        self.version += 1;
        group
    }

    pub fn rename_group(&mut self, group_id: &str, name: &str) -> bool {
        let Some(g) = self.data.custom_groups.iter_mut().find(|g| g.id == group_id) else {
            return false;
        };
        if !name.trim().is_empty() {
            g.name = name.trim().to_string();
            self.version += 1;
            true
        } else {
            false
        }
    }

    pub fn delete_group(&mut self, group_id: &str) -> bool {
        let before = self.data.custom_groups.len();
        self.data.custom_groups.retain(|g| g.id != group_id);
        self.data.group_assignments.retain(|_, gid| gid != group_id);
        if self.data.custom_groups.len() != before {
            self.version += 1;
            true
        } else {
            false
        }
    }

    pub fn assign_group(&mut self, brush_uuid: &str, group_id: Option<&str>) -> bool {
        if self.get(brush_uuid).is_none() {
            return false;
        }
        match group_id {
            Some(gid) if self.data.custom_groups.iter().any(|g| g.id == gid) => {
                self.data
                    .group_assignments
                    .insert(brush_uuid.to_string(), gid.to_string());
                self.version += 1;
                true
            }
            None => {
                let changed = self.data.group_assignments.remove(brush_uuid).is_some();
                if changed {
                    self.version += 1;
                }
                true
            }
            _ => false,
        }
    }

    pub fn all_brushes_json(&self) -> String {
        if let Some((ver, cached)) = lock_ignore_poison(&self.json_cache).as_ref() {
            if *ver == self.version {
                return cached.clone();
            }
        }
        let brushes = self.all_brushes();
        prewarm_thumbnails(&brushes);
        let thumbnails: Vec<String> = {
            let cache = lock_ignore_poison(THUMB_CACHE.get_or_init(|| Mutex::new(HashMap::new())));
            brushes
                .iter()
                .map(|b| {
                    cache
                        .get(&thumbnail_key(b))
                        .map(|s| s.as_str().to_string())
                        .unwrap_or_else(|| brush_thumbnail_base64(b))
                })
                .collect()
        };
        let mut json = String::with_capacity(brushes.len() * 4096 + 16);
        json.push('[');
        for (i, b) in brushes.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str("{\"uuid\":");
            push_json_string(&mut json, &b.uuid);
            json.push_str(",\"name\":");
            push_json_string(&mut json, &b.name);
            json.push_str(",\"category\":");
            push_json_string(&mut json, &b.category);
            json.push_str(",\"isBuiltIn\":");
            json.push_str(if b.is_built_in { "true" } else { "false" });
            json.push_str(",\"isEraser\":");
            json.push_str(if b.is_eraser { "true" } else { "false" });
            json.push_str(",\"isModified\":");
            json.push_str(if self.is_modified(&b.uuid) { "true" } else { "false" });
            json.push_str(",\"groupId\":");
            match self.data.group_assignments.get(&b.uuid) {
                Some(g) => push_json_string(&mut json, g),
                None => json.push_str("null"),
            }
            json.push_str(",\"defaultSize\":");
            let _ = std::fmt::Write::write_fmt(&mut json, format_args!("{}", b.default_size));
            json.push_str(",\"willowEnabled\":");
            json.push_str(if b.willow.enabled { "true" } else { "false" });
            json.push_str(",\"thumbnailPngBase64\":\"");
            json.push_str(&thumbnails[i]);
            json.push('"');
            json.push('}');
        }
        json.push(']');
        if let Some(mut slot) = self.json_cache.lock().ok() {
            *slot = Some((self.version, json.clone()));
        }
        json
    }

    pub fn groups_json(&self) -> String {
        serde_json::to_string(&self.data.custom_groups).unwrap_or_else(|_| "[]".to_string())
    }
}

// ============================================================================
// .conibrush pack codec (FR-704)
// ============================================================================

#[derive(Debug, Serialize, Deserialize)]
struct PackTexture {
    texture_id: u32,
    pixels: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BrushPackPayload {
    schema_version: u32,
    brushes: Vec<BrushDescriptor>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<PackTexture>,
}

/// Exact v0.8 (pack version 2) descriptor layout: identical to v1 plus the
/// blending fields, without the new impasto_depth field.
#[derive(Debug, Deserialize)]
struct BrushDescriptorV08 {
    uuid: String,
    name: String,
    category: String,
    is_built_in: bool,
    is_eraser: bool,
    dab_texture_id: u32,
    roundness: f32,
    base_angle_deg: f32,
    follow_stroke_dir: bool,
    default_size: f32,
    spacing_ratio: f32,
    scatter_radius: f32,
    count_per_step: u32,
    taper_start: f32,
    taper_end: f32,
    size_dynamics: DynamicMapping,
    opacity_dynamics: DynamicMapping,
    flow_dynamics: DynamicMapping,
    angle_jitter: f32,
    grain_enabled: bool,
    grain_penetration: f32,
    grain_blend_mode: u8,
    wet_edge_strength: f32,
    wet_edge_width: f32,
    hue_jitter: f32,
    saturation_jitter: f32,
    brightness_jitter: f32,
    blend_enabled: bool,
    blend: BrushBlendParams,
}

impl BrushDescriptorV08 {
    fn into_current(self) -> BrushDescriptor {
        BrushDescriptor {
            uuid: self.uuid,
            name: self.name,
            category: self.category,
            is_built_in: self.is_built_in,
            is_eraser: self.is_eraser,
            dab_texture_id: self.dab_texture_id,
            roundness: self.roundness,
            base_angle_deg: self.base_angle_deg,
            follow_stroke_dir: self.follow_stroke_dir,
            default_size: self.default_size,
            spacing_ratio: self.spacing_ratio,
            scatter_radius: self.scatter_radius,
            count_per_step: self.count_per_step,
            taper_start: self.taper_start,
            taper_end: self.taper_end,
            size_dynamics: self.size_dynamics,
            opacity_dynamics: self.opacity_dynamics,
            flow_dynamics: self.flow_dynamics,
            angle_jitter: self.angle_jitter,
            grain_enabled: self.grain_enabled,
            grain_penetration: self.grain_penetration,
            grain_blend_mode: self.grain_blend_mode,
            wet_edge_strength: self.wet_edge_strength,
            wet_edge_width: self.wet_edge_width,
            hue_jitter: self.hue_jitter,
            saturation_jitter: self.saturation_jitter,
            brightness_jitter: self.brightness_jitter,
            blend_enabled: self.blend_enabled,
            blend: self.blend,
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct BrushPackPayloadV08 {
    schema_version: u32,
    brushes: Vec<BrushDescriptorV08>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<PackTexture>,
}

/// Exact v1.0.1 (pack version 3) descriptor layout: identical to current
/// minus the v1.0.2 Willow Leaf settings block.
#[derive(Debug, Deserialize)]
struct BrushDescriptorV10 {
    uuid: String,
    name: String,
    category: String,
    is_built_in: bool,
    is_eraser: bool,
    dab_texture_id: u32,
    roundness: f32,
    base_angle_deg: f32,
    follow_stroke_dir: bool,
    default_size: f32,
    spacing_ratio: f32,
    scatter_radius: f32,
    count_per_step: u32,
    taper_start: f32,
    taper_end: f32,
    size_dynamics: DynamicMapping,
    opacity_dynamics: DynamicMapping,
    flow_dynamics: DynamicMapping,
    angle_jitter: f32,
    grain_enabled: bool,
    grain_penetration: f32,
    grain_blend_mode: u8,
    wet_edge_strength: f32,
    wet_edge_width: f32,
    hue_jitter: f32,
    saturation_jitter: f32,
    brightness_jitter: f32,
    blend_enabled: bool,
    blend: BrushBlendParams,
    impasto_depth: f32,
}

impl BrushDescriptorV10 {
    fn into_current(self) -> BrushDescriptor {
        BrushDescriptor {
            uuid: self.uuid,
            name: self.name,
            category: self.category,
            is_built_in: self.is_built_in,
            is_eraser: self.is_eraser,
            dab_texture_id: self.dab_texture_id,
            roundness: self.roundness,
            base_angle_deg: self.base_angle_deg,
            follow_stroke_dir: self.follow_stroke_dir,
            default_size: self.default_size,
            spacing_ratio: self.spacing_ratio,
            scatter_radius: self.scatter_radius,
            count_per_step: self.count_per_step,
            taper_start: self.taper_start,
            taper_end: self.taper_end,
            size_dynamics: self.size_dynamics,
            opacity_dynamics: self.opacity_dynamics,
            flow_dynamics: self.flow_dynamics,
            angle_jitter: self.angle_jitter,
            grain_enabled: self.grain_enabled,
            grain_penetration: self.grain_penetration,
            grain_blend_mode: self.grain_blend_mode,
            wet_edge_strength: self.wet_edge_strength,
            wet_edge_width: self.wet_edge_width,
            hue_jitter: self.hue_jitter,
            saturation_jitter: self.saturation_jitter,
            brightness_jitter: self.brightness_jitter,
            blend_enabled: self.blend_enabled,
            blend: self.blend,
            impasto_depth: self.impasto_depth,
            willow: WillowBrushSettings::default(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct BrushPackPayloadV10 {
    schema_version: u32,
    brushes: Vec<BrushDescriptorV10>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<PackTexture>,
}

/// Exact v0.7 bincode layout, kept only so old .conibrush files still load
/// losslessly after v0.8 appended the blending fields.
#[derive(Debug, Deserialize)]
struct BrushDescriptorV07 {
    uuid: String,
    name: String,
    category: String,
    is_built_in: bool,
    is_eraser: bool,
    dab_texture_id: u32,
    roundness: f32,
    base_angle_deg: f32,
    follow_stroke_dir: bool,
    default_size: f32,
    spacing_ratio: f32,
    scatter_radius: f32,
    count_per_step: u32,
    taper_start: f32,
    taper_end: f32,
    size_dynamics: DynamicMapping,
    opacity_dynamics: DynamicMapping,
    flow_dynamics: DynamicMapping,
    angle_jitter: f32,
    grain_enabled: bool,
    grain_penetration: f32,
    grain_blend_mode: u8,
    wet_edge_strength: f32,
    wet_edge_width: f32,
    hue_jitter: f32,
    saturation_jitter: f32,
    brightness_jitter: f32,
}

impl BrushDescriptorV07 {
    fn into_current(self) -> BrushDescriptor {
        BrushDescriptor {
            uuid: self.uuid,
            name: self.name,
            category: self.category,
            is_built_in: self.is_built_in,
            is_eraser: self.is_eraser,
            dab_texture_id: self.dab_texture_id,
            roundness: self.roundness,
            base_angle_deg: self.base_angle_deg,
            follow_stroke_dir: self.follow_stroke_dir,
            default_size: self.default_size,
            spacing_ratio: self.spacing_ratio,
            scatter_radius: self.scatter_radius,
            count_per_step: self.count_per_step,
            taper_start: self.taper_start,
            taper_end: self.taper_end,
            size_dynamics: self.size_dynamics,
            opacity_dynamics: self.opacity_dynamics,
            flow_dynamics: self.flow_dynamics,
            angle_jitter: self.angle_jitter,
            grain_enabled: self.grain_enabled,
            grain_penetration: self.grain_penetration,
            grain_blend_mode: self.grain_blend_mode,
            wet_edge_strength: self.wet_edge_strength,
            wet_edge_width: self.wet_edge_width,
            hue_jitter: self.hue_jitter,
            saturation_jitter: self.saturation_jitter,
            brightness_jitter: self.brightness_jitter,
            blend_enabled: false,
            blend: BrushBlendParams::default(),
            impasto_depth: 0.0,
            willow: WillowBrushSettings::default(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct BrushPackPayloadV07 {
    schema_version: u32,
    brushes: Vec<BrushDescriptorV07>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<PackTexture>,
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

impl BrushLibrary {
    pub fn export_pack_bytes(&self, brush_uuids: &[String]) -> Result<Vec<u8>, String> {
        if brush_uuids.is_empty() {
            return Err("请先选择要导出的笔刷".to_string());
        }
        let mut brushes = Vec::with_capacity(brush_uuids.len());
        let mut thumbnails = Vec::with_capacity(brush_uuids.len());
        let mut texture_ids: Vec<u32> = Vec::new();
        let mut seen_ids = HashSet::new();
        for uuid in brush_uuids {
            let desc = self
                .get(uuid)
                .ok_or_else(|| format!("未找到笔刷: {}", uuid))?;
            if desc.dab_texture_id >= FIRST_CUSTOM_TEXTURE_ID
                && !seen_ids.contains(&desc.dab_texture_id)
            {
                seen_ids.insert(desc.dab_texture_id);
                texture_ids.push(desc.dab_texture_id);
            }
            let thumb = brush_thumbnail_png(&desc);
            if thumb.is_empty() {
                return Err("生成笔刷缩略图失败".to_string());
            }
            thumbnails.push(thumb);
            brushes.push(desc);
        }
        let mut textures = Vec::with_capacity(texture_ids.len());
        for id in texture_ids {
            let pixels = self
                .custom_texture_pixels(id)
                .ok_or_else(|| format!("缺少自定义笔尖纹理 {}", id))?
                .as_ref()
                .clone();
            if pixels.len() != CUSTOM_TEXTURE_PIXELS {
                return Err("自定义笔尖纹理尺寸无效".to_string());
            }
            textures.push(PackTexture {
                texture_id: id,
                pixels,
            });
        }
        let payload = BrushPackPayload {
            schema_version: LIBRARY_SCHEMA_VERSION,
            brushes,
            thumbnails,
            textures,
        };
        let raw = bincode::serialize(&payload).map_err(|e| format!("编码笔刷包失败: {}", e))?;
        if raw.len() > MAX_PACK_BYTES {
            return Err("笔刷包数据过大".to_string());
        }
        let crc = crc32_ieee(&raw);
        let compressed = lz4_flex::compress_prepend_size(&raw);
        let mut out = Vec::with_capacity(24 + compressed.len());
        out.extend_from_slice(PACK_MAGIC);
        out.extend_from_slice(&PACK_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(payload.brushes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed);
        Ok(out)
    }

    pub fn write_pack(&self, brush_uuids: &[String], output_path: &Path) -> Result<bool, String> {
        let bytes = self.export_pack_bytes(brush_uuids)?;
        if !write_atomic_with_backup(output_path, &bytes, false) {
            return Err("写入笔刷包文件失败".to_string());
        }
        Ok(true)
    }

    fn parse_pack(bytes: &[u8]) -> Result<BrushPackPayload, String> {
        if bytes.len() < 24 {
            return Err("不是有效的 .conibrush 笔刷包（文件过短）".to_string());
        }
        if &bytes[0..8] != PACK_MAGIC {
            return Err("不是有效的 .conibrush 笔刷包（文件头不匹配）".to_string());
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != PACK_VERSION
            && version != PACK_VERSION_V10
            && version != PACK_VERSION_V08
            && version != PACK_VERSION_V07
        {
            return Err(format!("不支持的笔刷包版本: {}", version));
        }
        let count = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        let payload_len = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
        let crc = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if bytes.len() != 24 + payload_len {
            return Err("笔刷包长度校验失败".to_string());
        }
        let compressed = &bytes[24..];
        if compressed.len() < 4 {
            return Err("笔刷包数据损坏".to_string());
        }
        let declared = u32::from_le_bytes([
            compressed[0],
            compressed[1],
            compressed[2],
            compressed[3],
        ]) as usize;
        if declared > MAX_PACK_BYTES {
            return Err("笔刷包解压尺寸超出限制".to_string());
        }
        let raw = lz4_flex::decompress_size_prepended(compressed)
            .map_err(|_| "笔刷包解压失败，文件可能已损坏".to_string())?;
        if raw.len() != declared || raw.len() > MAX_PACK_BYTES {
            return Err("笔刷包解压长度不匹配".to_string());
        }
        if crc32_ieee(&raw) != crc {
            return Err("笔刷包 CRC32 校验失败，文件可能已损坏".to_string());
        }
        let payload: BrushPackPayload = if version == PACK_VERSION_V07 {
            let old: BrushPackPayloadV07 =
                bincode::deserialize(&raw).map_err(|_| "笔刷包内容格式不兼容".to_string())?;
            BrushPackPayload {
                schema_version: old.schema_version,
                brushes: old
                    .brushes
                    .into_iter()
                    .map(BrushDescriptorV07::into_current)
                    .collect(),
                thumbnails: old.thumbnails,
                textures: old.textures,
            }
        } else if version == PACK_VERSION_V08 {
            let old: BrushPackPayloadV08 =
                bincode::deserialize(&raw).map_err(|_| "笔刷包内容格式不兼容".to_string())?;
            BrushPackPayload {
                schema_version: old.schema_version,
                brushes: old.brushes.into_iter().map(BrushDescriptorV08::into_current).collect(),
                thumbnails: old.thumbnails,
                textures: old.textures,
            }
        } else if version == PACK_VERSION_V10 {
            let old: BrushPackPayloadV10 =
                bincode::deserialize(&raw).map_err(|_| "笔刷包内容格式不兼容".to_string())?;
            BrushPackPayload {
                schema_version: old.schema_version,
                brushes: old.brushes.into_iter().map(BrushDescriptorV10::into_current).collect(),
                thumbnails: old.thumbnails,
                textures: old.textures,
            }
        } else {
            bincode::deserialize(&raw).map_err(|_| "笔刷包内容格式不兼容".to_string())?
        };
        if payload.schema_version > LIBRARY_SCHEMA_VERSION {
            return Err("笔刷包来自更高版本，无法导入".to_string());
        }
        if payload.brushes.len() != count {
            return Err("笔刷包数量校验失败".to_string());
        }
        if payload.brushes.is_empty() || payload.brushes.len() > 1000 {
            return Err("笔刷包笔刷数量无效".to_string());
        }
        if payload.thumbnails.len() != payload.brushes.len() {
            return Err("笔刷包缩略图数量校验失败".to_string());
        }
        for t in &payload.textures {
            if t.pixels.len() != CUSTOM_TEXTURE_PIXELS {
                return Err("笔刷包自定义笔尖纹理尺寸无效".to_string());
            }
        }
        Ok(payload)
    }

    /// FR-704: validates and imports a .conibrush pack. The library is only
    /// modified after the whole pack has been verified in memory; corrupted
    /// or incompatible files return Err and leave the library untouched.
    pub fn import_pack(&mut self, path: &Path) -> Result<usize, String> {
        let meta = fs::metadata(path).map_err(|e| format!("读取笔刷包失败: {}", e))?;
        if meta.len() as usize > MAX_PACK_BYTES {
            return Err("笔刷包文件过大".to_string());
        }
        let bytes = fs::read(path).map_err(|e| format!("读取笔刷包失败: {}", e))?;
        let payload = Self::parse_pack(&bytes)?;
        let imported_count = payload.brushes.len();

        let mut data = self.data.clone();
        let mut new_texture_pixels: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let mut next_tex = data.next_texture_id.max(FIRST_CUSTOM_TEXTURE_ID);
        for t in payload.textures {
            if let Some(existing_target) = remap.get(&t.texture_id).copied() {
                // Duplicate texture table entry with the same ID: ignore if
                // identical, otherwise fail-closed.
                if let Some(prev) = new_texture_pixels
                    .iter()
                    .find(|(id, _)| *id == existing_target)
                    .map(|(_, p)| p)
                {
                    if prev.as_slice() != t.pixels.as_slice() {
                        return Err("笔刷包纹理表包含冲突数据".to_string());
                    }
                }
                continue;
            }
            let mut target = t.texture_id;
            if let Some(existing) = dab_texture_pixels(target) {
                if existing.as_slice() != t.pixels.as_slice() {
                    while dab_texture_pixels(next_tex).is_some()
                        || data.custom_textures.contains(&next_tex)
                    {
                        next_tex = next_tex.saturating_add(1);
                    }
                    target = next_tex;
                    next_tex = next_tex.saturating_add(1);
                }
            } else {
                while target >= FIRST_CUSTOM_TEXTURE_ID && data.custom_textures.contains(&target) {
                    target = next_tex;
                    next_tex = next_tex.saturating_add(1);
                }
            }
            remap.insert(t.texture_id, target);
            if !data.custom_textures.contains(&target) {
                data.custom_textures.push(target);
            }
            new_texture_pixels.push((target, t.pixels));
        }

        let mut existing: HashSet<String> = builtin_brushes().into_iter().map(|b| b.uuid).collect();
        for b in &data.custom_brushes {
            existing.insert(b.uuid.clone());
        }
        let mut counter = 1u32;
        for mut desc in payload.brushes {
            desc.sanitize();
            if let Some(new_id) = remap.get(&desc.dab_texture_id) {
                desc.dab_texture_id = *new_id;
            }
            desc.is_built_in = false;
            if existing.contains(&desc.uuid) || desc.uuid.starts_with("builtin-") {
                loop {
                    let candidate = format!("custom-import-{:04}", counter);
                    counter += 1;
                    if !existing.contains(&candidate) {
                        desc.uuid = candidate;
                        break;
                    }
                }
            }
            existing.insert(desc.uuid.clone());
            data.custom_brushes.push(desc);
        }
        let max_tex = data
            .custom_textures
            .iter()
            .copied()
            .max()
            .unwrap_or(FIRST_CUSTOM_TEXTURE_ID - 1);
        data.next_texture_id = next_tex.max(max_tex.saturating_add(1));
        data.schema_version = LIBRARY_SCHEMA_VERSION;

        // Commit: register textures, write files, install data.
        self.data = data;
        for (id, pixels) in &new_texture_pixels {
            register_dab_texture(*id, pixels.clone());
            if let Some(dir) = self.textures_dir() {
                if let Ok(png) = encode_gray_png(
                    CUSTOM_TEXTURE_SIZE as u32,
                    CUSTOM_TEXTURE_SIZE as u32,
                    pixels,
                ) {
                    let p = dir.join(format!("{}.png", id));
                    write_atomic_with_backup(&p, &png, false);
                }
            }
        }
        self.version += 1;
        self.normalize();
        Ok(imported_count)
    }
}
