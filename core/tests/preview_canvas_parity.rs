//! v1.0.3 FR-1034/1035: Brush Studio preview board vs main canvas parity.
//!
//! Both pipelines consume the exact same canvas-space stroke sequence, but
//! the preview board receives it through a 100% / 0-degree virtual viewport
//! while the main canvas receives it through a 150% / 37-degree viewport and
//! rasterizes across four 256x256 sparse tiles. The main canvas output is then
//! inverse-transformed and sampled back onto the preview pixel grid.

use conipainter_core::brush::StrokePoint;
use conipainter_core::brush_studio::{builtin_brushes, BrushDescriptor};
use conipainter_core::document::{Document, PAPER_WHITE};
use conipainter_core::stylus::RawStylusSample;
use conipainter_core::viewport::Viewport;
use glam::Vec2;
use std::f32::consts::{PI, TAU};

const CANVAS: u32 = 512;

fn preview_viewport() -> Viewport {
    // eff_scale = fit_scale * zoom; fit_scale = min(vw, vh) * 0.84 / 512.
    // Choosing min(vw, vh) = 512 / 0.84 gives 100% logical scale at zoom 1.
    let side = CANVAS as f32 / 0.84;
    let mut vp = Viewport::default();
    vp.set_size(side, side, CANVAS, CANVAS);
    vp.set_transform(1.0, 0.0, 0.0, CANVAS, CANVAS);
    vp.rotation = 0.0;
    vp
}

fn main_viewport() -> Viewport {
    let side = CANVAS as f32 / 0.84;
    let mut vp = Viewport::default();
    vp.set_size(side, side, CANVAS, CANVAS);
    let snapped = vp.set_transform_full(1.5, 37.0_f32.to_radians(), 0.0, 0.0, CANVAS, CANVAS);
    assert!(!snapped, "37 degrees must not snap");
    vp
}

fn builtin(uuid: &str) -> BrushDescriptor {
    builtin_brushes()
        .into_iter()
        .find(|b| b.uuid == uuid)
        .unwrap_or_else(|| panic!("missing builtin brush {uuid}"))
}

/// Canvas-space stroke samples: (x, y, pressure, tilt_rad, orientation_rad).
fn canvas_stroke_sequence() -> Vec<(f32, f32, f32, f32, f32)> {
    let mut out = Vec::new();
    let n = 36;
    for i in 0..=n {
        let t = i as f32 / n as f32;
        // S-shaped arc that visits all four 256x256 tiles around the seam.
        let x = 100.0 + 312.0 * t;
        let y = 256.0 + 140.0 * (TAU * (t - 0.25)).sin();
        let pressure = 0.25 + 0.70 * (t * PI).sin().max(0.0) + 0.05 * t;
        let tilt = 0.55 * t;
        let orientation = 0.35 + 0.9 * t;
        out.push((x, y, pressure.clamp(0.05, 1.0), tilt, orientation));
    }
    out
}

fn paint_through_viewport(
    desc: &BrushDescriptor,
    vp: &Viewport,
    color_argb: u32,
    size: f32,
    samples: &[(f32, f32, f32, f32, f32)],
) -> Document {
    let mut doc = Document::new(CANVAS, CANVAS, PAPER_WHITE);
    let m = vp.canvas_to_screen_matrix(CANVAS, CANVAS);
    let mut ts = 1000u64;
    for (idx, &(cx, cy, pressure, tilt, orientation)) in samples.iter().enumerate() {
        let screen = m.transform_point2(Vec2::new(cx, cy));
        let raw = RawStylusSample {
            screen_x: screen.x,
            screen_y: screen.y,
            pressure,
            tilt_rad: tilt,
            // Screen-space azimuth compensates for viewport rotation.
            azimuth_rad: (orientation + vp.rotation).rem_euclid(TAU),
            timestamp_ms: ts,
        };
        ts += 4;
        let t = vp.screen_to_canvas_sample(&raw);
        let p = StrokePoint {
            x: t.canvas_x,
            y: t.canvas_y,
            pressure: t.pressure,
        };
        if idx == 0 {
            doc.begin_stroke_v07(
                desc,
                size,
                1.0,
                color_argb,
                p,
                t.tilt_rad,
                t.canvas_azimuth_rad,
            )
            .unwrap();
        } else {
            doc.stroke_to_stylus(p, t.tilt_rad, t.canvas_azimuth_rad);
        }
    }
    let _ = doc.end_stroke_and_tiles();
    // Deterministic bake so wet watercolor strokes are comparable in both docs.
    let _ = doc.bake_all_watercolor();
    doc
}

