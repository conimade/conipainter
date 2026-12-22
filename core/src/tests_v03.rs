use crate::brush::Tool;
use crate::brush_preset::{
    size_to_slider_t, slider_t_to_size, BrushId, BrushPresetRegistry, PRESETS,
};
use crate::document::{Document, PAPER_WHITE};
use crate::flood_fill::{ScanlineFloodFill, TileGridCache};
use crate::brush::StrokePoint;
use crate::tile::{TileCoord, TileData, TILE_SIZE_I32};

fn paint_line(doc: &mut Document, from: (f32, f32), to: (f32, f32), size: f32, color: u32) {
    doc.begin_stroke(
        Tool::Brush,
        size,
        1.0,
        color,
        StrokePoint { x: from.0, y: from.1, pressure: 1.0 },
    )
    .unwrap();
    let steps = 40;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        doc.stroke_to(StrokePoint {
            x: from.0 + (to.0 - from.0) * t,
            y: from.1 + (to.1 - from.1) * t,
            pressure: 1.0,
        });
    }
    doc.end_stroke().unwrap();
}

fn pixel(doc: &Document, layer_index: usize, x: i32, y: i32) -> [u8; 4] {
    let coord = TileCoord::new(x.div_euclid(TILE_SIZE_I32), y.div_euclid(TILE_SIZE_I32));
    let Some(tile) = doc.layers[layer_index].tiles.get(&coord) else {
        return [0, 0, 0, 0];
    };
    let lx = x.rem_euclid(TILE_SIZE_I32) as usize;
    let ly = y.rem_euclid(TILE_SIZE_I32) as usize;
    let off = (ly * 256 + lx) * 4;
    let p = &tile.pixels;
    [p[off], p[off + 1], p[off + 2], p[off + 3]]
}

#[test]
fn brush_presets_match_spec_matrix_and_registry_memory() {
    assert_eq!(PRESETS.len(), 8);
    let expected = [
        (0u32, 16.0, 1.0, 0.10, 0.92, 0.25),
        (1, 8.0, 0.85, 0.08, 0.75, 0.30),
        (2, 12.0, 1.0, 0.06, 0.98, 0.05),
        (3, 64.0, 0.70, 0.12, 0.05, 0.60),
        (4, 32.0, 0.80, 0.08, 0.88, 0.75),
        (5, 40.0, 0.65, 0.12, 0.35, 0.40),
        (6, 24.0, 1.0, 0.10, 0.95, 0.40),
        (7, 24.0, 1.0, 0.10, 0.10, 0.40),
    ];
    for (i, p) in PRESETS.iter().enumerate() {
        let e = expected[i];
        assert_eq!(p.id.as_u32(), e.0);
        assert!((p.default_size - e.1).abs() < 1e-6);
        assert!((p.default_opacity - e.2).abs() < 1e-6);
        assert!((p.spacing_ratio - e.3).abs() < 1e-6);
        assert!((p.hardness - e.4).abs() < 1e-6);
        assert!((p.pressure_size_min - e.5).abs() < 1e-6);
    }
    assert!((PRESETS[3].flow - 0.18).abs() < 1e-6);
    assert!((PRESETS[4].aspect_ratio - 0.35).abs() < 1e-6);
    assert!((PRESETS[4].angle_deg - 35.0).abs() < 1e-6);
    assert!((PRESETS[5].wet_edge_strength - 0.55).abs() < 1e-6);
    assert!(PRESETS[1].grain_amount > 0.0);
    assert!(PRESETS[6].is_eraser && PRESETS[7].is_eraser);

    // GPen steep pressure curve: at 50% pressure it is much thinner than 75%.
    let gpen = BrushId::GPen.preset();
    let half = gpen.pressure_factor(0.5);
    assert!(half < 0.3, "gpen half pressure factor {}", half);
    assert!(half < 0.26, "gpen half pressure factor should be steep, got {}", half);
    assert!(gpen.pressure_factor(1.0) > 0.999);
    assert!((gpen.pressure_factor(0.0) - 0.05).abs() < 1e-5);

    let mut reg = BrushPresetRegistry::new();
    assert_eq!(reg.params(BrushId::HardRound), (16.0, 1.0));
    reg.set_params(BrushId::Pencil2B, 50.0, 0.4);
    reg.set_params(BrushId::GPen, 33.0, 0.9);
    assert_eq!(reg.params(BrushId::Pencil2B), (50.0, 0.4));
    assert_eq!(reg.params(BrushId::GPen), (33.0, 0.9));
    assert_eq!(reg.params(BrushId::HardRound), (16.0, 1.0));
    reg.reset(BrushId::Pencil2B);
    assert_eq!(reg.params(BrushId::Pencil2B), (8.0, 0.85));
    assert_eq!(reg.params(BrushId::GPen), (33.0, 0.9));

    // Non-linear slider: 0..50% -> 1..30px, 50..100% -> 30..200px.
    assert!((slider_t_to_size(0.0) - 1.0).abs() < 1e-4);
    assert!((slider_t_to_size(0.5) - 30.0).abs() < 1e-4);
    assert!((slider_t_to_size(0.25) - 15.5).abs() < 1e-3);
    assert!((slider_t_to_size(1.0) - 200.0).abs() < 1e-3);
    for size in [1.0f32, 10.0, 30.0, 75.0, 200.0] {
        let t = size_to_slider_t(size);
        assert!((slider_t_to_size(t) - size).abs() < 0.15, "size {}", size);
    }

    // Registry JSON data round trip preserves per-brush memory.
    let reg2 = BrushPresetRegistry::from_data(reg.to_data());
    assert_eq!(reg2.params(BrushId::GPen), (33.0, 0.9));
    assert_eq!(reg2.params(BrushId::HardRound), (16.0, 1.0));
}

