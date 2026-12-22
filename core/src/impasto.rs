//! FR-1001 Impasto (厚涂) engine core.
//!
//! Height is kept in a channel independent from RGBA so impasto brushes can
//! build real relief without changing colour blending. Height tiles are
//! allocated lazily (only when an impasto brush actually touches a tile) and
//! are encoded as IEEE 754 half floats (GL_R16F) when saved or uploaded.

use serde::{Deserialize, Serialize};
use crate::tile::{TILE_BYTE_SIZE, TILE_SIZE};

pub const IMPASTO_TILE_PIXELS: usize = TILE_SIZE * TILE_SIZE;

/// Global impasto lighting controls shared by every layer of the document.
/// Ranges are clamped by [`ImpastoGlobalSettings::sanitized`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ImpastoGlobalSettings {
    pub enabled: bool,
    /// Global depth multiplier 0.0..=2.0 (default 1.0).
    pub depth_scale: f32,
    /// Surface glossiness 0.05..=1.0 (default 0.45).
    pub glossiness: f32,
    /// Virtual light azimuth 0..=360 degrees (default 135).
    pub light_azimuth_deg: f32,
    /// Virtual light elevation 15..=85 degrees (default 55).
    pub light_elevation_deg: f32,
}

impl Default for ImpastoGlobalSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            depth_scale: 1.0,
            glossiness: 0.45,
            light_azimuth_deg: 135.0,
            light_elevation_deg: 55.0,
        }
    }
}

impl ImpastoGlobalSettings {
    pub fn sanitized(self) -> Self {
        Self {
            enabled: self.enabled,
            depth_scale: if self.depth_scale.is_finite() {
                self.depth_scale.clamp(0.0, 2.0)
            } else {
                1.0
            },
            glossiness: if self.glossiness.is_finite() {
                self.glossiness.clamp(0.05, 1.0)
            } else {
                0.45
            },
            light_azimuth_deg: if self.light_azimuth_deg.is_finite() {
                self.light_azimuth_deg.rem_euclid(360.0)
            } else {
                135.0
            },
            light_elevation_deg: if self.light_elevation_deg.is_finite() {
                self.light_elevation_deg.clamp(15.0, 85.0)
            } else {
                55.0
            },
        }
    }

    pub fn sanitize(&mut self) {
        *self = self.sanitized();
    }

    /// Unit vector pointing towards the virtual light source.
    pub fn light_dir(&self) -> [f32; 3] {
        let s = self.sanitized();
        let az = s.light_azimuth_deg.to_radians();
        let el = s.light_elevation_deg.to_radians();
        let ce = el.cos();
        [ce * az.cos(), ce * az.sin(), el.sin()]
    }
}

/// One 256x256 independent height tile. Values are relief heights in pixels,
/// normally 0.0..=~8.0 depending on brush pressure/depth.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImpastoHeightTile {
    pub heights: Box<[f32]>,
    #[serde(skip)]
    pub gl_texture_id: u32,
    #[serde(skip)]
    pub is_dirty_gpu: bool,
    /// Monotonic revision bumped on every edit (renderer texture cache key).
    #[serde(default)]
    pub revision: u64,
}

impl ImpastoHeightTile {
    pub fn new_zeroed() -> Self {
        Self {
            heights: vec![0.0f32; IMPASTO_TILE_PIXELS].into_boxed_slice(),
            gl_texture_id: 0,
            is_dirty_gpu: true,
            revision: 1,
        }
    }

    #[inline]
    pub fn index(lx: usize, ly: usize) -> usize {
        ly * TILE_SIZE + lx
    }

    #[inline]
    pub fn get(&self, lx: usize, ly: usize) -> f32 {
        self.heights[Self::index(lx.min(TILE_SIZE - 1), ly.min(TILE_SIZE - 1))]
    }

    pub fn is_uniform_zero(&self) -> bool {
        self.heights.iter().all(|&h| h == 0.0)
    }