/// Bilinear sample of an RGBA8 composite buffer at canvas pixel coordinates
/// (pixel centres at +0.5). Works in premultiplied space to avoid halos.
fn sample_bilinear(buf: &[u8], w: u32, h: u32, cx: f32, cy: f32) -> [f32; 4] {
    let fx = cx - 0.5;
    let fy = cy - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let fetch = |x: i32, y: i32| -> [f32; 4] {
        let xx = x.clamp(0, w as i32 - 1) as usize;
        let yy = y.clamp(0, h as i32 - 1) as usize;
        let o = (yy * w as usize + xx) * 4;
        let a = buf[o + 3] as f32 / 255.0;
        [
            (buf[o] as f32 / 255.0) * a,
            (buf[o + 1] as f32 / 255.0) * a,
            (buf[o + 2] as f32 / 255.0) * a,
            a,
        ]
    };
    let p00 = fetch(x0, y0);
    let p10 = fetch(x0 + 1, y0);
    let p01 = fetch(x0, y0 + 1);
    let p11 = fetch(x0 + 1, y0 + 1);
    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bot = p01[c] + (p11[c] - p01[c]) * tx;
        let v = top + (bot - top) * ty;
        // Convert back to straight 8-bit domain.
        out[c] = if c == 3 {
            v * 255.0
        } else if v > 0.0 && out[3] > 0.0 {
            v * 255.0
        } else {
            v * 255.0
        };
    }
    // Straight RGBA values for comparison with composite_rgba.
    let a = out[3];
    if a > 0.5 {
        let af = a / 255.0;
        [out[0] / af, out[1] / af, out[2] / af, a]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

#[test]
fn test_studio_preview_matches_main_canvas() {
    let preview_vp = preview_viewport();
    let main_vp = main_viewport();
    assert_eq!(main_vp.canvas_w, CANVAS);
    assert_eq!(main_vp.canvas_h, CANVAS);

    let cases: [(&str, &str, u32, f32); 5] = [
        ("basic-round", "builtin-ink-06", 0xFF1A1A1A, 18.0),
        ("2b-side-pencil", "builtin-sketch-04", 0xFF333333, 22.0),
        ("granular-watercolor", "builtin-wc-11", 0xCC1E88C7, 36.0),
        ("translucent-airbrush", "builtin-air-26", 0x99CC3344, 46.0),
        ("impasto-bristle", "builtin-oil-16", 0xFF8A5A22, 40.0),
    ];

    let samples = canvas_stroke_sequence();
    for (label, uuid, color, size) in cases {
        let desc = builtin(uuid);
        let preview_doc = paint_through_viewport(&desc, &preview_vp, color, size, &samples);
        let main_doc = paint_through_viewport(&desc, &main_vp, color, size, &samples);
        let preview = preview_doc.composite_rgba();
        let main = main_doc.composite_rgba();

        // The main canvas must have rasterized across all four tiles.
        for (tx, ty) in [(0i32, 0i32), (1, 0), (0, 1), (1, 1)] {
            let coord = conipainter_core::tile::TileCoord::new(tx, ty);
            let touched = main_doc.layers.iter().skip(1).any(|l| {
                l.tiles
                    .get(&coord)
                    .map(|t| t.pixels.chunks_exact(4).any(|p| p[3] > 0))
                    .unwrap_or(false)
            });
            assert!(touched, "{label}: main canvas tile {coord} untouched");
        }

        // Inverse-transform resample: preview screen pixel -> preview canvas ->
        // main screen -> main canvas -> sample main composite.
        let mut max_diff = 0i32;
        let mut worst = (0u32, 0u32, [0i32; 4]);
        for y in 0..CANVAS {
            for x in 0..CANVAS {
                let (cx, cy) = preview_vp.screen_to_canvas(
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    CANVAS,
                    CANVAS,
                );
                let main_screen = main_vp
                    .canvas_to_screen_matrix(CANVAS, CANVAS)
                    .transform_point2(Vec2::new(cx, cy));
                let (mx, my) = main_vp.screen_to_canvas(
                    main_screen.x,
                    main_screen.y,
                    CANVAS,
                    CANVAS,
                );
                let pv = sample_bilinear(&preview, CANVAS, CANVAS, cx, cy);
                let mv = sample_bilinear(&main, CANVAS, CANVAS, mx, my);
                for c in 0..4 {
                    let d = (pv[c] - mv[c]).abs().round() as i32;
                    if d > max_diff {
                        max_diff = d;
                        worst = (
                            x,
                            y,
                            [
                                pv[c].round() as i32,
                                mv[c].round() as i32,
                                0,
                                0,
                            ],
                        );
                    }
                }
            }
        }
        assert!(
            max_diff <= 2,
            "{label}: max RGBA channel diff {max_diff} at {:?} (worst {:?})",
            (worst.0, worst.1),
            worst
        );
    }
}
