//! Layer blend-mode math shared by the CPU compositor, merge baking and
//! the GLSL Ping-Pong blend shader (renderer.rs).
//!
//! All operations follow the standard separable / non-separable blend
//! formulas (W3C Compositing and Blending). The Soft Light formula matches
//! the v0.4 design document's GLSL reference exactly so CPU and GPU results
//! agree within +/-1 per channel.

use crate::layer::BlendMode;

#[inline]
fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

#[inline]
fn screen(b: f32, s: f32) -> f32 {
    b + s - b * s
}

#[inline]
fn overlay_channel(b: f32, s: f32) -> f32 {
    if b < 0.5 {
        2.0 * b * s
    } else {
        1.0 - 2.0 * (1.0 - b) * (1.0 - s)
    }
}

#[inline]
fn hard_light_channel(b: f32, s: f32) -> f32 {
    if s < 0.5 {
        2.0 * b * s
    } else {
        1.0 - 2.0 * (1.0 - b) * (1.0 - s)
    }
}

#[inline]
fn soft_light_channel(b: f32, s: f32) -> f32 {
    let b = clamp01(b);
    let s = clamp01(s);
    if s < 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        b + (2.0 * s - 1.0) * (b.sqrt() - b)
    }
}

#[inline]
fn color_dodge_channel(b: f32, s: f32) -> f32 {
    if b <= 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

#[inline]
fn color_burn_channel(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        1.0
    } else if s <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

#[inline]
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

#[inline]
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn clip_color(mut c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 && l - n > 1e-8 {
        for v in c.iter_mut() {
            *v = l + ((*v - l) * l) / (l - n);
        }
    }
    if x > 1.0 && x - l > 1e-8 {
        for v in c.iter_mut() {
            *v = l + ((*v - l) * (1.0 - l)) / (x - l);
        }
    }
    c
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mn = c[0].min(c[1]).min(c[2]);
    let mx = c[0].max(c[1]).max(c[2]);
    if mx - mn <= 1e-6 || s <= 0.0 {
        return [0.0, 0.0, 0.0];
    }
    let scale = s / (mx - mn);
    [
        clamp01((c[0] - mn) * scale),
        clamp01((c[1] - mn) * scale),
        clamp01((c[2] - mn) * scale),
    ]
}

/// Separable / non-separable blend of straight-source over straight-backdrop.
pub fn blend_rgb(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    let cb = [clamp01(cb[0]), clamp01(cb[1]), clamp01(cb[2])];
    let cs = [clamp01(cs[0]), clamp01(cs[1]), clamp01(cs[2])];
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Multiply => [cb[0] * cs[0], cb[1] * cs[1], cb[2] * cs[2]],
        BlendMode::Screen => [screen(cb[0], cs[0]), screen(cb[1], cs[1]), screen(cb[2], cs[2])],
        BlendMode::Overlay => [
            overlay_channel(cb[0], cs[0]),
            overlay_channel(cb[1], cs[1]),
            overlay_channel(cb[2], cs[2]),
        ],
        BlendMode::SoftLight => [
            soft_light_channel(cb[0], cs[0]),
            soft_light_channel(cb[1], cs[1]),
            soft_light_channel(cb[2], cs[2]),
        ],
        BlendMode::HardLight => [
            hard_light_channel(cb[0], cs[0]),
            hard_light_channel(cb[1], cs[1]),
            hard_light_channel(cb[2], cs[2]),
        ],
        BlendMode::Darken => [cb[0].min(cs[0]), cb[1].min(cs[1]), cb[2].min(cs[2])],
        BlendMode::Lighten => [cb[0].max(cs[0]), cb[1].max(cs[1]), cb[2].max(cs[2])],
        BlendMode::ColorDodge => [
            color_dodge_channel(cb[0], cs[0]),
            color_dodge_channel(cb[1], cs[1]),
            color_dodge_channel(cb[2], cs[2]),
        ],
        BlendMode::ColorBurn => [
            color_burn_channel(cb[0], cs[0]),
            color_burn_channel(cb[1], cs[1]),
            color_burn_channel(cb[2], cs[2]),
        ],
        BlendMode::Difference => [
            (cb[0] - cs[0]).abs(),
            (cb[1] - cs[1]).abs(),
            (cb[2] - cs[2]).abs(),
        ],
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
    }
}

/// Porter-Duff source-over with a blend mode on premultiplied f32 RGBA
/// (channels 0.0..1.0). Mirrors the GLSL blend shader exactly:
/// unpremultiply both inputs, blend straight RGB, then re-premultiply.
#[inline]
pub fn source_over_blend(dst: &mut [f32; 4], mode: BlendMode, src: [f32; 4]) {
    let sa = src[3];
    if sa <= 1e-5 {
        return;
    }
    let da = dst[3];
    let inv_sa = if sa > 1e-5 { 1.0 / sa } else { 0.0 };
    let cs = [src[0] * inv_sa, src[1] * inv_sa, src[2] * inv_sa];
    let cb = if da > 1e-5 {
        let inv_da = 1.0 / da;
        [dst[0] * inv_da, dst[1] * inv_da, dst[2] * inv_da]
    } else {
        [0.0, 0.0, 0.0]
    };
    let blended = blend_rgb(mode, cb, cs);
    let w_backdrop = sa * (1.0 - da);
    let w_blend = sa * da;
    let inv = 1.0 - sa;
    for i in 0..3 {
        dst[i] = w_backdrop * cs[i] + w_blend * blended[i] + inv * dst[i];
    }
    dst[3] = sa + da * inv;
}