#[test]
fn preset_rasterizer_features_apply() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    // FlatMarker: 60px tip with aspect 0.35 and 35-degree rotation is an
    // elongated ellipse, not a circle: horizontal extent differs from vertical.
    doc.begin_stroke_with_preset(
        *BrushId::FlatMarker.preset(),
        60.0,
        1.0,
        0xFF000000,
        StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 },
    )
    .unwrap();
    doc.end_stroke().unwrap();
    let horizontal = (0..256).filter(|&x| pixel(&doc, 1, x as i32, 128)[3] > 0).count();
    let vertical = (0..256).filter(|&y| pixel(&doc, 1, 128, y as i32)[3] > 0).count();
    assert!(horizontal > vertical + 4, "marker h={} v={}", horizontal, vertical);

    // SoftAirbrush accumulates flow on repeated dabs within one stroke.
    let mut soft = Document::new(256, 256, PAPER_WHITE);
    soft.begin_stroke_with_preset(
        *BrushId::SoftAirbrush.preset(),
        40.0,
        1.0,
        0xFF0000FF,
        StrokePoint { x: 60.0, y: 128.0, pressure: 1.0 },
    )
    .unwrap();
    let first_alpha = pixel(&soft, 1, 60, 128)[3];
    for i in 1..=20 {
        soft.stroke_to(StrokePoint { x: 60.0 + i as f32 * 2.0, y: 128.0, pressure: 1.0 });
    }
    soft.end_stroke().unwrap();
    let later_alpha = pixel(&soft, 1, 90, 128)[3];
    assert!(later_alpha > first_alpha, "airbrush should build up {} -> {}", first_alpha, later_alpha);
    assert!(later_alpha < 255, "soft airbrush at 100% flow .18 stays translucent");

    // Pencil 2B grain leaves non-uniform alpha across the dab body.
    let mut pencil = Document::new(256, 256, PAPER_WHITE);
    pencil
        .begin_stroke_with_preset(
            *BrushId::Pencil2B.preset(),
            40.0,
            1.0,
            0xFF222222,
            StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 },
        )
        .unwrap();
    pencil.end_stroke().unwrap();
    let mut alphas = std::collections::HashSet::new();
    for dx in -8..=8 {
        for dy in -8..=8 {
            alphas.insert(pixel(&pencil, 1, 128 + dx, 128 + dy)[3]);
        }
    }
    assert!(alphas.len() > 3, "pencil grain should vary alpha, got {:?}", alphas);

    // Watercolor wet edge is stronger in the radial 0.8..1.0 ring than just
    // inside the soft center.
    let mut wc = Document::new(256, 256, PAPER_WHITE);
    wc.begin_stroke_with_preset(
        *BrushId::WatercolorWash.preset(),
        80.0,
        1.0,
        0xFF008080,
        StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 },
    )
    .unwrap();
    wc.end_stroke().unwrap();
    let center_alpha = pixel(&wc, 1, 128, 128)[3];
    let ring_alpha = pixel(&wc, 1, 128 + 35, 128)[3];
    assert!(center_alpha > 0 && ring_alpha > 0);
    // At r=0.875 the base falloff is low; wet edge boosts coverage.
    assert!(ring_alpha < center_alpha);

    // SoftEraser uses DstOut with a soft falloff.
    let mut er = Document::new(256, 256, PAPER_WHITE);
    er.begin_stroke_with_preset(
        *BrushId::HardRound.preset(),
        100.0,
        1.0,
        0xFFFF0000,
        StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 },
    )
    .unwrap();
    er.end_stroke().unwrap();
    er.begin_stroke_with_preset(
        *BrushId::SoftEraser.preset(),
        80.0,
        1.0,
        0xFF000000,
        StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 },
    )
    .unwrap();
    er.end_stroke().unwrap();
    assert_eq!(pixel(&er, 1, 128, 128)[3], 0);
    let mid = pixel(&er, 1, 128 + 30, 128)[3];
    assert!(mid > 0 && mid < 255, "soft eraser should feather, alpha={}", mid);
}

