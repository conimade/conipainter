//! Adobe Photoshop PSD (version 1, 8-bit RGB/RGBA) import and export.
//!
//! Import supports layered and flattened PSD files with raw or PackBits RLE
//! channel data, Unicode layer names (`luni`), visibility, opacity and DPI.
//! Export writes a standards-compliant layered PSD (RLE compressed) with all
//! ConiPainter layers plus the flattened composite image and resolution info.
//!
//! Only new PSD files are written; existing .coniproj data is untouched.

use crate::document::{
    composite_layers_rgba, Document, BACKGROUND_LAYER_ID, FIRST_PAINT_LAYER_ID, MAX_DRAW_LAYERS,
    PAPER_WHITE,
};
use crate::layer::{argb_to_rgba, Layer};
use crate::project_v2::{self, ProjectSnapshot};
use crate::tile::{TileCoord, TileData, TILE_BYTE_SIZE, TILE_SIZE, TILE_SIZE_I32};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

const PSD_SIGNATURE: &[u8; 4] = b"8BPS";
const MAX_DIMENSION: u32 = 4096;
const MAX_LAYER_PIXELS: u64 = (MAX_DIMENSION as u64) * (MAX_DIMENSION as u64);
const MAX_LAYER_COUNT: usize = 512;
const MAX_READ_BLOCK: usize = 64 * 1024 * 1024;
const RESOLUTION_INFO_ID: u16 = 0x03ED;

fn io_read_err(e: std::io::Error) -> String {
    format!("读取 PSD 失败: {}", e)
}

fn io_write_err(e: std::io::Error) -> String {
    format!("写入 PSD 失败: {}", e)
}

fn read_u8<R: Read>(r: &mut R) -> Result<u8, String> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b).map_err(io_read_err)?;
    Ok(b[0])
}

fn read_u16<R: Read>(r: &mut R) -> Result<u16, String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).map_err(io_read_err)?;
    Ok(u16::from_be_bytes(b))
}

fn read_i16<R: Read>(r: &mut R) -> Result<i16, String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).map_err(io_read_err)?;
    Ok(i16::from_be_bytes(b))
}

fn read_u32<R: Read>(r: &mut R) -> Result<u32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(io_read_err)?;
    Ok(u32::from_be_bytes(b))
}

fn read_i32<R: Read>(r: &mut R) -> Result<i32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(io_read_err)?;
    Ok(i32::from_be_bytes(b))
}

fn read_exact_vec<R: Read>(r: &mut R, len: usize) -> Result<Vec<u8>, String> {
    if len > MAX_READ_BLOCK {
        return Err("PSD 数据块过大".to_string());
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).map_err(io_read_err)?;
    Ok(buf)
}

fn skip_bytes<R: Read>(r: &mut R, len: u64) -> Result<(), String> {
    if len == 0 {
        return Ok(());
    }
    let copied = std::io::copy(&mut (&mut *r).take(len), &mut std::io::sink())
        .map_err(io_read_err)?;
    if copied != len {
        return Err("PSD 文件意外结束".to_string());
    }
    Ok(())
}

fn write_u16<W: Write>(w: &mut W, v: u16) -> Result<(), String> {
    w.write_all(&v.to_be_bytes()).map_err(io_write_err)
}

fn write_i16<W: Write>(w: &mut W, v: i16) -> Result<(), String> {
    w.write_all(&v.to_be_bytes()).map_err(io_write_err)
}

fn write_u32<W: Write>(w: &mut W, v: u32) -> Result<(), String> {
    w.write_all(&v.to_be_bytes()).map_err(io_write_err)
}

fn write_i32<W: Write>(w: &mut W, v: i32) -> Result<(), String> {
    w.write_all(&v.to_be_bytes()).map_err(io_write_err)
}

#[derive(Debug, Clone)]
struct PsdHeader {
    channels: u16,
    width: u32,
    height: u32,
}

struct LayerRecord {
    name: String,
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    opacity: f32,
    visible: bool,
    channels: Vec<(i16, u32)>,
}

fn read_header<R: Read>(r: &mut R, file_len: u64) -> Result<PsdHeader, String> {
    let mut sig = [0u8; 4];
    r.read_exact(&mut sig).map_err(|_| "不是有效的 PSD 文件".to_string())?;
    if &sig != PSD_SIGNATURE {
        return Err("不是有效的 PSD 文件（缺少 8BPS 文件头）".to_string());
    }
    let version = read_u16(r)?;
    if version == 2 {
        return Err("暂不支持 PSB 大文档格式，请另存为 PSD".to_string());
    }
    if version != 1 {
        return Err(format!("不支持的 PSD 版本: {}", version));
    }
    skip_bytes(r, 6)?;
    let channels = read_u16(r)?;
    let height = read_u32(r)?;
    let width = read_u32(r)?;
    let depth = read_u16(r)?;
    let color_mode = read_u16(r)?;
    if depth != 8 {
        return Err(format!("仅支持 8 位深度的 PSD 文件（当前 {} 位）", depth));
    }
    if color_mode != 3 {
        return Err("仅支持 RGB 色彩模式的 PSD 文件".to_string());
    }
    if channels < 3 || channels > 56 {
        return Err(format!("PSD 通道数非法: {}", channels));
    }
    if width == 0 || height == 0 {
        return Err("PSD 画布尺寸非法".to_string());
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(format!(
            "PSD 画布尺寸 {}×{} 超出支持范围（最大 {}×{}）",
            width, height, MAX_DIMENSION, MAX_DIMENSION
        ));
    }
    if width as u64 * height as u64 * channels as u64 > file_len.saturating_mul(16).max(1024) {
        return Err("PSD 画布数据长度异常".to_string());
    }
    Ok(PsdHeader { channels, width, height })
}