    /// Lossless (for f16) little-endian height encoding used by .coniproj v4
    /// and the GPU upload path.
    pub fn encode_f16_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(IMPASTO_TILE_PIXELS * 2);
        for &h in self.heights.iter() {
            out.extend_from_slice(&f32_to_f16(h).to_le_bytes());
        }
        out
    }

    pub fn decode_f16_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != IMPASTO_TILE_PIXELS * 2 {
            return Err("厚涂高度图块数据长度非法".to_string());
        }
        let mut heights = Vec::with_capacity(IMPASTO_TILE_PIXELS);
        for chunk in bytes.chunks_exact(2) {
            let h = u16::from_le_bytes([chunk[0], chunk[1]]);
            heights.push(f16_to_f32(h));
        }
        Ok(Self {
            heights: heights.into_boxed_slice(),
            gl_texture_id: 0,
            is_dirty_gpu: true,
            revision: 1,
        })
    }

    /// Memory footprint estimation helper for QA memory budget checks.
    pub fn byte_size(&self) -> usize {
        self.heights.len() * std::mem::size_of::<f32>()
    }
}

/// Converts f32 to IEEE 754 binary16 (round-to-nearest-even).
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x007f_ffff;
    if exp == 0xff {
        // Inf / NaN
        if mantissa != 0 {
            return sign | 0x7e00;
        }
        return sign | 0x7c00;
    }
    let half_exp = exp - 127 + 15;
    if half_exp >= 0x1f {
        return sign | 0x7c00;
    }
    if half_exp <= 0 {
        if half_exp < -10 {
            return sign;
        }
        let m = (mantissa | 0x0080_0000) >> (14 - half_exp);
        let mut h = m as u16;
        if (m & 0x1000) != 0 {
            // Round to nearest even.
            h = ((m + 0x2000) >> 13) as u16;
        }
        return sign | h;
    }
    let h_exp = (half_exp as u16) << 10;
    let mut h_mant = (mantissa >> 13) as u16;
    let rem = mantissa & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && (h_mant & 1) != 0) {
        h_mant += 1;
        if h_mant == 0x400 {
            return sign | ((half_exp as u16 + 1) << 10);
        }
    }
    sign | h_exp | h_mant
}

/// Converts IEEE 754 binary16 to f32.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mantissa = (h & 0x03ff) as u32;
    let bits = if exp == 0 {
        if mantissa == 0 {
            sign
        } else {
            let mut e = 127 - 14;
            let mut m = mantissa;
            while (m & 0x400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x3ff;
            sign | ((e as u32) << 23) | (m << 13)
        }
    } else if exp == 0x1f {
        sign | 0x7f80_0000 | ((mantissa << 13) as u32)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mantissa << 13)
    };
    f32::from_bits(bits)
}

/// Applies one impasto dab to a height tile.
///
/// * `depth` — brush height gain (in height pixels, already scaled by depth_scale/opacity/pressure).
/// * `flatten` — palette-knife mode: presses existing relief down and leaves a
///   one-sided highlight ridge on the upper/right side of the blade.
/// * `nx`,`ny` — local dab coordinates in [-1,1] (ellipse space).
/// * `coverage` — paint coverage 0..1 (also gates height deposit).
/// * `angle` — dab rotation for the ridge orientation.
#[allow(clippy::too_many_arguments)]
pub fn apply_height_dab_pixel(
    tile: &mut ImpastoHeightTile,
    lx: usize,
    ly: usize,
    nx: f32,
    ny: f32,
    coverage: f32,
    depth: f32,
    flatten: bool,
    angle: f32,
) {
    if coverage <= 0.0 || depth <= 0.0 {
        return;
    }
    let idx = ImpastoHeightTile::index(lx, ly);
    let h = tile.heights[idx];
    let new_h = if flatten {
        // Palette knife presses the ridge down toward a flattened plane,
        // then drags pigment into a one-sided raised lip.
        let flat = h * (1.0 - coverage * 0.85);
        // Ridge on the +u side of the blade (one-sided highlight).
        let u = nx * angle.cos() + ny * angle.sin();
        let ridge = ((u * 1.6 - 0.35).clamp(0.0, 1.0)).powf(3.0) * coverage;
        (flat + ridge * depth).clamp(0.0, 8.0)
    } else {
        let profile = (1.0 - (nx * nx + ny * ny).min(1.0)).max(0.0).sqrt();
        (h + coverage * depth * (0.35 + 0.65 * profile)).clamp(0.0, 8.0)
    };
    if (new_h - h).abs() > 1e-6 {
        tile.heights[idx] = new_h;
        tile.is_dirty_gpu = true;
        tile.revision = tile.revision.wrapping_add(1);
    }
}