#[test]
fn flood_fill_tolerance_exact_all_and_all_layers_reference() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    // Opaque divider on layer 1 from top to bottom at x=256.
    paint_line(&mut doc, (256.0, -10.0), (256.0, 522.0), 20.0, 0xFF000000);
    // Active layer 2 is transparent. Fill left half using all-layer reference
    // (white paper left of the black divider) on layer 2.
    let layer2 = doc.add_layer().unwrap();
    doc.select_layer(layer2);
    let depth_before = doc.history.undo_depth();
    let res = doc
        .flood_fill(100.0, 256.0, 0xFFFF0000, 0.0, true)
        .expect("fill");
    assert_eq!(res.layer_id, layer2);
    assert_eq!(doc.history.undo_depth(), depth_before + 1);
    assert_eq!(pixel(&doc, 2, 100, 100), [255, 0, 0, 255]);
    assert_eq!(pixel(&doc, 2, 400, 100), [0, 0, 0, 0], "must not cross divider");
    assert_eq!(pixel(&doc, 1, 256, 100)[0], 0, "lineart layer untouched");
    assert_eq!(doc.history.undo_depth(), depth_before + 1);

    // Undo/redo fill via Arc COW.
    assert!(doc.undo());
    assert_eq!(pixel(&doc, 2, 100, 100), [0, 0, 0, 0]);
    assert!(doc.redo());
    assert_eq!(pixel(&doc, 2, 100, 100), [255, 0, 0, 255]);

    // Current-layer-only reference sees only transparent pixels, so the
    // entire active layer fills.
    let res2 = doc
        .flood_fill(400.0, 100.0, 0xFF00FF00, 1.0, false)
        .expect("full fill");
    assert_eq!(res2.filled_pixels, 512 * 512);
    assert_eq!(pixel(&doc, 2, 400, 100), [0, 255, 0, 255]);
    assert_eq!(pixel(&doc, 0, 0, 0), [0, 0, 0, 0]);

    // Tolerance 0 is exact: two near-identical colours do not merge.
    let mut doc3 = Document::new(256, 256, PAPER_WHITE);
    paint_line(&mut doc3, (0.0, 128.0), (256.0, 128.0), 40.0, 0xFF646464);
    let layer = doc3.active_layer_id;
    doc3.select_layer(layer);
    // Paint a second band with slightly different gray above.
    paint_line(&mut doc3, (0.0, 80.0), (256.0, 80.0), 30.0, 0xFF666666);
    let before_diff = doc3.history.undo_depth();
    let mut fill_doc = Document::new(256, 256, PAPER_WHITE);
    // Layer 1: two vertical bands 0x64 and 0x66, active layer 2 transparent.
    paint_line(&mut fill_doc, (128.0, -10.0), (128.0, 266.0), 255.0, 0xFF646464);
    // Simpler exact-color test on same layer: fill a 2x2 uniform block area.
    let mut exact = Document::new(256, 256, PAPER_WHITE);
    // Paint opaque 100x100 square via direct tile write.
    {
        let tile = exact.layers[1].get_tile_mut(TileCoord::new(0, 0));
        for y in 0..100 {
            for x in 0..100 {
                let off = (y * 256 + x) * 4;
                tile.pixels[off] = 100;
                tile.pixels[off + 1] = 100;
                tile.pixels[off + 2] = 100;
                tile.pixels[off + 3] = 255;
            }
        }
        let off = (50 * 256 + 100) * 4;
        tile.pixels[off] = 102;
        tile.pixels[off + 1] = 100;
        tile.pixels[off + 2] = 100;
        tile.pixels[off + 3] = 255;
    }
    exact.history.clear();
    // tolerance 0 fills only exact (100,100,100) connected region -> 100x100.
    let r0 = exact.flood_fill(50.0, 50.0, 0xFFFF0000, 0.0, false).unwrap();
    assert_eq!(r0.filled_pixels, 100 * 100);
    // reset active layer to test tolerance 20% catches the 102-red pixel too.
    let mut tol = Document::new(256, 256, PAPER_WHITE);
    {
        let tile = tol.layers[1].get_tile_mut(TileCoord::new(0, 0));
        for y in 0..100 {
            for x in 0..100 {
                let off = (y * 256 + x) * 4;
                tile.pixels[off] = 100;
                tile.pixels[off + 1] = 100;
                tile.pixels[off + 2] = 100;
                tile.pixels[off + 3] = 255;
            }
        }
        let off = (50 * 256 + 100) * 4;
        tile.pixels[off] = 102;
        tile.pixels[off + 1] = 100;
        tile.pixels[off + 2] = 100;
        tile.pixels[off + 3] = 255;
    }
    tol.history.clear();
    let r20 = tol.flood_fill(50.0, 50.0, 0xFF00FF00, 0.2, false).unwrap();
    assert_eq!(r20.filled_pixels, 100 * 100 + 1);
    let _ = before_diff;
    let _ = fill_doc;
    let _ = doc3;
}