fn parse_resources(data: &[u8]) -> u32 {
    let mut pos = 0usize;
    let mut dpi = 72u32;
    while pos + 12 <= data.len() {
        let sig = &data[pos..pos + 4];
        if sig != b"8BIM" && sig != b"MeSa" && sig != b"AgHg" && sig != b"PHUT" && sig != b"DCSR" {
            break;
        }
        pos += 4;
        let id = u16::from_be_bytes([data[pos], data[pos + 1]]);
        pos += 2;
        if pos >= data.len() {
            break;
        }
        let name_len = data[pos] as usize;
        pos += 1;
        let total = 1 + name_len;
        let pad = total & 1;
        pos = match pos.checked_add(name_len + pad) {
            Some(v) if v <= data.len() => v,
            _ => break,
        };
        if pos + 4 > data.len() {
            break;
        }
        let size = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + size > data.len() {
            break;
        }
        if id == RESOLUTION_INFO_ID && size >= 16 {
            let h_res_fixed = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
            let h_unit = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
            let mut value = h_res_fixed as f64 / 65536.0;
            if h_unit == 2 {
                value *= 2.54;
            }
            if value >= 1.0 {
                dpi = value.round().clamp(36.0, 600.0) as u32;
            }
        }
        pos = match pos.checked_add(size + (size & 1)) {
            Some(v) if v <= data.len() => v,
            _ => data.len(),
        };
    }
    dpi
}

fn decode_luni(data: &[u8]) -> Option<String> {
    if data.len() < 4 {
        return None;
    }
    let count = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if count > 4096 || 4usize.checked_add(count.checked_mul(2)?)? > data.len() {
        return None;
    }
    let mut units = Vec::with_capacity(count);
    for i in 0..count {
        let o = 4 + i * 2;
        units.push(u16::from_be_bytes([data[o], data[o + 1]]));
    }
    String::from_utf16(&units).ok()
}

fn read_layer_record<R: Read + Seek>(
    r: &mut R,
    li_end: u64,
    file_len: u64,
) -> Result<LayerRecord, String> {
    let top = read_i32(r)?;
    let left = read_i32(r)?;
    let bottom = read_i32(r)?;
    let right = read_i32(r)?;
    if bottom < top || right < left {
        return Err("PSD 图层边界非法".to_string());
    }
    let width = (right - left) as u32;
    let height = (bottom - top) as u32;
    if width > 16384 || height > 16384 || width as u64 * height as u64 > MAX_LAYER_PIXELS {
        return Err("PSD 图层尺寸超出支持范围".to_string());
    }
    let channel_count = read_u16(r)? as usize;
    if channel_count == 0 || channel_count > 56 {
        return Err(format!("PSD 图层通道数非法: {}", channel_count));
    }
    let mut channels = Vec::with_capacity(channel_count);
    for _ in 0..channel_count {
        let id = read_i16(r)?;
        let len = read_u32(r)?;
        if len as u64 > file_len {
            return Err("PSD 图层通道长度非法".to_string());
        }
        channels.push((id, len));
    }
    let mut sig = [0u8; 4];
    r.read_exact(&mut sig).map_err(io_read_err)?;
    if &sig != b"8BIM" {
        return Err("PSD 图层混合签名非法".to_string());
    }
    let mut blend = [0u8; 4];
    r.read_exact(&mut blend).map_err(io_read_err)?;
    let opacity = read_u8(r)? as f32 / 255.0;
    let _clipping = read_u8(r)?;
    let flags = read_u8(r)?;
    let _filler = read_u8(r)?;

    let extra_len = read_u32(r)? as u64;
    let pos = r.stream_position().map_err(io_read_err)?;
    let extra_end = pos
        .checked_add(extra_len)
        .ok_or_else(|| "PSD 图层附加数据长度非法".to_string())?;
    if extra_end > li_end || extra_end > file_len || extra_len < 8 {
        return Err("PSD 图层附加数据长度非法".to_string());
    }

    let mask_len = read_u32(r)? as u64;
    let cur = r.stream_position().map_err(io_read_err)?;
    if mask_len > extra_end - cur {
        return Err("PSD 图层蒙版数据长度非法".to_string());
    }
    skip_bytes(r, mask_len)?;
    let range_len = read_u32(r)? as u64;
    let cur = r.stream_position().map_err(io_read_err)?;
    if range_len > extra_end - cur {
        return Err("PSD 图层混合范围长度非法".to_string());
    }
    skip_bytes(r, range_len)?;

    let name_len = read_u8(r)? as usize;
    let cur = r.stream_position().map_err(io_read_err)?;
    if (name_len as u64) > extra_end - cur {
        return Err("PSD 图层名称长度非法".to_string());
    }
    let name_bytes = read_exact_vec(r, name_len)?;
    let pad = (4 - ((1 + name_len) % 4)) % 4;
    skip_bytes(r, pad as u64)?;
    let mut name: String = name_bytes.iter().map(|&b| b as char).collect();
    name = name.trim_end_matches(' ').to_string();

    while r.stream_position().map_err(io_read_err)? + 12 <= extra_end {
        let mut block_sig = [0u8; 4];
        r.read_exact(&mut block_sig).map_err(io_read_err)?;
        if &block_sig != b"8BIM" && &block_sig != b"8B64" {
            break;
        }
        let mut key = [0u8; 4];
        r.read_exact(&mut key).map_err(io_read_err)?;
        let block_len = if &block_sig == b"8B64" {
            let mut b = [0u8; 8];
            r.read_exact(&mut b).map_err(io_read_err)?;
            u64::from_be_bytes(b)
        } else {
            read_u32(r)? as u64
        };
        let bstart = r.stream_position().map_err(io_read_err)?;
        let bend = bstart
            .checked_add(block_len)
            .ok_or_else(|| "PSD 附加块长度非法".to_string())?;
        if bend > extra_end {
            return Err("PSD 附加块长度非法".to_string());
        }
        if &key == b"luni" && block_len >= 4 && block_len <= 65536 {
            let data = read_exact_vec(r, block_len as usize)?;
            if let Some(decoded) = decode_luni(&data) {
                if !decoded.is_empty() {
                    name = decoded;
                }
            }
        } else {
            skip_bytes(r, block_len)?;
        }
        if block_len & 1 == 1 && r.stream_position().map_err(io_read_err)? < extra_end {
            skip_bytes(r, 1)?;
        }
    }
    r.seek(SeekFrom::Start(extra_end)).map_err(io_read_err)?;

    Ok(LayerRecord {
        name,
        left,
        top,
        width,
        height,
        opacity: opacity.clamp(0.0, 1.0),
        visible: (flags & 0x02) == 0,
        channels,
    })
}

