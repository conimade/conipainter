use crate::document::Document;
use crate::layer::argb_to_rgba;
use crate::paper::texture_for;
use crate::stylus::{HoverCursor, PredictedOverlay};
use crate::tile::{TileCoord, TILE_SIZE, TILE_SIZE_I32};
use crate::viewport::Viewport;
use crate::willow_brush::WillowPreview;
use glow::HasContext;
use khronos_egl as egl;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Arc;

type Egl = egl::DynamicInstance<egl::EGL1_5>;

struct GpuTile {
    tex: glow::Texture,
}

struct GpuHeightTile {
    tex: glow::Texture,
    revision: u64,
}

const TILE_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uRect;
out vec2 vUv;
void main() {
    vec2 canvasPos = uRect.xy + aUnit * uRect.zw;
    vUv = aUnit;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

const TILE_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex;
uniform float uOpacity;
out vec4 outColor;
void main() {
    vec4 c = texture(uTex, vUv);
    outColor = c * uOpacity;
}
"#;

const COLOR_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uRect;
void main() {
    vec2 canvasPos = uRect.xy + aUnit * uRect.zw;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

const COLOR_FS: &str = r#"#version 300 es
precision mediump float;
uniform vec4 uColor;
out vec4 outColor;
void main() {
    outColor = vec4(uColor.rgb * uColor.a, uColor.a);
}
"#;

const CHECKER_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
void main() {
    gl_Position = vec4(aUnit * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const CHECKER_FS: &str = r#"#version 300 es
precision highp float;
uniform float uCell;
out vec4 outColor;
void main() {
    vec2 cell = floor(gl_FragCoord.xy / uCell);
    float c = mod(cell.x + cell.y, 2.0);
    vec3 dark = vec3(0.085, 0.090, 0.105);
    vec3 light = vec3(0.115, 0.122, 0.140);
    outColor = vec4(mix(dark, light, c), 1.0);
}
"#;

const BLIT_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
out vec2 vUv;
void main() {
    vUv = aUnit;
    gl_Position = vec4(aUnit * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const BLIT_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex;
out vec4 outColor;
void main() {
    outColor = texture(uTex, vUv);
}
"#;

/// FR-1001: packs a layer's impasto height tile (GL_R16F, unit 3) weighted
/// by its paint coverage (color tile unit 0 alpha * layer opacity) into the
/// screen-size total height field.
const HEIGHT_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uHeightTex;
uniform sampler2D uColorTex;
uniform float uOpacity;
out vec4 outColor;
void main() {
    float h = texture(uHeightTex, vUv).r;
    float a = clamp(texture(uColorTex, vUv).a * uOpacity, 0.0, 1.0);
    outColor = vec4(vec3(h * a), a);
}
"#;

/// FR-1001 `ImpastoLighting.frag`: 3x3 Sobel normals from the total height
/// field + Blinn-Phong diffuse/specular post-process over the final composite.
const IMPASTO_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
out vec4 fragColor;
uniform sampler2D uColorTex;
uniform sampler2D uTotalHeightTex;
uniform vec2 uTexelSize;
uniform vec3 uLightDir;
uniform float uDepthScale;
uniform float uGlossiness;
void main() {
    vec4 baseColor = texture(uColorTex, vUv);
    if (baseColor.a <= 1e-4) { fragColor = baseColor; return; }
    float tl = texture(uTotalHeightTex, vUv + vec2(-uTexelSize.x, -uTexelSize.y)).r;
    float t  = texture(uTotalHeightTex, vUv + vec2(0.0,           -uTexelSize.y)).r;
    float tr = texture(uTotalHeightTex, vUv + vec2( uTexelSize.x, -uTexelSize.y)).r;
    float l  = texture(uTotalHeightTex, vUv + vec2(-uTexelSize.x,  0.0)).r;
    float r  = texture(uTotalHeightTex, vUv + vec2( uTexelSize.x,  0.0)).r;
    float bl = texture(uTotalHeightTex, vUv + vec2(-uTexelSize.x,  uTexelSize.y)).r;
    float b  = texture(uTotalHeightTex, vUv + vec2(0.0,            uTexelSize.y)).r;
    float br = texture(uTotalHeightTex, vUv + vec2( uTexelSize.x,  uTexelSize.y)).r;
    float dX = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
    float dY = (bl + 2.0 * b + br) - (tl + 2.0 * t + tr);
    vec3 normal = normalize(vec3(-dX * uDepthScale, -dY * uDepthScale, 1.0));
    vec3 viewDir = vec3(0.0, 0.0, 1.0);
    vec3 halfVec = normalize(uLightDir + viewDir);
    float diff = clamp(dot(normal, uLightDir), 0.35, 1.15);
    float specPower = mix(8.0, 96.0, uGlossiness);
    float spec = max(pow(max(dot(normal, halfVec), 0.0), specPower) * uGlossiness * 0.65, 0.0);
    vec3 litRgb = baseColor.rgb * diff + vec3(spec) * baseColor.a;
    fragColor = vec4(litRgb, baseColor.a);
}
"#;

const BLEND_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vUv;
uniform highp sampler2D uDst;
uniform highp sampler2D uSrc;
uniform highp sampler2D uMask;
uniform int uMaskMode;
uniform float uMaskAlpha;
uniform float uLayerOpacity;
uniform int uBlendMode;
out vec4 outColor;

float lum(vec3 c) { return dot(c, vec3(0.3, 0.59, 0.11)); }
float sat(vec3 c) { return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b); }
vec3 clip_color(vec3 c) {
    float l = lum(c);
    float n = min(min(c.r, c.g), c.b);
    float x = max(max(c.r, c.g), c.b);
    if (n < 0.0 && l - n > 1e-8) {
        c = l + ((c - l) * l) / (l - n);
    }
    if (x > 1.0 && x - l > 1e-8) {
        c = l + ((c - l) * (1.0 - l)) / (x - l);
    }
    return c;
}
vec3 set_lum(vec3 c, float l) { return clip_color(c + vec3(l - lum(c))); }
vec3 set_sat(vec3 c, float s) {
    float mn = min(min(c.r, c.g), c.b);
    float mx = max(max(c.r, c.g), c.b);
    if (mx - mn <= 1e-6 || s <= 0.0) return vec3(0.0);
    float scale = s / (mx - mn);
    return clamp((c - vec3(mn)) * scale, 0.0, 1.0);
}
float overlay_ch(float b, float s) {
    return b < 0.5 ? 2.0 * b * s : 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}
float hard_light_ch(float b, float s) {
    return s < 0.5 ? 2.0 * b * s : 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}
float soft_light_ch(float b, float s) {
    if (s < 0.5) {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    return b + (2.0 * s - 1.0) * (sqrt(b) - b);
}
float color_dodge_ch(float b, float s) {
    if (b <= 0.0) return 0.0;
    if (s >= 1.0) return 1.0;
    return min(1.0, b / (1.0 - s));
}
float color_burn_ch(float b, float s) {
    if (b >= 1.0) return 1.0;
    if (s <= 0.0) return 0.0;
    return 1.0 - min(1.0, (1.0 - b) / s);
}
vec3 blend_rgb(int mode, vec3 cb, vec3 cs) {
    if (mode == 1) return cb * cs;
    if (mode == 2) return 1.0 - (1.0 - cb) * (1.0 - cs);
    if (mode == 3) return vec3(overlay_ch(cb.r, cs.r), overlay_ch(cb.g, cs.g), overlay_ch(cb.b, cs.b));
    if (mode == 4) return vec3(soft_light_ch(cb.r, cs.r), soft_light_ch(cb.g, cs.g), soft_light_ch(cb.b, cs.b));
    if (mode == 5) return vec3(hard_light_ch(cb.r, cs.r), hard_light_ch(cb.g, cs.g), hard_light_ch(cb.b, cs.b));
    if (mode == 6) return min(cb, cs);
    if (mode == 7) return max(cb, cs);
    if (mode == 8) return vec3(color_dodge_ch(cb.r, cs.r), color_dodge_ch(cb.g, cs.g), color_dodge_ch(cb.b, cs.b));
    if (mode == 9) return vec3(color_burn_ch(cb.r, cs.r), color_burn_ch(cb.g, cs.g), color_burn_ch(cb.b, cs.b));
    if (mode == 10) return abs(cb - cs);
    if (mode == 11) return set_lum(set_sat(cs, sat(cb)), lum(cb));
    if (mode == 12) return set_lum(set_sat(cb, sat(cs)), lum(cb));
    return cs;
}
void main() {
    vec4 dst = texture(uDst, vUv);
    vec4 src = texture(uSrc, vUv) * uLayerOpacity;
    // FR-1002 clipping chain: out_rgba *= base_layer.a in screen space.
    if (uMaskMode == 1) {
        src *= texture(uMask, vUv).a * uMaskAlpha;
    } else if (uMaskMode == 2) {
        src *= uMaskAlpha;
    }
    float sa = src.a;
    if (sa <= 1e-5) {
        outColor = dst;
        return;
    }
    float da = dst.a;
    vec3 cs = clamp(src.rgb / sa, 0.0, 1.0);
    vec3 cb = da > 1e-5 ? clamp(dst.rgb / da, 0.0, 1.0) : vec3(0.0);
    vec3 blended = blend_rgb(uBlendMode, cb, cs);
    vec3 rgb = sa * (1.0 - da) * cs + sa * da * blended + (1.0 - sa) * dst.rgb;
    float alpha = sa + da * (1.0 - sa);
    outColor = vec4(rgb, alpha);
}
"#;

const HOVER_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
void main() {
    gl_Position = vec4(aUnit * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const HOVER_FS: &str = r#"#version 300 es
precision highp float;
uniform vec2 uCenter;
uniform vec2 uRadii;
uniform float uAngle;
uniform float uViewH;
out vec4 outColor;
void main() {
    vec2 p = vec2(gl_FragCoord.x, uViewH - gl_FragCoord.y) - uCenter;
    float c = cos(uAngle);
    float s = sin(uAngle);
    float major = max(uRadii.x, 0.5);
    float minor = max(uRadii.y, 0.5);
    float u = dot(p, vec2(c, s)) / major;
    float v = dot(p, vec2(-s, c)) / minor;
    float f = length(vec2(u, v));
    float grad = sqrt((u / major) * (u / major) + (v / minor) * (v / minor)) / max(f, 1e-4);
    float sdf = (f - 1.0) / max(grad, 1e-4);
    if (sdf >= 0.0 && sdf < 1.0) {
        outColor = vec4(0.0, 0.0, 0.0, 1.0);
        return;
    }
    if (sdf >= -1.0 && sdf < 0.0) {
        outColor = vec4(1.0, 1.0, 1.0, 1.0);
        return;
    }
    discard;
}
"#;

// v0.6 FR-603: world-space canvas UV mapping shared by the background paper
// relief shader and the predicted-dab grain shader. R = Mat2::from_angle(-angle)
const PAPER_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uRect;
out vec2 vCanvas;
void main() {
    vec2 canvasPos = uRect.xy + aUnit * uRect.zw;
    vCanvas = canvasPos;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

// v0.6 FR-603 PaperReliefShader: micro-relief normal difference (~3%) of the
// background paper layer using the 512x512 GL_R8 height map.
const PAPER_RELIEF_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vCanvas;
uniform highp sampler2D uPaper;
uniform vec4 uColor;
uniform float uScale;
uniform float uAngleDeg;
uniform float uInvert;
uniform float uContrast;
uniform float uBrightness;
uniform float uShowRelief;
out vec4 outColor;

vec2 canvas_to_paper_uv(vec2 p) {
    float ang = radians(-uAngleDeg);
    float c = cos(ang);
    float s = sin(ang);
    vec2 r = vec2(p.x * c - p.y * s, p.x * s + p.y * c);
    return r / (512.0 * clamp(uScale, 0.25, 4.0));
}

float paper_height(vec2 p) {
    float h = texture(uPaper, canvas_to_paper_uv(p)).r;
    h = mix(h, 1.0 - h, clamp(uInvert, 0.0, 1.0));
    return clamp((h - 0.5) * uContrast + 0.5 + uBrightness, 0.0, 1.0);
}

void main() {
    float h = paper_height(vCanvas);
    float shade = 1.0;
    if (uShowRelief > 0.5) {
        float hx = paper_height(vCanvas + vec2(1.0, 0.0));
        float hy = paper_height(vCanvas + vec2(0.0, 1.0));
        shade = clamp(1.0 + 0.03 * ((h - hx) + (h - hy)), 0.85, 1.15);
    }
    outColor = vec4(uColor.rgb * uColor.a * shade, uColor.a);
}
"#;

const PRED_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uDab;
uniform float uAngle;
out vec2 vLocal;
out vec2 vCanvas;
void main() {
    vec2 local = aUnit * 2.0 - 1.0;
    vLocal = local;
    float c = cos(uAngle);
    float s = sin(uAngle);
    vec2 axis = vec2(local.x * uDab.z, local.y * uDab.w);
    vec2 canvasPos = uDab.xy + vec2(axis.x * c - axis.y * s, axis.x * s + axis.y * c);
    vCanvas = canvasPos;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

// v0.6 PaperGrainBrush.frag equivalent: physical ink threshold matching the
// CPU dab rasterizer on the predicted-stroke overlay:
//   threshold = 1 - effectiveInk
//   mask = smoothstep(threshold - 0.15, threshold + 0.15, h)
//   finalAlpha = dabAlpha * mask
const PRED_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vLocal;
in vec2 vCanvas;
uniform vec4 uColor;
uniform float uHardness;
uniform float uOpacity;
uniform highp sampler2D uPaper;
uniform float uPaperScale;
uniform float uPaperAngleDeg;
uniform float uPaperInvert;
uniform float uPaperContrast;
uniform float uPaperBrightness;
uniform float uGrainEnabled;
uniform float uGrainPenetration;
uniform float uGrainPressureWeight;
uniform float uDabPressure;
out vec4 outColor;

vec2 canvas_to_paper_uv(vec2 p) {
    float ang = radians(-uPaperAngleDeg);
    float c = cos(ang);
    float s = sin(ang);
    vec2 r = vec2(p.x * c - p.y * s, p.x * s + p.y * c);
    return r / (512.0 * clamp(uPaperScale, 0.25, 4.0));
}

void main() {
    float d = length(vLocal);
    if (d > 1.0) discard;
    float hard = clamp(uHardness, 0.0, 1.0);
    float inner = min(hard * 0.98, 0.98);
    float a = 1.0 - smoothstep(inner, 1.0, d);
    float alpha = a * uColor.a * uOpacity;
    if (uGrainEnabled > 0.5) {
        float h = texture(uPaper, canvas_to_paper_uv(vCanvas)).r;
        h = mix(h, 1.0 - h, clamp(uPaperInvert, 0.0, 1.0));
        h = clamp((h - 0.5) * uPaperContrast + 0.5 + uPaperBrightness, 0.0, 1.0);
        float p = clamp(uDabPressure, 0.0, 1.0);
        float effective = clamp(
            uGrainPenetration * mix(1.0, p, uGrainPressureWeight), 0.02, 1.0);
        float threshold = 1.0 - effective;
        float grainMask = smoothstep(threshold - 0.15, threshold + 0.15, h);
        alpha *= grainMask;
    }
    if (alpha <= 0.001) discard;
    outColor = vec4(uColor.rgb * alpha, alpha);
}
"#;

fn compile_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::Program, String> {
    unsafe {
        let vs = gl.create_shader(glow::VERTEX_SHADER)?;
        gl.shader_source(vs, vs_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            return Err(format!("vertex shader compile failed: {}", log));
        }
        let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
        gl.shader_source(fs, fs_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            return Err(format!("fragment shader compile failed: {}", log));
        }
        let program = gl.create_program()?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        let linked = gl.get_program_link_status(program);
        gl.detach_shader(program, vs);
        gl.detach_shader(program, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !linked {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("program link failed: {}", log));
        }
        Ok(program)
    }
}


// v0.7 FR-702 / v1.0.3 FR-1033 GPU InstancedDabBatcher: one
// glDrawArraysInstanced call for up to 1500 dabs per frame. The per-instance
// layout is exactly 36 bytes, aligned with the CPU dab definition:
//   0..8   center: [f32; 2]
//   8..16  radii:  [f32; 2]
//   16..20 angle:  f32 (radians, includes viewport azimuth compensation)
//   20..24 hardness: f32 [0, 1]
//   24..28 flow: f32 [0, 1]
//   28..32 color_rgba8: u32 (little-endian premultiplied RGBA8)
//   32..36 flags_grain: u32 (high 16 bits blend flags, low 16 grain penetration)
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DabInstance {
    pub center: [f32; 2],
    pub radii: [f32; 2],
    pub angle: f32,
    pub hardness: f32,
    pub flow: f32,
    pub color_rgba8: u32,
    pub flags_grain: u32,
}
pub const DAB_INSTANCE_BYTES: usize = std::mem::size_of::<DabInstance>();
const _: [(); 36] = [(); DAB_INSTANCE_BYTES];
pub const MAX_DAB_INSTANCES_PER_FRAME: usize = 1500;

/// A single-offset 36-byte instance, retained for callers/tests that build
/// instances as bytes/floats. New code should prefer `DabInstance`.
pub const DAB_INSTANCE_FLOATS: usize = 9;

impl DabInstance {
    /// Builds a predicted-overlay instance from straight RGBA8 + alpha.
    pub fn from_rgba8(
        center: [f32; 2],
        radii: [f32; 2],
        angle: f32,
        hardness: f32,
        flow: f32,
        rgba: [u8; 4],
        flags_grain: u32,
    ) -> Self {
        let a = rgba[3] as u32;
        let premul = |c: u8| -> u32 {
            ((c as u32 * a + 127) / 255).min(a)
        };
        let r = premul(rgba[0]);
        let g = premul(rgba[1]);
        let b = premul(rgba[2]);
        Self {
            center,
            radii,
            angle,
            hardness: hardness.clamp(0.0, 1.0),
            flow: flow.clamp(0.0, 1.0),
            color_rgba8: r | (g << 8) | (b << 16) | (a << 24),
            flags_grain,
        }
    }
}

const INSTANCED_DAB_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
layout(location = 1) in vec2 iCenter;
layout(location = 2) in vec2 iRadii;
layout(location = 3) in float iAngle;
layout(location = 4) in float iHardness;
layout(location = 5) in float iFlow;
layout(location = 6) in uint iColorRgba8;
layout(location = 7) in uint iFlagsGrain;
uniform mat4 uMvp;
out vec2 vLocal;
flat out vec4 vColor;
flat out float vHardness;
flat out float vFlow;
flat out uint vFlagsGrain;
void main() {
    vec2 local = aUnit * 2.0 - 1.0;
    vLocal = local;
    vHardness = clamp(iHardness, 0.0, 1.0);
    vFlow = clamp(iFlow, 0.0, 1.0);
    vFlagsGrain = iFlagsGrain;
    vec4 c = vec4(
        float(iColorRgba8 & 255u),
        float((iColorRgba8 >> 8u) & 255u),
        float((iColorRgba8 >> 16u) & 255u),
        float((iColorRgba8 >> 24u) & 255u)
    ) / 255.0;
    vColor = vec4(c.rgb, c.a);
    float cA = cos(iAngle);
    float sA = sin(iAngle);
    vec2 axis = vec2(local.x * iRadii.x, local.y * iRadii.y);
    vec2 canvasPos = iCenter + vec2(axis.x * cA - axis.y * sA, axis.x * sA + axis.y * cA);
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

const INSTANCED_DAB_FS: &str = r#"#version 300 es
precision highp float;
in vec2 vLocal;
flat in vec4 vColor;
flat in float vHardness;
flat in float vFlow;
flat in uint vFlagsGrain;
out vec4 outColor;
void main() {
    float d = length(vLocal);
    if (d >= 1.0) discard;
    float inner = min(clamp(vHardness, 0.0, 1.0) * 0.98, 0.98);
    float falloff = 1.0 - smoothstep(inner, 1.0, d);
    if (falloff <= 0.001) discard;
    float alpha = clamp(falloff * clamp(vFlow, 0.0, 1.0) * vColor.a, 0.0, 1.0);
    if (alpha <= 0.001) discard;
    outColor = vec4(vColor.rgb * alpha, alpha);
}
"#;

/// Single-DrawCall GPU instanced dab batcher. Supports both paint
/// (premultiplied ONE / ONE_MINUS_SRC_ALPHA) and eraser
/// (glBlendFunc(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA)) pipelines.
pub struct InstancedDabBatcher {
    program: glow::Program,
    vao: glow::VertexArray,
    quad_vbo: glow::Buffer,
    inst_vbo: glow::Buffer,
    inst_capacity: usize,
}

impl InstancedDabBatcher {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = compile_program(gl, INSTANCED_DAB_VS, INSTANCED_DAB_FS)?;
            let vao = gl.create_vertex_array()?;
            let quad_vbo = gl.create_buffer()?;
            let inst_vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
            let quad: [f32; 12] = [
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0,
            ];
            let qbytes = std::slice::from_raw_parts(quad.as_ptr() as *const u8, 48);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, qbytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(inst_vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &[0u8; 36], glow::DYNAMIC_DRAW);
            let stride = DAB_INSTANCE_BYTES as i32;
            // location 1: center vec2 (offset 0)
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_divisor(1, 1);
            // location 2: radii vec2 (offset 8)
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 8);
            gl.vertex_attrib_divisor(2, 1);
            // location 3: angle float (offset 16)
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 1, glow::FLOAT, false, stride, 16);
            gl.vertex_attrib_divisor(3, 1);
            // location 4: hardness float (offset 20)
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 1, glow::FLOAT, false, stride, 20);
            gl.vertex_attrib_divisor(4, 1);
            // location 5: flow float (offset 24)
            gl.enable_vertex_attrib_array(5);
            gl.vertex_attrib_pointer_f32(5, 1, glow::FLOAT, false, stride, 24);
            gl.vertex_attrib_divisor(5, 1);
            // location 6: color_rgba8 uint (offset 28)
            gl.enable_vertex_attrib_array(6);
            gl.vertex_attrib_pointer_i32(6, 1, glow::UNSIGNED_INT, stride, 28);
            gl.vertex_attrib_divisor(6, 1);
            // location 7: flags_grain uint (offset 32)
            gl.enable_vertex_attrib_array(7);
            gl.vertex_attrib_pointer_i32(7, 1, glow::UNSIGNED_INT, stride, 32);
            gl.vertex_attrib_divisor(7, 1);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(Self {
                program,
                vao,
                quad_vbo,
                inst_vbo,
                inst_capacity: 1,
            })
        }
    }

    /// Draws all instances in one glDrawArraysInstanced call, capping at the
    /// 1500 dab/frame budget. mvp is the column-major canvas-to-clip matrix.
    pub fn draw(
        &self,
        gl: &glow::Context,
        mvp: &[f32; 16],
        instances: &[DabInstance],
        is_eraser: bool,
    ) {
        let count = instances.len().min(MAX_DAB_INSTANCES_PER_FRAME);
        if count == 0 {
            return;
        }
        unsafe {
            gl.use_program(Some(self.program));
            let loc_mvp = gl.get_uniform_location(self.program, "uMvp");
            gl.uniform_matrix_4_f32_slice(loc_mvp.as_ref(), false, mvp);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.inst_vbo));
            let bytes = std::slice::from_raw_parts(
                instances.as_ptr() as *const u8,
                count * DAB_INSTANCE_BYTES,
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            gl.enable(glow::BLEND);
            if is_eraser {
                gl.blend_func(glow::ZERO, glow::ONE_MINUS_SRC_ALPHA);
            } else {
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            }
            gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, count as i32);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
    }

    pub fn destroy(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.quad_vbo);
            gl.delete_buffer(self.inst_vbo);
        }
    }
}

unsafe fn create_render_target(
    gl: &glow::Context,
    w: i32,
    h: i32,
) -> Result<(glow::Framebuffer, glow::Texture), String> {
    create_render_target_fmt(
        gl,
        w,
        h,
        glow::RGBA as i32,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
    )
}

unsafe fn create_render_target_fmt(
    gl: &glow::Context,
    w: i32,
    h: i32,
    internal_format: i32,
    format: u32,
    ty: u32,
) -> Result<(glow::Framebuffer, glow::Texture), String> {
    let tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        internal_format,
        w,
        h,
        0,
        format,
        ty,
        None,
    );
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_MIN_FILTER,
        glow::LINEAR as i32,
    );
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_MAG_FILTER,
        glow::LINEAR as i32,
    );
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_WRAP_S,
        glow::CLAMP_TO_EDGE as i32,
    );
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_WRAP_T,
        glow::CLAMP_TO_EDGE as i32,
    );
    let fbo = gl.create_framebuffer()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(
        glow::FRAMEBUFFER,
        glow::COLOR_ATTACHMENT0,
        glow::TEXTURE_2D,
        Some(tex),
        0,
    );
    let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
    if status != glow::FRAMEBUFFER_COMPLETE {
        gl.delete_framebuffer(fbo);
        gl.delete_texture(tex);
        return Err(format!("offscreen framebuffer incomplete: 0x{:x}", status));
    }
    Ok((fbo, tex))
}

