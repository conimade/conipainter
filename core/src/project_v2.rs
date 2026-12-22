//! .coniproj v1 (v0.2) binary project format.
//!
//! Layout:
//!   [0..32)   header: "CONIPROJ" magic, version, width, height, dpi,
//!             thumbnail length, reserved flags
//!   [32..)    256x256 JPEG cover thumbnail (gallery list loads this only)
//!   then      u32 meta_len + lz4(bincode(ProjectMeta))
//!   then      u32 tile_count + per tile: layer_id, x, y, u32 len, lz4 pixels
//!
//! The legacy v0.1 "CONI" format stays readable through project.rs so the
//! one-time gallery migration can never lose old work.

use crate::document::{composite_layers_rgba, Document};
use crate::impasto::{ImpastoGlobalSettings, ImpastoHeightTile, IMPASTO_TILE_PIXELS};
use crate::layer::{BlendMode, Layer};
use crate::paper::{PaperConfig, PaperTexture, PAPER_PIXELS};
use crate::project;
use crate::tile::{TileCoord, TileData, TILE_BYTE_SIZE, TILE_SIZE_I32};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROJECT_MAGIC: &[u8; 8] = b"CONIPROJ";
/// v1.0 writes format version 4: adds per-layer clipping flags, impasto
/// global lighting settings and the trailing impasto height-tile stream
/// (f16 + lz4). Versions 1..=3 stay fully readable and are upgraded
/// losslessly only when the project is saved/rewritten.
pub const PROJECT_VERSION: u32 = 4;
pub const MIN_READ_VERSION: u32 = 1;
pub const HEADER_LEN: usize = 32;
pub const THUMB_SIZE: u32 = 256;
pub const THUMB_QUALITY: u8 = 85;
const MAX_META_BYTES: usize = 16 * 1024 * 1024;
const MAX_PAPER_META_BYTES: usize = 64 * 1024;
const MAX_CUSTOM_PAPER_BYTES: usize = 2 * 1024 * 1024;

/// v0.6 header-block payload for PROJECT_VERSION >= 3.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PaperBlockMeta {
    config: PaperConfig,
}

fn build_paper_block(
    paper: &PaperConfig,
    custom: Option<&PaperTexture>,
) -> Result<Vec<u8>, String> {
    let meta = PaperBlockMeta {
        config: paper.clone().sanitized(),
    };
    let meta_bytes = bincode::serialize(&meta).map_err(|e| format!("纸纹元数据序列化失败: {}", e))?;
    let packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut out = Vec::new();
    let meta_len = u32::try_from(packed.len()).map_err(|_| "纸纹元数据过大".to_string())?;
    out.extend_from_slice(&meta_len.to_le_bytes());
    out.extend_from_slice(&packed);
    let custom_packed = match custom {
        Some(tex) => {
            if tex.pixels.len() != PAPER_PIXELS {
                return Err("自定义纸纹尺寸非法".to_string());
            }
            lz4_flex::compress_prepend_size(&tex.pixels)
        }
        None => Vec::new(),
    };
    let custom_len =
        u32::try_from(custom_packed.len()).map_err(|_| "自定义纸纹数据过大".to_string())?;
    out.extend_from_slice(&custom_len.to_le_bytes());
    out.extend_from_slice(&custom_packed);
    Ok(out)
}

/// Reads the v3 paper block, returning (config, optional custom texture) and
/// the exact wire bytes so rewrite/duplicate can copy them losslessly.
fn read_paper_block(file: &mut File) -> Result<(PaperConfig, Option<Arc<PaperTexture>>, Vec<u8>), String> {
    let mut raw = Vec::new();
    let mut len_buf = [0u8; 4];
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取纸纹元数据长度失败: {}", e))?;
    raw.extend_from_slice(&len_buf);
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_PAPER_META_BYTES {
        return Err("纸纹元数据长度非法".to_string());
    }
    let mut packed = vec![0u8; len];
    file.read_exact(&mut packed)
        .map_err(|e| format!("读取纸纹元数据失败: {}", e))?;
    raw.extend_from_slice(&packed);
    let meta_raw = lz4_flex::decompress_size_prepended(&packed)
        .map_err(|e| format!("纸纹元数据解压失败: {}", e))?;
    let meta: PaperBlockMeta =
        bincode::deserialize(&meta_raw).map_err(|e| format!("纸纹元数据解析失败: {}", e))?;
    let config = meta.config.sanitized();
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取自定义纸纹长度失败: {}", e))?;
    raw.extend_from_slice(&len_buf);
    let custom_len = u32::from_le_bytes(len_buf) as usize;
    if custom_len > MAX_CUSTOM_PAPER_BYTES {
        return Err("自定义纸纹数据长度非法".to_string());
    }
    let custom = if custom_len == 0 {
        None
    } else {
        let mut packed_custom = vec![0u8; custom_len];
        file.read_exact(&mut packed_custom)
            .map_err(|e| format!("读取自定义纸纹数据失败: {}", e))?;
        raw.extend_from_slice(&packed_custom);
        let pixels = lz4_flex::decompress_size_prepended(&packed_custom)
            .map_err(|e| format!("自定义纸纹解压失败: {}", e))?;
        if pixels.len() != PAPER_PIXELS {
            return Err("自定义纸纹高度图尺寸非法".to_string());
        }
        Some(
            PaperTexture::from_pixels(pixels)
                .ok_or_else(|| "自定义纸纹数据损坏".to_string())?,
        )
    };
    Ok((config, custom, raw))
}