fn packbits_decode_row(src: &[u8], dst: &mut [u8]) -> Result<(), String> {
    let mut si = 0usize;
    let mut di = 0usize;
    while di < dst.len() {
        if si >= src.len() {
            return Err("PSD RLE 数据截断".to_string());
        }
        let h = src[si] as i8;
        si += 1;
        if h >= 0 {
            let count = h as usize + 1;
            if si + count > src.len() || di + count > dst.len() {
                return Err("PSD RLE 字面量越界".to_string());
            }
            dst[di..di + count].copy_from_slice(&src[si..si + count]);
            si += count;
            di += count;
        } else if h != -128 {
            let count = (1 - h as i32) as usize;
            if si >= src.len() || di + count > dst.len() {
                return Err("PSD RLE 重复段越界".to_string());
            }
            dst[di..di + count].fill(src[si]);
            si += 1;
            di += count;
        }
    }
    Ok(())
}

fn packbits_encode_row(src: &[u8], out: &mut Vec<u8>) {
    out.clear();
    let n = src.len();
    let mut i = 0usize;
    while i < n {
        let mut run = 1usize;
        while i + run < n && run < 128 && src[i + run] == src[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((257 - run) as u8);
            out.push(src[i]);
            i += run;
            continue;
        }
        let start = i;
        let mut lit = 0usize;
        while i < n && lit < 128 {
            if i + 2 < n && src[i] == src[i + 1] && src[i] == src[i + 2] {
                break;
            }
            i += 1;
            lit += 1;
        }
        if lit == 0 {
            out.push(0);
            out.push(src[start]);
            i = start + 1;
        } else {
            out.push((lit - 1) as u8);
            out.extend_from_slice(&src[start..start + lit]);
        }
    }
}

#[inline]
fn scatter_channel_row(rgba: &mut [u8], width: usize, y: usize, component: usize, row: &[u8]) {
    let mut off = y * width * 4 + component;
    for &v in row {
        rgba[off] = v;
        off += 4;
    }
}

fn decode_channel_into<R: Read>(
    r: &mut R,
    channel_id: i16,
    width: usize,
    height: usize,
    rgba: &mut [u8],
    channel_len: usize,
) -> Result<(), String> {
    if channel_len < 2 {
        return Err("PSD 通道数据长度非法".to_string());
    }
    let compression = read_u16(r)?;
    let component = match channel_id {
        -1 => 3usize,
        0 => 0,
        1 => 1,
        2 => 2,
        _ => return Ok(()),
    };
    if width == 0 || height == 0 {
        return Ok(());
    }
    let mut row = vec![0u8; width];
    match compression {
        0 => {
            let need = 2u64 + width as u64 * height as u64;
            if need > channel_len as u64 {
                return Err("PSD 原始通道数据截断".to_string());
            }
            for y in 0..height {
                r.read_exact(&mut row).map_err(io_read_err)?;
                scatter_channel_row(rgba, width, y, component, &row);
            }
        }
        1 => {
            let header = 2u64 + height as u64 * 2;
            if header > channel_len as u64 {
                return Err("PSD RLE 通道表截断".to_string());
            }
            let mut counts = vec![0u16; height];
            let mut total = 0u64;
            for c in counts.iter_mut() {
                *c = read_u16(r)?;
                total += *c as u64;
            }
            if header + total > channel_len as u64 {
                return Err("PSD RLE 通道数据长度非法".to_string());
            }
            let mut enc = Vec::new();
            for y in 0..height {
                let n = counts[y] as usize;
                enc.resize(n, 0);
                r.read_exact(&mut enc).map_err(io_read_err)?;
                packbits_decode_row(&enc, &mut row)?;
                scatter_channel_row(rgba, width, y, component, &row);
            }
        }
        other => {
            return Err(format!(
                "不支持的 PSD 通道压缩方式: {}（仅支持原始和 RLE）",
                other
            ));
        }
    }
    Ok(())
}

fn premul_channel(c: u8, a: u8) -> u8 {
    ((c as u32 * a as u32 + 127) / 255) as u8
}

fn unpremul_channel(c: u8, a: u8) -> u8 {
    if a == 0 {
        0
    } else if a == 255 {
        c
    } else {
        ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
    }
}