/// OpenGL ES 3.2 renderer running on the dedicated Rust render thread.
/// Holds the EGL window surface created from the Kotlin SurfaceView's
/// ANativeWindow plus per-tile GPU texture cache.
pub struct Renderer {
    egl: Egl,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
    window: *mut c_void,
    gl: glow::Context,
    tile_prog: glow::Program,
    color_prog: glow::Program,
    checker_prog: glow::Program,
    blit_prog: glow::Program,
    blend_prog: glow::Program,
    hover_prog: glow::Program,
    pred_prog: glow::Program,
    paper_prog: glow::Program,
    /// FR-1001 impasto lighting post-process and height accumulation.
    impasto_prog: glow::Program,
    height_prog: glow::Program,
    /// v0.7 FR-702 single-DrawCall instanced dab batcher.
    dab_batcher: InstancedDabBatcher,
    /// v0.6 FR-601 active paper 512x512 GL_R8 height map (256 KiB VRAM).
    paper_tex: Option<glow::Texture>,
    paper_key: Option<(u32, usize)>,
    /// Offscreen composite ping-pong targets (A/B, Stage 2). All scene
    /// drawing goes into one of them so the eyedropper can glReadPixels exact
    /// on-screen colours and blend modes can read/modify the destination.
    fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    fbo_b: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    /// Isolated single-layer target used as the blend shader source.
    layer_fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    /// FR-1002 screen-space alpha copy of the current clipping base layer.
    base_fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    /// FR-1001 screen-size total impasto height field (RGBA16F).
    height_fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    /// v0.5 FR-501 ephemeral predicted-stroke FBO, cleared every frame.
    predicted_fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    front_is_b: bool,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    gpu_tiles: HashMap<(u32, TileCoord), GpuTile>,
    /// FR-1001 GL_R16F height tile cache, keyed by layer + tile coord.
    gpu_heights: HashMap<(u32, TileCoord), GpuHeightTile>,
    /// v1.0.2 FR-WL01 live Willow Leaf preview texture + last uploaded key.
    willow_preview_tex: Option<glow::Texture>,
    willow_preview_key: Option<(u64, u32, u32)>,
    surface_w: i32,
    surface_h: i32,
    pub frame_count: u64,
}