/// Skips the v3 paper block without decompressing the custom height map.
fn skip_paper_block(file: &mut File) -> Result<(), String> {
    let mut len_buf = [0u8; 4];
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取纸纹元数据长度失败: {}", e))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_PAPER_META_BYTES {
        return Err("纸纹元数据长度非法".to_string());
    }
    skip_bytes(file, len, "纸纹元数据")?;
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取自定义纸纹长度失败: {}", e))?;
    let custom_len = u32::from_le_bytes(len_buf) as usize;
    if custom_len > MAX_CUSTOM_PAPER_BYTES {
        return Err("自定义纸纹数据长度非法".to_string());
    }
    skip_bytes(file, custom_len, "自定义纸纹数据")?;
    Ok(())
}

fn skip_bytes(file: &mut File, mut remaining: usize, what: &str) -> Result<(), String> {
    let mut buf = [0u8; 8192];
    while remaining > 0 {
        let take = remaining.min(buf.len());
        file.read_exact(&mut buf[..take])
            .map_err(|e| format!("读取{}失败: {}", what, e))?;
        remaining -= take;
    }
    Ok(())
}

/// Reads the raw paper block bytes for rewrite/duplicate. Files older than v3
/// have no block and get a lossless default FineSketchPaper block.
fn read_paper_block_raw(file: &mut File, version: u32) -> Result<Vec<u8>, String> {
    if version >= 3 {
        let (_, _, raw) = read_paper_block(file)?;
        Ok(raw)
    } else {
        build_paper_block(&PaperConfig::default(), None)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerMeta {
    pub id: u32,
    pub name: String,
    pub is_visible: bool,
    pub is_locked: bool,
    pub blend_mode: BlendMode,
    pub alpha_locked: bool,
    pub opacity: f32,
    pub solid_color: u32,
    pub is_background: bool,
    pub tile_count: u32,
    /// FR-1002 clipping mask flag (v4).
    #[serde(default)]
    pub is_clipped: bool,
    /// FR-1001 number of impasto height tiles (v4 diagnostics).
    #[serde(default)]
    pub impasto_tile_count: u32,
}

/// Legacy v2/v3 layer metadata layout (bincode is positional, so this exact
/// struct must never gain or reorder fields).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LayerMetaV2 {
    id: u32,
    name: String,
    is_visible: bool,
    is_locked: bool,
    blend_mode: BlendMode,
    alpha_locked: bool,
    opacity: f32,
    solid_color: u32,
    is_background: bool,
    tile_count: u32,
}

/// Legacy v2/v3 project metadata layout (exact v0.4..v0.9 bincode layout).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectMetaV2 {
    name: String,
    width: u32,
    height: u32,
    dpi: u32,
    bg_color: u32,
    stabilizer_level: f32,
    active_layer_id: u32,
    next_layer_id: u32,
    next_layer_number: u32,
    created_at_ms: i64,
    modified_at_ms: i64,
    layers: Vec<LayerMetaV2>,
}

impl From<ProjectMetaV2> for ProjectMeta {
    fn from(v2: ProjectMetaV2) -> Self {
        ProjectMeta {
            name: v2.name,
            width: v2.width,
            height: v2.height,
            dpi: v2.dpi,
            bg_color: v2.bg_color,
            stabilizer_level: v2.stabilizer_level,
            active_layer_id: v2.active_layer_id,
            next_layer_id: v2.next_layer_id,
            next_layer_number: v2.next_layer_number,
            created_at_ms: v2.created_at_ms,
            modified_at_ms: v2.modified_at_ms,
            layers: v2
                .layers
                .into_iter()
                .map(|l| LayerMeta {
                    id: l.id,
                    name: l.name,
                    is_visible: l.is_visible,
                    is_locked: l.is_locked,
                    blend_mode: l.blend_mode,
                    alpha_locked: l.alpha_locked,
                    opacity: l.opacity,
                    solid_color: l.solid_color,
                    is_background: l.is_background,
                    tile_count: l.tile_count,
                    is_clipped: false,
                    impasto_tile_count: 0,
                })
                .collect(),
            impasto_settings: ImpastoGlobalSettings::default(),
        }
    }
}

/// On-disk metadata schema for PROJECT_VERSION 1 (v0.2/v0.3). Never change.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LayerMetaV1 {
    id: u32,
    name: String,
    is_visible: bool,
    is_locked: bool,
    opacity: f32,
    solid_color: u32,
    is_background: bool,
    tile_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectMetaV1 {
    name: String,
    width: u32,
    height: u32,
    dpi: u32,
    bg_color: u32,
    stabilizer_level: f32,
    active_layer_id: u32,
    next_layer_id: u32,
    next_layer_number: u32,
    created_at_ms: i64,
    modified_at_ms: i64,
    layers: Vec<LayerMetaV1>,
}