fn layer_from_straight_rgba(
    id: u32,
    name: String,
    visible: bool,
    opacity: f32,
    canvas_w: u32,
    canvas_h: u32,
    left: i32,
    top: i32,
    src_w: u32,
    src_h: u32,
    rgba: &[u8],
) -> Layer {
    let mut tile_bufs: HashMap<TileCoord, Vec<u8>> = HashMap::new();
    let cw = canvas_w as i32;
    let ch = canvas_h as i32;
    for sy in 0..src_h as i32 {
        let cy = top + sy;
        if cy < 0 || cy >= ch {
            continue;
        }
        let row_off = sy as usize * src_w as usize * 4;
        for sx in 0..src_w as i32 {
            let cx = left + sx;
            if cx < 0 || cx >= cw {
                continue;
            }
            let off = row_off + sx as usize * 4;
            let a = rgba[off + 3];
            if a == 0 {
                continue;
            }
            let r = premul_channel(rgba[off], a);
            let g = premul_channel(rgba[off + 1], a);
            let b = premul_channel(rgba[off + 2], a);
            let coord = TileCoord::new(cx >> 8, cy >> 8);
            let tile = tile_bufs
                .entry(coord)
                .or_insert_with(|| vec![0u8; TILE_BYTE_SIZE]);
            let lx = (cx & 255) as usize;
            let ly = (cy & 255) as usize;
            let toff = (ly * TILE_SIZE + lx) * 4;
            tile[toff] = r;
            tile[toff + 1] = g;
            tile[toff + 2] = b;
            tile[toff + 3] = a;
        }
    }
    let tiles = tile_bufs
        .into_iter()
        .filter_map(|(coord, pixels)| {
            TileData::from_pixels(pixels).map(|data| (coord, Arc::new(data)))
        })
        .collect();
    Layer {
        id,
        name,
        is_visible: visible,
        is_locked: false,
        alpha_locked: false,
        blend_mode: crate::layer::BlendMode::Normal,
        opacity: opacity.clamp(0.0, 1.0),
        solid_color: 0,
        is_background: false,
        is_clipped: false,
        tiles,
        impasto_tiles: HashMap::new(),
    }
}

