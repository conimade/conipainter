use crate::brush::{diameter_for, pressure_factor, StrokePoint, Tool};
use crate::document::{Document, MAX_DRAW_LAYERS, PAPER_CREAM, PAPER_WHITE};
use crate::history::MAX_UNDO_STEPS;
use crate::project;
use crate::project_v2;
use crate::viewport::{Viewport, MAX_ZOOM, MIN_ZOOM};
use std::sync::Arc;

fn dab_doc(doc: &mut Document, x: f32, y: f32) -> bool {
    let p = StrokePoint { x, y, pressure: 1.0 };
    let first = doc.begin_stroke(Tool::Brush, 40.0, 1.0, 0xFFFF0000, p).expect("begin");
    let _ = first;
    let mut ok = true;
    for i in 1..6 {
        doc.stroke_to(StrokePoint { x: x + i as f32 * 8.0, y, pressure: 1.0 });
    }
    ok &= doc.end_stroke().is_some();
    ok
}

#[test]
fn default_document_is_dual_layer() {
    let doc = Document::new(2048, 2048, PAPER_WHITE);
    assert_eq!(doc.layers.len(), 2);
    assert!(doc.layers[0].is_background);
    assert!(doc.layers[0].is_locked);
    assert_eq!(doc.layers[0].solid_color, PAPER_WHITE);
    assert_eq!(doc.layers[1].name, "图层 1");
    assert!(!doc.layers[1].is_background);
    assert_eq!(doc.active_layer_id, doc.layers[1].id);
    assert_eq!(doc.tile_cols(), 8);
    assert_eq!(doc.tile_rows(), 8);
}

#[test]
fn pressure_mapping_matches_spec() {
    assert!((pressure_factor(0.0) - 0.2).abs() < 1e-6);
    assert!((pressure_factor(1.0) - 1.0).abs() < 1e-6);
    assert!((pressure_factor(0.5) - 0.6).abs() < 1e-6);
    assert!((diameter_for(100.0, 0.5) - 60.0).abs() < 1e-4);
    assert!((diameter_for(1000.0, 1.0) - 300.0).abs() < 1e-4);
}

#[test]
fn stroke_is_sparse_and_cow_undo_redo_works() {
    let mut doc = Document::new(2048, 2048, PAPER_WHITE);
    // Paint a short line crossing x=256 tile boundary.
    assert!(dab_doc(&mut doc, 230.0, 100.0));
    assert_eq!(doc.history.undo_depth(), 1);
    let tiles: Vec<_> = doc.layers[1].tiles.keys().cloned().collect();
    assert!(!tiles.is_empty());
    // A short horizontal stroke far from other tiles touches only 1-2 tiles.
    assert!(tiles.len() <= 2, "expected sparse tiles, got {:?}", tiles);
    assert!(doc.layers[1].tiles.values().all(|t| !t.is_empty()));

    let snapshot_before = doc.layers[1].tiles.clone();
    // Second stroke in the exact same tiles must trigger Arc::make_mut COW.
    assert!(dab_doc(&mut doc, 235.0, 100.0));
    let mut cloned = false;
    for (coord, before_arc) in &snapshot_before {
        if let Some(after_arc) = doc.layers[1].tiles.get(coord) {
            if !Arc::ptr_eq(before_arc, after_arc) {
                cloned = true;
            }
        }
    }
    assert!(cloned, "second stroke must clone shared tiles instead of mutating snapshots");

    // Undo second stroke -> Arc pointers equal to the first snapshot again.
    assert!(doc.undo());
    for (coord, before_arc) in &snapshot_before {
        assert!(Arc::ptr_eq(before_arc, &doc.layers[1].tiles[coord]));
    }
    // Undo first stroke -> tiles removed.
    assert!(doc.undo());
    assert!(doc.layers[1].tiles.is_empty());
    assert!(!doc.undo());
    // Redo both strokes.
    assert!(doc.redo());
    assert!(!doc.layers[1].tiles.is_empty());
    assert!(doc.redo());
    for (coord, before_arc) in &snapshot_before {
        assert!(!Arc::ptr_eq(before_arc, &doc.layers[1].tiles[coord]));
    }
    assert!(!doc.redo());
}

#[test]
fn undo_stack_is_capped_at_20_steps() {
    let mut doc = Document::new(1024, 1024, PAPER_WHITE);
    for i in 0..(MAX_UNDO_STEPS + 5) {
        let p = StrokePoint { x: 50.0 + (i % 100) as f32 * 8.0, y: 50.0 + (i / 100) as f32 * 60.0, pressure: 1.0 };
        doc.begin_stroke(Tool::Brush, 10.0, 1.0, 0xFF112233, p).unwrap();
        assert!(doc.end_stroke().is_some());
    }
    assert_eq!(doc.history.undo_depth(), MAX_UNDO_STEPS);
    let mut undone = 0;
    while doc.undo() {
        undone += 1;
    }
    assert_eq!(undone, MAX_UNDO_STEPS);
    // 5 oldest strokes are no longer undoable.
    assert!(doc.layers[1].tiles.values().any(|t| !t.is_empty()));

    doc.trim_history();
    let mut doc2 = Document::new(1024, 1024, PAPER_WHITE);
    for i in 0..20 {
        let p = StrokePoint { x: 50.0 + i as f32 * 30.0, y: 50.0, pressure: 1.0 };
        doc2.begin_stroke(Tool::Brush, 10.0, 1.0, 0xFF112233, p).unwrap();
        doc2.end_stroke().unwrap();
    }
    doc2.trim_history();
    assert_eq!(doc2.history.undo_depth(), 10);
}