impl From<ProjectMetaV1> for ProjectMeta {
    fn from(v1: ProjectMetaV1) -> Self {
        ProjectMeta {
            name: v1.name,
            width: v1.width,
            height: v1.height,
            dpi: v1.dpi,
            bg_color: v1.bg_color,
            stabilizer_level: v1.stabilizer_level,
            active_layer_id: v1.active_layer_id,
            next_layer_id: v1.next_layer_id,
            next_layer_number: v1.next_layer_number,
            created_at_ms: v1.created_at_ms,
            modified_at_ms: v1.modified_at_ms,
            layers: v1
                .layers
                .into_iter()
                .map(|l| LayerMeta {
                    id: l.id,
                    name: l.name,
                    is_visible: l.is_visible,
                    is_locked: l.is_locked,
                    blend_mode: BlendMode::Normal,
                    alpha_locked: false,
                    opacity: l.opacity,
                    solid_color: l.solid_color,
                    is_background: l.is_background,
                    tile_count: l.tile_count,
                    is_clipped: false,
                    impasto_tile_count: 0,
                })
                .collect(),
            impasto_settings: ImpastoGlobalSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub bg_color: u32,
    pub stabilizer_level: f32,
    pub active_layer_id: u32,
    pub next_layer_id: u32,
    pub next_layer_number: u32,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub layers: Vec<LayerMeta>,
    /// FR-1001 global impasto lighting settings (v4).
    #[serde(default)]
    pub impasto_settings: ImpastoGlobalSettings,
}

impl ProjectMeta {
    pub fn draw_layer_count(&self) -> usize {
        self.layers.iter().filter(|l| !l.is_background).count()
    }

    pub fn to_json(&self) -> String {
        let layers: Vec<serde_json::Value> = self
            .layers
            .iter()
            .map(|l| {
                serde_json::json!({
                    "id": l.id,
                    "name": l.name,
                    "isVisible": l.is_visible,
                    "isLocked": l.is_locked,
                    "blendMode": l.blend_mode.as_u32(),
                    "alphaLocked": l.alpha_locked,
                    "opacity": l.opacity,
                    "solidColor": l.solid_color,
                    "isBackground": l.is_background,
                    "tileCount": l.tile_count,
                    "isClipped": l.is_clipped,
                    "impastoTileCount": l.impasto_tile_count,
                })
            })
            .collect();
        serde_json::json!({
            "name": self.name,
            "width": self.width,
            "height": self.height,
            "dpi": self.dpi,
            "bgColor": self.bg_color,
            "stabilizerLevel": self.stabilizer_level,
            "activeLayerId": self.active_layer_id,
            "createdAt": self.created_at_ms,
            "modifiedAt": self.modified_at_ms,
            "layerCount": self.draw_layer_count(),
            "layers": layers,
            "impasto": {
                "enabled": self.impasto_settings.enabled,
                "depthScale": self.impasto_settings.depth_scale,
                "glossiness": self.impasto_settings.glossiness,
                "lightAzimuthDeg": self.impasto_settings.light_azimuth_deg,
                "lightElevationDeg": self.impasto_settings.light_elevation_deg,
            },
        })
        .to_string()
    }
}

/// Cheap-to-build save payload: layer maps are cloned, tile pixels stay in
/// shared Arc buffers, so the render thread never copies megabytes of pixels.
pub struct ProjectSnapshot {
    pub meta: ProjectMeta,
    pub layers: Vec<Layer>,
    /// v0.6 FR-602/FR-604 paper surface state persisted in v3 files.
    pub paper: PaperConfig,
    pub custom_paper: Option<Arc<PaperTexture>>,
}

impl ProjectSnapshot {
    pub fn from_document(doc: &Document, name: &str, created_at_ms: i64) -> Self {
        let now = now_ms();
        let layers = doc
            .layers
            .iter()
            .map(|l| LayerMeta {
                id: l.id,
                name: l.name.clone(),
                is_visible: l.is_visible,
                is_locked: l.is_locked,
                blend_mode: l.blend_mode,
                alpha_locked: l.alpha_locked,
                opacity: l.opacity,
                solid_color: l.solid_color,
                is_background: l.is_background,
                tile_count: l.tile_count() as u32,
                is_clipped: l.is_clipped,
                impasto_tile_count: l.impasto_tiles.len() as u32,
            })
            .collect();
        Self {
            meta: ProjectMeta {
                name: name.to_string(),
                width: doc.width,
                height: doc.height,
                dpi: doc.dpi,
                bg_color: doc.bg_color,
                stabilizer_level: doc.stabilizer_level,
                active_layer_id: doc.active_layer_id,
                next_layer_id: doc.next_layer_id,
                next_layer_number: doc.next_layer_number,
                created_at_ms,
                modified_at_ms: now,
                layers,
                impasto_settings: doc.impasto_settings.sanitized(),
            },
            layers: doc.layers.clone(),
            paper: doc.paper.sanitized(),
            custom_paper: doc.custom_paper.clone(),
        }
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn write_header(
    out: &mut Vec<u8>,
    width: u32,
    height: u32,
    dpi: u32,
    thumb_len: usize,
) -> Result<(), String> {
    write_header_version(out, PROJECT_VERSION, width, height, dpi, thumb_len)
}

fn write_header_version(
    out: &mut Vec<u8>,
    version: u32,
    width: u32,
    height: u32,
    dpi: u32,
    thumb_len: usize,
) -> Result<(), String> {
    out.extend_from_slice(PROJECT_MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&dpi.to_le_bytes());
    let thumb_len = u32::try_from(thumb_len).map_err(|_| "缩略图过大".to_string())?;
    out.extend_from_slice(&thumb_len.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    if out.len() != HEADER_LEN {
        return Err("工程头长度非法".to_string());
    }
    Ok(())
}

/// Renders a 256x256 JPEG cover: canvas scaled to fit, letterboxed with the
/// paper colour. Runs on the saver thread only.
pub fn render_thumbnail(snap: &ProjectSnapshot) -> Result<Vec<u8>, String> {
    let w = snap.meta.width.max(1);
    let h = snap.meta.height.max(1);
    let rgba = composite_layers_rgba(&snap.layers, w, h);
    let [br, bg, bb, _] = crate::layer::argb_to_rgba(snap.meta.bg_color);
    let size = THUMB_SIZE;
    let mut rgb = vec![0u8; (size * size * 3) as usize];
    for px in rgb.chunks_exact_mut(3) {
        px[0] = br;
        px[1] = bg;
        px[2] = bb;
    }
    let scale = (size as f32 / w as f32).min(size as f32 / h as f32);
    let dw = ((w as f32 * scale).round() as u32).clamp(1, size);
    let dh = ((h as f32 * scale).round() as u32).clamp(1, size);
    let ox = (size - dw) / 2;
    let oy = (size - dh) / 2;

    for ty in 0..dh {
        let sy0 = ((ty as f32 / scale) as u32).min(h - 1);
        let sy1 = ((((ty + 1) as f32 / scale).ceil() as u32).max(sy0 + 1)).min(h);
        let step_y = (((sy1 - sy0) / 4).max(1)) as u32;
        for tx in 0..dw {
            let sx0 = ((tx as f32 / scale) as u32).min(w - 1);
            let sx1 = ((((tx + 1) as f32 / scale).ceil() as u32).max(sx0 + 1)).min(w);
            let step_x = (((sx1 - sx0) / 4).max(1)) as u32;
            let mut acc = [0u64; 4];
            let mut n = 0u64;
            let mut sy = sy0;
            while sy < sy1 {
                let mut sx = sx0;
                while sx < sx1 {
                    let o = ((sy as usize * w as usize + sx as usize) * 4) as usize;
                    let a = rgba[o + 3] as u64;
                    acc[0] += rgba[o] as u64 * a;
                    acc[1] += rgba[o + 1] as u64 * a;
                    acc[2] += rgba[o + 2] as u64 * a;
                    acc[3] += a;
                    n += 1;
                    sx += step_x;
                }
                sy += step_y;
            }
            let dst = (((oy + ty) * size + ox + tx) * 3) as usize;
            if acc[3] == 0 || n == 0 {
                rgb[dst] = br;
                rgb[dst + 1] = bg;
                rgb[dst + 2] = bb;
            } else {
                let a = acc[3] as f32;
                let inv = 1.0 / (n as f32 * 255.0);
                // Composite the averaged straight colour over the paper.
                let alpha = (a * inv).clamp(0.0, 1.0);
                let r = (acc[0] as f32 / a) * alpha + br as f32 * (1.0 - alpha);
                let g = (acc[1] as f32 / a) * alpha + bg as f32 * (1.0 - alpha);
                let b = (acc[2] as f32 / a) * alpha + bb as f32 * (1.0 - alpha);
                rgb[dst] = r.clamp(0.0, 255.0) as u8;
                rgb[dst + 1] = g.clamp(0.0, 255.0) as u8;
                rgb[dst + 2] = b.clamp(0.0, 255.0) as u8;
            }
        }
    }

    let mut jpeg = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut jpeg, THUMB_QUALITY);
    encoder
        .encode(&rgb, size as u16, size as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("缩略图编码失败: {}", e))?;
    Ok(jpeg)
}

/// Writes tmp -> fsync -> atomic rename. The closure streams the payload so a
/// 10-layer 4096 canvas never has to be buffered fully in RAM.
fn atomic_write_stream<F>(path: &Path, write_fn: F) -> Result<(), String>
where
    F: FnOnce(&mut BufWriter<File>) -> Result<(), String>,
{
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "非法文件路径".to_string())?;
    let tmp = path.with_file_name(format!("{}.tmp", file_name));
    {
        let file = File::create(&tmp).map_err(|e| format!("创建临时文件失败: {}", e))?;
        let mut writer = BufWriter::new(file);
        write_fn(&mut writer)?;
        writer.flush().map_err(|e| format!("写入工程失败: {}", e))?;
        let file = writer
            .into_inner()
            .map_err(|e| format!("写入工程失败: {}", e))?;
        file.sync_all().map_err(|e| format!("同步磁盘失败: {}", e))?;
    }
    if let Err(first_err) = fs::rename(&tmp, path) {
        #[cfg(target_os = "windows")]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                fs::rename(&tmp, path).map_err(|e| {
                    let _ = fs::remove_file(&tmp);
                    format!("重命名工程文件失败: {} ({})", e, first_err)
                })?;
            } else {
                let _ = fs::remove_file(&tmp);
                return Err(format!("重命名工程文件失败: {}", first_err));
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(format!("重命名工程文件失败: {}", first_err));
        }
    }
    Ok(())
}