fn read_layer_pixels<R: Read + Seek>(
    r: &mut R,
    records: &[LayerRecord],
    canvas_w: u32,
    canvas_h: u32,
    li_end: u64,
    file_len: u64,
) -> Result<Vec<Layer>, String> {
    let mut layers = Vec::with_capacity(records.len());
    for rec in records {
        let w = rec.width;
        let h = rec.height;
        let has_alpha = rec.channels.iter().any(|(id, _)| *id == -1);
        let mut buf: Option<Vec<u8>> = if w > 0 && h > 0 {
            let mut b = vec![0u8; w as usize * h as usize * 4];
            if !has_alpha {
                for px in b.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
            Some(b)
        } else {
            None
        };
        for &(channel_id, channel_len) in &rec.channels {
            let start = r.stream_position().map_err(io_read_err)?;
            let end = start
                .checked_add(channel_len as u64)
                .ok_or_else(|| "PSD 图层通道长度非法".to_string())?;
            if end > li_end || end > file_len {
                return Err("PSD 图层通道数据长度非法".to_string());
            }
            if let Some(rgba) = buf.as_mut() {
                if matches!(channel_id, -1 | 0 | 1 | 2) {
                    decode_channel_into(
                        r,
                        channel_id,
                        w as usize,
                        h as usize,
                        rgba,
                        channel_len as usize,
                    )?;
                }
            }
            r.seek(SeekFrom::Start(end)).map_err(io_read_err)?;
        }
        if let Some(rgba) = buf {
            let index = layers.len() + 1;
            let mut name = rec.name.trim().to_string();
            if name.is_empty() {
                name = format!("图层 {}", index);
            }
            layers.push(layer_from_straight_rgba(
                0,
                name,
                rec.visible,
                rec.opacity,
                canvas_w,
                canvas_h,
                rec.left,
                rec.top,
                w,
                h,
                &rgba,
            ));
        }
    }
    Ok(layers)
}

fn read_composite<R: Read>(
    r: &mut R,
    width: u32,
    height: u32,
    channels: usize,
) -> Result<Vec<u8>, String> {
    if channels < 3 || channels > 56 {
        return Err("PSD RGB 通道数非法".to_string());
    }
    let w = width as usize;
    let h = height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let compression = read_u16(r)?;
    let mut row = vec![0u8; w];
    match compression {
        0 => {
            for c in 0..channels {
                for y in 0..h {
                    r.read_exact(&mut row).map_err(io_read_err)?;
                    if c < 4 {
                        scatter_channel_row(&mut rgba, w, y, c, &row);
                    }
                }
            }
        }
        1 => {
            let total_rows = channels
                .checked_mul(h)
                .ok_or_else(|| "PSD 图像数据长度非法".to_string())?;
            let mut counts = vec![0u16; total_rows];
            for c in counts.iter_mut() {
                *c = read_u16(r)?;
            }
            let mut enc = Vec::new();
            for c in 0..channels {
                for y in 0..h {
                    let n = counts[c * h + y] as usize;
                    enc.resize(n, 0);
                    r.read_exact(&mut enc).map_err(io_read_err)?;
                    if c < 4 {
                        packbits_decode_row(&enc, &mut row)?;
                        scatter_channel_row(&mut rgba, w, y, c, &row);
                    }
                }
            }
        }
        other => {
            return Err(format!(
                "不支持的 PSD 图像压缩方式: {}（仅支持原始和 RLE）",
                other
            ));
        }
    }
    Ok(rgba)
}

fn cap_draw_layers(mut layers: Vec<Layer>, width: u32, height: u32) -> Vec<Layer> {
    if layers.len() <= MAX_DRAW_LAYERS {
        return layers;
    }
    let keep = MAX_DRAW_LAYERS - 1;
    let merge_count = layers.len() - keep;
    let bottom: Vec<Layer> = layers.drain(0..merge_count).collect();
    let rgba = composite_layers_rgba(&bottom, width, height);
    let merged = layer_from_straight_rgba(
        0,
        "合并图层".to_string(),
        true,
        1.0,
        width,
        height,
        0,
        0,
        width,
        height,
        &rgba,
    );
    let mut out = Vec::with_capacity(MAX_DRAW_LAYERS);
    out.push(merged);
    out.extend(layers);
    out
}

fn build_document(width: u32, height: u32, dpi: u32, imported: Vec<Layer>) -> Document {
    let mut layers = Vec::with_capacity(imported.len() + 1);
    layers.push(Layer::new_background(BACKGROUND_LAYER_ID, PAPER_WHITE));
    let draw_count = imported.len();
    for (i, mut layer) in imported.into_iter().enumerate() {
        layer.id = FIRST_PAINT_LAYER_ID + i as u32;
        if layer.name.trim().is_empty() {
            layer.name = format!("图层 {}", i + 1);
        }
        layers.push(layer);
    }
    if draw_count == 0 {
        layers.push(Layer::new_paint_layer(
            FIRST_PAINT_LAYER_ID,
            "图层 1".to_string(),
        ));
    }
    let draw_total = if draw_count == 0 { 1 } else { draw_count as u32 };
    let next_layer_id = FIRST_PAINT_LAYER_ID + draw_total;
    let next_layer_number = draw_total + 1;
    let active_layer_id = layers
        .iter()
        .rev()
        .find(|l| !l.is_background && l.is_visible)
        .or_else(|| layers.iter().rev().find(|l| !l.is_background))
        .map(|l| l.id)
        .unwrap_or(FIRST_PAINT_LAYER_ID);
    Document::from_loaded(
        width,
        height,
        dpi.clamp(36, 600),
        PAPER_WHITE,
        0.0,
        layers,
        active_layer_id,
        next_layer_id,
        next_layer_number,
    )
}

/// Imports a PSD v1 8-bit RGB/RGBA file into a new Document.
pub fn import_psd(path: &Path) -> Result<Document, String> {
    let file = File::open(path).map_err(|e| format!("打开 PSD 失败: {}", e))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("读取 PSD 文件大小失败: {}", e))?
        .len();
    let mut r = BufReader::new(file);
    let header = read_header(&mut r, file_len)?;

    let color_mode_len = read_u32(&mut r)? as u64;
    if color_mode_len > file_len {
        return Err("PSD 颜色模式数据长度非法".to_string());
    }
    skip_bytes(&mut r, color_mode_len)?;

    let resources_len = read_u32(&mut r)? as u64;
    if resources_len > file_len {
        return Err("PSD 图像资源长度非法".to_string());
    }
    let dpi = if resources_len == 0 {
        72
    } else if resources_len <= 32 * 1024 * 1024 {
        let data = read_exact_vec(&mut r, resources_len as usize)?;
        parse_resources(&data)
    } else {
        skip_bytes(&mut r, resources_len)?;
        72
    };

    let layer_mask_len = read_u32(&mut r)? as u64;
    let layer_mask_start = r.stream_position().map_err(io_read_err)?;
    let layer_mask_end = layer_mask_start
        .checked_add(layer_mask_len)
        .ok_or_else(|| "PSD 图层与蒙版数据长度非法".to_string())?;
    if layer_mask_end > file_len {
        return Err("PSD 图层与蒙版数据长度非法".to_string());
    }

    let mut layers: Vec<Layer> = Vec::new();
    if layer_mask_len > 0 {
        let layer_info_len = read_u32(&mut r)? as u64;
        let layer_info_start = r.stream_position().map_err(io_read_err)?;
        let layer_info_end = layer_info_start
            .checked_add(layer_info_len)
            .ok_or_else(|| "PSD 图层信息长度非法".to_string())?;
        if layer_info_end > layer_mask_end {
            return Err("PSD 图层信息长度非法".to_string());
        }
        if layer_info_len > 0 {
            let signed_count = read_i16(&mut r)?;
            let count = signed_count.unsigned_abs() as usize;
            if count > MAX_LAYER_COUNT {
                return Err(format!("PSD 图层数量过多: {}", count));
            }
            if count > 0 {
                let mut records = Vec::with_capacity(count);
                for _ in 0..count {
                    records.push(read_layer_record(&mut r, layer_info_end, file_len)?);
                }
                layers = read_layer_pixels(
                    &mut r,
                    &records,
                    header.width,
                    header.height,
                    layer_info_end,
                    file_len,
                )?;
            }
        }
        r.seek(SeekFrom::Start(layer_info_end)).map_err(io_read_err)?;
    }

    r.seek(SeekFrom::Start(layer_mask_end)).map_err(io_read_err)?;
    if layers.is_empty() {
        let composite = read_composite(
            &mut r,
            header.width,
            header.height,
            header.channels as usize,
        )?;
        layers.push(layer_from_straight_rgba(
            0,
            "PSD 图像".to_string(),
            true,
            1.0,
            header.width,
            header.height,
            0,
            0,
            header.width,
            header.height,
            &composite,
        ));
    }

    let layers = cap_draw_layers(layers, header.width, header.height);
    Ok(build_document(header.width, header.height, dpi, layers))
}

fn layer_channel_row(layer: &Layer, width: u32, y: u32, channel_id: i16, out: &mut [u8]) {
    let w = width as usize;
    if layer.is_background {
        let [r, g, b, a] = argb_to_rgba(layer.solid_color);
        let v = match channel_id {
            -1 => a,
            0 => r,
            1 => g,
            2 => b,
            _ => 0,
        };
        out[..w].fill(v);
        return;
    }
    let ty = (y as i32) / TILE_SIZE_I32;
    let ly = ((y as i32) % TILE_SIZE_I32) as usize;
    let mut x = 0i32;
    let total = width as i32;
    while x < total {
        let tx = x / TILE_SIZE_I32;
        let lx = (x % TILE_SIZE_I32) as usize;
        let seg = (TILE_SIZE_I32 - lx as i32).min(total - x) as usize;
        let start = x as usize;
        match layer.tiles.get(&TileCoord::new(tx, ty)) {
            Some(arc) => {
                let pix = &arc.pixels;
                let base = (ly * TILE_SIZE + lx) * 4;
                match channel_id {
                    -1 => {
                        for i in 0..seg {
                            out[start + i] = pix[base + i * 4 + 3];
                        }
                    }
                    0 | 1 | 2 => {
                        let comp = channel_id as usize;
                        for i in 0..seg {
                            let off = base + i * 4;
                            out[start + i] = unpremul_channel(pix[off + comp], pix[off + 3]);
                        }
                    }
                    _ => out[start..start + seg].fill(0),
                }
            }
            None => out[start..start + seg].fill(0),
        }
        x += seg as i32;
    }
}