impl Renderer {
    pub fn new(window: *mut c_void, surface_w: i32, surface_h: i32) -> Result<Self, String> {
        let egl = unsafe {
            Egl::load_required().map_err(|e| format!("failed to load EGL: {}", e))?
        };
        let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
            .ok_or_else(|| "failed to get EGL display".to_string())?;
        egl.initialize(display)
            .map_err(|e| format!("eglInitialize failed: {:?}", e))?;
        egl.bind_api(egl::OPENGL_ES_API)
            .map_err(|e| format!("eglBindAPI failed: {:?}", e))?;

        let config = egl
            .choose_first_config(
                display,
                &[
                    egl::SURFACE_TYPE,
                    egl::WINDOW_BIT,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_ES3_BIT,
                    egl::RED_SIZE,
                    8,
                    egl::GREEN_SIZE,
                    8,
                    egl::BLUE_SIZE,
                    8,
                    egl::ALPHA_SIZE,
                    8,
                    egl::DEPTH_SIZE,
                    0,
                    egl::STENCIL_SIZE,
                    0,
                    egl::NONE,
                ],
            )
            .map_err(|e| format!("eglChooseConfig failed: {:?}", e))?
            .ok_or_else(|| "no EGL config with ES3 + RGBA8".to_string())?;

        let context = egl
            .create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, 3, egl::NONE],
            )
            .map_err(|e| format!("eglCreateContext failed: {:?}", e))?;
        let surface = unsafe {
            egl.create_window_surface(display, config, window as egl::NativeWindowType, None)
        }
        .map_err(|e| format!("eglCreateWindowSurface failed: {:?}", e))?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(|e| format!("eglMakeCurrent failed: {:?}", e))?;
        let _ = egl.swap_interval(display, 1);

        let gl = {
            let egl_ref = &egl;
            unsafe {
                glow::Context::from_loader_function(|symbol| {
                    egl_ref
                        .get_proc_address(symbol)
                        .map_or(std::ptr::null(), |f| f as *const c_void)
                })
            }
        };

        let result: Result<
            (
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::Program,
                glow::VertexArray,
                glow::Buffer,
                InstancedDabBatcher,
            ),
            String,
        > = (|| unsafe {
            let tile_prog = compile_program(&gl, TILE_VS, TILE_FS)?;
            let color_prog = compile_program(&gl, COLOR_VS, COLOR_FS)?;
            let checker_prog = compile_program(&gl, CHECKER_VS, CHECKER_FS)?;
            let blit_prog = compile_program(&gl, BLIT_VS, BLIT_FS)?;
            let blend_prog = compile_program(&gl, BLIT_VS, BLEND_FS)?;
            let hover_prog = compile_program(&gl, HOVER_VS, HOVER_FS)?;
            let pred_prog = compile_program(&gl, PRED_VS, PRED_FS)?;
            let paper_prog = compile_program(&gl, PAPER_VS, PAPER_RELIEF_FS)?;
            let impasto_prog = compile_program(&gl, BLIT_VS, IMPASTO_FS)?;
            let height_prog = compile_program(&gl, TILE_VS, HEIGHT_FS)?;
            let dab_batcher = InstancedDabBatcher::new(&gl)?;
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            // Unit quad as two triangles (top-left origin in UV space).
            let verts: [f32; 12] = [
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0,
            ];
            let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, 48);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            Ok((
                tile_prog,
                color_prog,
                checker_prog,
                blit_prog,
                blend_prog,
                hover_prog,
                pred_prog,
                paper_prog,
                impasto_prog,
                height_prog,
                vao,
                vbo,
                dab_batcher,
            ))
        })();

        match result {
            Ok((
                tile_prog,
                color_prog,
                checker_prog,
                blit_prog,
                blend_prog,
                hover_prog,
                pred_prog,
                paper_prog,
                impasto_prog,
                height_prog,
                vao,
                vbo,
                dab_batcher,
            )) => Ok(Self {
                egl,
                display,
                context,
                surface,
                window,
                gl,
                tile_prog,
                color_prog,
                checker_prog,
                blit_prog,
                blend_prog,
                hover_prog,
                pred_prog,
                paper_prog,
                impasto_prog,
                height_prog,
                dab_batcher,
                paper_tex: None,
                paper_key: None,
                fbo: None,
                fbo_b: None,
                layer_fbo: None,
                base_fbo: None,
                height_fbo: None,
                predicted_fbo: None,
                front_is_b: false,
                vao,
                vbo,
                gpu_tiles: HashMap::new(),
                gpu_heights: HashMap::new(),
                willow_preview_tex: None,
                willow_preview_key: None,
                surface_w,
                surface_h,
                frame_count: 0,
            }),
            Err(err) => {
                let _ = egl.make_current(display, None, None, None);
                let _ = egl.destroy_surface(display, surface);
                let _ = egl.destroy_context(display, context);
                let _ = egl.terminate(display);
                Err(err)
            }
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 {
            self.surface_w = width;
            self.surface_h = height;
        }
    }

    /// Drops all cached tile textures (next frame re-uploads visible tiles).
    pub fn clear_tile_cache(&mut self) {
        unsafe {
            for (_, tile) in self.gpu_tiles.drain() {
                self.gl.delete_texture(tile.tex);
            }
            for (_, tile) in self.gpu_heights.drain() {
                self.gl.delete_texture(tile.tex);
            }
        }
    }

    /// Frees cached textures that belonged to a deleted layer.
    pub fn remove_layer(&mut self, layer_id: u32) {
        let keys: Vec<(u32, TileCoord)> = self
            .gpu_tiles
            .keys()
            .filter(|(id, _)| *id == layer_id)
            .cloned()
            .collect();
        let hkeys: Vec<(u32, TileCoord)> = self
            .gpu_heights
            .keys()
            .filter(|(id, _)| *id == layer_id)
            .cloned()
            .collect();
        unsafe {
            for key in keys {
                if let Some(tile) = self.gpu_tiles.remove(&key) {
                    self.gl.delete_texture(tile.tex);
                }
            }
            for key in hkeys {
                if let Some(tile) = self.gpu_heights.remove(&key) {
                    self.gl.delete_texture(tile.tex);
                }
            }
        }
    }

    /// v0.6 FR-601: lazily uploads the active paper height map as a
    /// 512x512 single-channel GL_R8 texture (exactly 256 KiB VRAM) with
    /// GL_REPEAT wrapping so UV sampling is continuous across tile seams.
    fn ensure_paper_texture(&mut self, doc: &Document) -> Option<glow::Texture> {
        let tex_arc = texture_for(doc.paper.active_paper, doc.custom_paper.as_ref())?;
        let key = (
            doc.paper.active_paper.as_u32(),
            Arc::as_ptr(&tex_arc) as usize,
        );
        if self.paper_key == Some(key) {
            if let Some(tex) = self.paper_tex {
                return Some(tex);
            }
        }
        unsafe {
            let gl = &self.gl;
            let tex = match self.paper_tex {
                Some(t) => t,
                None => match gl.create_texture() {
                    Ok(t) => {
                        self.paper_tex = Some(t);
                        t
                    }
                    Err(_) => return None,
                },
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                512,
                512,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                Some(&tex_arc.pixels),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.paper_key = Some(key);
        self.paper_tex
    }

    /// (Re)creates the offscreen ping-pong + layer targets at surface size.
    fn ensure_fbo(&mut self) -> Result<(), String> {
        let w = self.surface_w.max(1);
        let h = self.surface_h.max(1);
        if let Some((_, _, fw, fh)) = self.fbo {
            if fw == w
                && fh == h
                && self.fbo_b.is_some()
                && self.layer_fbo.is_some()
                && self.predicted_fbo.is_some()
            {
                return Ok(());
            }
        }
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            for slot in [
                &mut self.fbo,
                &mut self.fbo_b,
                &mut self.layer_fbo,
                &mut self.base_fbo,
                &mut self.height_fbo,
                &mut self.predicted_fbo,
            ] {
                if let Some((fbo, tex, _, _)) = slot.take() {
                    self.gl.delete_framebuffer(fbo);
                    self.gl.delete_texture(tex);
                }
            }
            let (a_fbo, a_tex) = create_render_target(&self.gl, w, h)?;
            let (b_fbo, b_tex) = create_render_target(&self.gl, w, h)?;
            let (l_fbo, l_tex) = create_render_target(&self.gl, w, h)?;
            let (p_fbo, p_tex) = create_render_target(&self.gl, w, h)?;
            self.fbo = Some((a_fbo, a_tex, w, h));
            self.fbo_b = Some((b_fbo, b_tex, w, h));
            self.layer_fbo = Some((l_fbo, l_tex, w, h));
            self.predicted_fbo = Some((p_fbo, p_tex, w, h));
            self.base_fbo = match create_render_target(&self.gl, w, h) {
                Ok((f, t)) => Some((f, t, w, h)),
                Err(err) => {
                    log::warn!("clipping base target unavailable: {}", err);
                    None
                }
            };
            self.height_fbo = match create_render_target_fmt(
                &self.gl,
                w,
                h,
                glow::RGBA16F as i32,
                glow::RGBA,
                glow::HALF_FLOAT,
            ) {
                Ok((f, t)) => Some((f, t, w, h)),
                Err(err) => {
                    log::warn!("impasto height target unavailable: {}", err);
                    None
                }
            };
            self.front_is_b = false;
            self.gl.bind_texture(glow::TEXTURE_2D, None);
        }
        Ok(())
    }

    /// Eyedropper (FR-206): averages the 3x3 screen pixels around the given
    /// surface coordinate from the composite FBO and returns straight
    /// ARGB8888. None when the offscreen target is unavailable.
    pub fn sample_screen(&self, screen_x: f32, screen_y: f32) -> Option<u32> {
        let (fbo, _, w, h) = if self.front_is_b {
            self.fbo_b?
        } else {
            self.fbo?
        };
        if w < 3 || h < 3 {
            return None;
        }
        let px = (screen_x.floor() as i32).clamp(0, w - 1);
        let py = (screen_y.floor() as i32).clamp(0, h - 1);
        // GL origin is bottom-left; clamp the 3x3 window inside the target.
        let gx = (px - 1).clamp(0, w - 3);
        let gy = ((h - 1 - py) - 1).clamp(0, h - 3);
        let mut buf = [0u8; 3 * 3 * 4];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                gx,
                gy,
                3,
                3,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(&mut buf),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        let mut acc = [0u32; 4];
        for px in buf.chunks_exact(4) {
            acc[0] += px[0] as u32;
            acc[1] += px[1] as u32;
            acc[2] += px[2] as u32;
            acc[3] += px[3] as u32;
        }
        let n = 9u32;
        let a = acc[3] / n;
        if a == 0 {
            return None;
        }
        // Composite is premultiplied; unpremultiply to straight ARGB8888.
        let r = ((acc[0] / n) * 255 / a).min(255);
        let g = ((acc[1] / n) * 255 / a).min(255);
        let b = ((acc[2] / n) * 255 / a).min(255);
        Some((a << 24) | (r << 16) | (g << 8) | b)
    }
    pub fn render(
        &mut self,
        doc: &Document,
        viewport: &Viewport,
        dirty_tiles: &mut HashSet<(u32, TileCoord)>,
        predicted: &PredictedOverlay,
        willow_preview: Option<&WillowPreview>,
        hover: Option<HoverCursor>,
    ) -> Result<(), String> {
        if self.surface_w <= 0 || self.surface_h <= 0 {
            return Ok(());
        }
        if viewport.view_w <= 0.0 || viewport.view_h <= 0.0 {
            return Ok(());
        }
        if let Err(err) = self.ensure_fbo() {
            log::warn!("offscreen FBO unavailable, skip frame: {}", err);
            return Ok(());
        }
        let (fbo_a, tex_a) = match self.fbo {
            Some((f, t, _, _)) => (f, t),
            None => return Ok(()),
        };
        let (fbo_b, tex_b) = match self.fbo_b {
            Some((f, t, _, _)) => (f, t),
            None => return Ok(()),
        };
        let (layer_fbo, layer_tex) = match self.layer_fbo {
            Some((f, t, _, _)) => (f, t),
            None => return Ok(()),
        };
        let (pred_fbo, pred_tex) = match self.predicted_fbo {
            Some((f, t, _, _)) => (f, t),
            None => return Ok(()),
        };
        let paper_tex = self.ensure_paper_texture(doc);
        let paper_cfg = doc.paper.sanitized();
        let paper_grain = doc.brush_grain.sanitized();
        let paper_grain_on = paper_grain.grain_enabled && paper_tex.is_some();
        let sw = self.surface_w;
        let sh = self.surface_h;
        let gl = &self.gl;
        let gpu_tiles = &mut self.gpu_tiles;
        let gpu_heights = &mut self.gpu_heights;
        let willow_preview_tex = &mut self.willow_preview_tex;
        let willow_preview_key = &mut self.willow_preview_key;
        let base_target = self.base_fbo;
        let height_target = self.height_fbo;
        let impasto_cfg = doc.impasto_settings.sanitized();
        let impasto_on = impasto_cfg.enabled;
        let has_impasto = doc.layers.iter().any(|l| {
            !l.is_background && l.is_visible && l.opacity > 0.0 && !l.impasto_tiles.is_empty()
        });
        let canvas_w = doc.width;
        let canvas_h = doc.height;
        let mvp = viewport.mvp(canvas_w, canvas_h).to_cols_array();

        unsafe {
            // ---- v0.5 FR-501: ephemeral predicted-stroke FBO. Cleared and
            // overwritten every frame so predicted overshoot leaves zero residue.
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(pred_fbo));
            gl.viewport(0, 0, sw, sh);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            if !predicted.is_empty() {
                let [pr, pg, pb, pa] = argb_to_rgba(predicted.color_argb);
                let mut instances: Vec<DabInstance> = Vec::with_capacity(predicted.dabs.len());
                for dab in &predicted.dabs {
                    let major = dab.radius.max(0.1);
                    let minor = (major * dab.aspect.clamp(0.05, 1.0)).max(0.05);
                    // Keep full color alpha in color_rgba8; flow carries the
                    // per-dab opacity so the shader matches the CPU falloff.
                    instances.push(DabInstance::from_rgba8(
                        [dab.x, dab.y],
                        [major, minor],
                        dab.angle_rad,
                        dab.hardness,
                        dab.opacity.clamp(0.0, 1.0),
                        [pr, pg, pb, pa],
                        0,
                    ));
                }
                self.dab_batcher.draw(gl, &mvp, &instances, false);
                gl.disable(glow::BLEND);
            }

            // ---- Stage 1: viewport backdrop + paper into composite A
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo_a));
            gl.viewport(0, 0, sw, sh);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0.07, 0.075, 0.09, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(self.vao));

            gl.use_program(Some(self.checker_prog));
            let loc_cell = gl.get_uniform_location(self.checker_prog, "uCell");
            gl.uniform_1_f32(loc_cell.as_ref(), 28.0);
            gl.draw_arrays(glow::TRIANGLES, 0, 6);

            gl.use_program(Some(self.color_prog));
            let loc_c_mvp = gl.get_uniform_location(self.color_prog, "uMvp");
            let loc_c_rect = gl.get_uniform_location(self.color_prog, "uRect");
            let loc_c_color = gl.get_uniform_location(self.color_prog, "uColor");
            gl.uniform_matrix_4_f32_slice(loc_c_mvp.as_ref(), false, &mvp);

            let border = 6.0_f32;
            gl.uniform_4_f32(
                loc_c_rect.as_ref(),
                -border,
                -border,
                canvas_w as f32 + border * 2.0,
                canvas_h as f32 + border * 2.0,
            );
            gl.uniform_4_f32(loc_c_color.as_ref(), 0.36, 0.38, 0.44, 0.9);
            gl.draw_arrays(glow::TRIANGLES, 0, 6);

            if let Some(bg) = doc.layers.iter().find(|l| l.is_background) {
                if bg.is_visible && bg.opacity > 0.0 {
                    let [r, g, b, a] = argb_to_rgba(bg.solid_color);
                    let bg_alpha = (a as f32 / 255.0) * bg.opacity;
                    if let Some(pt) = paper_tex {
                        // v0.6 FR-603 PaperReliefShader background paper layer.
                        gl.use_program(Some(self.paper_prog));
                        let loc_pp_mvp = gl.get_uniform_location(self.paper_prog, "uMvp");
                        let loc_pp_rect = gl.get_uniform_location(self.paper_prog, "uRect");
                        let loc_pp_color = gl.get_uniform_location(self.paper_prog, "uColor");
                        let loc_pp_paper = gl.get_uniform_location(self.paper_prog, "uPaper");
                        let loc_pp_scale = gl.get_uniform_location(self.paper_prog, "uScale");
                        let loc_pp_angle = gl.get_uniform_location(self.paper_prog, "uAngleDeg");
                        let loc_pp_invert = gl.get_uniform_location(self.paper_prog, "uInvert");
                        let loc_pp_contrast =
                            gl.get_uniform_location(self.paper_prog, "uContrast");
                        let loc_pp_bright =
                            gl.get_uniform_location(self.paper_prog, "uBrightness");
                        let loc_pp_relief =
                            gl.get_uniform_location(self.paper_prog, "uShowRelief");
                        gl.uniform_matrix_4_f32_slice(loc_pp_mvp.as_ref(), false, &mvp);
                        gl.uniform_4_f32(
                            loc_pp_rect.as_ref(),
                            0.0,
                            0.0,
                            canvas_w as f32,
                            canvas_h as f32,
                        );
                        gl.uniform_4_f32(
                            loc_pp_color.as_ref(),
                            r as f32 / 255.0,
                            g as f32 / 255.0,
                            b as f32 / 255.0,
                            bg_alpha,
                        );
                        gl.uniform_1_i32(loc_pp_paper.as_ref(), 1);
                        gl.uniform_1_f32(loc_pp_scale.as_ref(), paper_cfg.scale);
                        gl.uniform_1_f32(loc_pp_angle.as_ref(), paper_cfg.angle_deg);
                        gl.uniform_1_f32(
                            loc_pp_invert.as_ref(),
                            if paper_cfg.invert { 1.0 } else { 0.0 },
                        );
                        gl.uniform_1_f32(loc_pp_contrast.as_ref(), paper_cfg.contrast);
                        gl.uniform_1_f32(loc_pp_bright.as_ref(), paper_cfg.brightness);
                        gl.uniform_1_f32(
                            loc_pp_relief.as_ref(),
                            if paper_cfg.show_paper_relief { 1.0 } else { 0.0 },
                        );
                        gl.active_texture(glow::TEXTURE1);
                        gl.bind_texture(glow::TEXTURE_2D, Some(pt));
                        gl.draw_arrays(glow::TRIANGLES, 0, 6);
                        gl.bind_texture(glow::TEXTURE_2D, None);
                        gl.active_texture(glow::TEXTURE0);
                        gl.use_program(Some(self.color_prog));
                    } else {
                        gl.use_program(Some(self.color_prog));
                        gl.uniform_4_f32(
                            loc_c_rect.as_ref(),
                            0.0,
                            0.0,
                            canvas_w as f32,
                            canvas_h as f32,
                        );
                        gl.uniform_4_f32(
                            loc_c_color.as_ref(),
                            r as f32 / 255.0,
                            g as f32 / 255.0,
                            b as f32 / 255.0,
                            bg_alpha,
                        );
                        gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    }
                }
            }

            // ---- Stage 2: per-layer FBO -> GLSL blend Ping-Pong
            let mut front_is_b = false;
            let mut base_mask_layer: Option<u32> = None;
            if impasto_on && has_impasto {
                if let Some((hfbo, _, _, _)) = height_target {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(hfbo));
                    gl.viewport(0, 0, sw, sh);
                    gl.disable(glow::BLEND);
                    gl.clear_color(0.0, 0.0, 0.0, 0.0);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
            }
            for (idx, layer) in doc.layers.iter().enumerate() {
                if layer.is_background || !layer.is_visible || layer.opacity <= 0.0 {
                    continue;
                }
                // FR-1002: clipped layers lock to their base layer alpha and
                // hide with the base when it is hidden or transparent.
                let mut clip_mask_mode: i32 = 0;
                let mut clip_mask_alpha: f32 = 1.0;
                let mut clip_mask_tex: Option<glow::Texture> = None;
                if layer.is_clipped {
                    let mut bi = idx;
                    while bi > 0 && doc.layers[bi].is_clipped {
                        bi -= 1;
                    }
                    if doc.layers[bi].is_clipped {
                        continue;
                    }
                    let base = &doc.layers[bi];
                    if !base.is_visible || base.opacity <= 0.0 {
                        continue;
                    }
                    if base.is_background {
                        let ba = argb_to_rgba(base.solid_color)[3] as f32 / 255.0
                            * base.opacity.clamp(0.0, 1.0);
                        if ba <= 0.0 {
                            continue;
                        }
                        clip_mask_mode = 2;
                        clip_mask_alpha = ba;
                    } else if base_mask_layer == Some(base.id) && base_target.is_some() {
                        clip_mask_mode = 1;
                        clip_mask_alpha = base.opacity.clamp(0.0, 1.0);
                        clip_mask_tex = base_target.map(|(_, t, _, _)| t);
                    } else {
                        continue;
                    }
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(layer_fbo));
                gl.viewport(0, 0, sw, sh);
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                gl.active_texture(glow::TEXTURE0);
                gl.use_program(Some(self.tile_prog));
                let loc_t_mvp = gl.get_uniform_location(self.tile_prog, "uMvp");
                let loc_t_rect = gl.get_uniform_location(self.tile_prog, "uRect");
                let loc_t_opacity = gl.get_uniform_location(self.tile_prog, "uOpacity");
                let loc_t_tex = gl.get_uniform_location(self.tile_prog, "uTex");
                gl.uniform_matrix_4_f32_slice(loc_t_mvp.as_ref(), false, &mvp);
                gl.uniform_1_i32(loc_t_tex.as_ref(), 0);
                gl.uniform_1_f32(loc_t_opacity.as_ref(), 1.0);

                for (coord, arc) in &layer.tiles {
                    let x = coord.x as f32 * TILE_SIZE_I32 as f32;
                    let y = coord.y as f32 * TILE_SIZE_I32 as f32;
                    if !viewport.canvas_rect_visible(
                        x,
                        y,
                        TILE_SIZE as f32,
                        TILE_SIZE as f32,
                        canvas_w,
                        canvas_h,
                    ) {
                        continue;
                    }
                    let key = (layer.id, *coord);
                    let existing = gpu_tiles.get(&key).map(|t| t.tex);
                    let tex = match existing {
                        Some(tex) => {
                            if dirty_tiles.remove(&key) {
                                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                                gl.tex_sub_image_2d(
                                    glow::TEXTURE_2D,
                                    0,
                                    0,
                                    0,
                                    TILE_SIZE as i32,
                                    TILE_SIZE as i32,
                                    glow::RGBA,
                                    glow::UNSIGNED_BYTE,
                                    glow::PixelUnpackData::Slice(&arc.pixels[..]),
                                );
                            }
                            tex
                        }
                        None => {
                            let tex = gl.create_texture()?;
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MIN_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MAG_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_S,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_T,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.tex_image_2d(
                                glow::TEXTURE_2D,
                                0,
                                glow::RGBA as i32,
                                TILE_SIZE as i32,
                                TILE_SIZE as i32,
                                0,
                                glow::RGBA,
                                glow::UNSIGNED_BYTE,
                                Some(&arc.pixels[..]),
                            );
                            dirty_tiles.remove(&key);
                            gpu_tiles.insert(key, GpuTile { tex });
                            tex
                        }
                    };

                    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                    gl.uniform_4_f32(
                        loc_t_rect.as_ref(),
                        x,
                        y,
                        TILE_SIZE as f32,
                        TILE_SIZE as f32,
                    );
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                }

                // FR-1001: accumulate this layer's GL_R16F height tiles
                // into the screen-size total height field.
                if impasto_on && has_impasto && !layer.impasto_tiles.is_empty() {
                    if let Some((hfbo, _, _, _)) = height_target {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(hfbo));
                        gl.viewport(0, 0, sw, sh);
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                        gl.use_program(Some(self.height_prog));
                        let loc_h_mvp = gl.get_uniform_location(self.height_prog, "uMvp");
                        let loc_h_rect = gl.get_uniform_location(self.height_prog, "uRect");
                        let loc_h_tex = gl.get_uniform_location(self.height_prog, "uHeightTex");
                        let loc_h_col = gl.get_uniform_location(self.height_prog, "uColorTex");
                        let loc_h_op = gl.get_uniform_location(self.height_prog, "uOpacity");
                        gl.uniform_matrix_4_f32_slice(loc_h_mvp.as_ref(), false, &mvp);
                        gl.uniform_1_i32(loc_h_tex.as_ref(), 3);
                        gl.uniform_1_i32(loc_h_col.as_ref(), 0);
                        gl.uniform_1_f32(loc_h_op.as_ref(), layer.opacity);
                        for (coord, h_arc) in &layer.impasto_tiles {
                            let x = coord.x as f32 * TILE_SIZE_I32 as f32;
                            let y = coord.y as f32 * TILE_SIZE_I32 as f32;
                            if !viewport.canvas_rect_visible(
                                x,
                                y,
                                TILE_SIZE as f32,
                                TILE_SIZE as f32,
                                canvas_w,
                                canvas_h,
                            ) {
                                continue;
                            }
                            let ckey = (layer.id, *coord);
                            let Some(color_tex) = gpu_tiles.get(&ckey).map(|g| g.tex) else {
                                continue;
                            };
                            let existing = gpu_heights
                                .get(&ckey)
                                .filter(|g| g.revision == h_arc.revision)
                                .map(|g| g.tex);
                            let htex = match existing {
                                Some(tex) => tex,
                                None => {
                                    let tex = gl.create_texture()?;
                                    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                                    gl.tex_parameter_i32(
                                        glow::TEXTURE_2D,
                                        glow::TEXTURE_MIN_FILTER,
                                        glow::LINEAR as i32,
                                    );
                                    gl.tex_parameter_i32(
                                        glow::TEXTURE_2D,
                                        glow::TEXTURE_MAG_FILTER,
                                        glow::LINEAR as i32,
                                    );
                                    gl.tex_parameter_i32(
                                        glow::TEXTURE_2D,
                                        glow::TEXTURE_WRAP_S,
                                        glow::CLAMP_TO_EDGE as i32,
                                    );
                                    gl.tex_parameter_i32(
                                        glow::TEXTURE_2D,
                                        glow::TEXTURE_WRAP_T,
                                        glow::CLAMP_TO_EDGE as i32,
                                    );
                                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                                    let hbytes = std::slice::from_raw_parts(
                                        h_arc.heights.as_ptr() as *const u8,
                                        h_arc.heights.len() * 4,
                                    );
                                    gl.tex_image_2d(
                                        glow::TEXTURE_2D,
                                        0,
                                        glow::R16F as i32,
                                        TILE_SIZE as i32,
                                        TILE_SIZE as i32,
                                        0,
                                        glow::RED,
                                        glow::FLOAT,
                                        Some(hbytes),
                                    );
                                    if let Some(old) = gpu_heights.insert(
                                        ckey,
                                        GpuHeightTile {
                                            tex,
                                            revision: h_arc.revision,
                                        },
                                    ) {
                                        gl.delete_texture(old.tex);
                                    }
                                    tex
                                }
                            };
                            gl.active_texture(glow::TEXTURE3);
                            gl.bind_texture(glow::TEXTURE_2D, Some(htex));
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(color_tex));
                            gl.uniform_4_f32(
                                loc_h_rect.as_ref(),
                                x,
                                y,
                                TILE_SIZE as f32,
                                TILE_SIZE as f32,
                            );
                            gl.draw_arrays(glow::TRIANGLES, 0, 6);
                        }
                        gl.active_texture(glow::TEXTURE3);
                        gl.bind_texture(glow::TEXTURE_2D, None);
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, None);
                    }
                }

                // FR-1002: snapshot a base layer's alpha for clipped children.
                if !layer.is_clipped {
                    let next_clipped = doc
                        .layers
                        .get(idx + 1)
                        .map(|l| l.is_clipped)
                        .unwrap_or(false);
                    if next_clipped {
                        if let Some((bfbo, _, _, _)) = base_target {
                            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(bfbo));
                            gl.viewport(0, 0, sw, sh);
                            gl.disable(glow::BLEND);
                            gl.use_program(Some(self.blit_prog));
                            let loc_cp = gl.get_uniform_location(self.blit_prog, "uTex");
                            gl.uniform_1_i32(loc_cp.as_ref(), 0);
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(layer_tex));
                            gl.draw_arrays(glow::TRIANGLES, 0, 6);
                            base_mask_layer = Some(layer.id);
                        } else {
                            base_mask_layer = None;
                        }
                    } else {
                        base_mask_layer = None;
                    }
                }

                // Blend this layer over the running composite into the other
                // ping-pong target, using the same formula as blend.rs.
                // front_is_b selects where the running composite currently
                // lives: read that texture as uDst and write the other one.
                let (dst_fbo, src_tex) = if front_is_b {
                    (fbo_a, tex_b)
                } else {
                    (fbo_b, tex_a)
                };
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst_fbo));
                gl.viewport(0, 0, sw, sh);
                gl.disable(glow::BLEND);
                gl.use_program(Some(self.blend_prog));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
                let loc_b_dst = gl.get_uniform_location(self.blend_prog, "uDst");
                gl.uniform_1_i32(loc_b_dst.as_ref(), 0);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(layer_tex));
                let loc_b_src = gl.get_uniform_location(self.blend_prog, "uSrc");
                gl.uniform_1_i32(loc_b_src.as_ref(), 1);
                let loc_b_mask = gl.get_uniform_location(self.blend_prog, "uMask");
                gl.uniform_1_i32(loc_b_mask.as_ref(), 2);
                let loc_b_mask_mode = gl.get_uniform_location(self.blend_prog, "uMaskMode");
                gl.uniform_1_i32(loc_b_mask_mode.as_ref(), clip_mask_mode);
                let loc_b_mask_alpha = gl.get_uniform_location(self.blend_prog, "uMaskAlpha");
                gl.uniform_1_f32(loc_b_mask_alpha.as_ref(), clip_mask_alpha);
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(
                    glow::TEXTURE_2D,
                    if clip_mask_mode == 1 { clip_mask_tex } else { None },
                );
                let loc_b_op = gl.get_uniform_location(self.blend_prog, "uLayerOpacity");
                gl.uniform_1_f32(loc_b_op.as_ref(), layer.opacity);
                let loc_b_mode = gl.get_uniform_location(self.blend_prog, "uBlendMode");
                gl.uniform_1_i32(loc_b_mode.as_ref(), layer.blend_mode.as_u32() as i32);
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.active_texture(glow::TEXTURE0);
                front_is_b = !front_is_b;
            }
            self.front_is_b = front_is_b;

            // ---- Stage 3: impasto lighting post-process or plain blit to
            // the window surface.
            let front_tex = if front_is_b { tex_b } else { tex_a };
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, sw, sh);
            gl.disable(glow::BLEND);
            let loc_blit = gl.get_uniform_location(self.blit_prog, "uTex");
            let height_tex = if impasto_on && has_impasto {
                height_target.map(|(_, t, _, _)| t)
            } else {
                None
            };
            if let Some(h_tex) = height_tex {
                gl.use_program(Some(self.impasto_prog));
                let loc_i_color = gl.get_uniform_location(self.impasto_prog, "uColorTex");
                let loc_i_height = gl.get_uniform_location(self.impasto_prog, "uTotalHeightTex");
                let loc_i_texel = gl.get_uniform_location(self.impasto_prog, "uTexelSize");
                let loc_i_light = gl.get_uniform_location(self.impasto_prog, "uLightDir");
                let loc_i_depth = gl.get_uniform_location(self.impasto_prog, "uDepthScale");
                let loc_i_gloss = gl.get_uniform_location(self.impasto_prog, "uGlossiness");
                gl.uniform_1_i32(loc_i_color.as_ref(), 0);
                gl.uniform_1_i32(loc_i_height.as_ref(), 1);
                gl.uniform_2_f32(
                    loc_i_texel.as_ref(),
                    1.0 / sw as f32,
                    1.0 / sh as f32,
                );
                let ld = impasto_cfg.light_dir();
                gl.uniform_3_f32(loc_i_light.as_ref(), ld[0], ld[1], ld[2]);
                gl.uniform_1_f32(loc_i_depth.as_ref(), impasto_cfg.depth_scale);
                gl.uniform_1_f32(loc_i_gloss.as_ref(), impasto_cfg.glossiness);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(front_tex));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(h_tex));
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.active_texture(glow::TEXTURE0);
            } else {
                gl.use_program(Some(self.blit_prog));
                gl.uniform_1_i32(loc_blit.as_ref(), 0);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(front_tex));
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
            }

            // ---- v1.0.2 FR-WL01: live closed-polygon Willow preview overlay
            if let Some(preview) = willow_preview {
                if preview.tex_width > 0
                    && preview.tex_height > 0
                    && preview.canvas_w > 0.0
                    && preview.canvas_h > 0.0
                    && !preview.pixels.is_empty()
                {
                    let key = (preview.revision, preview.tex_width, preview.tex_height);
                    let mut uploaded = *willow_preview_key == Some(key);
                    if !uploaded {
                        let tex = match *willow_preview_tex {
                            Some(t) => Some(t),
                            None => match gl.create_texture() {
                                Ok(t) => {
                                    *willow_preview_tex = Some(t);
                                    Some(t)
                                }
                                Err(_) => None,
                            },
                        };
                        if let Some(tex) = tex {
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MIN_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MAG_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_S,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_T,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                            gl.tex_image_2d(
                                glow::TEXTURE_2D,
                                0,
                                glow::RGBA as i32,
                                preview.tex_width as i32,
                                preview.tex_height as i32,
                                0,
                                glow::RGBA,
                                glow::UNSIGNED_BYTE,
                                Some(&preview.pixels),
                            );
                            *willow_preview_key = Some(key);
                            uploaded = true;
                        }
                    }
                    if uploaded {
                        if let Some(tex) = *willow_preview_tex {
                            gl.enable(glow::BLEND);
                            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                            gl.use_program(Some(self.tile_prog));
                            let loc_p_mvp = gl.get_uniform_location(self.tile_prog, "uMvp");
                            let loc_p_rect = gl.get_uniform_location(self.tile_prog, "uRect");
                            let loc_p_op = gl.get_uniform_location(self.tile_prog, "uOpacity");
                            let loc_p_tex = gl.get_uniform_location(self.tile_prog, "uTex");
                            gl.uniform_matrix_4_f32_slice(loc_p_mvp.as_ref(), false, &mvp);
                            gl.uniform_4_f32(
                                loc_p_rect.as_ref(),
                                preview.canvas_x,
                                preview.canvas_y,
                                preview.canvas_w,
                                preview.canvas_h,
                            );
                            gl.uniform_1_f32(loc_p_op.as_ref(), 1.0);
                            gl.uniform_1_i32(loc_p_tex.as_ref(), 0);
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            gl.draw_arrays(glow::TRIANGLES, 0, 6);
                        }
                    }
                }
            }

            // ---- v0.5 FR-501: overlay predicted dabs on top of the composite
            if !predicted.is_empty() {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                gl.use_program(Some(self.blit_prog));
                gl.uniform_1_i32(loc_blit.as_ref(), 0);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(pred_tex));
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
            }

            // ---- v0.5 FR-504: GPU hover cursor (1px dual-color tip outline)
            // drawn after Stage 3 composite, in 1:1 screen pixels.
            if let Some(cursor) = hover {
                gl.disable(glow::BLEND);
                gl.use_program(Some(self.hover_prog));
                let loc_h_center = gl.get_uniform_location(self.hover_prog, "uCenter");
                let loc_h_radii = gl.get_uniform_location(self.hover_prog, "uRadii");
                let loc_h_angle = gl.get_uniform_location(self.hover_prog, "uAngle");
                let loc_h_h = gl.get_uniform_location(self.hover_prog, "uViewH");
                let major = cursor.radius_px.max(0.5);
                let minor = (major * cursor.aspect.clamp(0.05, 1.0)).max(0.5);
                gl.uniform_2_f32(loc_h_center.as_ref(), cursor.screen_x, cursor.screen_y);
                gl.uniform_2_f32(loc_h_radii.as_ref(), major, minor);
                gl.uniform_1_f32(loc_h_angle.as_ref(), cursor.angle_rad);
                gl.uniform_1_f32(loc_h_h.as_ref(), sh as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
            }
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);

            // ---- Present to the window surface (vsync via swap)
            self.egl
                .swap_buffers(self.display, self.surface)
                .map_err(|e| format!("eglSwapBuffers failed: {:?}", e))?;
            self.frame_count = self.frame_count.wrapping_add(1);
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            self.clear_tile_cache();
            let gl = &self.gl;
            for slot in [
                &mut self.fbo,
                &mut self.fbo_b,
                &mut self.layer_fbo,
                &mut self.base_fbo,
                &mut self.height_fbo,
                &mut self.predicted_fbo,
            ] {
                if let Some((fbo, tex, _, _)) = slot.take() {
                    gl.delete_framebuffer(fbo);
                    gl.delete_texture(tex);
                }
            }
            if let Some(tex) = self.paper_tex.take() {
                gl.delete_texture(tex);
            }
            if let Some(tex) = self.willow_preview_tex.take() {
                gl.delete_texture(tex);
            }
            self.dab_batcher.destroy(gl);
            gl.delete_program(self.paper_prog);
            gl.delete_program(self.hover_prog);
            gl.delete_program(self.pred_prog);
            gl.delete_program(self.blend_prog);
            gl.delete_program(self.blit_prog);
            gl.delete_program(self.tile_prog);
            gl.delete_program(self.color_prog);
            gl.delete_program(self.checker_prog);
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            let _ = self.egl.make_current(self.display, None, None, None);
            let _ = self.egl.destroy_surface(self.display, self.surface);
            let _ = self.egl.destroy_context(self.display, self.context);
            let _ = self.egl.terminate(self.display);
            let _ = self.egl.release_thread();
            if !self.window.is_null() {
                ndk_sys::ANativeWindow_release(self.window as *mut _);
            }
        }
    }
}