pub fn save_snapshot(path: &Path, snap: &ProjectSnapshot) -> Result<(), String> {
    let thumb = render_thumbnail(snap)?;
    let mut header = Vec::with_capacity(HEADER_LEN);
    write_header(
        &mut header,
        snap.meta.width,
        snap.meta.height,
        snap.meta.dpi,
        thumb.len(),
    )?;
    let paper_block = build_paper_block(&snap.paper, snap.custom_paper.as_deref())?;
    let meta_bytes = bincode::serialize(&snap.meta).map_err(|e| format!("元数据序列化失败: {}", e))?;
    let meta_packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut tiles: Vec<(u32, TileCoord, &Arc<TileData>)> = Vec::new();
    let mut impasto_tiles: Vec<(u32, TileCoord, &Arc<ImpastoHeightTile>)> = Vec::new();
    for layer in &snap.layers {
        if layer.is_background {
            continue;
        }
        let mut coords: Vec<&TileCoord> = layer.tiles.keys().collect();
        coords.sort();
        for coord in coords {
            tiles.push((layer.id, *coord, &layer.tiles[coord]));
        }
        let mut imp_coords: Vec<&TileCoord> = layer.impasto_tiles.keys().collect();
        imp_coords.sort();
        for coord in imp_coords {
            impasto_tiles.push((layer.id, *coord, &layer.impasto_tiles[coord]));
        }
    }

    atomic_write_stream(path, |out| {
        out.write_all(&header).map_err(|e| e.to_string())?;
        out.write_all(&paper_block).map_err(|e| e.to_string())?;
        out.write_all(&thumb).map_err(|e| e.to_string())?;
        let meta_len = u32::try_from(meta_packed.len()).map_err(|_| "元数据过大".to_string())?;
        out.write_all(&meta_len.to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&meta_packed).map_err(|e| e.to_string())?;
        let count = u32::try_from(tiles.len()).map_err(|_| "图块数量过大".to_string())?;
        out.write_all(&count.to_le_bytes()).map_err(|e| e.to_string())?;
        for (layer_id, coord, arc) in &tiles {
            let packed = lz4_flex::compress(&arc.pixels);
            out.write_all(&layer_id.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.x.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.y.to_le_bytes()).map_err(|e| e.to_string())?;
            let len = u32::try_from(packed.len()).map_err(|_| "图块数据过大".to_string())?;
            out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&packed).map_err(|e| e.to_string())?;
        }
        // v4 impasto height tiles (f16 + lz4_flex), appended after RGBA tiles.
        let imp_count = u32::try_from(impasto_tiles.len())
            .map_err(|_| "厚涂高度图块数量过大".to_string())?;
        out.write_all(&imp_count.to_le_bytes()).map_err(|e| e.to_string())?;
        for (layer_id, coord, arc) in &impasto_tiles {
            let encoded = arc.encode_f16_bytes();
            let packed = lz4_flex::compress(&encoded);
            out.write_all(&layer_id.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.x.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.y.to_le_bytes()).map_err(|e| e.to_string())?;
            let len = u32::try_from(packed.len()).map_err(|_| "厚涂高度数据过大".to_string())?;
            out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&packed).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

struct Header {
    version: u32,
    width: u32,
    height: u32,
    dpi: u32,
    thumb_len: usize,
}

fn read_header(file: &mut File) -> Result<Header, String> {
    let mut header = [0u8; HEADER_LEN];
    file.read_exact(&mut header)
        .map_err(|e| format!("读取工程头失败: {}", e))?;
    if &header[0..8] != PROJECT_MAGIC {
        return Err("不是有效的 ConiPainter v0.2 工程文件".to_string());
    }
    let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    if !(MIN_READ_VERSION..=PROJECT_VERSION).contains(&version) {
        return Err(format!("不支持的工程版本: {}", version));
    }
    let width = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let height = u32::from_le_bytes([header[16], header[17], header[18], header[19]]);
    let dpi = u32::from_le_bytes([header[20], header[21], header[22], header[23]]);
    let thumb_len = u32::from_le_bytes([header[24], header[25], header[26], header[27]]) as usize;
    if !(64..=4096).contains(&width) || !(64..=4096).contains(&height) {
        return Err("画布尺寸超出范围".to_string());
    }
    if thumb_len > 4 * 1024 * 1024 {
        return Err("缩略图长度非法".to_string());
    }
    Ok(Header {
        version,
        width,
        height,
        dpi: dpi.clamp(36, 600),
        thumb_len,
    })
}

fn read_meta(file: &mut File, version: u32) -> Result<ProjectMeta, String> {
    let mut len_buf = [0u8; 4];
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取元数据长度失败: {}", e))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_META_BYTES {
        return Err("工程元数据长度非法".to_string());
    }
    let mut packed = vec![0u8; len];
    file.read_exact(&mut packed)
        .map_err(|e| format!("读取元数据失败: {}", e))?;
    let raw = lz4_flex::decompress_size_prepended(&packed)
        .map_err(|e| format!("元数据解压失败: {}", e))?;
    let meta: ProjectMeta = if version <= 1 {
        let v1: ProjectMetaV1 =
            bincode::deserialize(&raw).map_err(|e| format!("元数据解析失败: {}", e))?;
        v1.into()
    } else if version <= 3 {
        let v2: ProjectMetaV2 =
            bincode::deserialize(&raw).map_err(|e| format!("元数据解析失败: {}", e))?;
        v2.into()
    } else {
        bincode::deserialize(&raw).map_err(|e| format!("元数据解析失败: {}", e))?
    };
    if meta.layers.is_empty() {
        return Err("工程缺少图层".to_string());
    }
    if meta.layers[0].is_background == false {
        return Err("工程缺少背景纸层".to_string());
    }
    Ok(meta)
}

pub fn read_thumbnail(path: &Path) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开工程失败: {}", e))?;
    let header = read_header(&mut file)?;
    if header.version >= 3 {
        skip_paper_block(&mut file)?;
    }
    let mut thumb = vec![0u8; header.thumb_len];
    file.read_exact(&mut thumb)
        .map_err(|e| format!("读取缩略图失败: {}", e))?;
    Ok(thumb)
}