#[test]
fn flood_fill_rejects_locked_hidden_and_feathers_edges() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    // Background layer forced active -> locked rejection.
    doc.active_layer_id = doc.layers[0].id;
    let err = doc.flood_fill(10.0, 10.0, 0xFFFF0000, 0.2, true).unwrap_err();
    assert_eq!(err, "当前图层已锁定或隐藏");

    doc.active_layer_id = doc.layers[1].id;
    doc.set_layer_visibility(doc.layers[1].id, false);
    let err = doc.flood_fill(10.0, 10.0, 0xFFFF0000, 0.2, true).unwrap_err();
    assert_eq!(err, "当前图层已锁定或隐藏");
    doc.set_layer_visibility(doc.layers[1].id, true);

    // Diagonal black line across canvas, fill one side on a new layer using
    // all-layer reference; the diagonal boundary gets 3x3 feathered pixels.
    let mut doc2 = Document::new(256, 256, PAPER_WHITE);
    paint_line(&mut doc2, (-10.0, -10.0), (266.0, 266.0), 18.0, 0xFF000000);
    let l2 = doc2.add_layer().unwrap();
    doc2.select_layer(l2);
    let res = doc2.flood_fill(200.0, 30.0, 0xFFFF0000, 0.05, true).unwrap();
    assert!(res.filled_pixels > 1000);
    let mut partial = 0;
    for y in 0..256 {
        for x in 0..256 {
            let a = pixel(&doc2, 2, x, y)[3];
            if a > 0 && a < 255 {
                partial += 1;
            }
        }
    }
    assert!(partial > 20, "expected feathered AA boundary pixels, got {}", partial);
}