#[test]
fn eraser_uses_dst_out() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    // Opaque red dab at (128,128).
    let p = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Brush, 60.0, 1.0, 0xFFFF0000, p).unwrap();
    doc.end_stroke().unwrap();
    let center_pixel = |doc: &Document| -> [u8; 4] {
        let tile = &doc.layers[1].tiles[&crate::tile::TileCoord::new(0, 0)].pixels;
        let off = (128 * 256 + 128) * 4;
        [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]
    };
    assert_eq!(center_pixel(&doc), [255, 0, 0, 255]);

    // Erase the center.
    doc.begin_stroke(Tool::Eraser, 30.0, 1.0, 0xFF000000, p).unwrap();
    doc.end_stroke().unwrap();
    assert_eq!(center_pixel(&doc), [0, 0, 0, 0]);
    // A pixel inside the red disc (radius 30) but outside the eraser
    // (radius 15) remains fully opaque under the smoothstep hardness edge.
    let tile = &doc.layers[1].tiles[&crate::tile::TileCoord::new(0, 0)].pixels;
    let off = (128 * 256 + 150) * 4;
    assert_eq!(&tile[off..off + 4], &[255, 0, 0, 255]);
    // Undo eraser restores red.
    doc.undo();
    assert_eq!(center_pixel(&doc), [255, 0, 0, 255]);
}

#[test]
fn locked_background_and_hidden_layer_reject_strokes() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    let bg_id = doc.layers[0].id;
    assert!(!doc.select_layer(bg_id));
    // Force active id to background to test the paint guard.
    doc.active_layer_id = bg_id;
    let p = StrokePoint { x: 10.0, y: 10.0, pressure: 1.0 };
    assert!(doc.begin_stroke(Tool::Brush, 10.0, 1.0, 0xFF000000, p).is_err());

    let layer1 = doc.layers[1].id;
    doc.active_layer_id = layer1;
    doc.set_layer_visibility(layer1, false);
    assert!(doc.begin_stroke(Tool::Brush, 10.0, 1.0, 0xFF000000, p).is_err());
    doc.set_layer_visibility(layer1, true);
    assert!(doc.begin_stroke(Tool::Brush, 10.0, 1.0, 0xFF000000, p).is_ok());
    doc.cancel_stroke();
    assert!(doc.layers[1].tiles.is_empty());
}

#[test]
fn layer_management_and_undo() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    let bg_id = doc.layers[0].id;
    let first_id = doc.layers[1].id;
    assert!(!doc.delete_layer(bg_id));
    assert!(!doc.delete_layer(first_id), "last paint layer must stay");

    let mut ids = vec![first_id];
    for _ in 0..(MAX_DRAW_LAYERS - 1) {
        let id = doc.add_layer().expect("add layer within limit");
        ids.push(id);
    }
    assert_eq!(doc.draw_layer_count(), MAX_DRAW_LAYERS);
    assert!(doc.add_layer().is_none());
    assert_eq!(doc.active_layer_id, *ids.last().unwrap());
    let top = doc.layers.last().unwrap().clone();
    assert_eq!(top.name, format!("图层 {}", MAX_DRAW_LAYERS));

    // Delete the top layer, then undo/redo.
    assert!(doc.delete_layer(top.id));
    assert_eq!(doc.draw_layer_count(), MAX_DRAW_LAYERS - 1);
    assert!(doc.undo());
    assert_eq!(doc.draw_layer_count(), MAX_DRAW_LAYERS);
    assert_eq!(doc.layers.last().unwrap().id, top.id);
    assert!(doc.redo());
    assert_eq!(doc.draw_layer_count(), MAX_DRAW_LAYERS - 1);

    // Undo LayerAdded restores count.
    assert!(doc.undo()); // undo delete
    assert!(doc.undo()); // undo last add
    assert_eq!(doc.draw_layer_count(), MAX_DRAW_LAYERS - 1);

    // Opacity single-step undo/redo.
    doc.set_layer_opacity(first_id, 0.4);
    let entry = doc.layer(first_id).unwrap().opacity;
    assert!((entry - 0.4).abs() < 1e-5);
    assert!(doc.undo());
    assert!((doc.layer(first_id).unwrap().opacity - 1.0).abs() < 1e-6);
    assert!(doc.redo());
    assert!((doc.layer(first_id).unwrap().opacity - 0.4).abs() < 1e-5);

    // Gesture-coalesced opacity drag -> exactly one undo step.
    let depth_before = doc.history.undo_depth();
    doc.set_layer_opacity_live(first_id, 0.8);
    doc.set_layer_opacity_live(first_id, 0.6);
    doc.set_layer_opacity_live(first_id, 0.3);
    assert!(doc.commit_layer_opacity(first_id, 0.4));
    assert_eq!(doc.history.undo_depth(), depth_before + 1);
    assert!(doc.undo());
    assert!((doc.layer(first_id).unwrap().opacity - 0.4).abs() < 1e-5);
}

#[test]
fn composite_respects_visibility_opacity_and_paper_color() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    let bg_id = doc.layers[0].id;
    doc.set_background_color(PAPER_CREAM);
    let p = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Brush, 100.0, 1.0, 0xFF0000FF, p).unwrap();
    doc.end_stroke().unwrap();
    let layer_id = doc.active_layer_id;
    doc.set_layer_opacity(layer_id, 0.5);

    let rgba = doc.composite_rgba();
    let center = (128 * 256 + 128) * 4;
    // Blue 50% over cream paper.
    let cream = [0xF5u8, 0xEB, 0xD3];
    let expect_r = ((cream[0] as f32 * 0.5) + 0.5) as u8;
    assert!((rgba[center] as i32 - expect_r as i32).abs() <= 1);
    assert!((rgba[center + 2] as i32 - ((0x80 + 0x40) / 2 * 1 + 0x69 * 0)).abs() > 20);
    assert_eq!(rgba[center + 3], 255);
    // Unpainted corner is paper color.
    assert_eq!(&rgba[0..3], &cream);

    doc.set_layer_visibility(layer_id, false);
    let rgba2 = doc.composite_rgba();
    assert_eq!(&rgba2[center..center + 3], &cream);

    // Hide background -> transparent output.
    doc.set_layer_visibility(bg_id, false);
    let mut doc3 = Document::new(256, 256, PAPER_WHITE);
    doc3.set_layer_visibility(bg_id, false);
    let rgba3 = doc3.composite_rgba();
    assert_eq!(rgba3[3], 0);
}