pub fn read_project_meta(path: &Path) -> Result<ProjectMeta, String> {
    let mut file = File::open(path).map_err(|e| format!("打开工程失败: {}", e))?;
    let header = read_header(&mut file)?;
    if header.version >= 3 {
        skip_paper_block(&mut file)?;
    }
    let mut skip = vec![0u8; header.thumb_len];
    file.read_exact(&mut skip)
        .map_err(|e| format!("读取缩略图失败: {}", e))?;
    read_meta(&mut file, header.version)
}

pub fn load_document(path: &Path) -> Result<(Document, ProjectMeta), String> {
    let mut file = File::open(path).map_err(|e| format!("打开工程失败: {}", e))?;
    let header = read_header(&mut file)?;
    let (paper_config, custom_paper) = if header.version >= 3 {
        let (config, custom, _) = read_paper_block(&mut file)?;
        (config, custom)
    } else {
        (PaperConfig::default(), None)
    };
    let mut thumb = vec![0u8; header.thumb_len];
    file.read_exact(&mut thumb)
        .map_err(|e| format!("读取缩略图失败: {}", e))?;
    let meta = read_meta(&mut file, header.version)?;

    let width = header.width;
    let height = header.height;
    let cols = ((width as i32) + TILE_SIZE_I32 - 1) / TILE_SIZE_I32;
    let rows = ((height as i32) + TILE_SIZE_I32 - 1) / TILE_SIZE_I32;
    let max_tiles = (cols * rows) as usize * meta.layers.len().max(1);
    let mut len_buf = [0u8; 4];
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("读取图块数量失败: {}", e))?;
    let tile_count = u32::from_le_bytes(len_buf) as usize;
    if tile_count > max_tiles {
        return Err("工程图块数量非法".to_string());
    }

    let mut layers: Vec<Layer> = meta
        .layers
        .iter()
        .map(|lm| Layer {
            id: lm.id,
            name: lm.name.clone(),
            is_visible: lm.is_visible,
            is_locked: lm.is_locked,
            alpha_locked: if lm.is_background { false } else { lm.alpha_locked },
            blend_mode: if lm.is_background { BlendMode::Normal } else { lm.blend_mode },
            opacity: lm.opacity.clamp(0.0, 1.0),
            solid_color: lm.solid_color,
            is_background: lm.is_background,
            is_clipped: if lm.is_background { false } else { lm.is_clipped },
            tiles: std::collections::HashMap::new(),
            impasto_tiles: std::collections::HashMap::new(),
        })
        .collect();
    layers[0].is_locked = true;
    let index_by_id: std::collections::HashMap<u32, usize> =
        layers.iter().enumerate().map(|(i, l)| (l.id, i)).collect();
    let mut seen: HashSet<(u32, i32, i32)> = HashSet::new();

    for _ in 0..tile_count {
        let mut head = [0u8; 16];
        file.read_exact(&mut head)
            .map_err(|e| format!("读取图块头失败: {}", e))?;
        let layer_id = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let x = i32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let y = i32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let len = u32::from_le_bytes([head[12], head[13], head[14], head[15]]) as usize;
        if len == 0 || len > TILE_BYTE_SIZE + 4096 {
            return Err("图块数据长度非法".to_string());
        }
        if x < 0 || y < 0 || x >= cols || y >= rows {
            return Err("工程包含越界图块".to_string());
        }
        let Some(&li) = index_by_id.get(&layer_id) else {
            return Err("工程图块引用了不存在的图层".to_string());
        };
        if layers[li].is_background {
            return Err("背景纸层不应包含图块".to_string());
        }
        if !seen.insert((layer_id, x, y)) {
            return Err("工程包含重复图块".to_string());
        }
        let mut packed = vec![0u8; len];
        file.read_exact(&mut packed)
            .map_err(|e| format!("读取图块数据失败: {}", e))?;
        let pixels = lz4_flex::decompress(&packed, TILE_BYTE_SIZE)
            .map_err(|e| format!("图块解压失败: {}", e))?;
        let data = TileData::from_pixels(pixels).ok_or_else(|| "工程图块数据损坏".to_string())?;
        layers[li]
            .tiles
            .insert(TileCoord::new(x, y), Arc::new(data));
    }

    // v4 impasto height-tile stream. Older versions have no trailing stream
    // and simply leave impasto_tiles empty.
    if header.version >= 4 {
        file.read_exact(&mut len_buf)
            .map_err(|e| format!("读取厚涂图块数量失败: {}", e))?;
        let imp_count = u32::from_le_bytes(len_buf) as usize;
        if imp_count > max_tiles {
            return Err("工程厚涂图块数量非法".to_string());
        }
        let mut seen_imp: HashSet<(u32, i32, i32)> = HashSet::new();
        const EXPECTED_F16_BYTES: usize = IMPASTO_TILE_PIXELS * 2;
        for _ in 0..imp_count {
            let mut head = [0u8; 16];
            file.read_exact(&mut head)
                .map_err(|e| format!("读取厚涂图块头失败: {}", e))?;
            let layer_id = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
            let x = i32::from_le_bytes([head[4], head[5], head[6], head[7]]);
            let y = i32::from_le_bytes([head[8], head[9], head[10], head[11]]);
            let len = u32::from_le_bytes([head[12], head[13], head[14], head[15]]) as usize;
            if len == 0 || len > EXPECTED_F16_BYTES + 4096 {
                return Err("厚涂图块数据长度非法".to_string());
            }
            if x < 0 || y < 0 || x >= cols || y >= rows {
                return Err("工程包含越界厚涂图块".to_string());
            }
            let Some(&li) = index_by_id.get(&layer_id) else {
                return Err("厚涂图块引用了不存在的图层".to_string());
            };
            if layers[li].is_background {
                return Err("背景纸层不应包含厚涂图块".to_string());
            }
            if !seen_imp.insert((layer_id, x, y)) {
                return Err("工程包含重复厚涂图块".to_string());
            }
            let mut packed = vec![0u8; len];
            file.read_exact(&mut packed)
                .map_err(|e| format!("读取厚涂图块数据失败: {}", e))?;
            let raw = lz4_flex::decompress(&packed, EXPECTED_F16_BYTES)
                .map_err(|e| format!("厚涂图块解压失败: {}", e))?;
            let tile = ImpastoHeightTile::decode_f16_bytes(&raw)?;
            layers[li]
                .impasto_tiles
                .insert(TileCoord::new(x, y), Arc::new(tile));
        }
    }

    if layers.len() < 2 {
        return Err("工程缺少绘图层".to_string());
    }
    let max_id = layers.iter().map(|l| l.id).max().unwrap_or(0);
    let next_layer_id = meta.next_layer_id.max(max_id + 1);
    let next_layer_number = meta.next_layer_number.max(2);
    let active_ok = layers
        .iter()
        .any(|l| l.id == meta.active_layer_id && !l.is_background);
    let active_layer_id = if active_ok {
        meta.active_layer_id
    } else {
        layers
            .iter()
            .rev()
            .find(|l| !l.is_background)
            .map(|l| l.id)
            .unwrap_or(0)
    };
    let bg_color = layers[0].solid_color;
    let mut doc = Document::from_loaded(
        width,
        height,
        header.dpi,
        bg_color,
        meta.stabilizer_level,
        layers,
        active_layer_id,
        next_layer_id,
        next_layer_number,
    );
    doc.set_loaded_paper(paper_config, custom_paper);
    doc.impasto_settings = meta.impasto_settings.sanitized();
    Ok((doc, meta))
}

