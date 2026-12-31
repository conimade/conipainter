use crate::blender::{
    blender_descriptor, blender_presets_json, BlenderPresetId, BrushBlendParams,
};
use crate::brush::{StrokePoint, Tool};
use crate::brush_preset::{
    adjust_size_by_step, BrushId, BrushPresetRegistry, BrushRegistryData, PRESETS,
};
use crate::brush_studio::{BrushDescriptor, BrushLibrary, WillowBrushSettings};
use crate::willow_brush::{
    WillowBrushParams, WillowFillMode, WillowPreview, WindingRule,
};
use crate::document::{render_layer_thumbnail_argb, Document, MAX_DRAW_LAYERS};
use crate::impasto::ImpastoGlobalSettings;
use crate::layer::BlendMode;
use crate::paper::{
    generate_custom_paper_from_png, load_custom_paper_cache, render_paper_preview,
    render_paper_thumbnail, save_custom_paper_cache_atomic, texture_for, BrushGrainParams, PaperId,
};
use crate::project;
use crate::project_v2::{self, ProjectMeta, ProjectSnapshot};
use crate::stabilizer::StrokeStabilizer;
use crate::stylus::{
    android_orientation_to_screen_angle, hover_cursor_geometry, load_stylus_settings,
    save_stylus_settings_atomic, screen_angle_to_canvas_angle, tilt_mapping, PredictedDab,
    PredictedOverlay, PressureCurveLUT, StylusSample, StylusSettings, TimedStylusSample,
};
use crate::tile::TileCoord;
use crate::viewport::Viewport;
#[cfg(target_os = "android")]
use crate::renderer::Renderer;
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use glam::Vec2;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "android")]
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const AUTOSAVE_DEBOUNCE: Duration = Duration::from_secs(2);
const SAVE_TIMEOUT: Duration = Duration::from_secs(20);

pub enum EngineCmd {
    SurfaceCreated { window: usize },
    SurfaceDestroyed { reply: Sender<()> },
    SurfaceChanged { width: i32, height: i32 },
    Vsync,
    Touch { action: u8, x: f32, y: f32, pressure: f32, timestamp_ms: u64 },
    UpdateViewport { zoom: f32, pan_x: f32, pan_y: f32 },
    UpdateViewportFull { zoom: f32, rotation: f32, pan_x: f32, pan_y: f32 },
    ResetViewport,
    ResetViewportFit,
    SetStabilizerLevel(f32),
    SampleColor { x: f32, y: f32, reply: Sender<i32> },
    SetToolType(u8),
    /// v0.8 FR-801: selects one of the 6 blender presets and switches to the
    /// BLENDER tool (toolType 4).
    SelectBlenderPreset { preset: u32 },
    /// v0.8 FR-802: live 混色物理 sliders from Brush Studio.
    SetBrushBlendParams {
        resaturation: f32,
        bleed: f32,
        pickup_drag: f32,
        sample_all_layers: bool,
    },
    /// v0.8 FR-802: enables/disables blending for the selected brush.
    SetBrushBlendEnabled { enabled: bool },
    /// v0.8 FR-801: toolbar 混色力度 (1% ~ 100%).
    SetBlenderStrength(f32),
    /// v1.0.2 FR-WL03: Willow Leaf (lasso fill) exclusive Brush Studio params.
    SetWillowBrushParams {
        enabled: bool,
        fill_mode: u32,
        winding_rule: u32,
        max_width_px: f32,
        taper_sharpness: f32,
        contour_smooth: f32,
        edge_feather_px: f32,
        is_eraser: bool,
    },
    SetBrushParams { size: f32, opacity: f32, argb: u32 },
    SelectBrushPreset { brush_id: u32 },
    ResetBrushPreset { brush_id: u32 },
    GetBrushPresetParams { brush_id: u32, reply: Sender<Vec<f32>> },
    SetFillOptions { tolerance: f32, sample_all_layers: bool },
    FloodFillAtCanvas {
        canvas_x: f32,
        canvas_y: f32,
        argb: u32,
        tolerance: f32,
        sample_all_layers: bool,
        reply: Sender<i32>,
    },
    AddLayer { reply: Sender<i32> },
    DeleteLayer { id: u32, reply: Sender<bool> },
    SelectLayer { id: u32 },
    SetLayerVisibility { id: u32, visible: bool },
    BeginLayerOpacity { id: u32 },
    SetLayerOpacity { id: u32, opacity: f32 },
    EndLayerOpacity,
    SetBackgroundColor(u32),
    /// v0.4 FR-401: commit a layer blend mode (pushes one undo step).
    SetLayerBlendMode { id: u32, mode: u32, reply: Sender<bool> },
    /// v0.4 FR-401: live dropdown-scroll preview without history.
    PreviewLayerBlendMode { id: u32, mode: u32 },
    /// v0.4 FR-401: restore the mode active before the preview began.
    CancelLayerBlendPreview { id: u32 },
    /// v0.4 FR-402: alpha lock toggle.
    SetLayerAlphaLocked { id: u32, locked: bool, reply: Sender<bool> },
    /// v1.0 FR-1002: clipping mask toggle (PSD semantics).
    SetLayerClipped { id: u32, clipped: bool, reply: Sender<bool> },
    /// v1.0 FR-1001: global impasto lighting console settings.
    SetImpastoGlobalSettings {
        enabled: bool,
        depth_scale: f32,
        glossiness: f32,
        light_azimuth_deg: f32,
        light_elevation_deg: f32,
        reply: Sender<bool>,
    },
    /// v1.0 FR-1003: undo/redo depth + spill diagnostics
    /// [undo_depth, redo_depth, hot_undo, undo_spill_files, max_steps].
    GetHistoryStats { reply: Sender<Vec<u32>> },
    /// v0.4 FR-403 structural operations (document bottom->top indices).
    MoveLayer { from_index: u32, to_index: u32, reply: Sender<bool> },
    DuplicateLayer { id: u32, reply: Sender<i32> },
    MergeLayerDown { id: u32, reply: Sender<bool> },
    MergeVisibleLayers { reply: Sender<bool> },
    ClearLayer { id: u32, reply: Sender<bool> },
    RenderLayerThumbnail { layer_id: u32, size_px: u32, reply: Sender<Vec<i32>> },
    Undo { reply: Sender<bool> },
    Redo { reply: Sender<bool> },
    SaveProject { path: String, reply: Sender<bool> },
    LoadProject { path: String, reply: Sender<bool> },
    ExportPng { path: String, reply: Sender<bool> },
    ExportPsd { path: String, reply: Sender<bool> },
    FlushAutosave { reply: Sender<bool> },
    TrimMemory { level: i32 },
    QueryState { reply: Sender<String> },
    AutosaveFinished(Result<(), String>),
    CloseProject { reply: Sender<()> },
    Shutdown { reply: Sender<()> },
    // ------------------------------------------------------------ v0.5 stylus
    /// FR-501: batched historical + predicted stylus samples.
    StylusBatch {
        action: u8,
        samples: Vec<StylusSample>,
        is_eraser_tip: bool,
    },
    /// v1.0.3: time-stamped stylus batch used for dt-normalized stabilization
    /// and monotonic timestamp validation.
    StylusBatchTimed {
        action: u8,
        samples: Vec<TimedStylusSample>,
        is_eraser_tip: bool,
    },
    /// FR-504: hover cursor state (screen coordinates, radians).
    Hover {
        hovering: bool,
        x: f32,
        y: f32,
        tilt_rad: f32,
        orientation_rad: f32,
    },
    /// FR-502: two cubic Bezier control points.
    SetPressureCurve {
        p1x: f32,
        p1y: f32,
        p2x: f32,
        p2y: f32,
    },
    /// FR-505: keyboard [ / ] brush-size increment.
    AdjustBrushSizeByStep(f32),
    /// FR-503/504: palm rejection mode, side button mapping, hover toggle.
    SetStylusSettings {
        palm_mode: u8,
        side_button_action: u8,
        hover_cursor_enabled: bool,
    },
    // ------------------------------------------------------------ v0.6 paper
    /// FR-601/FR-602: one-tap switch to a built-in or imported paper.
    SetActivePaper(u32),
    /// FR-602: live paper console sliders/toggles.
    UpdatePaperParams {
        scale: f32,
        contrast: f32,
        brightness: f32,
        angle_deg: f32,
        invert: bool,
        show_relief: bool,
    },
    /// FR-602: per-brush grain linkage (persisted in brush_presets.json).
    SetBrushGrainParams {
        enabled: bool,
        penetration: f32,
        pressure_weight: f32,
    },
    /// FR-604: photo -> seamless 512x512 custom height map.
    ImportCustomPaper { path: String, reply: Sender<bool> },
    /// FR-601: grayscale relief card thumbnail for the paper grid.
    RenderPaperThumbnail {
        paper_id: u32,
        size_px: u32,
        reply: Sender<Vec<i32>>,
    },
    /// FR-602: 120dp live light/medium/heavy pressure macro preview.
    RenderPaperPreview {
        width_px: u32,
        height_px: u32,
        reply: Sender<Vec<i32>>,
    },
    // ------------------------------------------------------------ v0.7 Brush Studio
    /// FR-701: activates a brush from the standalone brush_library.json.
    SelectBrushByUuid { uuid: String, reply: Sender<bool> },
    GetSelectedBrushUuid { reply: Sender<String> },
    /// FR-701/702: full library JSON with 128px waveform PNG thumbnails.
    QueryAllBrushesJson { reply: Sender<String> },
    QueryBrushGroupsJson { reply: Sender<String> },
    QueryBrushDescriptorJson { uuid: String, reply: Sender<String> },
    UpdateBrushDescriptorJson { uuid: String, json: String, reply: Sender<bool> },
    /// v1.0.3 FR-1034: single-source active brush update from Brush Studio.
    UpdateActiveBrush(BrushDescriptor),
    QueryActiveBrushJson { reply: Sender<String> },
    DuplicateBrush { uuid: String, reply: Sender<String> },
    ResetBuiltInBrush { uuid: String, reply: Sender<bool> },
    DeleteCustomBrush { uuid: String, reply: Sender<bool> },
    ImportCustomDabShape { uuid: String, path: String, invert: bool, reply: Sender<bool> },
    ExportBrushPack { uuids: Vec<String>, path: String, reply: Sender<bool> },
    ImportBrushPack { path: String, reply: Sender<i32> },
    CreateBrushGroup { name: String, reply: Sender<String> },
    RenameBrushGroup { id: String, name: String, reply: Sender<bool> },
    DeleteBrushGroup { id: String, reply: Sender<bool> },
    AssignBrushGroup { uuid: String, group_id: String, reply: Sender<bool> },
    // ------------------------------------------------------------ v0.9 real watercolor
    /// FR-901: creates a dedicated wet-capable watercolor layer.
    AddWatercolorLayer { reply: Sender<i32> },
    /// FR-902: live watercolor physics parameters (5 sliders).
    SetWatercolorParams {
        wetness: f32,
        diffusion_speed: f32,
        fringe_intensity: f32,
        paper_absorbency: f32,
        pigment_density: f32,
        reply: Sender<bool>,
    },
    /// FR-903: one-click dry/bake the active watercolor layer.
    DryActiveWatercolorLayer { reply: Sender<bool> },
    DryAllWatercolorLayers { reply: Sender<bool> },
    /// FR-903: query whether a layer still has active wet tiles.
    IsLayerWet { layer_id: u32, reply: Sender<bool> },
    /// FR-903: query whether a layer is marked as a watercolor layer.
    IsWatercolorLayer { layer_id: u32, reply: Sender<bool> },
    /// FR-902: read the active watercolor parameters
    /// [wetness, diffusion_speed, fringe_intensity, paper_absorbency, pigment_density].
    GetWatercolorParams { reply: Sender<Vec<f32>> },
}

enum SaverMsg {
    Save {
        path: PathBuf,
        snapshot: ProjectSnapshot,
        notify: bool,
        reply: Option<Sender<Result<(), String>>>,
    },
    Shutdown,
}

struct EngineHandle {
    tx: Sender<EngineCmd>,
    join: Option<JoinHandle<()>>,
}

static ENGINE: Mutex<Option<EngineHandle>> = Mutex::new(None);
static STORAGE_DIR: Mutex<Option<String>> = Mutex::new(None);

struct EngineConfig {
    doc: Document,
    project_path: Option<PathBuf>,
    project_name: String,
    created_at_ms: i64,
    storage_dir: Option<String>,
}

pub fn set_storage_dir(dir: String) {
    *STORAGE_DIR.lock() = Some(dir);
}

pub fn storage_dir() -> Option<PathBuf> {
    STORAGE_DIR.lock().clone().map(PathBuf::from)
}

const BRUSH_SETTINGS_FILE: &str = "brush_presets.json";

fn load_brush_registry(storage_dir: Option<&Path>) -> BrushPresetRegistry {
    let Some(dir) = storage_dir else {
        return BrushPresetRegistry::new();
    };
    let path = dir.join(BRUSH_SETTINGS_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BrushPresetRegistry::new();
    };
    match serde_json::from_str::<BrushRegistryData>(&text) {
        Ok(data) => BrushPresetRegistry::from_data(data),
        Err(_) => BrushPresetRegistry::new(),
    }
}

fn save_brush_registry_atomic(dir: &Path, registry: &BrushPresetRegistry) -> bool {
    let json = match serde_json::to_string_pretty(&registry.to_data()) {
        Ok(j) => j,
        Err(_) => return false,
    };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let path = dir.join(BRUSH_SETTINGS_FILE);
    let tmp = dir.join(format!("{}.tmp", BRUSH_SETTINGS_FILE));
    {
        use std::io::Write;
        let Ok(mut file) = std::fs::File::create(&tmp) else {
            return false;
        };
        if file.write_all(json.as_bytes()).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if file.sync_all().is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
    }
    std::fs::rename(&tmp, &path).is_ok()
}

/// Legacy entry point kept for the v0.1 JNI contract.
pub fn start_engine(width: i32, height: i32, bg_color: u32) {
    let doc = Document::new(
        width.clamp(64, 4096) as u32,
        height.clamp(64, 4096) as u32,
        bg_color,
    );
    start_engine_with_doc(doc, None, "未命名作品".to_string(), project_v2::now_ms());
}