fn write_layer_channel_data<W: Write + Seek>(
    w: &mut W,
    layer: &Layer,
    width: u32,
    height: u32,
    channel_id: i16,
) -> Result<(), String> {
    write_u16(w, 1)?; // PackBits RLE
    let wpx = width as usize;
    let mut row = vec![0u8; wpx];
    let mut encoded = Vec::with_capacity(wpx + wpx / 128 + 8);
    for y in 0..height {
        layer_channel_row(layer, width, y, channel_id, &mut row);
        packbits_encode_row(&row, &mut encoded);
        if encoded.len() > u16::MAX as usize {
            return Err("PSD 图层行压缩长度超限".to_string());
        }
        write_u16(w, encoded.len() as u16)?;
    }
    for y in 0..height {
        layer_channel_row(layer, width, y, channel_id, &mut row);
        packbits_encode_row(&row, &mut encoded);
        w.write_all(&encoded).map_err(io_write_err)?;
    }
    Ok(())
}

fn patch_u32<W: Write + Seek>(w: &mut W, pos: u64, value: u32) -> Result<(), String> {
    let cur = w.stream_position().map_err(io_write_err)?;
    w.seek(SeekFrom::Start(pos)).map_err(io_write_err)?;
    w.write_all(&value.to_be_bytes()).map_err(io_write_err)?;
    w.seek(SeekFrom::Start(cur)).map_err(io_write_err)?;
    Ok(())
}