/// Rewrites only the metadata block of an existing project, copying the
/// thumbnail and the compressed tile stream byte-for-byte.
pub fn rewrite_meta<F>(path: &Path, mutate: F) -> Result<ProjectMeta, String>
where
    F: FnOnce(&mut ProjectMeta),
{
    let mut file = File::open(path).map_err(|e| format!("打开工程失败: {}", e))?;
    let header = read_header(&mut file)?;
    let paper_block = read_paper_block_raw(&mut file, header.version)?;
    let mut thumb = vec![0u8; header.thumb_len];
    file.read_exact(&mut thumb)
        .map_err(|e| format!("读取缩略图失败: {}", e))?;
    let mut meta = read_meta(&mut file, header.version)?;
    let mut rest = Vec::new();
    file.read_to_end(&mut rest)
        .map_err(|e| format!("读取图块流失败: {}", e))?;
    if header.version < 4 {
        // Upgrading pre-v4 layout: no impasto stream yet, write an empty count.
        rest.extend_from_slice(&0u32.to_le_bytes());
    }
    mutate(&mut meta);
    meta.modified_at_ms = now_ms();
    let meta_bytes = bincode::serialize(&meta).map_err(|e| format!("元数据序列化失败: {}", e))?;
    let packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut head = Vec::with_capacity(HEADER_LEN);
    write_header(&mut head, header.width, header.height, header.dpi, thumb.len())?;
    atomic_write_stream(path, |out| {
        out.write_all(&head).map_err(|e| e.to_string())?;
        out.write_all(&paper_block).map_err(|e| e.to_string())?;
        out.write_all(&thumb).map_err(|e| e.to_string())?;
        let len = u32::try_from(packed.len()).map_err(|_| "元数据过大".to_string())?;
        out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&packed).map_err(|e| e.to_string())?;
        out.write_all(&rest).map_err(|e| e.to_string())?;
        Ok(())
    })?;
    Ok(meta)
}