pub fn start_engine_with_doc(
    doc: Document,
    project_path: Option<PathBuf>,
    project_name: String,
    created_at_ms: i64,
) {
    shutdown_engine();
    let storage_dir = STORAGE_DIR.lock().clone();
    let config = EngineConfig {
        doc,
        project_path,
        project_name,
        created_at_ms,
        storage_dir,
    };
    let (tx, rx) = unbounded::<EngineCmd>();
    let cmd_tx = tx.clone();
    let join = thread::Builder::new()
        .name("coni-render".to_string())
        .spawn(move || render_thread_main(rx, cmd_tx, config))
        .ok();
    let mut guard = ENGINE.lock();
    *guard = join.map(|join| EngineHandle { tx, join: Some(join) });
}

pub fn shutdown_engine() {
    let handle = { ENGINE.lock().take() };
    if let Some(mut handle) = handle {
        let (reply_tx, reply_rx) = crossbeam_channel::bounded::<()>(1);
        if handle.tx.send(EngineCmd::Shutdown { reply: reply_tx }).is_ok() {
            let _ = reply_rx.recv_timeout(Duration::from_secs(20));
        }
        if let Some(join) = handle.join.take() {
            let _ = join.join();
        }
    }
}

pub fn send_cmd(cmd: EngineCmd) -> bool {
    let tx = { ENGINE.lock().as_ref().map(|h| h.tx.clone()) };
    match tx {
        Some(tx) => tx.send(cmd).is_ok(),
        None => false,
    }
}

/// Sends a command and waits for its reply (used by synchronous JNI calls).
pub fn send_sync<T>(build: impl FnOnce(Sender<T>) -> EngineCmd) -> Option<T> {
    let tx = { ENGINE.lock().as_ref().map(|h| h.tx.clone()) }?;
    let (reply_tx, reply_rx) = crossbeam_channel::bounded::<T>(1);
    tx.send(build(reply_tx)).ok()?;
    reply_rx.recv_timeout(SAVE_TIMEOUT).ok()
}