/// CPU lighting helper mirroring `ImpastoLighting.frag` exactly:
/// 3x3 Sobel normal reconstruction + Blinn-Phong
/// (`clamp(dot(normal,lightDir), 0.35, 1.15)`,
/// `specPower = mix(8, 96, glossiness)`, `spec = pow(ndh, specPower) * glossiness * 0.65`).
///
/// Returns per-pixel `(diff, spec)` where `lit_rgb = base_rgb * diff + vec3(spec) * base_a`.
pub fn compute_lighting_map(
    heights: &[f32],
    w: usize,
    h: usize,
    settings: ImpastoGlobalSettings,
) -> Vec<(f32, f32)> {
    let s = settings.sanitized();
    let mut out = vec![(1.0f32, 0.0f32); w * h];
    if !s.enabled || w == 0 || h == 0 {
        return out;
    }
    let light = normalize3(s.light_dir());
    let half = normalize3([light[0], light[1], light[2] + 1.0]);
    let spec_power = 8.0 + (96.0 - 8.0) * s.glossiness;
    let depth = s.depth_scale;
    let sample = |x: i32, y: i32| -> f32 {
        let cx = x.clamp(0, w as i32 - 1) as usize;
        let cy = y.clamp(0, h as i32 - 1) as usize;
        heights[cy * w + cx]
    };
    for y in 0..h {
        for x in 0..w {
            let xi = x as i32;
            let yi = y as i32;
            let tl = sample(xi - 1, yi - 1);
            let t = sample(xi, yi - 1);
            let tr = sample(xi + 1, yi - 1);
            let l = sample(xi - 1, yi);
            let r = sample(xi + 1, yi);
            let bl = sample(xi - 1, yi + 1);
            let b = sample(xi, yi + 1);
            let br = sample(xi + 1, yi + 1);
            let dx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
            let dy = (bl + 2.0 * b + br) - (tl + 2.0 * t + tr);
            let n = normalize3([-dx * depth, -dy * depth, 1.0]);
            let diff = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).clamp(0.35, 1.15);
            let ndh = (n[0] * half[0] + n[1] * half[1] + n[2] * half[2]).max(0.0);
            let spec = ndh.powf(spec_power) * s.glossiness * 0.65;
            out[y * w + x] = (diff, spec);
        }
    }
    out
}

/// CPU equivalent of the `ImpastoLighting.frag` post-process for a
/// premultiplied RGBA float image (`base_rgba` length = w*h*4). Pixels with
/// alpha <= 1e-4 pass through unchanged.
pub fn apply_impasto_lighting_rgba(
    base_rgba: &[f32],
    heights: &[f32],
    w: usize,
    h: usize,
    settings: ImpastoGlobalSettings,
) -> Vec<[f32; 4]> {
    let s = settings.sanitized();
    let factors = compute_lighting_map(heights, w, h, s);
    let mut out = vec![[0.0f32; 4]; w * h];
    for i in 0..w * h {
        let off = i * 4;
        if off + 3 >= base_rgba.len() || i >= heights.len() {
            break;
        }
        let base = [
            base_rgba[off],
            base_rgba[off + 1],
            base_rgba[off + 2],
            base_rgba[off + 3],
        ];
        if base[3] <= 1e-4 || !s.enabled {
            out[i] = base;
            continue;
        }
        let (diff, spec) = factors[i];
        out[i] = [
            base[0] * diff + spec * base[3],
            base[1] * diff + spec * base[3],
            base[2] * diff + spec * base[3],
            base[3],
        ];
    }
    out
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Exposes the encoded GL_R16F texture size for diagnostics/tests.
pub const fn impasto_tile_byte_size() -> usize {
    IMPASTO_TILE_PIXELS * 2
}

#[allow(dead_code)]
pub const IMPASTO_EMPTY_RGBA_SIZE: usize = TILE_BYTE_SIZE;