pub fn rename_project(path: &Path, name: &str) -> Result<ProjectMeta, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let name: String = name.chars().take(48).collect();
    rewrite_meta(path, |meta| meta.name = name)
}

pub fn duplicate_project(src: &Path, dst: &Path, name: &str) -> Result<ProjectMeta, String> {
    let name: String = name.trim().chars().take(48).collect();
    let mut file = File::open(src).map_err(|e| format!("打开工程失败: {}", e))?;
    let header = read_header(&mut file)?;
    let paper_block = read_paper_block_raw(&mut file, header.version)?;
    let mut thumb = vec![0u8; header.thumb_len];
    file.read_exact(&mut thumb)
        .map_err(|e| format!("读取缩略图失败: {}", e))?;
    let mut meta = read_meta(&mut file, header.version)?;
    let mut rest = Vec::new();
    file.read_to_end(&mut rest)
        .map_err(|e| format!("读取图块流失败: {}", e))?;
    if header.version < 4 {
        rest.extend_from_slice(&0u32.to_le_bytes());
    }
    meta.name = if name.is_empty() {
        format!("{} 副本", meta.name)
    } else {
        name
    };
    meta.created_at_ms = now_ms();
    meta.modified_at_ms = meta.created_at_ms;
    let meta_bytes = bincode::serialize(&meta).map_err(|e| format!("元数据序列化失败: {}", e))?;
    let packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut head = Vec::with_capacity(HEADER_LEN);
    write_header(&mut head, header.width, header.height, header.dpi, thumb.len())?;
    atomic_write_stream(dst, |out| {
        out.write_all(&head).map_err(|e| e.to_string())?;
        out.write_all(&paper_block).map_err(|e| e.to_string())?;
        out.write_all(&thumb).map_err(|e| e.to_string())?;
        let len = u32::try_from(packed.len()).map_err(|_| "元数据过大".to_string())?;
        out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&packed).map_err(|e| e.to_string())?;
        out.write_all(&rest).map_err(|e| e.to_string())?;
        Ok(())
    })?;
    Ok(meta)
}

pub fn export_project_png(project_path: &Path, png_path: &Path) -> Result<(), String> {
    let (doc, _) = load_document(project_path)?;
    project::export_png(png_path, &doc)
}

/// One-time, non-destructive import of the v0.1 autosave canvas into the
/// gallery. The original autosave file is never modified or deleted.
pub fn migrate_legacy_autosave(storage_dir: &Path) -> Result<Option<PathBuf>, String> {
    let legacy = storage_dir.join("autosave.coniproj");
    if !legacy.exists() {
        return Ok(None);
    }
    let projects = storage_dir.join("projects");
    let marker = projects.join(".legacy_v01_migrated");
    if marker.exists() {
        return Ok(None);
    }
    let doc = project::load_project(&legacy)?;
    let stamp = now_ms();
    let target = projects.join(format!("{}_{}.coniproj", stamp, random_suffix()));
    let snap = ProjectSnapshot::from_document(&doc, "v0.1 自动保存作品", stamp);
    save_snapshot(&target, &snap)?;
    let _ = fs::create_dir_all(&projects);
    let _ = fs::write(&marker, stamp.to_string());
    Ok(Some(target))
}

fn random_suffix() -> u32 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::process::id().hash(&mut hasher);
    now_ms().hash(&mut hasher);
    std::thread::current().id().hash(&mut hasher);
    (hasher.finish() & 0xFFFF) as u32
}


