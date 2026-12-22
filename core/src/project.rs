use crate::document::Document;
use crate::layer::Layer;
use crate::tile::{TileCoord, TileData, TILE_BYTE_SIZE};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::Arc;

pub const PROJECT_MAGIC: &[u8; 4] = b"CONI";
pub const PROJECT_VERSION: u32 = 1;
pub const FILE_HEADER_LEN: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TileFile {
    pub x: i32,
    pub y: i32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerFile {
    pub id: u32,
    pub name: String,
    pub is_visible: bool,
    pub is_locked: bool,
    pub opacity: f32,
    pub solid_color: u32,
    pub is_background: bool,
    pub tiles: Vec<TileFile>,
}

/// On-disk project payload (bincode inside lz4). Contains only non-empty tile
/// pixel buffers - the sparse tile table means an empty 2048 canvas serializes
/// to a few hundred bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFileV1 {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub bg_color: u32,
    pub active_layer_id: u32,
    pub next_layer_id: u32,
    pub next_layer_number: u32,
    pub layers: Vec<LayerFile>,
}

impl ProjectFileV1 {
    pub fn from_document(doc: &Document) -> Self {
        let mut layers = Vec::with_capacity(doc.layers.len());
        for layer in &doc.layers {
            let mut coords: Vec<&TileCoord> = layer.tiles.keys().collect();
            coords.sort();
            let mut tiles = Vec::new();
            for coord in coords {
                let data = &layer.tiles[coord];
                if data.is_empty() {
                    continue;
                }
                tiles.push(TileFile {
                    x: coord.x,
                    y: coord.y,
                    pixels: data.pixels.to_vec(),
                });
            }
            layers.push(LayerFile {
                id: layer.id,
                name: layer.name.clone(),
                is_visible: layer.is_visible,
                is_locked: layer.is_locked,
                opacity: layer.opacity,
                solid_color: layer.solid_color,
                is_background: layer.is_background,
                tiles,
            });
        }
        Self {
            version: PROJECT_VERSION,
            width: doc.width,
            height: doc.height,
            bg_color: doc.bg_color,
            active_layer_id: doc.active_layer_id,
            next_layer_id: doc.next_layer_id,
            next_layer_number: doc.next_layer_number,
            layers,
        }
    }

    pub fn into_document(self) -> Result<Document, String> {
        if self.version != PROJECT_VERSION {
            return Err(format!("不支持的项目版本: {}", self.version));
        }
        let width = self.width;
        let height = self.height;
        if width < 64 || height < 64 || width > 4096 || height > 4096 {
            return Err("画布尺寸超出范围".to_string());
        }
        if self.layers.is_empty() {
            return Err("项目缺少图层".to_string());
        }
        let cols = (width as i32 + 255) / 256;
        let rows = (height as i32 + 255) / 256;

        let mut layers = Vec::with_capacity(self.layers.len());
        let mut seen_ids = std::collections::HashSet::new();
        for lf in self.layers {
            if !seen_ids.insert(lf.id) {
                return Err("项目包含重复图层 ID".to_string());
            }
            let mut tiles = std::collections::HashMap::new();
            if !lf.is_background {
                for tf in lf.tiles {
                    if tf.x < 0 || tf.y < 0 || tf.x >= cols || tf.y >= rows {
                        return Err("项目包含越界图块".to_string());
                    }
                    if tf.pixels.len() != TILE_BYTE_SIZE {
                        return Err("项目图块像素长度非法".to_string());
                    }
                    let data = TileData::from_pixels(tf.pixels)
                        .ok_or_else(|| "项目图块数据损坏".to_string())?;
                    tiles.insert(TileCoord::new(tf.x, tf.y), Arc::new(data));
                }
            }
            layers.push(Layer {
                id: lf.id,
                name: lf.name,
                is_visible: lf.is_visible,
                is_locked: lf.is_locked,
                alpha_locked: false,
                blend_mode: crate::layer::BlendMode::Normal,
                opacity: lf.opacity.clamp(0.0, 1.0),
                solid_color: lf.solid_color,
                is_background: lf.is_background,
                is_clipped: false,
                tiles,
                impasto_tiles: std::collections::HashMap::new(),
            });
        }
        if !layers[0].is_background {
            return Err("项目缺少背景纸层".to_string());
        }
        layers[0].is_locked = true;
        layers[0].tiles.clear();
        if layers.len() < 2 {
            return Err("项目缺少绘图层".to_string());
        }
        let max_id = layers.iter().map(|l| l.id).max().unwrap_or(0);
        let next_layer_id = self.next_layer_id.max(max_id + 1);
        let next_layer_number = self.next_layer_number.max(2);
        let active_ok = layers
            .iter()
            .any(|l| l.id == self.active_layer_id && !l.is_background);
        let active_layer_id = if active_ok {
            self.active_layer_id
        } else {
            layers
                .iter()
                .rev()
                .find(|l| !l.is_background)
                .map(|l| l.id)
                .unwrap_or(0)
        };
        let bg_color = layers[0].solid_color;
        Ok(Document::from_loaded(
            width,
            height,
            72,
            bg_color,
            0.0,
            layers,
            active_layer_id,
            next_layer_id,
            next_layer_number,
        ))
    }
}