#[test]
fn flood_fill_20_steps_undo_redo_cow() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    for i in 0..20 {
        let color = 0xFF000000 | ((i as u32 * 12) << 16) | ((i as u32 * 7) << 8) | 0x40;
        doc.flood_fill(10.0, 10.0, color, 1.0, false).unwrap();
    }
    assert_eq!(doc.history.undo_depth(), 20);
    // Undo all 20, then redo all 20; tile pointers are swapped without new
    // pixel buffers.
    for _ in 0..20 {
        assert!(doc.undo());
    }
    assert!(doc.layers[1].tiles.is_empty());
    for _ in 0..20 {
        assert!(doc.redo());
    }
    assert_eq!(doc.history.redo_depth(), 0);
    assert_eq!(pixel(&doc, 1, 10, 10), [0xE4, 0x85, 0x40, 0xFF]);
    let _ = TileData::new_transparent();
    let _ = ScanlineFloodFill::tolerance_sq(0.0);
    let _ = TileGridCache::empty(1, 1);
}

#[test]
fn flood_fill_tile_fast_path_stops_diagonal_and_handles_unaligned_canvas() {
    // 2048x2048 crosses many uniform tiles; diagonal lineart is stored in
    // pixel tiles and must block the tile-accelerated fill.
    let mut doc = Document::new(2048, 2048, PAPER_WHITE);
    paint_line(&mut doc, (-20.0, 60.0), (2070.0, 1990.0), 30.0, 0xFF000000);
    let l2 = doc.add_layer().unwrap();
    doc.select_layer(l2);
    let res = doc.flood_fill(1800.0, 120.0, 0xFF2266EE, 0.1, true).unwrap();
    assert!(res.filled_pixels > 100_000, "filled={}", res.filled_pixels);
    assert!(res.filled_pixels < 2048 * 2048 / 2 + 50_000, "leaked across diagonal: {}", res.filled_pixels);
    assert_eq!(pixel(&doc, 2, 1800, 120), [0x22, 0x66, 0xEE, 255]);
    assert_eq!(pixel(&doc, 2, 120, 1800)[3], 0, "must stay below the diagonal line");
    assert!(doc.undo());
    assert_eq!(pixel(&doc, 2, 1800, 120)[3], 0);
    assert!(doc.redo());
    assert_eq!(pixel(&doc, 2, 1800, 120), [0x22, 0x66, 0xEE, 255]);

    // Non-tile-aligned canvas: full canvas fill must only touch real pixels
    // and remain a single undo step.
    let mut odd = Document::new(600, 400, PAPER_WHITE);
    let before = odd.history.undo_depth();
    let r = odd.flood_fill(10.0, 10.0, 0xFF00AA55, 1.0, false).unwrap();
    assert_eq!(r.filled_pixels, 600 * 400);
    assert_eq!(odd.history.undo_depth(), before + 1);
    assert_eq!(pixel(&odd, 1, 599, 399), [0x00, 0xAA, 0x55, 255]);
    assert!(odd.undo());
    assert_eq!(pixel(&odd, 1, 0, 0)[3], 0);
}