/// Writes a legacy PROJECT_VERSION 1 file (v0.2/v0.3 layout) for backward
/// compatibility tests. Existing user data is never touched.
#[cfg(test)]
pub(crate) fn write_v1_for_test(path: &Path, snap: &ProjectSnapshot) -> Result<(), String> {
    let meta_v1 = ProjectMetaV1 {
        name: snap.meta.name.clone(),
        width: snap.meta.width,
        height: snap.meta.height,
        dpi: snap.meta.dpi,
        bg_color: snap.meta.bg_color,
        stabilizer_level: snap.meta.stabilizer_level,
        active_layer_id: snap.meta.active_layer_id,
        next_layer_id: snap.meta.next_layer_id,
        next_layer_number: snap.meta.next_layer_number,
        created_at_ms: snap.meta.created_at_ms,
        modified_at_ms: snap.meta.modified_at_ms,
        layers: snap
            .meta
            .layers
            .iter()
            .map(|l| LayerMetaV1 {
                id: l.id,
                name: l.name.clone(),
                is_visible: l.is_visible,
                is_locked: l.is_locked,
                opacity: l.opacity,
                solid_color: l.solid_color,
                is_background: l.is_background,
                tile_count: l.tile_count,
            })
            .collect(),
    };
    let thumb = render_thumbnail(snap)?;
    let mut header = Vec::with_capacity(HEADER_LEN);
    write_header_version(
        &mut header,
        1,
        snap.meta.width,
        snap.meta.height,
        snap.meta.dpi,
        thumb.len(),
    )?;
    let meta_bytes = bincode::serialize(&meta_v1).map_err(|e| format!("元数据序列化失败: {}", e))?;
    let meta_packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut tiles: Vec<(u32, TileCoord, &Arc<TileData>)> = Vec::new();
    for layer in &snap.layers {
        if layer.is_background {
            continue;
        }
        let mut coords: Vec<&TileCoord> = layer.tiles.keys().collect();
        coords.sort();
        for coord in coords {
            tiles.push((layer.id, *coord, &layer.tiles[coord]));
        }
    }
    atomic_write_stream(path, |out| {
        out.write_all(&header).map_err(|e| e.to_string())?;
        out.write_all(&thumb).map_err(|e| e.to_string())?;
        let meta_len = u32::try_from(meta_packed.len()).map_err(|_| "元数据过大".to_string())?;
        out.write_all(&meta_len.to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&meta_packed).map_err(|e| e.to_string())?;
        let count = u32::try_from(tiles.len()).map_err(|_| "图块数量过大".to_string())?;
        out.write_all(&count.to_le_bytes()).map_err(|e| e.to_string())?;
        for (layer_id, coord, arc) in &tiles {
            let packed = lz4_flex::compress(&arc.pixels);
            out.write_all(&layer_id.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.x.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.y.to_le_bytes()).map_err(|e| e.to_string())?;
            let len = u32::try_from(packed.len()).map_err(|_| "图块数据过大".to_string())?;
            out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&packed).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Writes a legacy PROJECT_VERSION 2 file (v0.4/v0.5 layout, no paper block)
/// for backward compatibility tests. Existing user data is never touched.
#[cfg(test)]
pub(crate) fn write_v2_for_test(path: &Path, snap: &ProjectSnapshot) -> Result<(), String> {
    let thumb = render_thumbnail(snap)?;
    let mut header = Vec::with_capacity(HEADER_LEN);
    write_header_version(
        &mut header,
        2,
        snap.meta.width,
        snap.meta.height,
        snap.meta.dpi,
        thumb.len(),
    )?;
    let meta_v2 = ProjectMetaV2 {
        name: snap.meta.name.clone(),
        width: snap.meta.width,
        height: snap.meta.height,
        dpi: snap.meta.dpi,
        bg_color: snap.meta.bg_color,
        stabilizer_level: snap.meta.stabilizer_level,
        active_layer_id: snap.meta.active_layer_id,
        next_layer_id: snap.meta.next_layer_id,
        next_layer_number: snap.meta.next_layer_number,
        created_at_ms: snap.meta.created_at_ms,
        modified_at_ms: snap.meta.modified_at_ms,
        layers: snap
            .meta
            .layers
            .iter()
            .map(|l| LayerMetaV2 {
                id: l.id,
                name: l.name.clone(),
                is_visible: l.is_visible,
                is_locked: l.is_locked,
                blend_mode: l.blend_mode,
                alpha_locked: l.alpha_locked,
                opacity: l.opacity,
                solid_color: l.solid_color,
                is_background: l.is_background,
                tile_count: l.tile_count,
            })
            .collect(),
    };
    let meta_bytes = bincode::serialize(&meta_v2).map_err(|e| format!("元数据序列化失败: {}", e))?;
    let meta_packed = lz4_flex::compress_prepend_size(&meta_bytes);
    let mut tiles: Vec<(u32, TileCoord, &Arc<TileData>)> = Vec::new();
    for layer in &snap.layers {
        if layer.is_background {
            continue;
        }
        let mut coords: Vec<&TileCoord> = layer.tiles.keys().collect();
        coords.sort();
        for coord in coords {
            tiles.push((layer.id, *coord, &layer.tiles[coord]));
        }
    }
    atomic_write_stream(path, |out| {
        out.write_all(&header).map_err(|e| e.to_string())?;
        out.write_all(&thumb).map_err(|e| e.to_string())?;
        let meta_len = u32::try_from(meta_packed.len()).map_err(|_| "元数据过大".to_string())?;
        out.write_all(&meta_len.to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&meta_packed).map_err(|e| e.to_string())?;
        let count = u32::try_from(tiles.len()).map_err(|_| "图块数量过大".to_string())?;
        out.write_all(&count.to_le_bytes()).map_err(|e| e.to_string())?;
        for (layer_id, coord, arc) in &tiles {
            let packed = lz4_flex::compress(&arc.pixels);
            out.write_all(&layer_id.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.x.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&coord.y.to_le_bytes()).map_err(|e| e.to_string())?;
            let len = u32::try_from(packed.len()).map_err(|_| "图块数据过大".to_string())?;
            out.write_all(&len.to_le_bytes()).map_err(|e| e.to_string())?;
            out.write_all(&packed).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Best-effort path for a new project file.
pub fn new_project_path(storage_dir: &Path) -> PathBuf {
    storage_dir
        .join("projects")
        .join(format!("{}_{}.coniproj", now_ms(), random_suffix()))
}