pub fn encode_project(project: &ProjectFileV1) -> Result<Vec<u8>, String> {
    let raw = bincode::serialize(project).map_err(|e| format!("序列化失败: {}", e))?;
    let packed = lz4_flex::compress_prepend_size(&raw);
    let mut out = Vec::with_capacity(FILE_HEADER_LEN + packed.len());
    out.extend_from_slice(PROJECT_MAGIC);
    out.extend_from_slice(&PROJECT_VERSION.to_le_bytes());
    out.extend_from_slice(&packed);
    Ok(out)
}

pub fn decode_project(bytes: &[u8]) -> Result<ProjectFileV1, String> {
    if bytes.len() < FILE_HEADER_LEN || &bytes[0..4] != PROJECT_MAGIC {
        return Err("不是有效的 ConiPainter 项目文件".to_string());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != PROJECT_VERSION {
        return Err(format!("不支持的项目版本: {}", version));
    }
    let raw = lz4_flex::decompress_size_prepended(&bytes[FILE_HEADER_LEN..])
        .map_err(|e| format!("解压失败: {}", e))?;
    let project: ProjectFileV1 =
        bincode::deserialize(&raw).map_err(|e| format!("反序列化失败: {}", e))?;
    Ok(project)
}

/// Writes bytes to a sibling temp file, fsyncs and atomically renames over
/// the destination so a process kill or crash never leaves a corrupt project.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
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
        let mut file = File::create(&tmp).map_err(|e| format!("创建临时文件失败: {}", e))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时文件失败: {}", e))?;
        file.sync_all().map_err(|e| format!("同步磁盘失败: {}", e))?;
    }
    if let Err(first_err) = fs::rename(&tmp, path) {
        // Windows does not replace an existing destination atomically.
        #[cfg(target_os = "windows")]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                fs::rename(&tmp, path).map_err(|e| {
                    let _ = fs::remove_file(&tmp);
                    format!("重命名项目文件失败: {} ({})", e, first_err)
                })?;
            } else {
                let _ = fs::remove_file(&tmp);
                return Err(format!("重命名项目文件失败: {}", first_err));
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(format!("重命名项目文件失败: {}", first_err));
        }
    }
    Ok(())
}

pub fn save_project(path: &Path, doc: &Document) -> Result<(), String> {
    let project = ProjectFileV1::from_document(doc);
    save_project_file(path, &project)
}

pub fn save_project_file(path: &Path, project: &ProjectFileV1) -> Result<(), String> {
    let bytes = encode_project(project)?;
    atomic_write(path, &bytes)
}

pub fn load_project(path: &Path) -> Result<Document, String> {
    let mut file = File::open(path).map_err(|e| format!("打开项目失败: {}", e))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("读取项目失败: {}", e))?;
    let project = decode_project(&bytes)?;
    project.into_document()
}

/// Composites visible layers and writes a lossless RGBA PNG.
pub fn export_png(path: &Path, doc: &Document) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建导出目录失败: {}", e))?;
        }
    }
    let rgba = doc.composite_rgba();
    let file = File::create(path).map_err(|e| format!("创建 PNG 失败: {}", e))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, doc.width, doc.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("写入 PNG 头失败: {}", e))?;
    png_writer
        .write_image_data(&rgba)
        .map_err(|e| format!("写入 PNG 数据失败: {}", e))?;
    png_writer
        .finish()
        .map_err(|e| format!("完成 PNG 编码失败: {}", e))?;
    Ok(())
}

/// Composites visible layers directly into a caller-supplied output path while
/// reporting the resulting byte size.
pub fn export_png_with_size(path: &Path, doc: &Document) -> Result<u64, String> {
    export_png(path, doc)?;
    fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())
}