#[test]
fn project_roundtrip_and_autosave_atomic_write() {
    let mut doc = Document::new(2048, 2048, PAPER_WHITE);
    doc.set_background_color(PAPER_CREAM);
    dab_doc(&mut doc, 300.0, 300.0);
    let first_layer = doc.active_layer_id;
    let second = doc.add_layer().unwrap();
    dab_doc(&mut doc, 1500.0, 1700.0);
    doc.set_layer_opacity(second, 0.65);
    doc.set_layer_visibility(first_layer, true);
    doc.set_layer_opacity(first_layer, 0.9);

    let dir = std::env::temp_dir().join(format!("conipainter_test_{}", std::process::id()));
    let path = dir.join("roundtrip.coniproj");
    let _ = std::fs::remove_dir_all(&dir);
    project::save_project(&path, &doc).unwrap();
    assert!(!dir.join("roundtrip.coniproj.tmp").exists());
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[0..4], b"CONI");
    assert!(bytes.len() < 2_000_000, "lz4 compressed project too large: {}", bytes.len());

    let loaded = project::load_project(&path).unwrap();
    assert_eq!(loaded.width, 2048);
    assert_eq!(loaded.layers.len(), doc.layers.len());
    assert_eq!(loaded.active_layer_id, doc.active_layer_id);
    assert_eq!(loaded.layers[0].solid_color, PAPER_CREAM);
    assert_eq!(loaded.bg_color, PAPER_CREAM);
    assert!(loaded.history.undo_depth() == 0);
    assert!((loaded.layer(second).unwrap().opacity - 0.65).abs() < 1e-5);
    for (a, b) in doc.layers.iter().zip(loaded.layers.iter()) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.tiles.len(), b.tiles.len());
        for (coord, arc) in &a.tiles {
            assert_eq!(&arc.pixels[..], &b.tiles[coord].pixels[..]);
        }
    }
    assert_eq!(doc.composite_rgba(), loaded.composite_rgba());

    // Corrupt file must fail cleanly without panicking.
    let bad = dir.join("bad.coniproj");
    std::fs::write(&bad, b"NOTCONI").unwrap();
    assert!(project::load_project(&bad).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn png_export_is_lossless_rgba() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    let p = StrokePoint { x: 64.0, y: 64.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Brush, 80.0, 1.0, 0xFFFF8800, p).unwrap();
    doc.end_stroke().unwrap();
    let dir = std::env::temp_dir().join(format!("conipainter_png_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("out.png");
    project::export_png(&path, &doc).unwrap();

    let decoder = png::Decoder::new(std::fs::File::open(&path).unwrap());
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (256, 256));
    let off = (64 * 256 + 64) * 4;
    assert_eq!(&buf[off..off + 4], &[255, 136, 0, 255]);
    let off0 = 0;
    assert_eq!(&buf[off0..off0 + 4], &[255, 255, 255, 255]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn viewport_fit_zoom_pan_and_mvp() {
    let mut vp = Viewport::default();
    vp.set_size(1080.0, 2340.0, 2048, 2048);
    // Fit uses smaller dimension with >= 8% margin per side.
    let fit = vp.fit_scale(2048, 2048);
    assert!((fit - 1080.0 * 0.84 / 2048.0).abs() < 1e-5);
    let canvas_px = 2048.0 * fit;
    assert!(canvas_px <= 1080.0 * 0.84 + 0.01);

    // Screen <-> canvas roundtrip.
    let (cx, cy) = vp.screen_to_canvas(540.0, 1170.0, 2048, 2048);
    assert!((cx - 1024.0).abs() < 1e-3 && (cy - 1024.0).abs() < 1e-3);
    let (sx, sy) = vp.canvas_to_screen(1024.0, 1024.0, 2048, 2048);
    assert!((sx - 540.0).abs() < 1e-3 && (sy - 1170.0).abs() < 1e-3);

    // Zoom clamp.
    vp.set_transform(999.0, 0.0, 0.0, 2048, 2048);
    assert_eq!(vp.zoom, MAX_ZOOM);
    vp.set_transform(0.0001, 0.0, 0.0, 2048, 2048);
    assert_eq!(vp.zoom, MIN_ZOOM);
    vp.set_transform(2.0, 0.0, 0.0, 2048, 2048);

    // MVP maps canvas center to NDC origin and corners inside [-1, 1] at fit.
    vp.reset();
    let m = vp.mvp(2048, 2048);
    let center = m * glam::Vec4::new(1024.0, 1024.0, 0.0, 1.0);
    assert!(center.x.abs() < 1e-4 && center.y.abs() < 1e-4);
    let top_left = m * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
    assert!(top_left.x.abs() <= 0.92 && top_left.y.abs() <= 0.92);
    assert!(top_left.x < -0.5 && top_left.y > 0.0); // top-left canvas -> negative x, positive y

    // Pan clamp keeps at least 15% of canvas visible.
    vp.set_transform(2.0, 99999.0, -99999.0, 2048, 2048);
    let eff = vp.eff_scale(2048, 2048);
    let cw = 2048.0 * eff;
    let limit_x = 1080.0 * 0.5 + 0.35 * cw;
    assert!((vp.pan_x - limit_x).abs() < 1e-2);
    let (left, _) = vp.canvas_to_screen(0.0, 0.0, 2048, 2048);
    assert!(left < 1080.0 - 0.15 * cw + 0.01);
}

#[test]
fn stroke_catmull_rom_and_pressure_affect_diameter() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    let layer_id = doc.active_layer_id;
    let p = StrokePoint { x: 100.0, y: 100.0, pressure: 0.2 };
    doc.begin_stroke(Tool::Brush, 100.0, 1.0, 0xFF000000, p).unwrap();
    // At 20% pressure diameter is 20% base + mapping 20% -> 100 * (0.2 + 0.8*0.2) = 36 px.
    let tile = &doc.layers[layer_id as usize - 1].tiles[&crate::tile::TileCoord::new(0, 0)].pixels;
    let span = (60..140).filter(|&y| tile[(y * 256 + 100) * 4 + 3] > 0).count();
    assert!((30..=44).contains(&span), "pressure-20% stroke span was {}", span);
    // Moving with full pressure along a curve paints a continuous line.
    for i in 1..=20 {
        doc.stroke_to(StrokePoint {
            x: 100.0 + i as f32 * 6.0,
            y: 100.0 + (i as f32 * 0.6).sin() * 18.0,
            pressure: 1.0,
        });
    }
    assert!(doc.end_stroke().is_some());
    assert!(doc.layers[layer_id as usize - 1].tiles.len() >= 1);
}

#[test]
fn stroke_opacity_is_applied_once_per_stroke() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    let check = |doc: &Document, x: i32, y: i32| -> [u8; 4] {
        let coord = crate::tile::TileCoord::new(x / 256, y / 256);
        let off = (((y % 256) * 256 + (x % 256)) * 4) as usize;
        let t = &doc.layers[1].tiles[&coord].pixels;
        [t[off], t[off + 1], t[off + 2], t[off + 3]]
    };

    // 50% red stroke: overlapping dabs along 12%-diameter spacing must not
    // accumulate past 50% alpha inside the stroke body.
    doc.begin_stroke(Tool::Brush, 40.0, 0.5, 0xFFFF0000, StrokePoint { x: 80.0, y: 80.0, pressure: 1.0 })
        .unwrap();
    for i in 1..=30 {
        doc.stroke_to(StrokePoint { x: 80.0 + i as f32 * 8.0, y: 80.0 + i as f32 * 4.0, pressure: 1.0 });
    }
    doc.end_stroke().unwrap();
    assert_eq!(check(&doc, 200, 140), [128, 0, 0, 128]);

    // A second 50% stroke over the first builds 50% -> 75% (source-over).
    doc.begin_stroke(Tool::Brush, 40.0, 0.5, 0xFFFF0000, StrokePoint { x: 80.0, y: 140.0, pressure: 1.0 })
        .unwrap();
    for i in 1..=30 {
        doc.stroke_to(StrokePoint { x: 80.0 + i as f32 * 8.0, y: 140.0, pressure: 1.0 });
    }
    doc.end_stroke().unwrap();
    assert_eq!(check(&doc, 200, 140), [192, 0, 0, 192]);

    // 50% eraser halves alpha once (DstOut with stroke opacity) rather than
    // erasing completely through overlap accumulation.
    doc.begin_stroke(Tool::Eraser, 60.0, 0.5, 0xFF000000, StrokePoint { x: 160.0, y: 140.0, pressure: 1.0 })
        .unwrap();
    for i in 1..=15 {
        doc.stroke_to(StrokePoint { x: 160.0 + i as f32 * 4.0, y: 140.0, pressure: 1.0 });
    }
    doc.end_stroke().unwrap();
    assert_eq!(check(&doc, 200, 140), [96, 0, 0, 96]);

    // Undo restores the exact pre-eraser pixels.
    assert!(doc.undo());
    assert_eq!(check(&doc, 200, 140), [192, 0, 0, 192]);
}

#[test]
fn viewport_rotation_inverse_and_snapping() {
    use crate::viewport::{SNAP_THRESHOLD_DEG, Viewport};
    let mut vp = Viewport::default();
    vp.set_size(1080.0, 2340.0, 2048, 2048);
    let rot = 32.0f32.to_radians();
    let snapped = vp.set_transform_full(2.0, rot, 120.0, -80.0, 2048, 2048);
    assert!(!snapped);
    assert!((vp.rotation - rot).abs() < 1e-6);

    // Canvas centre always maps to view centre + pan, independent of rotation.
    let (cx, cy) = vp.canvas_to_screen(1024.0, 1024.0, 2048, 2048);
    assert!((cx - (540.0 + 120.0)).abs() < 1e-3);
    assert!((cy - (1170.0 - 80.0)).abs() < 1e-3);

    // screen <-> canvas roundtrip under rotation + zoom + pan.
    for (sx, sy) in [(10.0, 20.0), (540.0, 1170.0), (1000.0, 2200.0)] {
        let (x, y) = vp.screen_to_canvas(sx, sy, 2048, 2048);
        let (bx, by) = vp.canvas_to_screen(x, y, 2048, 2048);
        assert!((bx - sx).abs() < 1e-2, "x {} vs {}", bx, sx);
        assert!((by - sy).abs() < 1e-2, "y {} vs {}", by, sy);
    }

    // 90-degree magnetic snapping within 2.5 degrees.
    let mut vp2 = Viewport::default();
    vp2.set_size(1080.0, 2340.0, 2048, 2048);
    let near90 = (90.0 - SNAP_THRESHOLD_DEG + 0.5).to_radians();
    assert!(vp2.set_transform_full(1.0, near90, 0.0, 0.0, 2048, 2048));
    assert!((vp2.rotation_deg() - 90.0).abs() < 1e-4);
    let free = 45.0f32.to_radians();
    assert!(!vp2.set_transform_full(1.0, free, 0.0, 0.0, 2048, 2048));
    assert!((vp2.rotation_deg() - 45.0).abs() < 1e-4);

    // Quick Pinch reset: rotation 0, centered, fit with 8% margin.
    vp2.reset_to_fit();
    assert_eq!(vp2.rotation, 0.0);
    assert_eq!(vp2.zoom, 1.0);
    assert_eq!(vp2.pan_x, 0.0);
    assert_eq!(vp2.pan_y, 0.0);
    let eff = vp2.eff_scale(2048, 2048);
    assert!((2048.0 * eff - 1080.0 * 0.84).abs() < 0.01);

    // MVP keeps the rotated canvas centre at NDC origin.
    vp2.set_transform_full(1.0, 90.0f32.to_radians(), 0.0, 0.0, 2048, 2048);
    let m = vp2.mvp(2048, 2048);
    let c = m * glam::Vec4::new(1024.0, 1024.0, 0.0, 1.0);
    assert!(c.x.abs() < 1e-4 && c.y.abs() < 1e-4);
}

#[test]
fn stabilizer_passthrough_lag_and_tail_convergence() {
    use crate::stabilizer::StrokeStabilizer;
    use glam::Vec2;

    // Level 0: exact passthrough.
    let mut st = StrokeStabilizer::new();
    st.set_level(0.0);
    let _ = st.begin(Vec2::new(10.0, 10.0), 1.0);
    let (p, _) = st.filter(Vec2::new(50.0, 50.0), 1.0);
    assert!((p - Vec2::new(50.0, 50.0)).length() < 1e-6);
    let tail = st.finish(Vec2::new(60.0, 60.0), 1.0);
    assert_eq!(tail.len(), 1);
    assert!((tail[0].0 - Vec2::new(60.0, 60.0)).length() < 1e-6);

    // 100%: virtual spring drags behind the finger but converges on pen-up.
    let mut st = StrokeStabilizer::new();
    st.set_level(1.0);
    let _ = st.begin(Vec2::new(0.0, 0.0), 1.0);
    let mut pos = Vec2::ZERO;
    for i in 1..=30 {
        let (p, _) = st.filter(Vec2::new(i as f32 * 10.0, 0.0), 1.0);
        pos = p;
    }
    assert!(pos.x < 300.0, "stabilized position should lag, got {}", pos.x);
    assert!(pos.x > 0.0);
    let end = Vec2::new(300.0, 0.0);
    let tail = st.finish(end, 1.0);
    assert!(tail.len() <= 7 && !tail.is_empty());
    assert!((tail.last().unwrap().0 - end).length() < 1e-6);

    // Pressure is smoothed but stays within [0, 1].
    st.set_level(0.5);
    let _ = st.begin(Vec2::ZERO, 0.2);
    let (_, pr) = st.filter(Vec2::new(1.0, 0.0), 0.9);
    assert!(pr > 0.2 && pr < 0.9);
}

#[test]
fn project_v2_roundtrip_thumbnail_and_rename() {
    use crate::project_v2::ProjectSnapshot;
    let mut doc = Document::new_with_dpi(1024, 768, PAPER_WHITE, 150);
    doc.stabilizer_level = 0.45;
    dab_doc(&mut doc, 300.0, 300.0);
    let layer2 = doc.add_layer().unwrap();
    dab_doc(&mut doc, 700.0, 500.0);
    doc.set_layer_opacity(layer2, 0.6);

    let dir = std::env::temp_dir().join(format!("coni_v2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("art.coniproj");
    let snap = ProjectSnapshot::from_document(&doc, "角色线稿 01", 12345);
    project_v2::save_snapshot(&path, &snap).unwrap();
    assert!(!dir.join("art.coniproj.tmp").exists());

    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[0..8], b"CONIPROJ");
    assert_eq!(
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        project_v2::PROJECT_VERSION
    );

    let thumb = project_v2::read_thumbnail(&path).unwrap();
    assert!(thumb.len() > 100);
    assert_eq!(&thumb[0..2], &[0xFF, 0xD8], "JPEG SOI");
    assert_eq!(&thumb[thumb.len() - 2..], &[0xFF, 0xD9], "JPEG EOI");

    let meta = project_v2::read_project_meta(&path).unwrap();
    assert_eq!(meta.name, "角色线稿 01");
    assert_eq!((meta.width, meta.height, meta.dpi), (1024, 768, 150));
    assert_eq!(meta.draw_layer_count(), 2);
    assert!((meta.stabilizer_level - 0.45).abs() < 1e-5);

    let (loaded, meta2) = project_v2::load_document(&path).unwrap();
    assert_eq!(meta2.name, "角色线稿 01");
    assert_eq!(loaded.dpi, 150);
    assert!((loaded.stabilizer_level - 0.45).abs() < 1e-5);
    assert_eq!(loaded.layers.len(), doc.layers.len());
    for (a, b) in doc.layers.iter().zip(loaded.layers.iter()) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.tiles.len(), b.tiles.len());
        for (coord, arc) in &a.tiles {
            assert_eq!(&arc.pixels[..], &b.tiles[coord].pixels[..]);
        }
    }
    assert_eq!(doc.composite_rgba(), loaded.composite_rgba());

    // Rename rewrites only metadata and keeps tiles intact.
    project_v2::rename_project(&path, "场景速涂").unwrap();
    let (again, meta3) = project_v2::load_document(&path).unwrap();
    assert_eq!(meta3.name, "场景速涂");
    assert_eq!(again.composite_rgba(), loaded.composite_rgba());

    // Duplicate keeps pixels and gets a fresh name/timestamp.
    let copy = dir.join("copy.coniproj");
    project_v2::duplicate_project(&path, &copy, "场景速涂 副本").unwrap();
    let (dup, meta4) = project_v2::load_document(&copy).unwrap();
    assert_eq!(meta4.name, "场景速涂 副本");
    assert_eq!(dup.composite_rgba(), loaded.composite_rgba());

    // Corrupt/truncated files must fail without panicking.
    let bad = dir.join("bad.coniproj");
    std::fs::write(&bad, b"CONIPROJ\x01\x00\x00\x00").unwrap();
    assert!(project_v2::load_document(&bad).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eyedropper_3x3_canvas_sampling() {
    let mut doc = Document::new(512, 512, PAPER_WHITE);
    let p = StrokePoint { x: 100.0, y: 100.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Brush, 80.0, 1.0, 0xFFFF0000, p).unwrap();
    doc.end_stroke().unwrap();
    let red = doc.sample_canvas_argb(100, 100).unwrap();
    assert_eq!((red >> 16) & 0xFF, 255);
    assert_eq!((red >> 8) & 0xFF, 0);
    assert_eq!(red & 0xFF, 0);
    assert_eq!(red >> 24, 255);

    // Paper area is white and the outside of the canvas returns None.
    let white = doc.sample_canvas_argb(400, 400).unwrap();
    assert_eq!(white, 0xFFFFFFFF);
    assert!(doc.sample_canvas_argb(-1, 10).is_none());
    assert!(doc.sample_canvas_argb(512, 10).is_none());

    // 50% layer opacity halves the red channel over white paper.
    let layer = doc.active_layer_id;
    doc.set_layer_opacity(layer, 0.5);
    let half = doc.sample_canvas_argb(100, 100).unwrap();
    let r = (half >> 16) & 0xFF;
    assert!((r as i32 - 255).abs() <= 1);
    let g = (half >> 8) & 0xFF;
    assert!((g as i32 - 128).abs() <= 2, "g={}", g);
}

#[test]
fn legacy_v01_autosave_migration_is_non_destructive() {
    let dir = std::env::temp_dir().join(format!("coni_migrate_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let legacy = dir.join("autosave.coniproj");
    let mut doc = Document::new(1024, 1024, PAPER_CREAM);
    dab_doc(&mut doc, 200.0, 200.0);
    project::save_project(&legacy, &doc).unwrap();
    let legacy_bytes = std::fs::read(&legacy).unwrap();

    let created = project_v2::migrate_legacy_autosave(&dir).unwrap().expect("migrated");
    assert!(created.exists());
    assert!(legacy.exists(), "legacy autosave must never be deleted");
    assert_eq!(std::fs::read(&legacy).unwrap(), legacy_bytes);
    let (loaded, meta) = project_v2::load_document(&created).unwrap();
    assert_eq!(loaded.width, 1024);
    assert_eq!(meta.name, "v0.1 自动保存作品");
    assert_eq!(loaded.composite_rgba(), doc.composite_rgba());

    // The marker prevents duplicate imports on later launches.
    assert!(project_v2::migrate_legacy_autosave(&dir).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn viewport_screen_to_canvas_sample_rotation_and_azimuth() {
    use crate::stylus::RawStylusSample;
    let canvas_w = 512u32;
    let canvas_h = 512u32;
    let canvas_pt = (173.25f32, 241.75f32);
    let canvas_az = 0.7f32;
    for deg in [0.0f32, 90.0, 135.0, 270.0] {
        let rot_deg = deg.to_radians();
        let rot = rot_deg.rem_euclid(std::f32::consts::TAU);
        let mut vp = Viewport::default();
        vp.set_size(1000.0, 800.0, canvas_w, canvas_h);
        vp.set_transform_full(1.5, rot_deg, 37.5, -22.25, canvas_w, canvas_h);
        assert!((vp.rotation - rot).abs() < 1e-5, "deg={deg}");

        let (sx, sy) = vp.canvas_to_screen(canvas_pt.0, canvas_pt.1, canvas_w, canvas_h);
        let raw = RawStylusSample {
            screen_x: sx,
            screen_y: sy,
            pressure: 0.63,
            tilt_rad: 0.41,
            azimuth_rad: canvas_az + vp.rotation,
            timestamp_ms: 12345,
        };
        let t = vp.screen_to_canvas_sample(&raw);
        assert!((t.canvas_x - canvas_pt.0).abs() < 1e-4, "deg={deg} x={}", t.canvas_x);
        assert!((t.canvas_y - canvas_pt.1).abs() < 1e-4, "deg={deg} y={}", t.canvas_y);
        let expected_az = (canvas_az + vp.rotation - vp.rotation).rem_euclid(std::f32::consts::TAU);
        assert!(
            (t.canvas_azimuth_rad - expected_az).abs() < 1e-4,
            "deg={deg} az={} exp={expected_az}",
            t.canvas_azimuth_rad
        );
        assert_eq!(t.pressure, 0.63);
        assert_eq!(t.tilt_rad, 0.41);
        assert_eq!(t.timestamp_ms, 12345);

        // Explicit-dimension variant matches the recorded-canvas variant.
        let t2 = vp.screen_to_canvas_sample_with(&raw, canvas_w, canvas_h);
        assert!((t2.canvas_x - t.canvas_x).abs() < 1e-6);
        assert!((t2.canvas_azimuth_rad - t.canvas_azimuth_rad).abs() < 1e-6);
    }
}

#[test]
fn timed_packed_samples_drop_non_monotonic_and_duplicate_points() {
    use crate::stylus::{parse_packed_timed_samples, TIMED_SAMPLE_STRIDE};
    let mut p = Vec::new();
    let mut push = |x: f32, ts: f32, predicted: bool| {
        p.extend_from_slice(&[x, 10.0, 0.5, 0.0, 0.0, if predicted { 1.0 } else { 0.0 }, ts]);
    };
    push(1.0, 100.0, false);
    push(2.0, 100.0, false); // duplicate -> drop
    push(3.0, 90.0, false);  // regression -> drop
    push(4.0, 108.0, false);
    push(5.0, 108.0, true);  // predicted shares timestamp, keep
    push(6.0, 116.0, false);
    assert_eq!(p.len(), 6 * TIMED_SAMPLE_STRIDE);
    let out = parse_packed_timed_samples(&p, 6);
    assert_eq!(out.len(), 4);
    assert_eq!(out[0].sample.screen_x, 1.0);
    assert_eq!(out[1].sample.screen_x, 4.0);
    assert_eq!(out[2].sample.screen_x, 5.0);
    assert!(out[2].sample.is_predicted);
    assert_eq!(out[3].sample.screen_x, 6.0);
    assert_eq!(out[3].timestamp_ms, 116);
}

#[test]
fn stabilizer_60hz_120hz_arc_and_taper_consistency() {
    use crate::stabilizer::StrokeStabilizer;
    use glam::Vec2;
    use std::f32::consts::TAU;

    let radius = 100.0f32;
    let omega = TAU * 1.5; // rad/s
    let point_at = |t_ms: f32| {
        let a = omega * (t_ms / 1000.0);
        Vec2::new(radius * a.cos(), radius * a.sin())
    };
    let run = |dt_ms: u32| -> (Vec<Vec2>, f32) {
        let mut st = StrokeStabilizer::new();
        st.set_level(1.0);
        let mut t = 0u32;
        let p0 = point_at(0.0);
        st.begin_at(p0, 0.7, 0);
        let mut samples = Vec::new();
        while t < 480 {
            t += dt_ms;
            let p = st.filter_at(point_at(t as f32), 0.7 + 0.3 * (t as f32 / 480.0), t as u64);
            samples.push(p);
        }
        let end = point_at(510.0);
        let tail = st.finish(end, 1.0);
        let mut prev = samples.last().map(|(p, _)| *p).unwrap_or(p0);
        let mut taper_len = 0.0f32;
        for (tp, _) in &tail {
            taper_len += (*tp - prev).length();
            prev = *tp;
        }
        (samples.into_iter().map(|(p, _)| p).collect(), taper_len)
    };
    let (p60, taper60) = run(16);
    let (p120, taper120) = run(8);
    assert_eq!(p60.len(), 30);
    assert_eq!(p120.len(), 60);
    let mut max_pos_diff = 0.0f32;
    for (i, a) in p60.iter().enumerate() {
        let b = p120[i * 2 + 1]; // 120Hz sample at same timestamp (16*(i+1))
        max_pos_diff = max_pos_diff.max((*a - b).length());
    }
    assert!(
        max_pos_diff < 1.0,
        "60Hz vs 120Hz trajectory deviation {max_pos_diff}px"
    );
    assert!(
        (taper60 - taper120).abs() < 1.0,
        "taper length deviation {}px (60={}, 120={})",
        (taper60 - taper120).abs(),
        taper60,
        taper120
    );
}

#[test]
fn cross_tile_200px_dab_rasterizes_seamlessly_across_four_tiles() {
    use crate::tile::{tile_range_for_aabb, TileCoord, TILE_SIZE};
    assert_eq!(tile_range_for_aabb(-1, -1, 0, 0), Some((-1, -1, 0, 0)));
    assert_eq!(tile_range_for_aabb(0, 0, 255, 255), Some((0, 0, 0, 0)));
    assert_eq!(tile_range_for_aabb(256, 256, 256, 256), Some((1, 1, 1, 1)));

    let mut doc = Document::new(512, 512, PAPER_WHITE);
    doc.begin_stroke(
        Tool::Brush,
        200.0,
        1.0,
        0xFFFF0000,
        StrokePoint { x: 256.0, y: 256.0, pressure: 1.0 },
    )
    .unwrap();
    doc.end_stroke().unwrap();
    let layer = doc
        .layers
        .iter()
        .find(|l| l.id == doc.active_layer_id)
        .unwrap();
    for (tx, ty) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let coord = TileCoord::new(tx, ty);
        let tile = layer.tiles.get(&coord).expect("all four seam tiles touched");
        assert!(tile.pixels.chunks_exact(4).any(|p| p[3] > 0));
    }
    let px = |x: i32, y: i32| -> [u8; 4] {
        let coord = TileCoord::new(x.div_euclid(TILE_SIZE as i32), y.div_euclid(TILE_SIZE as i32));
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        let tile = layer.tiles.get(&coord).unwrap();
        let o = (ly * TILE_SIZE + lx) * 4;
        [tile.pixels[o], tile.pixels[o + 1], tile.pixels[o + 2], tile.pixels[o + 3]]
    };
    // Symmetric around the 4-tile seam point (256, 256): no step or crack.
    assert_eq!(px(255, 256)[3], px(256, 256)[3]);
    assert_eq!(px(256, 255)[3], px(256, 256)[3]);
    assert_eq!(px(255, 255)[3], px(256, 256)[3]);
    assert!(px(256, 256)[3] > 200);
    for i in 200..312 {
        let a = px(i, 256)[3] as i32;
        let b = px(i + 1, 256)[3] as i32;
        assert!((a - b).abs() <= 8, "discontinuity at x={i}: {a} -> {b}");
    }
    // Pixel-centre mapping: solid interior pixel fully opaque.
    assert_eq!(px(256, 256), [255, 0, 0, 255]);
}

#[test]
fn premultiplied_invariant_and_low_flow_multi_stroke_halo() {
    use crate::brush_studio::{builtin_brushes, DynamicMapping};
    use crate::tile::TILE_SIZE;

    let check_doc = |doc: &Document, label: &str| {
        for layer in &doc.layers {
            if layer.is_background {
                continue;
            }
            for (coord, tile) in &layer.tiles {
                for (i, p) in tile.pixels.chunks_exact(4).enumerate() {
                    assert!(
                        p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3],
                        "{label}: premul violation at {coord} px {i}: {p:?}"
                    );
                }
            }
        }
        let comp = doc.composite_rgba();
        for p in comp.chunks_exact(4) {
            if p[3] > 0 {
                let r = p[0] as u32;
                let g = p[1] as u32;
                let b = p[2] as u32;
                let a = p[3] as u32;
                assert!(r <= 255, "composite channel");
                assert!(a <= 255);
                let _ = (g, b);
            }
        }
    };

    // Low-flow (<20%) semi-transparent red/blue brush over transparent and
    // semi-transparent backgrounds, repeated 20 strokes.
    for &(bg, label) in &[(0x00000000u32, "transparent"), (0x80336699u32, "translucent")] {
        for palette in [&[0x80FF0000u32, 0x800000FFu32][..], &[0x80FF0000u32, 0x80FF0000u32][..]] {
            let mut doc = Document::new(256, 256, bg);
            let mut brush = builtin_brushes()
                .into_iter()
                .find(|b| b.uuid == "builtin-sketch-01")
                .unwrap();
            brush.flow_dynamics = DynamicMapping::fixed(0.15);
            brush.opacity_dynamics = DynamicMapping::fixed(1.0);
            brush.grain_enabled = false;
            brush.taper_start = 0.0;
            brush.taper_end = 0.0;
            for stroke_i in 0..20 {
                let color = palette[stroke_i % palette.len()];
                let p0 = StrokePoint { x: 60.0, y: 128.0, pressure: 0.8 };
                doc.begin_stroke_v07(&brush, 40.0, 0.5, color, p0, 0.0, 0.0)
                    .unwrap();
                for i in 1..=16 {
                    doc.stroke_to(StrokePoint {
                        x: 60.0 + i as f32 * 8.0,
                        y: 128.0,
                        pressure: 0.8,
                    });
                }
                doc.end_stroke();
                check_doc(&doc, label);
            }
            let layer = doc
                .layers
                .iter()
                .find(|l| l.id == doc.active_layer_id)
                .unwrap();
            // Pure red repeated low-flow strokes on a transparent layer must
            // keep unpremultiplied green/blue near zero (no gray/black halo).
            if bg == 0 && palette[0] == palette[1] {
                let mut checked = 0;
                for tile in layer.tiles.values() {
                    for p in tile.pixels.chunks_exact(4) {
                        if p[3] >= 8 {
                            assert!(
                                p[1] as u32 * 100 <= p[3] as u32 * 12
                                    && p[2] as u32 * 100 <= p[3] as u32 * 12,
                                "washed-out/black halo pixel: {p:?}"
                            );
                            checked += 1;
                        }
                    }
                }
                assert!(checked > 100);
            }
        }
        let _ = TILE_SIZE;
    }

    // Legacy preset path (stamp_dab) repeated 20 strokes.
    let mut doc = Document::new(256, 256, 0x00000000);
    for i in 0..20 {
        let color = if i % 2 == 0 { 0x80FF0000 } else { 0x800000FF };
        doc.begin_stroke(
            Tool::Brush,
            30.0,
            0.5,
            color,
            StrokePoint { x: 80.0, y: 128.0, pressure: 1.0 },
        )
        .unwrap();
        for k in 1..=8 {
            doc.stroke_to(StrokePoint {
                x: 80.0 + k as f32 * 10.0,
                y: 128.0,
                pressure: 1.0,
            });
        }
        doc.end_stroke();
        check_doc(&doc, "legacy");
    }
}

#[test]
fn dab_falloff_matches_glsl_smoothstep_formula_within_1_255() {
    use crate::brush::dab_falloff;
    // CPU mirror of the GLSL fragment computation:
    //   inner = min(clamp(h,0,1)*0.98, 0.98)
    //   falloff = 1.0 - smoothstep(inner, 1.0, d)
    let glsl_falloff = |d: f32, h: f32| -> f32 {
        if d >= 1.0 {
            return 0.0;
        }
        let inner = (h.clamp(0.0, 1.0) * 0.98_f32).min(0.98);
        let t = ((d - inner) / (1.0 - inner)).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    };
    let mut max_diff = 0.0_f32;
    for hi in 0..=20 {
        let h = hi as f32 / 20.0;
        for di in 0..=200 {
            let d = di as f32 / 200.0;
            let cpu = dab_falloff(d, h);
            let gpu = glsl_falloff(d, h);
            let diff = (cpu - gpu).abs();
            max_diff = max_diff.max(diff);
            assert!(diff <= 1.0 / 255.0, "h={h} d={d} cpu={cpu} gpu={gpu}");
        }
    }
    assert!(max_diff <= 1.0 / 255.0);
    // Boundary properties.
    assert_eq!(dab_falloff(0.0, 0.8), 1.0);
    assert_eq!(dab_falloff(1.0, 0.8), 0.0);
    assert_eq!(dab_falloff(1.2, 0.8), 0.0);
    // Higher hardness keeps a larger solid core.
    assert!(dab_falloff(0.5, 0.9) > dab_falloff(0.5, 0.1));
}