fn write_psd<W: Write + Seek>(
    w: &mut W,
    doc: &Document,
    composite: &[u8],
    out_channels: usize,
) -> Result<(), String> {
    w.write_all(PSD_SIGNATURE).map_err(io_write_err)?;
    write_u16(w, 1)?;
    w.write_all(&[0u8; 6]).map_err(io_write_err)?;
    write_u16(w, out_channels as u16)?;
    write_u32(w, doc.height)?;
    write_u32(w, doc.width)?;
    write_u16(w, 8)?;
    write_u16(w, 3)?;

    // Color Mode Data
    write_u32(w, 0)?;

    // Image Resources: resolution info (DPI)
    let mut res = Vec::with_capacity(28);
    res.extend_from_slice(b"8BIM");
    res.extend_from_slice(&RESOLUTION_INFO_ID.to_be_bytes());
    res.extend_from_slice(&[0u8, 0u8]);
    res.extend_from_slice(&16u32.to_be_bytes());
    let dpi_fixed = (doc.dpi.clamp(36, 600) as u32) << 16;
    res.extend_from_slice(&dpi_fixed.to_be_bytes());
    res.extend_from_slice(&1u16.to_be_bytes());
    res.extend_from_slice(&2u16.to_be_bytes());
    res.extend_from_slice(&dpi_fixed.to_be_bytes());
    res.extend_from_slice(&1u16.to_be_bytes());
    res.extend_from_slice(&2u16.to_be_bytes());
    write_u32(w, res.len() as u32)?;
    w.write_all(&res).map_err(io_write_err)?;

    // Layer and Mask Information
    let lm_len_pos = w.stream_position().map_err(io_write_err)?;
    write_u32(w, 0)?;
    let lm_start = w.stream_position().map_err(io_write_err)?;
    let li_len_pos = w.stream_position().map_err(io_write_err)?;
    write_u32(w, 0)?;
    let li_start = w.stream_position().map_err(io_write_err)?;

    let layer_count =
        i16::try_from(doc.layers.len()).map_err(|_| "图层数量过多，无法导出 PSD".to_string())?;
    write_i16(w, layer_count)?;
    let mut channel_len_positions: Vec<[u64; 4]> = Vec::with_capacity(doc.layers.len());

    for layer in &doc.layers {
        write_i32(w, 0)?;
        write_i32(w, 0)?;
        write_i32(w, doc.height as i32)?;
        write_i32(w, doc.width as i32)?;
        write_u16(w, 4)?;
        let mut positions = [0u64; 4];
        for (i, ch) in [-1i16, 0i16, 1i16, 2i16].iter().enumerate() {
            write_i16(w, *ch)?;
            positions[i] = w.stream_position().map_err(io_write_err)?;
            write_u32(w, 0)?;
        }
        channel_len_positions.push(positions);
        w.write_all(b"8BIM").map_err(io_write_err)?;
        w.write_all(b"norm").map_err(io_write_err)?;
        let opacity = (layer.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let flags = if layer.is_visible { 0u8 } else { 2u8 };
        w.write_all(&[opacity, 0, flags, 0]).map_err(io_write_err)?;

        let mut extra = Vec::new();
        extra.extend_from_slice(&0u32.to_be_bytes());
        extra.extend_from_slice(&0u32.to_be_bytes());
        let fallback: Vec<u8> = layer
            .name
            .chars()
            .map(|c| {
                if c.is_ascii() && c != ' ' {
                    c as u8
                } else {
                    b'?'
                }
            })
            .take(255)
            .collect();
        extra.push(fallback.len() as u8);
        extra.extend_from_slice(&fallback);
        let pad = (4 - ((1 + fallback.len()) % 4)) % 4;
        extra.extend(std::iter::repeat(0u8).take(pad));
        let units: Vec<u16> = layer.name.encode_utf16().collect();
        let luni_len = 4 + units.len() * 2;
        extra.extend_from_slice(b"8BIM");
        extra.extend_from_slice(b"luni");
        extra.extend_from_slice(&(luni_len as u32).to_be_bytes());
        extra.extend_from_slice(&(units.len() as u32).to_be_bytes());
        for unit in units {
            extra.extend_from_slice(&unit.to_be_bytes());
        }
        write_u32(w, extra.len() as u32)?;
        w.write_all(&extra).map_err(io_write_err)?;
    }

    for (li, layer) in doc.layers.iter().enumerate() {
        for (ci, ch) in [-1i16, 0i16, 1i16, 2i16].iter().enumerate() {
            let start = w.stream_position().map_err(io_write_err)?;
            write_layer_channel_data(w, layer, doc.width, doc.height, *ch)?;
            let end = w.stream_position().map_err(io_write_err)?;
            let len = u32::try_from(end - start).map_err(|_| "PSD 图层通道过大".to_string())?;
            patch_u32(w, channel_len_positions[li][ci], len)?;
        }
    }

    let li_end = w.stream_position().map_err(io_write_err)?;
    let mut li_len = li_end - li_start;
    if li_len % 2 == 1 {
        w.write_all(&[0u8]).map_err(io_write_err)?;
        li_len += 1;
    }
    patch_u32(w, li_len_pos, li_len as u32)?;
    write_u32(w, 0)?; // global layer mask info
    let lm_end = w.stream_position().map_err(io_write_err)?;
    let mut lm_len = lm_end - lm_start;
    if lm_len % 2 == 1 {
        w.write_all(&[0u8]).map_err(io_write_err)?;
        lm_len += 1;
    }
    patch_u32(w, lm_len_pos, lm_len as u32)?;

    // Composite image data (RLE)
    write_u16(w, 1)?;
    let wpx = doc.width as usize;
    let hpx = doc.height as usize;
    let mut row = vec![0u8; wpx];
    let mut encoded = Vec::with_capacity(wpx + wpx / 128 + 8);
    for c in 0..out_channels {
        for y in 0..hpx {
            let base = y * wpx * 4 + c;
            for x in 0..wpx {
                row[x] = composite[base + x * 4];
            }
            packbits_encode_row(&row, &mut encoded);
            if encoded.len() > u16::MAX as usize {
                return Err("PSD 图像行压缩长度超限".to_string());
            }
            write_u16(w, encoded.len() as u16)?;
        }
    }
    for c in 0..out_channels {
        for y in 0..hpx {
            let base = y * wpx * 4 + c;
            for x in 0..wpx {
                row[x] = composite[base + x * 4];
            }
            packbits_encode_row(&row, &mut encoded);
            w.write_all(&encoded).map_err(io_write_err)?;
        }
    }
    Ok(())
}

fn replace_file_atomic(tmp: &Path, dest: &Path) -> Result<(), String> {
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(first) => {
            #[cfg(target_os = "windows")]
            {
                if dest.exists() {
                    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("psd");
                    let bak = dest.with_file_name(format!("{}.bak", name));
                    let _ = fs::remove_file(&bak);
                    if let Err(e) = fs::rename(dest, &bak) {
                        let _ = fs::remove_file(tmp);
                        return Err(format!("替换 PSD 文件失败: {} ({})", e, first));
                    }
                    match fs::rename(tmp, dest) {
                        Ok(()) => {
                            let _ = fs::remove_file(&bak);
                            return Ok(());
                        }
                        Err(e) => {
                            let _ = fs::rename(&bak, dest);
                            let _ = fs::remove_file(tmp);
                            return Err(format!("替换 PSD 文件失败: {}", e));
                        }
                    }
                }
            }
            let _ = fs::remove_file(tmp);
            Err(format!("重命名 PSD 文件失败: {}", first))
        }
    }
}