pub fn is_running() -> bool {
    ENGINE.lock().is_some()
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct UiMessage {
    seq: u64,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerUi {
    id: u32,
    name: String,
    is_visible: bool,
    is_locked: bool,
    opacity: f32,
    solid_color: u32,
    is_background: bool,
    selected: bool,
    tile_count: usize,
    blend_mode: u32,
    alpha_locked: bool,
    content_revision: u64,
    /// v0.9 watercolor layer marker (☀已干燥 when not wet).
    is_watercolor: bool,
    /// v0.9 active wet simulation badge (💧湿润中).
    is_wet: bool,
    /// v1.0 FR-1002 clipping mask flag.
    is_clipped: bool,
    /// v1.0 FR-1001 impasto height tile count.
    impasto_tile_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrushPresetUi {
    id: u32,
    name: String,
    is_eraser: bool,
    size: f32,
    opacity: f32,
    default_size: f32,
    default_opacity: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PaperInfoUi {
    id: u32,
    name: String,
    builtin: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PaperUi {
    active_paper: u32,
    scale: f32,
    contrast: f32,
    brightness: f32,
    angle_deg: f32,
    invert: bool,
    show_paper_relief: bool,
    custom_available: bool,
    papers: Vec<PaperInfoUi>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrushGrainUi {
    enabled: bool,
    penetration: f32,
    pressure_weight: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiSnapshot {
    canvas_width: u32,
    canvas_height: u32,
    dpi: u32,
    tool: u8,
    brush_size: f32,
    brush_opacity: f32,
    eraser_size: f32,
    eraser_opacity: f32,
    active_size: f32,
    active_opacity: f32,
    brush_preset: u8,
    brush_presets: Vec<BrushPresetUi>,
    fill_tolerance: f32,
    fill_sample_all_layers: bool,
    color_argb: u32,
    /// Panel order: top layer first, background paper last.
    layers: Vec<LayerUi>,
    active_layer_id: u32,
    can_undo: bool,
    can_redo: bool,
    undo_depth: usize,
    redo_depth: usize,
    zoom: f32,
    rotation_deg: f32,
    stabilizer_level: f32,
    eff_scale: f32,
    pan_x: f32,
    pan_y: f32,
    view_w: f32,
    view_h: f32,
    project_name: String,
    project_path: String,
    saved_seq: u64,
    last_save_ok: bool,
    messages: Vec<UiMessage>,
    max_draw_layers: usize,
    draw_layer_count: usize,
    // v0.5 stylus & tablet state
    pressure_p1_x: f32,
    pressure_p1_y: f32,
    pressure_p2_x: f32,
    pressure_p2_y: f32,
    palm_mode: u8,
    side_button_action: u8,
    hover_cursor_enabled: bool,
    predicted_active: bool,
    // v0.6 paper console state
    paper: PaperUi,
    brush_grain: BrushGrainUi,
    // v0.7 Brush Studio state
    active_brush_uuid: Option<String>,
    brush_library_version: u64,
    brush_library_load_error: bool,
    v07_active: bool,
    // v0.8 blender tool state
    blender_preset: u32,
    blender_strength: f32,
    blender_sample_all_layers: bool,
    blender_resaturation: f32,
    blender_bleed: f32,
    blender_pickup_drag: f32,
    blender_presets: serde_json::Value,
    // v0.9 real watercolor engine state
    watercolor_wetness: f32,
    watercolor_diffusion_speed: f32,
    watercolor_fringe_intensity: f32,
    watercolor_paper_absorbency: f32,
    watercolor_pigment_density: f32,
    watercolor_brush_selected: bool,
    active_watercolor_brush: Option<String>,
    active_layer_is_watercolor: bool,
    active_layer_wet: bool,
    any_wet_layer: bool,
    needs_watercolor_layer: bool,
    active_wet_tile_count: usize,
    // v1.0 impasto lighting console state
    impasto_enabled: bool,
    impasto_depth_scale: f32,
    impasto_glossiness: f32,
    impasto_light_azimuth_deg: f32,
    impasto_light_elevation_deg: f32,
    impasto_undo_spill_enabled: bool,
    // v1.0.2 Willow Leaf brush state
    willow_enabled: bool,
    willow_fill_mode: u32,
    willow_winding_rule: u32,
    willow_max_width_px: f32,
    willow_taper_sharpness: f32,
    willow_contour_smooth: f32,
    willow_edge_feather_px: f32,
    willow_is_eraser: bool,
}

#[derive(PartialEq)]
struct PreviewKey {
    width: u32,
    height: u32,
    paper: u32,
    scale: u32,
    contrast: u32,
    brightness: u32,
    angle: u32,
    invert: bool,
    relief: bool,
    grain_enabled: bool,
    penetration: u32,
    pressure_weight: u32,
    custom_ptr: usize,
}

struct EngineState {
    doc: Document,
    viewport: Viewport,
    tool: Tool,
    brushes: BrushPresetRegistry,
    fill_tolerance: f32,
    fill_sample_all_layers: bool,
    brush_settings_dirty: bool,
    brush_settings_due: Option<Instant>,
    color_argb: u32,
    stabilizer: StrokeStabilizer,
    project_path: Option<PathBuf>,
    project_name: String,
    project_created_at: i64,
    #[cfg(target_os = "android")]
    renderer: Option<Renderer>,
    dirty_tiles: HashSet<(u32, TileCoord)>,
    paint_dirty: bool,
    /// Extra frames still to present after a surface resize/create: the
    /// first swap right after the window geometry changes can be dropped by
    /// the compositor, leaving a black viewport until the next user input.
    force_paint_frames: u8,
    storage_dir: Option<PathBuf>,
    autosave_due: Option<Instant>,
    layer_opacity_gesture: Option<(u32, f32)>,
    blend_preview_original: Option<(u32, BlendMode)>,
    content_revs: HashMap<u32, u64>,
    next_content_rev: u64,
    messages: Vec<UiMessage>,
    message_seq: u64,
    saved_seq: u64,
    last_save_ok: bool,
    saver_tx: Sender<SaverMsg>,
    saver_join: Option<JoinHandle<()>>,
    // v0.5 stylus pipeline state
    stylus: StylusSettings,
    stylus_lut: PressureCurveLUT,
    stylus_settings_dirty: bool,
    stylus_settings_due: Option<Instant>,
    hover_hovering: bool,
    hover_x: f32,
    hover_y: f32,
    hover_tilt_rad: f32,
    hover_orientation_rad: f32,
    predicted: PredictedOverlay,
    /// Last accepted real stylus sample timestamp (monotonic validation).
    stylus_last_ts_ms: Option<u64>,
    /// Previous (preset, tool) while a flipped eraser tip is active.
    eraser_tip_override: Option<(BrushId, Tool)>,
    // v0.6 paper console preview cache
    preview_key: Option<PreviewKey>,
    preview_pixels: Vec<i32>,
    // v0.7 Brush Studio library + persistence
    brush_library: BrushLibrary,
    brush_library_dirty: bool,
    brush_library_due: Option<Instant>,
    v07_active: bool,
    /// v1.0.3 FR-1034: active BrushDescriptor single source of truth shared
    /// between Brush Studio, the main canvas rasterizer and preview state.
    active_brush: Option<BrushDescriptor>,
    v07_last_brush: Option<String>,
    v07_last_eraser: Option<String>,
    // v0.8 blender tool state
    blender_preset: BlenderPresetId,
    blender_params: BrushBlendParams,
    blender_strength: f32,
    blender_sample_all_layers: bool,
    blender_size: f32,
    // v1.0.2 Willow Leaf live preview state
    willow_enabled: bool,
    willow_params: WillowBrushParams,
    willow_preview: Option<WillowPreview>,
}

impl EngineState {
    fn push_message(&mut self, text: impl Into<String>) {
        self.message_seq += 1;
        self.messages.push(UiMessage {
            seq: self.message_seq,
            text: text.into(),
        });
        if self.messages.len() > 12 {
            let overflow = self.messages.len() - 12;
            self.messages.drain(0..overflow);
        }
    }

    fn schedule_autosave(&mut self) {
        if self.project_path.is_some() {
            self.autosave_due = Some(Instant::now() + AUTOSAVE_DEBOUNCE);
        }
    }

    fn autosave_path(&self) -> Option<PathBuf> {
        self.project_path.clone()
    }

    fn snapshot(&mut self) -> ProjectSnapshot {
        // v0.9 FR-903: auto-bake all wet watercolor layers before saving so
        // .coniproj v3 stays a plain dry raster snapshot with zero schema drift.
        self.doc.bake_all_watercolor();
        let mut snap =
            ProjectSnapshot::from_document(&self.doc, &self.project_name, self.project_created_at);
        // A live blend-mode dropdown preview is a transient visual change only:
        // never persist it until the user confirms the selection.
        if let Some((pid, orig)) = self.blend_preview_original {
            if let Some(layer) = snap.layers.iter_mut().find(|l| l.id == pid) {
                layer.blend_mode = orig;
            }
            if let Some(meta) = snap.meta.layers.iter_mut().find(|l| l.id == pid) {
                meta.blend_mode = orig;
            }
        }
        snap
    }

    /// Restores the pre-preview blend mode of the layer currently being
    /// previewed in the blend-mode picker (if any) before a real edit.
    fn cancel_blend_preview(&mut self) {
        if let Some((pid, orig)) = self.blend_preview_original.take() {
            if self.doc.set_layer_blend_mode_preview(pid, orig) {
                self.paint_dirty = true;
            }
        }
    }

    fn check_autosave(&mut self) {
        if let Some(due) = self.autosave_due {
            if Instant::now() >= due {
                // Keep natural watercolor diffusion alive for its full 12..25 s
                // window; autosave waits until the wet field finishes drying.
                if self.doc.has_active_watercolor() {
                    self.autosave_due = Some(Instant::now() + Duration::from_millis(400));
                    return;
                }
                self.autosave_due = None;
                if let Some(path) = self.autosave_path() {
                    let snapshot = self.snapshot();
                    let _ = self.saver_tx.send(SaverMsg::Save {
                        path,
                        snapshot,
                        notify: true,
                        reply: None,
                    });
                }
            }
        }
    }

    /// Queues a save on the saver thread and waits for it (ordering with
    /// pending autosave jobs is preserved by the single saver queue).
    fn save_sync(&mut self, path: PathBuf, notify: bool) -> bool {
        let snapshot = self.snapshot();
        let (reply_tx, reply_rx) = crossbeam_channel::bounded::<Result<(), String>>(1);
        if self
            .saver_tx
            .send(SaverMsg::Save {
                path,
                snapshot,
                notify,
                reply: Some(reply_tx),
            })
            .is_err()
        {
            return false;
        }
        match reply_rx.recv_timeout(SAVE_TIMEOUT) {
            Ok(Ok(())) => {
                self.saved_seq += 1;
                self.last_save_ok = true;
                self.autosave_due = None;
                true
            }
            Ok(Err(e)) => {
                self.last_save_ok = false;
                self.push_message(format!("保存失败: {}", e));
                false
            }
            Err(_) => false,
        }
    }

    fn flush_autosave_sync(&mut self) -> bool {
        let Some(path) = self.autosave_path() else {
            return true;
        };
        self.save_sync(path, false)
    }

    fn invalidate_gpu(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_tile_cache();
        }
        self.dirty_tiles.clear();
        self.paint_dirty = true;
    }

    fn after_history_change(&mut self) {
        self.layer_opacity_gesture = None;
        self.blend_preview_original = None;
        self.predicted.clear();
        self.invalidate_gpu();
        self.bump_all_content_revs();
        self.schedule_autosave();
    }

    fn bump_layer_content_rev(&mut self, layer_id: u32) {
        self.next_content_rev += 1;
        self.content_revs.insert(layer_id, self.next_content_rev);
    }

    fn bump_all_content_revs(&mut self) {
        let ids: Vec<u32> = self.doc.layers.iter().map(|l| l.id).collect();
        for id in ids {
            self.bump_layer_content_rev(id);
        }
    }

    fn layer_content_rev(&self, layer_id: u32) -> u64 {
        self.content_revs.get(&layer_id).copied().unwrap_or(0)
    }

    /// Shared post-structural-op bookkeeping: drop GPU tile cache, repaint,
    /// refresh thumbnails and schedule an autosave.
    fn after_structural_change(&mut self) {
        self.layer_opacity_gesture = None;
        self.predicted.clear();
        self.invalidate_gpu();
        self.bump_all_content_revs();
        self.schedule_autosave();
    }

    /// v0.9 FR-902: advances wet-fluid diffusion and marks changed tiles for
    /// incremental GPU upload. Returns true while any wet tile remains.
    fn tick_watercolor(&mut self, dt: f32) -> bool {
        let changes = self.doc.tick_watercolor(dt);
        let mut touched_layer = false;
        for (layer_id, coords) in changes {
            if coords.is_empty() {
                continue;
            }
            self.bump_layer_content_rev(layer_id);
            for coord in coords {
                self.dirty_tiles.insert((layer_id, coord));
            }
            touched_layer = true;
        }
        if touched_layer {
            self.paint_dirty = true;
        }
        let still_wet = self.doc.has_active_watercolor();
        if !still_wet && touched_layer {
            self.schedule_autosave();
        }
        still_wet
    }

    fn active_size_opacity(&self) -> (f32, f32) {
        if self.tool == Tool::Blender {
            (self.blender_size, 1.0)
        } else {
            self.brushes.active_params()
        }
    }

    /// v0.6 FR-602: keeps Document.brush_grain in sync with the currently
    /// selected brush's persisted grain linkage.
    fn sync_brush_grain(&mut self) {
        if self.v07_active {
            if let Some(desc) = &self.active_brush {
                self.doc.brush_grain = BrushGrainParams {
                    grain_enabled: desc.grain_enabled,
                    grain_penetration: desc.grain_penetration,
                    pressure_to_grain: 0.5,
                }
                .sanitized();
                return;
            }
        }
        let id = self.brushes.selected();
        self.doc.brush_grain = self.brushes.grain(id);
    }

    /// Active Brush Studio descriptor (single source of truth). Falls back to
    /// the selected library entry when no brush has been materialised yet.
    fn active_brush_descriptor(&self) -> BrushDescriptor {
        if let Some(desc) = &self.active_brush {
            if self.brush_library.data.selected_uuid.as_deref() == Some(desc.uuid.as_str()) {
                return desc.clone();
            }
        }
        self.brush_library.selected()
    }

    /// Applies an edited descriptor from Brush Studio: updates the library,
    /// the active brush used by the main canvas, grain/willow/GPU uniform
    /// caches and schedules persistence.
    fn apply_brush_studio_update(
        &mut self,
        mut desc: BrushDescriptor,
    ) -> Result<BrushDescriptor, String> {
        desc.sanitize();
        if desc.uuid.is_empty() {
            return Err("笔刷 UUID 为空".to_string());
        }
        let uuid = desc.uuid.clone();
        if self.brush_library.get(&uuid).is_none() {
            return Err("未找到笔刷".to_string());
        }
        let saved = self.brush_library.update(desc)?;
        let is_active = self.brush_library.data.selected_uuid.as_deref() == Some(uuid.as_str())
            || self
                .active_brush
                .as_ref()
                .map(|b| b.uuid == uuid)
                .unwrap_or(false);
        if is_active {
            self.active_brush = Some(saved.clone());
            if self.v07_active {
                self.sync_willow_from_selected();
                self.sync_brush_grain();
                let active = self.brushes.selected();
                let (_, opacity) = self.brushes.params(active);
                self.brushes.set_params(active, saved.default_size, opacity);
            }
        }
        self.schedule_brush_library_save();
        self.schedule_brush_settings_save();
        self.paint_dirty = true;
        Ok(saved)
    }

    fn paper_preview(&mut self, width_px: u32, height_px: u32) -> Vec<i32> {
        let w = width_px.clamp(64, 1024);
        let h = height_px.clamp(48, 512);
        let config = self.doc.paper.sanitized();
        let mut grain = self.doc.brush_grain.sanitized();
        // The macro preview always demonstrates the paper grain threshold;
        // if the selected brush disabled grain, fall back to calm defaults so
        // the panel still previews the paper itself.
        if !grain.grain_enabled {
            if grain.grain_penetration <= 0.0 {
                grain.grain_penetration = 0.55;
            }
            if grain.pressure_to_grain <= 0.0 {
                grain.pressure_to_grain = 0.5;
            }
            grain.grain_enabled = true;
        }
        let custom_ptr = self
            .doc
            .custom_paper
            .as_ref()
            .map(|c| Arc::as_ptr(c) as usize)
            .unwrap_or(0);
        let key = PreviewKey {
            width: w,
            height: h,
            paper: config.active_paper.as_u32(),
            scale: config.scale.to_bits(),
            contrast: config.contrast.to_bits(),
            brightness: config.brightness.to_bits(),
            angle: config.angle_deg.to_bits(),
            invert: config.invert,
            relief: config.show_paper_relief,
            grain_enabled: grain.grain_enabled,
            penetration: grain.grain_penetration.to_bits(),
            pressure_weight: grain.pressure_to_grain.to_bits(),
            custom_ptr,
        };
        if self.preview_key.as_ref() == Some(&key) && !self.preview_pixels.is_empty() {
            return self.preview_pixels.clone();
        }
        let pixels = match texture_for(config.active_paper, self.doc.custom_paper.as_ref()) {
            Some(tex) => render_paper_preview(&config, &tex, &grain, w, h)
                .into_iter()
                .map(|c| c as i32)
                .collect(),
            None => Vec::new(),
        };
        self.preview_key = Some(key);
        self.preview_pixels = pixels.clone();
        pixels
    }

    fn schedule_brush_settings_save(&mut self) {
        self.brush_settings_dirty = true;
        self.brush_settings_due = Some(Instant::now() + Duration::from_millis(400));
    }

    fn flush_brush_settings(&mut self) {
        if !self.brush_settings_dirty {
            return;
        }
        self.brush_settings_dirty = false;
        self.brush_settings_due = None;
        if let Some(dir) = self.storage_dir.clone() {
            let _ = save_brush_registry_atomic(&dir, &self.brushes);
        }
    }

    fn schedule_brush_library_save(&mut self) {
        self.brush_library_dirty = true;
        self.brush_library_due = Some(Instant::now() + Duration::from_millis(400));
    }

    fn flush_brush_library(&mut self) {
        if !self.brush_library_dirty {
            return;
        }
        self.brush_library_dirty = false;
        self.brush_library_due = None;
        if self.brush_library.dir.is_some() {
            let _ = self.brush_library.save();
        }
    }

    /// v1.0.2: mirrors the selected Brush Studio descriptor Willow settings
    /// into the live engine state (called on brush selection / JSON edits).
    fn sync_willow_from_selected(&mut self) {
        let desc = self.brush_library.selected();
        if desc.willow.enabled {
            self.willow_enabled = true;
            self.willow_params = desc.willow.to_params(desc.is_eraser);
        } else {
            self.willow_enabled = false;
            self.willow_params = WillowBrushParams {
                is_eraser: desc.is_eraser,
                ..WillowBrushParams::default()
            };
        }
    }

    /// v0.7: activates a brush descriptor for subsequent strokes and syncs the
    /// legacy size/opacity params for the active tool so existing controls work.
    fn activate_v07_brush(&mut self, uuid: &str) -> bool {
        if !self.brush_library.select(uuid) {
            return false;
        }
        let desc = self.brush_library.selected();
        self.v07_active = true;
        self.active_brush = Some(desc.clone());
        self.sync_willow_from_selected();
        if desc.is_eraser {
            self.tool = Tool::Eraser;
            self.v07_last_eraser = Some(desc.uuid.clone());
        } else if self.tool == Tool::Eraser || self.tool == Tool::Brush {
            self.tool = Tool::Brush;
            self.v07_last_brush = Some(desc.uuid.clone());
        }
        let active = self.brushes.selected();
        self.brushes.set_params(active, desc.default_size, 1.0);
        self.sync_brush_grain();
        self.paint_dirty = true;
        self.schedule_brush_library_save();
        self.schedule_brush_settings_save();
        true
    }

    fn schedule_stylus_settings_save(&mut self) {
        self.stylus_settings_dirty = true;
        self.stylus_settings_due = Some(Instant::now() + Duration::from_millis(400));
    }

    fn flush_stylus_settings(&mut self) {
        if !self.stylus_settings_dirty {
            return;
        }
        self.stylus_settings_dirty = false;
        self.stylus_settings_due = None;
        if let Some(dir) = self.storage_dir.clone() {
            let _ = save_stylus_settings_atomic(&dir, &self.stylus);
        }
    }

    /// Current pressure-adjusted hover cursor geometry. None when hidden.
    fn hover_cursor(&self) -> Option<crate::stylus::HoverCursor> {
        if !self.stylus.hover_cursor_enabled || !self.hover_hovering {
            return None;
        }
        let preset = self.brushes.selected().preset();
        let (size, _) = self.active_size_opacity();
        // 1:1 on-screen tip size: canvas px scaled by the current viewport
        // fit+zoom so the hover outline matches the rendered stroke footprint.
        let eff = self.viewport.eff_scale(self.doc.width, self.doc.height);
        let base_radius = (size * 0.5 * eff).max(0.5);
        let screen_orientation =
            android_orientation_to_screen_angle(self.hover_orientation_rad);
        let (radius_px, aspect, angle_rad) = hover_cursor_geometry(
            self.hover_tilt_rad,
            screen_orientation,
            base_radius,
            preset.aspect_ratio,
            preset.angle_deg.to_radians(),
            preset.id,
        );
        Some(crate::stylus::HoverCursor {
            screen_x: self.hover_x,
            screen_y: self.hover_y,
            radius_px,
            aspect,
            angle_rad,
        })
    }

    fn state_json(&self) -> String {
        let (active_size, active_opacity) = self.active_size_opacity();
        let (brush_size, brush_opacity) = self.brushes.params(self.brushes.last_brush());
        let (eraser_size, eraser_opacity) = self.brushes.params(self.brushes.last_eraser());
        let brush_presets = PRESETS
            .iter()
            .map(|p| {
                let (size, opacity) = self.brushes.params(p.id);
                BrushPresetUi {
                    id: p.id.as_u32(),
                    name: p.name.to_string(),
                    is_eraser: p.is_eraser,
                    size,
                    opacity,
                    default_size: p.default_size,
                    default_opacity: p.default_opacity,
                }
            })
            .collect();
        let layers = self
            .doc
            .layers
            .iter()
            .rev()
            .map(|l| {
                let is_wc = self.doc.is_watercolor_layer(l.id);
                let is_wet = self.doc.is_layer_wet(l.id);
                LayerUi {
                    id: l.id,
                    name: l.name.clone(),
                    is_visible: l.is_visible,
                    is_locked: l.is_locked,
                    opacity: l.opacity,
                    solid_color: l.solid_color,
                    is_background: l.is_background,
                    selected: l.id == self.doc.active_layer_id,
                    tile_count: l.tile_count(),
                    blend_mode: l.blend_mode.as_u32(),
                    alpha_locked: l.alpha_locked,
                    content_revision: self.layer_content_rev(l.id),
                    is_watercolor: is_wc,
                    is_wet: is_wet,
                    is_clipped: l.is_clipped,
                    impasto_tile_count: l.impasto_tiles.len(),
                }
            })
            .collect();
        let start = self.messages.len().saturating_sub(8);
        let papers = PaperId::ALL
            .iter()
            .map(|id| PaperInfoUi {
                id: id.as_u32(),
                name: id.name().to_string(),
                builtin: *id != PaperId::CustomImported,
            })
            .collect();
        let paper_cfg = self.doc.paper.sanitized();
        let grain = self.doc.brush_grain.sanitized();
        let paper = PaperUi {
            active_paper: paper_cfg.active_paper.as_u32(),
            scale: paper_cfg.scale,
            contrast: paper_cfg.contrast,
            brightness: paper_cfg.brightness,
            angle_deg: paper_cfg.angle_deg,
            invert: paper_cfg.invert,
            show_paper_relief: paper_cfg.show_paper_relief,
            custom_available: self.doc.custom_paper.is_some(),
            papers,
        };
        let brush_grain = BrushGrainUi {
            enabled: grain.grain_enabled,
            penetration: grain.grain_penetration,
            pressure_weight: grain.pressure_to_grain,
        };
        let wc_params = self.doc.watercolor_params.sanitized();
        let selected_wc_brush = if self.v07_active {
            self.brush_library
                .data
                .selected_uuid
                .as_deref()
                .and_then(crate::watercolor::WatercolorBrushId::from_builtin_uuid)
        } else {
            None
        };
        let active_is_wc = self.doc.is_watercolor_layer(self.doc.active_layer_id);
        let active_wet = self.doc.is_layer_wet(self.doc.active_layer_id);
        let snapshot = UiSnapshot {
            canvas_width: self.doc.width,
            canvas_height: self.doc.height,
            dpi: self.doc.dpi,
            tool: self.tool as u8,
            brush_size,
            brush_opacity,
            eraser_size,
            eraser_opacity,
            active_size,
            active_opacity,
            brush_preset: self.brushes.selected().as_u32() as u8,
            brush_presets,
            fill_tolerance: self.fill_tolerance,
            fill_sample_all_layers: self.fill_sample_all_layers,
            color_argb: self.color_argb,
            layers,
            active_layer_id: self.doc.active_layer_id,
            can_undo: self.doc.history.can_undo(),
            can_redo: self.doc.history.can_redo(),
            undo_depth: self.doc.history.undo_depth(),
            redo_depth: self.doc.history.redo_depth(),
            zoom: self.viewport.zoom,
            rotation_deg: self.viewport.rotation_deg(),
            stabilizer_level: self.doc.stabilizer_level,
            eff_scale: self.viewport.eff_scale(self.doc.width, self.doc.height),
            pan_x: self.viewport.pan_x,
            pan_y: self.viewport.pan_y,
            view_w: self.viewport.view_w,
            view_h: self.viewport.view_h,
            project_name: self.project_name.clone(),
            project_path: self
                .project_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            saved_seq: self.saved_seq,
            last_save_ok: self.last_save_ok,
            messages: self.messages[start..].to_vec(),
            max_draw_layers: MAX_DRAW_LAYERS,
            draw_layer_count: self.doc.draw_layer_count(),
            pressure_p1_x: self.stylus.pressure_p1[0],
            pressure_p1_y: self.stylus.pressure_p1[1],
            pressure_p2_x: self.stylus.pressure_p2[0],
            pressure_p2_y: self.stylus.pressure_p2[1],
            palm_mode: self.stylus.palm_mode,
            side_button_action: self.stylus.side_button_action,
            hover_cursor_enabled: self.stylus.hover_cursor_enabled,
            predicted_active: !self.predicted.is_empty(),
            paper,
            brush_grain,
            active_brush_uuid: self.brush_library.data.selected_uuid.clone(),
            brush_library_version: self.brush_library.version,
            brush_library_load_error: self.brush_library.load_error,
            v07_active: self.v07_active,
            blender_preset: self.blender_preset.as_u32(),
            blender_strength: self.blender_strength,
            blender_sample_all_layers: self.blender_sample_all_layers,
            blender_resaturation: self.blender_params.resaturation,
            blender_bleed: self.blender_params.bleed,
            blender_pickup_drag: self.blender_params.pickup_drag,
            blender_presets: serde_json::from_str(&blender_presets_json())
                .unwrap_or(serde_json::Value::Array(Vec::new())),
            watercolor_wetness: wc_params.wetness,
            watercolor_diffusion_speed: wc_params.diffusion_speed,
            watercolor_fringe_intensity: wc_params.fringe_intensity,
            watercolor_paper_absorbency: wc_params.paper_absorbency,
            watercolor_pigment_density: wc_params.pigment_density,
            watercolor_brush_selected: selected_wc_brush.is_some(),
            active_watercolor_brush: selected_wc_brush.map(|b| b.key().to_string()),
            active_layer_is_watercolor: active_is_wc,
            active_layer_wet: active_wet,
            any_wet_layer: self.doc.has_active_watercolor(),
            needs_watercolor_layer: selected_wc_brush.is_some() && !active_is_wc,
            active_wet_tile_count: self.doc.active_wet_tile_count(),
            impasto_enabled: self.doc.impasto_settings.enabled,
            impasto_depth_scale: self.doc.impasto_settings.depth_scale,
            impasto_glossiness: self.doc.impasto_settings.glossiness,
            impasto_light_azimuth_deg: self.doc.impasto_settings.light_azimuth_deg,
            impasto_light_elevation_deg: self.doc.impasto_settings.light_elevation_deg,
            impasto_undo_spill_enabled: self.doc.history.spill_enabled(),
            willow_enabled: self.willow_enabled,
            willow_fill_mode: self.willow_params.mode as u32,
            willow_winding_rule: self.willow_params.winding_rule as u32,
            willow_max_width_px: self.willow_params.max_width_px,
            willow_taper_sharpness: self.willow_params.taper_sharpness,
            willow_contour_smooth: self.willow_params.contour_smooth,
            willow_edge_feather_px: self.willow_params.edge_feather_px,
            willow_is_eraser: self.willow_params.is_eraser,
        };
        serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string())
    }

    fn stroke_point(&self, x: f32, y: f32, pressure: f32) -> StrokePoint {
        let (cx, cy) = self
            .viewport
            .screen_to_canvas(x, y, self.doc.width, self.doc.height);
        let raw = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        StrokePoint {
            x: cx,
            y: cy,
            pressure: self.stylus_lut.map(raw),
        }
    }

    fn mark_tiles(&mut self, layer_id: u32, tiles: Vec<TileCoord>) {
        if tiles.is_empty() {
            return;
        }
        for coord in tiles {
            self.dirty_tiles.insert((layer_id, coord));
        }
        self.paint_dirty = true;
    }

    fn flood_fill_at(
        &mut self,
        canvas_x: f32,
        canvas_y: f32,
        argb: u32,
        tolerance: f32,
        sample_all_layers: bool,
    ) -> i32 {
        if self.doc.is_stroking() {
            let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
            let tiles = self.doc.cancel_stroke();
            self.mark_tiles(layer_id, tiles);
        }
        match self
            .doc
            .flood_fill(canvas_x, canvas_y, argb, tolerance, sample_all_layers)
        {
            Ok(result) => {
                if !result.touched_tiles.is_empty() {
                    self.mark_tiles(result.layer_id, result.touched_tiles);
                    self.bump_layer_content_rev(result.layer_id);
                    self.schedule_autosave();
                }
                result.elapsed_ms as i32
            }
            Err(msg) => {
                self.push_message(msg);
                -1
            }
        }
    }

    fn begin_eraser_tip_override(&mut self, is_eraser_tip: bool) {
        if !is_eraser_tip {
            return;
        }
        if self.eraser_tip_override.is_none() {
            self.eraser_tip_override = Some((self.brushes.selected(), self.tool));
        }
        let eraser = self.brushes.last_eraser();
        self.brushes.select(eraser);
        self.tool = Tool::Eraser;
        self.sync_brush_grain();
    }

    fn end_eraser_tip_override(&mut self) {
        if let Some((prev_brush, prev_tool)) = self.eraser_tip_override.take() {
            self.brushes.select(prev_brush);
            self.tool = prev_tool;
            self.sync_brush_grain();
            self.paint_dirty = true;
        }
    }

    fn stylus_stroke_point(&self, s: &StylusSample) -> StrokePoint {
        let (cx, cy) = self
            .viewport
            .screen_to_canvas(s.screen_x, s.screen_y, self.doc.width, self.doc.height);
        let raw = if s.pressure.is_finite() {
            s.pressure.clamp(0.0, 1.0)
        } else {
            0.0
        };
        StrokePoint {
            x: cx,
            y: cy,
            pressure: self.stylus_lut.map(raw),
        }
    }

    /// Shared stroke-start path for touch and stylus real samples. Uses the
    /// v0.7 Brush Studio descriptor when active, otherwise legacy presets.
    fn begin_engine_stroke(
        &mut self,
        point: StrokePoint,
        tilt: f32,
        angle: f32,
        timestamp_ms: Option<u64>,
    ) {
        let preset = *self.brushes.selected().preset();
        let stab_level = if self.v07_active || preset.id != BrushId::GPen {
            self.doc.stabilizer_level
        } else {
            0.0
        };
        self.stabilizer.set_level(stab_level);
        let (sp, spr) = match timestamp_ms {
            Some(ts) => self
                .stabilizer
                .begin_at(Vec2::new(point.x, point.y), point.pressure, ts),
            None => self.stabilizer.begin(Vec2::new(point.x, point.y), point.pressure),
        };
        let filtered = StrokePoint {
            x: sp.x,
            y: sp.y,
            pressure: spr,
        };
        let (size, opacity) = self.active_size_opacity();
        let result = if self.tool == Tool::Blender {
            let mut desc = blender_descriptor(self.blender_preset, self.blender_sample_all_layers);
            desc.blend = self.blender_params;
            desc.blend.sample_all_layers = self.blender_sample_all_layers;
            desc.default_size = self.blender_size;
            self.doc.begin_stroke_v07_with_blend(
                &desc,
                size,
                opacity,
                self.color_argb,
                filtered,
                tilt,
                angle,
                self.blender_strength,
            )
        } else if self.v07_active {
            let desc = self.active_brush_descriptor();
            if self.willow_enabled || desc.willow.enabled {
                let mut params = if self.willow_enabled {
                    self.willow_params.clone()
                } else {
                    desc.willow.to_params(desc.is_eraser)
                };
                if desc.is_eraser || self.tool == Tool::Eraser {
                    params.is_eraser = true;
                }
                self.doc
                    .begin_stroke_willow(
                        &desc,
                        params,
                        size,
                        opacity,
                        self.color_argb,
                        filtered,
                        tilt,
                        angle,
                        1.0,
                    )
                    .map(|_| Vec::<TileCoord>::new())
            } else {
                self.doc
                    .begin_stroke_v07(&desc, size, opacity, self.color_argb, filtered, tilt, angle)
            }
        } else {
            self.doc.begin_stroke_with_preset_tilt(
                preset,
                size,
                opacity,
                self.color_argb,
                filtered,
                tilt,
                angle,
            )
        };
        match result {
            Ok(tiles) => {
                let layer_id = self.doc.active_layer_id;
                self.mark_tiles(layer_id, tiles);
                self.willow_preview = self.doc.willow_preview();
                self.paint_dirty = true;
            }
            Err(msg) => {
                self.stabilizer.reset();
                self.push_message(msg);
            }
        }
    }

    /// Applies one *real* (non-predicted) sample to tools / active stroke.
    fn apply_stylus_real_sample(
        &mut self,
        action: u8,
        point: StrokePoint,
        tilt_rad: f32,
        canvas_angle_rad: f32,
        timestamp_ms: Option<u64>,
    ) {
        let tilt = if tilt_rad.is_finite() {
            tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
        } else {
            0.0
        };
        let angle = if canvas_angle_rad.is_finite() {
            canvas_angle_rad
        } else {
            0.0
        };
        if self.tool == Tool::FloodFill {
            if action == 0 {
                let _ = self.flood_fill_at(
                    point.x,
                    point.y,
                    self.color_argb,
                    self.fill_tolerance,
                    self.fill_sample_all_layers,
                );
            }
            return;
        }
        if self.tool == Tool::Eyedropper {
            if action == 0 {
                if let Some(argb) = self
                    .doc
                    .sample_canvas_argb(point.x.floor() as i32, point.y.floor() as i32)
                {
                    self.color_argb = argb | 0xFF00_0000;
                }
            }
            return;
        }
        if !self.doc.is_stroking() {
            if action == 2 || action == 3 {
                return;
            }
            self.begin_engine_stroke(point, tilt, angle, timestamp_ms);
            return;
        }
        let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
        let (sp, spr) = match timestamp_ms {
            Some(ts) => self
                .stabilizer
                .filter_at(Vec2::new(point.x, point.y), point.pressure, ts),
            None => self
                .stabilizer
                .filter(Vec2::new(point.x, point.y), point.pressure),
        };
        let tiles = self.doc.stroke_to_stylus(
            StrokePoint {
                x: sp.x,
                y: sp.y,
                pressure: spr,
            },
            tilt,
            angle,
        );
        self.mark_tiles(layer_id, tiles);
        self.willow_preview = self.doc.willow_preview();
        self.paint_dirty = true;
    }

    fn finish_stylus_stroke(&mut self, last_raw: Option<(Vec2, f32, f32, f32)>) {
        if !self.doc.is_stroking() {
            self.stabilizer.reset();
            self.predicted.clear();
            return;
        }
        let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
        if let Some((xy, pressure, tilt, angle)) = last_raw {
            for (tp, tpr) in self.stabilizer.finish(xy, pressure) {
                self.doc.stroke_to_stylus(
                    StrokePoint {
                        x: tp.x,
                        y: tp.y,
                        pressure: tpr,
                    },
                    tilt,
                    angle,
                );
            }
        } else {
            self.stabilizer.reset();
        }
        self.predicted.clear();
        let had_preview = self.willow_preview.take().is_some();
        let (ended, tiles) = self.doc.end_stroke_and_tiles();
        if ended.is_some() {
            self.mark_tiles(layer_id, tiles);
            self.paint_dirty = true;
            self.bump_layer_content_rev(layer_id);
            self.schedule_autosave();
        } else if had_preview {
            self.paint_dirty = true;
        }
    }

    fn cancel_stylus_stroke(&mut self) {
        self.stabilizer.reset();
        self.predicted.clear();
        let had_preview = self.willow_preview.take().is_some();
        let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
        let tiles = self.doc.cancel_stroke();
        self.mark_tiles(layer_id, tiles);
        if had_preview {
            self.paint_dirty = true;
        }
    }

    fn build_predicted_overlay(&mut self, samples: &[(StrokePoint, f32, f32)]) {
        let preset = *self.brushes.selected().preset();
        if preset.is_eraser
            || matches!(self.tool, Tool::FloodFill | Tool::Eyedropper)
            || !self.doc.is_stroking()
        {
            self.predicted.clear();
            return;
        }
        let dabs = self.doc.predicted_dabs(samples);
        if dabs.is_empty() {
            self.predicted.clear();
            return;
        }
        let (_, opacity) = self.active_size_opacity();
        let mut out = Vec::with_capacity(dabs.len());
        for d in dabs {
            let map = tilt_mapping(
                d.tilt_rad,
                d.orientation_rad,
                preset.aspect_ratio,
                preset.angle_deg.to_radians(),
                preset.id,
            );
            out.push(PredictedDab {
                x: d.x,
                y: d.y,
                radius: (d.radius.max(0.05) * map.radius_scale).max(0.1),
                aspect: map.aspect.clamp(0.05, 1.0),
                angle_rad: if map.angle_rad.is_finite() {
                    map.angle_rad
                } else {
                    0.0
                },
                hardness: (preset.hardness - map.softness).clamp(0.0, 1.0),
                opacity: (opacity * preset.flow).clamp(0.0, 1.0),
                pressure: d.pressure.clamp(0.0, 1.0),
            });
        }
        let layer_id = self
            .doc
            .stroke
            .as_ref()
            .map(|s| s.layer_id)
            .unwrap_or(self.doc.active_layer_id);
        self.predicted.replace(layer_id, self.color_argb, out);
    }

    fn handle_stylus_batch(&mut self, action: u8, samples: Vec<StylusSample>, is_eraser_tip: bool) {
        let timed: Vec<(StylusSample, Option<u64>)> =
            samples.into_iter().map(|s| (s, None)).collect();
        self.process_stylus_batch(action, timed, is_eraser_tip);
    }

    fn handle_stylus_batch_timed(
        &mut self,
        action: u8,
        samples: Vec<TimedStylusSample>,
        is_eraser_tip: bool,
    ) {
        if action == 0 {
            self.stylus_last_ts_ms = None;
        }
        let mut last_real_ts = self.stylus_last_ts_ms;
        let mut filtered: Vec<(StylusSample, Option<u64>)> = Vec::with_capacity(samples.len());
        for t in samples {
            if !t.sample.is_predicted {
                if let Some(last) = last_real_ts {
                    // Drop timestamp regressions and duplicate real samples.
                    if t.timestamp_ms <= last {
                        continue;
                    }
                }
                last_real_ts = Some(t.timestamp_ms);
            }
            filtered.push((t.sample, Some(t.timestamp_ms)));
        }
        self.stylus_last_ts_ms = if action == 2 || action == 3 {
            None
        } else {
            last_real_ts
        };
        self.process_stylus_batch(action, filtered, is_eraser_tip);
    }

    fn process_stylus_batch(
        &mut self,
        action: u8,
        samples: Vec<(StylusSample, Option<u64>)>,
        is_eraser_tip: bool,
    ) {
        if action == 0 {
            self.begin_eraser_tip_override(is_eraser_tip);
        }
        let has_real = samples.iter().any(|(s, _)| !s.is_predicted);
        if has_real && !self.predicted.is_empty() {
            self.predicted.clear();
            self.paint_dirty = true;
        }
        let mut last_raw: Option<(Vec2, f32, f32, f32)> = None;
        let mut predicted_samples: Vec<(StrokePoint, f32, f32)> = Vec::new();
        for (s, ts) in &samples {
            let point = self.stylus_stroke_point(s);
            let screen_angle = android_orientation_to_screen_angle(s.orientation_rad);
            let canvas_angle =
                screen_angle_to_canvas_angle(screen_angle, self.viewport.rotation);
            let tilt = if s.tilt_rad.is_finite() {
                s.tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
            } else {
                0.0
            };
            if s.is_predicted {
                predicted_samples.push((point, tilt, canvas_angle));
                continue;
            }
            last_raw = Some((Vec2::new(point.x, point.y), point.pressure, tilt, canvas_angle));
            self.apply_stylus_real_sample(action, point, tilt, canvas_angle, *ts);
        }
        if action == 2 {
            self.finish_stylus_stroke(last_raw);
            self.predicted.clear();
        } else if action == 3 {
            self.cancel_stylus_stroke();
        } else if !predicted_samples.is_empty() && self.doc.is_stroking() {
            self.build_predicted_overlay(&predicted_samples);
            if !self.predicted.is_empty() {
                self.paint_dirty = true;
            }
        }
        if action == 2 || action == 3 {
            self.end_eraser_tip_override();
        }
    }

    fn handle_hover(
        &mut self,
        hovering: bool,
        x: f32,
        y: f32,
        tilt_rad: f32,
        orientation_rad: f32,
    ) {
        let was_visible = self.stylus.hover_cursor_enabled && self.hover_hovering;
        self.hover_hovering = hovering;
        if hovering {
            let w = self.viewport.view_w;
            let h = self.viewport.view_h;
            let sx = if x.is_finite() { x } else { 0.0 };
            let sy = if y.is_finite() { y } else { 0.0 };
            self.hover_x = if w > 0.0 { sx.clamp(0.0, w) } else { sx };
            self.hover_y = if h > 0.0 { sy.clamp(0.0, h) } else { sy };
            self.hover_tilt_rad = if tilt_rad.is_finite() {
                tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2)
            } else {
                0.0
            };
            self.hover_orientation_rad = if orientation_rad.is_finite() {
                let o = orientation_rad.rem_euclid(std::f32::consts::TAU);
                if o > std::f32::consts::PI {
                    o - std::f32::consts::TAU
                } else {
                    o
                }
            } else {
                0.0
            };
        }
        let visible = self.stylus.hover_cursor_enabled && self.hover_hovering;
        if was_visible || visible {
            self.paint_dirty = true;
        }
    }

    fn handle_touch(&mut self, action: u8, x: f32, y: f32, pressure: f32, _ts: u64) {
        if !self.predicted.is_empty() {
            self.predicted.clear();
            self.paint_dirty = true;
        }
        let point = self.stroke_point(x, y, pressure);
        if self.tool == Tool::FloodFill {
            if action == 0 {
                let _ = self.flood_fill_at(
                    point.x,
                    point.y,
                    self.color_argb,
                    self.fill_tolerance,
                    self.fill_sample_all_layers,
                );
            }
            return;
        }
        if self.tool == Tool::Eyedropper {
            if action == 0 {
                if let Some(argb) = self
                    .doc
                    .sample_canvas_argb(point.x.floor() as i32, point.y.floor() as i32)
                {
                    self.color_argb = argb | 0xFF00_0000;
                }
            }
            return;
        }
        match action {
            0 => {
                if self.doc.is_stroking() {
                    return;
                }
                self.begin_engine_stroke(point, 0.0, 0.0, None);
            }
            1 => {
                if !self.doc.is_stroking() {
                    return;
                }
                let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
                let (sp, spr) =
                    self.stabilizer
                        .filter(Vec2::new(point.x, point.y), point.pressure);
                let tiles = self.doc.stroke_to(StrokePoint {
                    x: sp.x,
                    y: sp.y,
                    pressure: spr,
                });
                self.mark_tiles(layer_id, tiles);
                self.willow_preview = self.doc.willow_preview();
                self.paint_dirty = true;
            }
            2 => {
                if !self.doc.is_stroking() {
                    return;
                }
                let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
                let (sp, spr) =
                    self.stabilizer
                        .filter(Vec2::new(point.x, point.y), point.pressure);
                let mut tiles = self.doc.stroke_to(StrokePoint {
                    x: sp.x,
                    y: sp.y,
                    pressure: spr,
                });
                for (tp, tpr) in self.stabilizer.finish(Vec2::new(point.x, point.y), point.pressure)
                {
                    tiles.extend(self.doc.stroke_to(StrokePoint {
                        x: tp.x,
                        y: tp.y,
                        pressure: tpr,
                    }));
                }
                self.mark_tiles(layer_id, tiles);
                let had_preview = self.willow_preview.take().is_some();
                let (ended, final_tiles) = self.doc.end_stroke_and_tiles();
                if ended.is_some() {
                    self.mark_tiles(layer_id, final_tiles);
                    self.paint_dirty = true;
                    self.bump_layer_content_rev(layer_id);
                    self.schedule_autosave();
                } else if had_preview {
                    self.paint_dirty = true;
                }
            }
            3 => {
                self.stabilizer.reset();
                let had_preview = self.willow_preview.take().is_some();
                let layer_id = self.doc.stroke.as_ref().map(|s| s.layer_id).unwrap_or(0);
                let tiles = self.doc.cancel_stroke();
                self.mark_tiles(layer_id, tiles);
                if had_preview {
                    self.paint_dirty = true;
                }
            }
            _ => {}
        }
    }

    fn sample_color(&mut self, x: f32, y: f32) -> u32 {
        let (cx, cy) = self
            .viewport
            .screen_to_canvas(x, y, self.doc.width, self.doc.height);
        let inside = cx >= 0.0
            && cy >= 0.0
            && cx < self.doc.width as f32
            && cy < self.doc.height as f32;
        if !inside {
            return 0;
        }
        #[cfg(target_os = "android")]
        {
            self.render_if_needed();
            if let Some(renderer) = self.renderer.as_ref() {
                if let Some(color) = renderer.sample_screen(x, y) {
                    return color;
                }
            }
        }
        // CPU fallback (desktop / no GL surface yet).
        self.doc
            .sample_canvas_argb(cx.floor() as i32, cy.floor() as i32)
            .unwrap_or(0)
    }

    #[cfg(target_os = "android")]
    fn handle_surface_created(&mut self, window: usize) {
        if let Some(old) = self.renderer.take() {
            drop(old);
        }
        let win_ptr = window as *mut c_void;
        if win_ptr.is_null() {
            return;
        }
        let native = win_ptr as *mut _;
        let (sw, sh) = unsafe {
            (
                ndk_sys::ANativeWindow_getWidth(native),
                ndk_sys::ANativeWindow_getHeight(native),
            )
        };
        if sw > 0 && sh > 0 && self.viewport.view_w <= 0.0 {
            self.viewport
                .set_size(sw as f32, sh as f32, self.doc.width, self.doc.height);
        }
        match Renderer::new(win_ptr, sw.max(1), sh.max(1)) {
            Ok(renderer) => {
                log::info!("renderer created, window {}x{}", sw, sh);
                self.renderer = Some(renderer);
                self.dirty_tiles.clear();
                self.paint_dirty = true;
                self.force_paint_frames = 3;
            }
            Err(err) => {
                log::error!("renderer init failed: {}", err);
                unsafe {
                    ndk_sys::ANativeWindow_release(native);
                }
                self.push_message(format!("渲染初始化失败: {}", err));
            }
        }
    }

    fn render_if_needed(&mut self) {
        if !self.paint_dirty && self.force_paint_frames == 0 {
            return;
        }
        #[cfg(target_os = "android")]
        {
            let hover = self.hover_cursor();
            let doc = &self.doc;
            let viewport = &self.viewport;
            let predicted = &self.predicted;
            let willow = self.willow_preview.as_ref();
            let dirty_tiles = &mut self.dirty_tiles;
            if let Some(renderer) = self.renderer.as_mut() {
                match renderer.render(doc, viewport, dirty_tiles, predicted, willow, hover) {
                    Ok(()) => {
                        self.paint_dirty = false;
                        self.force_paint_frames = self.force_paint_frames.saturating_sub(1);
                    }
                    Err(err) => {
                        log::error!("render error: {}", err);
                        self.push_message(format!("渲染错误: {}", err));
                        self.paint_dirty = false;
                        self.force_paint_frames = self.force_paint_frames.saturating_sub(1);
                    }
                }
            }
        }
    }

    fn apply_loaded(&mut self, doc: Document, meta: Option<ProjectMeta>, path: Option<PathBuf>) {
        let name = meta
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "v0.1 作品".to_string());
        let created = meta
            .as_ref()
            .map(|m| m.created_at_ms)
            .unwrap_or_else(project_v2::now_ms);
        self.doc = doc;
        if let Some(dir) = self.storage_dir.clone() {
            self.doc.history.attach_spill_for_storage(&dir);
        }
        self.project_name = name;
        self.project_created_at = created;
        self.project_path = path;
        self.layer_opacity_gesture = None;
        self.blend_preview_original = None;
        self.stabilizer.reset();
        self.predicted.clear();
        self.hover_hovering = false;
        self.eraser_tip_override = None;
        self.content_revs.clear();
        self.sync_brush_grain();
        self.sync_willow_from_selected();
        self.willow_preview = None;
        self.preview_key = None;
        self.invalidate_gpu();
        self.bump_all_content_revs();
        if let (Some(dir), Some(tex)) = (self.storage_dir.as_deref(), self.doc.custom_paper.as_deref())
        {
            let _ = save_custom_paper_cache_atomic(dir, tex);
        }
        self.schedule_autosave();
    }

    /// Returns false when the render loop should stop.
    fn handle_cmd(&mut self, cmd: EngineCmd) -> bool {
        log_cmd(&cmd);
        match cmd {
            EngineCmd::SurfaceCreated { window } => {
                #[cfg(target_os = "android")]
                self.handle_surface_created(window);
                #[cfg(not(target_os = "android"))]
                let _ = window;
            }
            EngineCmd::SurfaceDestroyed { reply } => {
                #[cfg(target_os = "android")]
                if let Some(renderer) = self.renderer.take() {
                    drop(renderer);
                }
                self.dirty_tiles.clear();
                self.paint_dirty = true;
                let _ = reply.send(());
            }
            EngineCmd::SurfaceChanged { width, height } => {
                if width > 0 && height > 0 {
                    self.viewport
                        .set_size(width as f32, height as f32, self.doc.width, self.doc.height);
                    #[cfg(target_os = "android")]
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.resize(width, height);
                    }
                    self.paint_dirty = true;
                    self.force_paint_frames = 3;
                }
            }
            EngineCmd::Vsync => {
                self.render_if_needed();
            }
            EngineCmd::Touch { action, x, y, pressure, timestamp_ms } => {
                self.handle_touch(action, x, y, pressure, timestamp_ms);
            }
            EngineCmd::UpdateViewport { zoom, pan_x, pan_y } => {
                self.viewport
                    .set_transform(zoom, pan_x, pan_y, self.doc.width, self.doc.height);
                self.paint_dirty = true;
            }
            EngineCmd::UpdateViewportFull { zoom, rotation, pan_x, pan_y } => {
                self.viewport.set_transform_full(
                    zoom,
                    rotation,
                    pan_x,
                    pan_y,
                    self.doc.width,
                    self.doc.height,
                );
                self.paint_dirty = true;
            }
            EngineCmd::ResetViewport => {
                self.viewport.reset();
                self.viewport.clamp_pan(self.doc.width, self.doc.height);
                self.paint_dirty = true;
            }
            EngineCmd::ResetViewportFit => {
                self.viewport.reset_to_fit();
                self.viewport.clamp_pan(self.doc.width, self.doc.height);
                self.paint_dirty = true;
            }
            EngineCmd::SetStabilizerLevel(level) => {
                let level = if level.is_finite() {
                    level.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.doc.stabilizer_level = level;
                self.stabilizer.set_level(level);
                self.schedule_autosave();
            }
            EngineCmd::SampleColor { x, y, reply } => {
                let color = self.sample_color(x, y);
                let _ = reply.send(color as i32);
            }
            EngineCmd::SetToolType(tool_type) => {
                let tool = Tool::from_u8(tool_type);
                self.tool = tool;
                match tool {
                    Tool::Brush => {
                        let id = self.brushes.last_brush();
                        self.brushes.select(id);
                        if self.v07_active {
                            let want_eraser = false;
                            let target = self
                                .v07_last_brush
                                .clone()
                                .filter(|u| {
                                    self.brush_library
                                        .get(u)
                                        .map(|b| b.is_eraser == want_eraser && b.is_eraser == false)
                                        .unwrap_or(false)
                                })
                                .or_else(|| {
                                    self.brush_library
                                        .all_brushes()
                                        .into_iter()
                                        .find(|b| !b.is_eraser)
                                        .map(|b| b.uuid)
                                });
                            if let Some(u) = target {
                                if self.brush_library.select(&u) {
                                    let desc = self.brush_library.selected();
                                    self.active_brush = Some(desc.clone());
                                    self.brushes.set_params(id, desc.default_size, 1.0);
                                    self.v07_last_brush = Some(u);
                                    self.schedule_brush_library_save();
                                }
                            }
                        }
                        self.sync_brush_grain();
                        self.schedule_brush_settings_save();
                    }
                    Tool::Eraser => {
                        let id = self.brushes.last_eraser();
                        self.brushes.select(id);
                        if self.v07_active {
                            let target = self
                                .v07_last_eraser
                                .clone()
                                .filter(|u| {
                                    self.brush_library
                                        .get(u)
                                        .map(|b| b.is_eraser)
                                        .unwrap_or(false)
                                })
                                .or_else(|| {
                                    self.brush_library
                                        .all_brushes()
                                        .into_iter()
                                        .find(|b| b.is_eraser)
                                        .map(|b| b.uuid)
                                });
                            if let Some(u) = target {
                                if self.brush_library.select(&u) {
                                    let desc = self.brush_library.selected();
                                    self.active_brush = Some(desc.clone());
                                    self.brushes.set_params(id, desc.default_size, 1.0);
                                    self.v07_last_eraser = Some(u);
                                    self.schedule_brush_library_save();
                                }
                            }
                        }
                        self.sync_brush_grain();
                        self.schedule_brush_settings_save();
                    }
                    Tool::Blender => {
                        // v0.8: keep the blender preset/strength; the brush
                        // library selection is left untouched so switching back
                        // to BRUSH restores the previous v0.7 brush.
                    }
                    Tool::Eyedropper | Tool::FloodFill => {}
                }
            }
            EngineCmd::SelectBlenderPreset { preset } => {
                if let Some(p) = BlenderPresetId::from_u32(preset) {
                    self.blender_preset = p;
                    self.blender_params = p.params();
                    self.blender_size = p.default_size();
                    self.tool = Tool::Blender;
                    self.paint_dirty = true;
                }
            }
            EngineCmd::SetBlenderStrength(strength) => {
                self.blender_strength = if strength.is_finite() {
                    strength.clamp(0.01, 1.0)
                } else {
                    0.5
                };
            }
            EngineCmd::SetBrushBlendParams {
                resaturation,
                bleed,
                pickup_drag,
                sample_all_layers,
            } => {
                let params = BrushBlendParams {
                    resaturation,
                    bleed,
                    pickup_drag,
                    sample_all_layers,
                }
                .sanitized();
                if self.tool == Tool::Blender {
                    self.blender_params = params;
                    self.blender_sample_all_layers = sample_all_layers;
                } else if self.brush_library.data.selected_uuid.is_some() {
                    let mut desc = self.brush_library.selected();
                    desc.blend = params;
                    desc.blend_enabled = true;
                    if let Err(err) = self.apply_brush_studio_update(desc) {
                        self.push_message(err);
                    }
                }
            }
            EngineCmd::SetBrushBlendEnabled { enabled } => {
                if self.brush_library.data.selected_uuid.is_some() {
                    let mut desc = self.brush_library.selected();
                    desc.blend_enabled = enabled;
                    if let Err(err) = self.apply_brush_studio_update(desc) {
                        self.push_message(err);
                    }
                }
            }
            EngineCmd::SetWillowBrushParams {
                enabled,
                fill_mode,
                winding_rule,
                max_width_px,
                taper_sharpness,
                contour_smooth,
                edge_feather_px,
                is_eraser,
            } => {
                let mode = WillowFillMode::from_u32(fill_mode);
                let rule = WindingRule::from_u32(winding_rule);
                let params = WillowBrushParams {
                    mode,
                    winding_rule: rule,
                    max_width_px,
                    taper_sharpness,
                    contour_smooth,
                    edge_feather_px,
                    is_eraser,
                }
                .sanitized();
                self.willow_enabled = enabled;
                self.willow_params = params.clone();
                if let Some(uuid) = self.brush_library.data.selected_uuid.clone() {
                    if let Some(mut desc) = self.brush_library.get(&uuid) {
                        desc.willow = WillowBrushSettings {
                            enabled,
                            fill_mode: params.mode as u32,
                            winding_rule: params.winding_rule as u32,
                            max_width_px: params.max_width_px,
                            taper_sharpness: params.taper_sharpness,
                            contour_smooth: params.contour_smooth,
                            edge_feather_px: params.edge_feather_px,
                        }
                        .sanitized();
                        if let Err(err) = self.apply_brush_studio_update(desc) {
                            self.push_message(err);
                        }
                    }
                }
                self.willow_preview = None;
                self.paint_dirty = true;
            }
            EngineCmd::SetBrushParams { size, opacity, argb } => {
                if self.tool == Tool::Blender {
                    if size.is_finite() {
                        self.blender_size = size.clamp(1.0, 300.0);
                    }
                } else {
                    let selected = self.brushes.selected();
                    self.brushes.set_params(selected, size, opacity);
                }
                if argb != 0 {
                    self.color_argb = argb;
                }
                self.schedule_brush_settings_save();
            }
            EngineCmd::AddWatercolorLayer { reply } => {
                self.cancel_blend_preview();
                let result = match self.doc.add_watercolor_layer() {
                    Some(id) => {
                        self.invalidate_gpu();
                        self.bump_layer_content_rev(id);
                        self.schedule_autosave();
                        id as i32
                    }
                    None => {
                        self.push_message(format!("已达当前版本 {} 层上限", MAX_DRAW_LAYERS));
                        -1
                    }
                };
                let _ = reply.send(result);
            }
            EngineCmd::SetWatercolorParams {
                wetness,
                diffusion_speed,
                fringe_intensity,
                paper_absorbency,
                pigment_density,
                reply,
            } => {
                let mut p = self.doc.watercolor_params;
                p.wetness = wetness;
                p.diffusion_speed = diffusion_speed;
                p.fringe_intensity = fringe_intensity;
                p.paper_absorbency = paper_absorbency;
                p.pigment_density = pigment_density;
                self.doc.set_watercolor_params(p);
                self.paint_dirty = true;
                let _ = reply.send(true);
            }
            EngineCmd::DryActiveWatercolorLayer { reply } => {
                let active = self.doc.active_layer_id;
                let ok = self.doc.bake_watercolor_layer(active);
                if ok {
                    self.invalidate_gpu();
                    self.bump_layer_content_rev(active);
                    self.paint_dirty = true;
                    self.schedule_autosave();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::DryAllWatercolorLayers { reply } => {
                let baked = self.doc.bake_all_watercolor();
                if baked > 0 {
                    self.invalidate_gpu();
                    self.bump_all_content_revs();
                    self.paint_dirty = true;
                    self.schedule_autosave();
                }
                let _ = reply.send(baked > 0);
            }
            EngineCmd::IsLayerWet { layer_id, reply } => {
                let _ = reply.send(self.doc.is_layer_wet(layer_id));
            }
            EngineCmd::IsWatercolorLayer { layer_id, reply } => {
                let _ = reply.send(self.doc.is_watercolor_layer(layer_id));
            }
            EngineCmd::GetWatercolorParams { reply } => {
                let p = self.doc.watercolor_params.sanitized();
                let _ = reply.send(vec![
                    p.wetness,
                    p.diffusion_speed,
                    p.fringe_intensity,
                    p.paper_absorbency,
                    p.pigment_density,
                ]);
            }
            EngineCmd::SelectBrushPreset { brush_id } => {
                if let Some(id) = BrushId::from_u32(brush_id) {
                    self.v07_active = false;
                    self.brushes.select(id);
                    self.tool = if id.preset().is_eraser {
                        Tool::Eraser
                    } else {
                        Tool::Brush
                    };
                    self.sync_brush_grain();
                    self.schedule_brush_settings_save();
                }
            }
            EngineCmd::ResetBrushPreset { brush_id } => {
                if let Some(id) = BrushId::from_u32(brush_id) {
                    self.brushes.reset(id);
                    self.sync_brush_grain();
                    self.schedule_brush_settings_save();
                }
            }
            EngineCmd::GetBrushPresetParams { brush_id, reply } => {
                let result = match BrushId::from_u32(brush_id) {
                    Some(id) => {
                        let (size, opacity) = self.brushes.params(id);
                        vec![size, opacity]
                    }
                    None => Vec::new(),
                };
                let _ = reply.send(result);
            }
            EngineCmd::SetFillOptions { tolerance, sample_all_layers } => {
                self.fill_tolerance = if tolerance.is_finite() {
                    tolerance.clamp(0.0, 1.0)
                } else {
                    0.2
                };
                self.fill_sample_all_layers = sample_all_layers;
            }
            EngineCmd::FloodFillAtCanvas {
                canvas_x,
                canvas_y,
                argb,
                tolerance,
                sample_all_layers,
                reply,
            } => {
                let color = if (argb >> 24) == 0 { argb | 0xFF00_0000 } else { argb };
                let result = self.flood_fill_at(
                    canvas_x,
                    canvas_y,
                    color,
                    tolerance,
                    sample_all_layers,
                );
                let _ = reply.send(result);
            }
            EngineCmd::AddLayer { reply } => {
                self.cancel_blend_preview();
                let result = match self.doc.add_layer() {
                    Some(id) => {
                        self.invalidate_gpu();
                        self.bump_layer_content_rev(id);
                        self.schedule_autosave();
                        id as i32
                    }
                    None => {
                        self.push_message(format!("已达当前版本 {} 层上限", MAX_DRAW_LAYERS));
                        -1
                    }
                };
                let _ = reply.send(result);
            }
            EngineCmd::DeleteLayer { id, reply } => {
                self.cancel_blend_preview();
                let ok = self.doc.delete_layer(id);
                if ok {
                    #[cfg(target_os = "android")]
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.remove_layer(id);
                    }
                    self.dirty_tiles.retain(|(layer_id, _)| *layer_id != id);
                    self.content_revs.remove(&id);
                    self.paint_dirty = true;
                    self.schedule_autosave();
                } else if let Some(layer) = self.doc.layer(id) {
                    if layer.is_background {
                        self.push_message("背景纸层已锁定，不能删除或移动");
                    } else {
                        self.push_message("至少保留 1 个绘图层");
                    }
                }
                let _ = reply.send(ok);
            }
            EngineCmd::SelectLayer { id } => {
                let was_active = self.doc.active_layer_id;
                if self.doc.select_layer(id) {
                    if was_active != id {
                        // FR-903 auto-bake on layer switch: refresh GPU cache
                        // and UI state without disturbing the visible pixels.
                        self.invalidate_gpu();
                        self.bump_all_content_revs();
                    }
                    self.paint_dirty = true;
                }
            }
            EngineCmd::SetLayerVisibility { id, visible } => {
                if self.doc.set_layer_visibility(id, visible) {
                    self.paint_dirty = true;
                    self.schedule_autosave();
                }
            }
            EngineCmd::BeginLayerOpacity { id } => {
                if let Some(layer) = self.doc.layer(id) {
                    self.layer_opacity_gesture = Some((id, layer.opacity));
                }
            }
            EngineCmd::SetLayerOpacity { id, opacity } => {
                if let Some((gesture_id, _before)) = self.layer_opacity_gesture {
                    if gesture_id == id {
                        if self.doc.set_layer_opacity_live(id, opacity) {
                            self.paint_dirty = true;
                        }
                        return true;
                    }
                }
                let before = self.doc.layer(id).map(|l| l.opacity).unwrap_or(1.0);
                if self.doc.set_layer_opacity_live(id, opacity) {
                    self.doc.commit_layer_opacity(id, before);
                    self.paint_dirty = true;
                    self.schedule_autosave();
                }
            }
            EngineCmd::EndLayerOpacity => {
                if let Some((id, before)) = self.layer_opacity_gesture.take() {
                    if self.doc.commit_layer_opacity(id, before) {
                        self.schedule_autosave();
                    }
                    self.paint_dirty = true;
                }
            }
            EngineCmd::SetBackgroundColor(argb) => {
                let bg_id = self
                    .doc
                    .layers
                    .iter()
                    .find(|l| l.is_background)
                    .map(|l| l.id);
                if self.doc.set_background_color(argb) {
                    self.paint_dirty = true;
                    if let Some(id) = bg_id {
                        self.bump_layer_content_rev(id);
                    }
                    self.schedule_autosave();
                }
            }
            EngineCmd::SetLayerBlendMode { id, mode, reply } => {
                let mode = BlendMode::from_u32(mode);
                let had_preview = self.blend_preview_original.is_some();
                self.cancel_blend_preview();
                let ok = self.doc.set_layer_blend_mode(id, mode);
                if ok || had_preview {
                    self.paint_dirty = true;
                }
                if ok {
                    self.schedule_autosave();
                } else if self.doc.layer(id).map(|l| l.is_background).unwrap_or(false) {
                    self.push_message("背景纸层不支持混合模式");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::PreviewLayerBlendMode { id, mode } => {
                let mode = BlendMode::from_u32(mode);
                if let Some((pid, orig)) = self.blend_preview_original {
                    if pid != id {
                        self.doc.set_layer_blend_mode_preview(pid, orig);
                    }
                }
                let orig = match self.blend_preview_original {
                    Some((pid, orig)) if pid == id => Some(orig),
                    _ => self.doc.layer(id).map(|l| l.blend_mode),
                };
                if let Some(orig) = orig {
                    if self.doc.set_layer_blend_mode_preview(id, mode) {
                        self.blend_preview_original = Some((id, orig));
                        self.paint_dirty = true;
                    }
                }
            }
            EngineCmd::CancelLayerBlendPreview { id } => {
                if let Some((pid, _)) = self.blend_preview_original {
                    if pid == id {
                        self.cancel_blend_preview();
                    }
                }
            }
            EngineCmd::SetLayerAlphaLocked { id, locked, reply } => {
                let ok = self.doc.set_layer_alpha_locked(id, locked);
                if ok {
                    self.paint_dirty = true;
                    self.schedule_autosave();
                } else if self.doc.layer(id).map(|l| l.is_background).unwrap_or(false) {
                    self.push_message("背景纸层已锁定，不能修改");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::SetLayerClipped { id, clipped, reply } => {
                let ok = self.doc.set_layer_clipped(id, clipped);
                if ok {
                    self.after_structural_change();
                } else {
                    self.push_message("无法修改剪贴蒙版（背景层或超过 15 层链）");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::SetImpastoGlobalSettings {
                enabled,
                depth_scale,
                glossiness,
                light_azimuth_deg,
                light_elevation_deg,
                reply,
            } => {
                let settings = ImpastoGlobalSettings {
                    enabled,
                    depth_scale,
                    glossiness,
                    light_azimuth_deg,
                    light_elevation_deg,
                };
                let applied = self.doc.set_impasto_settings(settings);
                let _ = applied;
                self.paint_dirty = true;
                self.schedule_autosave();
                let _ = reply.send(true);
            }
            EngineCmd::GetHistoryStats { reply } => {
                let stats = vec![
                    self.doc.history.undo_depth() as u32,
                    self.doc.history.redo_depth() as u32,
                    self.doc.history.hot_undo_len() as u32,
                    self.doc
                        .history
                        .spill_dir()
                        .map(|_| 1u32)
                        .unwrap_or(0),
                    self.doc.history.effective_max_steps() as u32,
                ];
                let _ = reply.send(stats);
            }
            EngineCmd::MoveLayer { from_index, to_index, reply } => {
                self.cancel_blend_preview();
                let ok = self.doc.move_layer(from_index as usize, to_index as usize);
                if ok {
                    if from_index != to_index {
                        self.invalidate_gpu();
                        self.schedule_autosave();
                    }
                } else {
                    let touches_background = from_index == 0 || to_index == 0;
                    if touches_background {
                        self.push_message("背景纸层已锁定，不能删除或移动");
                    } else {
                        self.push_message("无法移动图层");
                    }
                }
                let _ = reply.send(ok);
            }
            EngineCmd::DuplicateLayer { id, reply } => {
                self.cancel_blend_preview();
                let result = match self.doc.duplicate_layer(id) {
                    Ok(new_id) => {
                        self.after_structural_change();
                        new_id as i32
                    }
                    Err(msg) => {
                        self.push_message(msg);
                        -1
                    }
                };
                let _ = reply.send(result);
            }
            EngineCmd::MergeLayerDown { id, reply } => {
                self.cancel_blend_preview();
                let ok = match self.doc.merge_layer_down(id) {
                    Ok(()) => {
                        self.after_structural_change();
                        true
                    }
                    Err(msg) => {
                        self.push_message(msg);
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::MergeVisibleLayers { reply } => {
                self.cancel_blend_preview();
                let ok = match self.doc.merge_visible_layers() {
                    Ok(()) => {
                        self.after_structural_change();
                        true
                    }
                    Err(msg) => {
                        self.push_message(msg);
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::ClearLayer { id, reply } => {
                self.cancel_blend_preview();
                let ok = self.doc.clear_layer(id);
                if ok {
                    self.after_structural_change();
                } else if self.doc.layer(id).map(|l| l.is_background).unwrap_or(false) {
                    self.push_message("背景纸层不能清空");
                } else {
                    self.push_message("未找到当前图层");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::RenderLayerThumbnail { layer_id, size_px, reply } => {
                let result = match self.doc.layer(layer_id) {
                    Some(layer) => render_layer_thumbnail_argb(layer, size_px)
                        .into_iter()
                        .map(|v| v as i32)
                        .collect(),
                    None => Vec::new(),
                };
                let _ = reply.send(result);
            }
            EngineCmd::Undo { reply } => {
                self.cancel_blend_preview();
                let ok = self.doc.undo();
                if ok {
                    self.after_history_change();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::Redo { reply } => {
                self.cancel_blend_preview();
                let ok = self.doc.redo();
                if ok {
                    self.after_history_change();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::SaveProject { path, reply } => {
                let ok = self.save_sync(PathBuf::from(&path), false);
                if ok {
                    self.project_path = Some(PathBuf::from(&path));
                    self.push_message("项目已保存");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::LoadProject { path, reply } => {
                let p = PathBuf::from(&path);
                match load_project_any(&p) {
                    Ok((doc, meta)) => {
                        self.apply_loaded(doc, meta, Some(p));
                        self.push_message("项目已加载");
                        let _ = reply.send(true);
                    }
                    Err(err) => {
                        self.push_message(format!("打开项目失败: {}", err));
                        let _ = reply.send(false);
                    }
                }
            }
            EngineCmd::ExportPng { path, reply } => {
                let result = project::export_png(&PathBuf::from(&path), &self.doc);
                match result {
                    Ok(()) => {
                        let _ = reply.send(true);
                    }
                    Err(err) => {
                        self.push_message(format!("导出失败: {}", err));
                        let _ = reply.send(false);
                    }
                }
            }
            EngineCmd::ExportPsd { path, reply } => {
                let result = crate::psd::export_psd(&PathBuf::from(&path), &self.doc);
                match result {
                    Ok(()) => {
                        let _ = reply.send(true);
                    }
                    Err(err) => {
                        self.push_message(format!("导出 PSD 失败: {}", err));
                        let _ = reply.send(false);
                    }
                }
            }
            EngineCmd::FlushAutosave { reply } => {
                let ok = self.flush_autosave_sync();
                let _ = reply.send(ok);
            }
            EngineCmd::TrimMemory { level } => {
                log::info!("onTrimMemory level={}, trimming undo history", level);
                self.doc.trim_history();
                self.invalidate_gpu();
            }
            EngineCmd::QueryState { reply } => {
                let _ = reply.send(self.state_json());
            }
            EngineCmd::StylusBatch {
                action,
                samples,
                is_eraser_tip,
            } => {
                self.handle_stylus_batch(action, samples, is_eraser_tip);
            }
            EngineCmd::StylusBatchTimed {
                action,
                samples,
                is_eraser_tip,
            } => {
                self.handle_stylus_batch_timed(action, samples, is_eraser_tip);
            }
            EngineCmd::Hover {
                hovering,
                x,
                y,
                tilt_rad,
                orientation_rad,
            } => {
                self.handle_hover(hovering, x, y, tilt_rad, orientation_rad);
            }
            EngineCmd::SetPressureCurve {
                p1x,
                p1y,
                p2x,
                p2y,
            } => {
                self.stylus.pressure_p1 = [p1x, p1y];
                self.stylus.pressure_p2 = [p2x, p2y];
                self.stylus.sanitize();
                self.stylus_lut = self.stylus.pressure_lut();
                self.schedule_stylus_settings_save();
                self.paint_dirty = true;
            }
            EngineCmd::AdjustBrushSizeByStep(delta_step) => {
                let selected = self.brushes.selected();
                let (size, opacity) = self.brushes.params(selected);
                let next = adjust_size_by_step(size, delta_step);
                self.brushes.set_params(selected, next, opacity);
                self.schedule_brush_settings_save();
                self.paint_dirty = true;
            }
            EngineCmd::SetStylusSettings {
                palm_mode,
                side_button_action,
                hover_cursor_enabled,
            } => {
                let was_cursor = self.stylus.hover_cursor_enabled && self.hover_hovering;
                self.stylus.palm_mode = palm_mode.min(1);
                self.stylus.side_button_action = side_button_action.min(3);
                self.stylus.hover_cursor_enabled = hover_cursor_enabled;
                if !hover_cursor_enabled {
                    self.hover_hovering = false;
                }
                self.schedule_stylus_settings_save();
                if was_cursor || (hover_cursor_enabled && self.hover_cursor().is_some()) {
                    self.paint_dirty = true;
                }
            }
            EngineCmd::SetActivePaper(paper_id) => {
                if let Some(id) = PaperId::from_u32(paper_id) {
                    if id == PaperId::CustomImported && self.doc.custom_paper.is_none() {
                        self.push_message("请先导入自定义纸纹");
                    } else {
                        self.doc.paper.active_paper = id;
                        self.doc.paper.sanitize();
                        self.preview_key = None;
                        self.paint_dirty = true;
                        self.schedule_autosave();
                    }
                }
            }
            EngineCmd::UpdatePaperParams {
                scale,
                contrast,
                brightness,
                angle_deg,
                invert,
                show_relief,
            } => {
                self.doc.paper.scale = scale;
                self.doc.paper.contrast = contrast;
                self.doc.paper.brightness = brightness;
                self.doc.paper.angle_deg = angle_deg;
                self.doc.paper.invert = invert;
                self.doc.paper.show_paper_relief = show_relief;
                self.doc.paper.sanitize();
                self.preview_key = None;
                self.paint_dirty = true;
                self.schedule_autosave();
            }
            EngineCmd::SetBrushGrainParams {
                enabled,
                penetration,
                pressure_weight,
            } => {
                let params = BrushGrainParams {
                    grain_enabled: enabled,
                    grain_penetration: penetration,
                    pressure_to_grain: pressure_weight,
                }
                .sanitized();
                let id = self.brushes.selected();
                self.brushes.set_grain(id, params);
                self.doc.brush_grain = self.brushes.grain(id);
                self.preview_key = None;
                self.schedule_brush_settings_save();
                self.paint_dirty = true;
            }
            EngineCmd::ImportCustomPaper { path, reply } => {
                let result = generate_custom_paper_from_png(Path::new(&path));
                let ok = match result {
                    Ok(tex) => {
                        if let Some(dir) = self.storage_dir.as_deref() {
                            let _ = save_custom_paper_cache_atomic(dir, &tex);
                        }
                        self.doc.custom_paper = Some(tex);
                        self.doc.paper.active_paper = PaperId::CustomImported;
                        self.doc.paper.sanitize();
                        self.preview_key = None;
                        self.paint_dirty = true;
                        self.push_message("已导入自定义纸纹");
                        self.schedule_autosave();
                        true
                    }
                    Err(err) => {
                        self.push_message(format!("导入纸纹失败: {}", err));
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::RenderPaperThumbnail {
                paper_id,
                size_px,
                reply,
            } => {
                let pixels = match PaperId::from_u32(paper_id) {
                    Some(id) => render_paper_thumbnail(id, self.doc.custom_paper.as_ref(), size_px)
                        .into_iter()
                        .map(|c| c as i32)
                        .collect(),
                    None => Vec::new(),
                };
                let _ = reply.send(pixels);
            }
            EngineCmd::RenderPaperPreview {
                width_px,
                height_px,
                reply,
            } => {
                let pixels = self.paper_preview(width_px, height_px);
                let _ = reply.send(pixels);
            }
            EngineCmd::SelectBrushByUuid { uuid, reply } => {
                let ok = self.activate_v07_brush(&uuid);
                if !ok {
                    self.push_message("未找到所选笔刷");
                }
                let _ = reply.send(ok);
            }
            EngineCmd::GetSelectedBrushUuid { reply } => {
                let uuid = self
                    .brush_library
                    .data
                    .selected_uuid
                    .clone()
                    .unwrap_or_else(|| "builtin-sketch-01".to_string());
                let _ = reply.send(uuid);
            }
            EngineCmd::QueryAllBrushesJson { reply } => {
                let _ = reply.send(self.brush_library.all_brushes_json());
            }
            EngineCmd::QueryBrushGroupsJson { reply } => {
                let _ = reply.send(self.brush_library.groups_json());
            }
            EngineCmd::QueryBrushDescriptorJson { uuid, reply } => {
                let json = self
                    .brush_library
                    .get(&uuid)
                    .map(|d| d.to_json())
                    .unwrap_or_default();
                let _ = reply.send(json);
            }
            EngineCmd::UpdateBrushDescriptorJson { uuid, json, reply } => {
                let ok = match BrushDescriptor::from_json(&json) {
                    Ok(mut desc) => {
                        desc.uuid = uuid.clone();
                        match self.apply_brush_studio_update(desc) {
                            Ok(_) => true,
                            Err(err) => {
                                self.push_message(err);
                                false
                            }
                        }
                    }
                    Err(err) => {
                        self.push_message(err);
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::UpdateActiveBrush(desc) => {
                if let Err(err) = self.apply_brush_studio_update(desc) {
                    self.push_message(err);
                }
            }
            EngineCmd::QueryActiveBrushJson { reply } => {
                let _ = reply.send(self.active_brush_descriptor().to_json());
            }
            EngineCmd::DuplicateBrush { uuid, reply } => {
                let new_uuid = match self.brush_library.duplicate(&uuid) {
                    Ok(copy) => {
                        self.schedule_brush_library_save();
                        copy.uuid
                    }
                    Err(err) => {
                        self.push_message(err);
                        String::new()
                    }
                };
                let _ = reply.send(new_uuid);
            }
            EngineCmd::ResetBuiltInBrush { uuid, reply } => {
                let ok = self.brush_library.reset_builtin(&uuid);
                if ok {
                    self.schedule_brush_library_save();
                    if self.brush_library.data.selected_uuid.as_deref() == Some(uuid.as_str()) {
                        let desc = self.brush_library.selected();
                        self.active_brush = Some(desc.clone());
                        if self.v07_active {
                            let active = self.brushes.selected();
                            let (_, opacity) = self.brushes.params(active);
                            self.brushes.set_params(active, desc.default_size, opacity);
                            self.sync_brush_grain();
                        }
                        self.sync_willow_from_selected();
                    }
                    self.paint_dirty = true;
                }
                let _ = reply.send(ok);
            }
            EngineCmd::DeleteCustomBrush { uuid, reply } => {
                let ok = self.brush_library.delete_custom(&uuid);
                if ok {
                    if self.v07_active && self.brush_library.data.selected_uuid.as_deref() == Some(uuid.as_str()) {
                        let fallback = self.brush_library.selected();
                        self.v07_active = false;
                        let _ = self.activate_v07_brush(&fallback.uuid);
                    }
                    self.schedule_brush_library_save();
                    self.paint_dirty = true;
                }
                let _ = reply.send(ok);
            }
            EngineCmd::ImportCustomDabShape { uuid, path, invert, reply } => {
                let ok = match self
                    .brush_library
                    .import_custom_dab_shape(&uuid, Path::new(&path), invert)
                {
                    Ok(_) => {
                        if self.brush_library.data.selected_uuid.as_deref() == Some(uuid.as_str()) {
                            self.active_brush = Some(self.brush_library.selected());
                        }
                        self.schedule_brush_library_save();
                        self.push_message("已导入自定义笔尖");
                        self.paint_dirty = true;
                        true
                    }
                    Err(err) => {
                        self.push_message(format!("导入笔尖失败: {}", err));
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::ExportBrushPack { uuids, path, reply } => {
                let ok = match self.brush_library.write_pack(&uuids, Path::new(&path)) {
                    Ok(_) => {
                        self.push_message(format!("已导出笔刷包（{} 款）", uuids.len()));
                        true
                    }
                    Err(err) => {
                        self.push_message(format!("导出笔刷包失败: {}", err));
                        false
                    }
                };
                let _ = reply.send(ok);
            }
            EngineCmd::ImportBrushPack { path, reply } => {
                let result = self.brush_library.import_pack(Path::new(&path));
                let code = match result {
                    Ok(n) => {
                        self.schedule_brush_library_save();
                        self.push_message(format!("已导入 {} 款笔刷", n));
                        self.paint_dirty = true;
                        n as i32
                    }
                    Err(err) => {
                        self.push_message(format!("导入笔刷包失败: {}", err));
                        -1
                    }
                };
                let _ = reply.send(code);
            }
            EngineCmd::CreateBrushGroup { name, reply } => {
                let group = self.brush_library.create_group(&name);
                self.schedule_brush_library_save();
                let _ = reply.send(group.id);
            }
            EngineCmd::RenameBrushGroup { id, name, reply } => {
                let ok = self.brush_library.rename_group(&id, &name);
                if ok {
                    self.schedule_brush_library_save();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::DeleteBrushGroup { id, reply } => {
                let ok = self.brush_library.delete_group(&id);
                if ok {
                    self.schedule_brush_library_save();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::AssignBrushGroup { uuid, group_id, reply } => {
                let gid = if group_id.trim().is_empty() {
                    None
                } else {
                    Some(group_id.as_str())
                };
                let ok = self.brush_library.assign_group(&uuid, gid);
                if ok {
                    self.schedule_brush_library_save();
                }
                let _ = reply.send(ok);
            }
            EngineCmd::AutosaveFinished(result) => match result {
                Ok(()) => {
                    self.saved_seq += 1;
                    self.last_save_ok = true;
                }
                Err(err) => {
                    self.last_save_ok = false;
                    self.push_message(format!("自动保存失败: {}", err));
                }
            },
            EngineCmd::CloseProject { reply } => {
                self.flush_autosave_sync();
                self.doc.history.cleanup_spill_files();
                let _ = self.saver_tx.send(SaverMsg::Shutdown);
                if let Some(join) = self.saver_join.take() {
                    let _ = join.join();
                }
                #[cfg(target_os = "android")]
                if let Some(renderer) = self.renderer.take() {
                    drop(renderer);
                }
                let _ = reply.send(());
                return false;
            }
            EngineCmd::Shutdown { reply } => {
                self.flush_autosave_sync();
                self.doc.history.cleanup_spill_files();
                let _ = self.saver_tx.send(SaverMsg::Shutdown);
                if let Some(join) = self.saver_join.take() {
                    let _ = join.join();
                }
                #[cfg(target_os = "android")]
                if let Some(renderer) = self.renderer.take() {
                    drop(renderer);
                }
                let _ = reply.send(());
                return false;
            }
        }
        true
    }
}

/// Loads either a .coniproj v1 (v0.2) or a legacy v0.1 "CONI" file.
pub fn load_project_any(path: &Path) -> Result<(Document, Option<ProjectMeta>), String> {
    let mut head = [0u8; 8];
    let mut file = std::fs::File::open(path).map_err(|e| format!("打开项目失败: {}", e))?;
    use std::io::Read;
    file.read_exact(&mut head)
        .map_err(|e| format!("读取项目头失败: {}", e))?;
    drop(file);
    if &head == project_v2::PROJECT_MAGIC {
        let (doc, meta) = project_v2::load_document(path)?;
        Ok((doc, Some(meta)))
    } else {
        let doc = project::load_project(path)?;
        Ok((doc, None))
    }
}

fn log_cmd(cmd: &EngineCmd) {
    match cmd {
        EngineCmd::StylusBatch { action, samples, .. } => {
            log::info!("cmd StylusBatch action={} samples={}", action, samples.len());
        }
        EngineCmd::StylusBatchTimed { action, samples, .. } => {
            log::info!(
                "cmd StylusBatchTimed action={} samples={}",
                action,
                samples.len()
            );
        }
        EngineCmd::Hover { hovering, .. } => {
            log::info!("cmd Hover hovering={}", hovering);
        }
        EngineCmd::Touch { action, x, y, pressure, timestamp_ms } => {
            if *action != 1 {
                log::info!(
                    "cmd Touch action={} x={:.1} y={:.1} p={:.2} t={}",
                    action, x, y, pressure, timestamp_ms
                );
            }
        }
        EngineCmd::AddLayer { .. } => log::info!("cmd AddLayer"),
        EngineCmd::DeleteLayer { id, .. } => log::info!("cmd DeleteLayer id={}", id),
        EngineCmd::SelectLayer { id } => log::info!("cmd SelectLayer id={}", id),
        EngineCmd::SetLayerVisibility { id, visible } => {
            log::info!("cmd SetLayerVisibility id={} visible={}", id, visible)
        }
        EngineCmd::BeginLayerOpacity { id } => log::info!("cmd BeginLayerOpacity id={}", id),
        EngineCmd::EndLayerOpacity => log::info!("cmd EndLayerOpacity"),
        EngineCmd::SetBackgroundColor(c) => log::info!("cmd SetBackgroundColor 0x{:08X}", c),
        EngineCmd::Undo { .. } => log::info!("cmd Undo"),
        EngineCmd::Redo { .. } => log::info!("cmd Redo"),
        EngineCmd::UpdateViewport { zoom, pan_x, pan_y } => {
            log::info!("cmd UpdateViewport zoom={:.3} pan=({:.1},{:.1})", zoom, pan_x, pan_y)
        }
        EngineCmd::UpdateViewportFull { zoom, rotation, pan_x, pan_y } => {
            log::info!(
                "cmd UpdateViewportFull zoom={:.3} rot={:.1} pan=({:.1},{:.1})",
                zoom,
                rotation.to_degrees(),
                pan_x,
                pan_y
            )
        }
        EngineCmd::ResetViewport => log::info!("cmd ResetViewport"),
        EngineCmd::ResetViewportFit => log::info!("cmd ResetViewportFit"),
        EngineCmd::SetStabilizerLevel(level) => log::info!("cmd SetStabilizerLevel {:.2}", level),
        EngineCmd::SetToolType(t) => log::info!("cmd SetToolType {}", t),
        EngineCmd::SurfaceCreated { window } => log::info!("cmd SurfaceCreated 0x{:x}", window),
        EngineCmd::SurfaceChanged { width, height } => {
            log::info!("cmd SurfaceChanged {}x{}", width, height)
        }
        EngineCmd::SurfaceDestroyed { .. } => log::info!("cmd SurfaceDestroyed"),
        EngineCmd::SaveProject { .. } => log::info!("cmd SaveProject"),
        EngineCmd::LoadProject { .. } => log::info!("cmd LoadProject"),
        EngineCmd::ExportPng { .. } => log::info!("cmd ExportPng"),
        EngineCmd::ExportPsd { .. } => log::info!("cmd ExportPsd"),
        EngineCmd::FlushAutosave { .. } => log::info!("cmd FlushAutosave"),
        EngineCmd::TrimMemory { level } => log::info!("cmd TrimMemory {}", level),
        EngineCmd::CloseProject { .. } => log::info!("cmd CloseProject"),
        EngineCmd::Shutdown { .. } => log::info!("cmd Shutdown"),
        _ => {}
    }
}

fn init_logging() {
    #[cfg(target_os = "android")]
    {
        use std::sync::Once;
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(log::LevelFilter::Info)
                    .with_tag("ConiPainterCore"),
            );
        });
    }
}

fn render_thread_main(cmd_rx: Receiver<EngineCmd>, cmd_tx: Sender<EngineCmd>, config: EngineConfig) {
    init_logging();
    let EngineConfig {
        mut doc,
        project_path,
        project_name,
        created_at_ms,
        storage_dir,
    } = config;
    log::info!(
        "engine starting: {}x{} dpi={}, bg=0x{:08X}, project={}",
        doc.width,
        doc.height,
        doc.dpi,
        doc.bg_color,
        project_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "<unsaved>".to_string())
    );

    let storage_dir = storage_dir.map(PathBuf::from);
    if doc.custom_paper.is_none() {
        doc.custom_paper = storage_dir.as_deref().and_then(load_custom_paper_cache);
    }
    doc.paper.sanitize();
    let (saver_tx, saver_rx) = unbounded::<SaverMsg>();
    let saver_cmd_tx = cmd_tx.clone();
    let saver_join = thread::Builder::new()
        .name("coni-saver".to_string())
        .spawn(move || {
            while let Ok(msg) = saver_rx.recv() {
                match msg {
                    SaverMsg::Save { path, snapshot, notify, reply } => {
                        let result = project_v2::save_snapshot(&path, &snapshot);
                        if let Some(reply_tx) = reply {
                            let _ = reply_tx.send(result.clone());
                        }
                        if notify {
                            let _ = saver_cmd_tx.send(EngineCmd::AutosaveFinished(result));
                        }
                    }
                    SaverMsg::Shutdown => break,
                }
            }
        })
        .ok();

    let brushes = load_brush_registry(storage_dir.as_deref());
    let storage_dir_path = storage_dir.clone();
    doc.brush_grain = brushes.grain(brushes.selected());
    let stylus = storage_dir
        .as_deref()
        .map(load_stylus_settings)
        .unwrap_or_default();
    let stylus_lut = stylus.pressure_lut();
    let mut state = EngineState {
        doc,
        viewport: Viewport::default(),
        tool: Tool::Brush,
        brushes,
        fill_tolerance: 0.2,
        fill_sample_all_layers: true,
        brush_settings_dirty: false,
        brush_settings_due: None,
        color_argb: 0xFF1E1E24,
        stabilizer: StrokeStabilizer::new(),
        project_path,
        project_name,
        project_created_at: created_at_ms,
        #[cfg(target_os = "android")]
        renderer: None,
        dirty_tiles: HashSet::new(),
        paint_dirty: true,
        force_paint_frames: 3,
        storage_dir,
        autosave_due: None,
        layer_opacity_gesture: None,
        blend_preview_original: None,
        content_revs: HashMap::new(),
        next_content_rev: 0,
        messages: Vec::new(),
        message_seq: 0,
        saved_seq: 0,
        last_save_ok: true,
        saver_tx,
        saver_join,
        stylus,
        stylus_lut,
        stylus_settings_dirty: false,
        stylus_settings_due: None,
        hover_hovering: false,
        hover_x: 0.0,
        hover_y: 0.0,
        hover_tilt_rad: 0.0,
        hover_orientation_rad: 0.0,
        predicted: PredictedOverlay::default(),
        eraser_tip_override: None,
        preview_key: None,
        preview_pixels: Vec::new(),
        brush_library: BrushLibrary::load(storage_dir_path.as_deref()),
        brush_library_dirty: false,
        brush_library_due: None,
        v07_active: false,
        active_brush: None,
        v07_last_brush: None,
        v07_last_eraser: None,
        stylus_last_ts_ms: None,
        blender_preset: BlenderPresetId::JustAddWater,
        blender_params: BlenderPresetId::JustAddWater.params(),
        blender_strength: 0.5,
        blender_sample_all_layers: false,
        blender_size: BlenderPresetId::JustAddWater.default_size(),
        willow_enabled: false,
        willow_params: WillowBrushParams::default(),
        willow_preview: None,
    };
    if let Some(dir) = state.storage_dir.clone() {
        state.doc.history.attach_spill_for_storage(&dir);
    }
    state.active_brush = Some(state.brush_library.selected());
    if state.brush_library.loaded_from_disk {
        let desc = state.brush_library.selected();
        state.v07_active = true;
        state.active_brush = Some(desc.clone());
        state.sync_willow_from_selected();
        if desc.is_eraser {
            state.tool = Tool::Eraser;
            state.v07_last_eraser = Some(desc.uuid.clone());
            let id = state.brushes.last_eraser();
            state.brushes.select(id);
            state.brushes.set_params(id, desc.default_size, 1.0);
            state.sync_brush_grain();
        } else {
            state.v07_last_brush = Some(desc.uuid.clone());
            let id = state.brushes.selected();
            state.brushes.set_params(id, desc.default_size, 1.0);
            state.sync_brush_grain();
        }
    }

    let mut last_wet_tick = Instant::now();
    'outer: loop {
        let timeout = if state.doc.has_active_watercolor() {
            Duration::from_millis(16)
        } else if state.autosave_due.is_some()
            || state.brush_settings_due.is_some()
            || state.stylus_settings_due.is_some()
            || state.brush_library_due.is_some()
        {
            Duration::from_millis(25)
        } else {
            Duration::from_millis(100)
        };
        match cmd_rx.recv_timeout(timeout) {
            Ok(cmd) => {
                if !state.handle_cmd(cmd) {
                    break 'outer;
                }
                while let Ok(next) = cmd_rx.try_recv() {
                    if !state.handle_cmd(next) {
                        break 'outer;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break 'outer,
        }
        let now = Instant::now();
        let wet_dt = now.duration_since(last_wet_tick).as_secs_f32();
        last_wet_tick = now;
        if state.doc.has_active_watercolor() && wet_dt > 0.0 {
            state.tick_watercolor(wet_dt);
            state.render_if_needed();
        }
        state.check_autosave();
        if let Some(due) = state.brush_settings_due {
            if Instant::now() >= due {
                state.flush_brush_settings();
            }
        }
        if let Some(due) = state.stylus_settings_due {
            if Instant::now() >= due {
                state.flush_stylus_settings();
            }
        }
        if let Some(due) = state.brush_library_due {
            if Instant::now() >= due {
                state.flush_brush_library();
            }
        }
    }

    // Ensure saver thread terminates if the loop ended without Shutdown.
    state.flush_brush_settings();
    state.flush_stylus_settings();
    state.flush_brush_library();
    let _ = state.saver_tx.send(SaverMsg::Shutdown);
    if let Some(join) = state.saver_join.take() {
        let _ = join.join();
    }
    log::info!("engine stopped");
}