/// Exports the document as a layered PSD file using atomic temp-file rename.
pub fn export_psd(path: &Path, doc: &Document) -> Result<(), String> {
    if doc.width == 0
        || doc.height == 0
        || doc.width > MAX_DIMENSION
        || doc.height > MAX_DIMENSION
    {
        return Err("画布尺寸超出 PSD 导出范围（最大 4096×4096）".to_string());
    }
    let composite = doc.composite_rgba();
    let out_channels = if composite.chunks_exact(4).any(|p| p[3] != 255) {
        4usize
    } else {
        3usize
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建导出目录失败: {}", e))?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "非法 PSD 文件路径".to_string())?;
    if file_name.is_empty() {
        return Err("非法 PSD 文件路径".to_string());
    }
    let tmp = path.with_file_name(format!("{}.tmp", file_name));
    let result = (|| -> Result<(), String> {
        let file = File::create(&tmp).map_err(|e| format!("创建 PSD 临时文件失败: {}", e))?;
        let mut w = BufWriter::new(file);
        write_psd(&mut w, doc, &composite, out_channels)?;
        w.flush().map_err(io_write_err)?;
        let file = w.into_inner().map_err(|e| format!("写入 PSD 失败: {}", e))?;
        file.sync_all().map_err(io_write_err)?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    replace_file_atomic(&tmp, path)
}

/// Exports a saved .coniproj project to a PSD file without touching the project.
pub fn export_project_psd(project_path: &Path, psd_path: &Path) -> Result<(), String> {
    let (doc, _) = project_v2::load_document(project_path)?;
    export_psd(psd_path, &doc)
}

/// Imports a PSD file and stores it as a new .coniproj project via atomic save.
pub fn import_psd_to_project(
    psd_path: &Path,
    project_path: &Path,
    name: &str,
) -> Result<(), String> {
    let doc = import_psd(psd_path)?;
    if doc.width < 64 || doc.height < 64 {
        return Err(format!(
            "PSD 画布尺寸过小（{}×{}），至少需要 64×64",
            doc.width, doc.height
        ));
    }
    let created = project_v2::now_ms();
    let snapshot = ProjectSnapshot::from_document(&doc, name, created);
    project_v2::save_snapshot(project_path, &snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_case_dir(name: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "coni_psd_test_{}_{}_{}",
            std::process::id(),
            name,
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_doc() -> Document {
        let w = 64u32;
        let h = 64u32;
        let mut a = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if x < 36 {
                    let off = ((y * w + x) * 4) as usize;
                    a[off] = 220;
                    a[off + 1] = (40 + x) as u8;
                    a[off + 2] = 60;
                    a[off + 3] = 255;
                }
            }
        }
        let mut b = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if (8..56).contains(&x) && (4..44).contains(&y) {
                    let off = ((y * w + x) * 4) as usize;
                    b[off] = 30;
                    b[off + 1] = 90;
                    b[off + 2] = 230;
                    b[off + 3] = if x < 32 { 160 } else { 255 };
                }
            }
        }
        let mut c = vec![0u8; (w * h * 4) as usize];
        for px in c.chunks_exact_mut(4) {
            px[0] = 10;
            px[1] = 200;
            px[2] = 30;
            px[3] = 255;
        }
        let layer_a = layer_from_straight_rgba(
            0,
            "线稿".to_string(),
            true,
            0.75,
            w,
            h,
            0,
            0,
            w,
            h,
            &a,
        );
        let layer_b = layer_from_straight_rgba(
            0,
            "上色".to_string(),
            true,
            0.5,
            w,
            h,
            0,
            0,
            w,
            h,
            &b,
        );
        let layer_c = layer_from_straight_rgba(
            0,
            "隐藏参考".to_string(),
            false,
            1.0,
            w,
            h,
            0,
            0,
            w,
            h,
            &c,
        );
        build_document(w, h, 300, vec![layer_a, layer_b, layer_c])
    }

    #[test]
    fn packbits_roundtrip() {
        let samples: Vec<Vec<u8>> = vec![
            vec![],
            vec![0],
            vec![1, 2, 3, 4],
            vec![7; 300],
            {
                let mut v = Vec::new();
                for i in 0..1000u32 {
                    v.push((i * 37 % 251) as u8);
                }
                v
            },
            vec![1, 1, 1, 2, 2, 2, 3, 4, 5, 5, 5, 5],
        ];
        for src in samples {
            let mut enc = Vec::new();
            packbits_encode_row(&src, &mut enc);
            let mut dec = vec![0u8; src.len()];
            packbits_decode_row(&enc, &mut dec).unwrap();
            assert_eq!(dec, src);
        }
    }

    #[test]
    fn psd_roundtrip_preserves_layers_pixels_and_dpi() {
        let dir = temp_case_dir("roundtrip");
        let path = dir.join("sample.psd");
        let doc = sample_doc();
        export_psd(&path, &doc).unwrap();
        let imported = import_psd(&path).unwrap();
        assert_eq!(imported.width, doc.width);
        assert_eq!(imported.height, doc.height);
        assert_eq!(imported.dpi, 300);

        let line = imported
            .layers
            .iter()
            .find(|l| !l.is_background && l.name == "线稿")
            .expect("missing 线稿 layer");
        assert!((line.opacity - 0.75).abs() < 0.01);
        assert!(line.is_visible);

        let color = imported
            .layers
            .iter()
            .find(|l| !l.is_background && l.name == "上色")
            .expect("missing 上色 layer");
        assert!((color.opacity - 0.5).abs() < 0.01);
        assert!(color.is_visible);

        let hidden = imported
            .layers
            .iter()
            .find(|l| !l.is_background && l.name == "隐藏参考")
            .expect("missing hidden layer");
        assert!(!hidden.is_visible);

        let original = doc.composite_rgba();
        let result = imported.composite_rgba();
        assert_eq!(original.len(), result.len());
        for (i, (a, b)) in original.chunks_exact(4).zip(result.chunks_exact(4)).enumerate() {
            for c in 0..4 {
                let diff = (a[c] as i32 - b[c] as i32).abs();
                assert!(
                    diff <= 2,
                    "pixel {} channel {} differs: {} vs {}",
                    i,
                    c,
                    a[c],
                    b[c]
                );
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn psd_project_export_and_import_workflow() {
        let dir = temp_case_dir("project");
        let src_project = dir.join("source.coniproj");
        let psd_path = dir.join("exported.psd");
        let dst_project = dir.join("imported.coniproj");
        let doc = sample_doc();
        let snap = ProjectSnapshot::from_document(&doc, "源作品", project_v2::now_ms());
        project_v2::save_snapshot(&src_project, &snap).unwrap();
        export_project_psd(&src_project, &psd_path).unwrap();
        assert!(psd_path.is_file());
        import_psd_to_project(&psd_path, &dst_project, "导入作品").unwrap();
        let (loaded, meta) = project_v2::load_document(&dst_project).unwrap();
        assert_eq!(meta.name, "导入作品");
        assert_eq!(meta.width, 64);
        assert_eq!(meta.height, 64);
        assert_eq!(meta.dpi, 300);
        assert!(loaded.layers.iter().any(|l| l.name == "线稿"));
        assert!(loaded.layers.iter().any(|l| l.name == "隐藏参考" && !l.is_visible));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reject_invalid_psd_signature() {
        let dir = temp_case_dir("invalid");
        let path = dir.join("bad.psd");
        fs::write(&path, b"not a psd").unwrap();
        let err = match import_psd(&path) {
            Ok(_) => panic!("invalid PSD should fail"),
            Err(e) => e,
        };
        assert!(err.contains("PSD"));
        let _ = fs::remove_dir_all(&dir);
    }
}
