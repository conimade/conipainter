//! v1.0.2 Willow Leaf (Lasso Fill) brush acceptance tests (FR-WL01..FR-WL05).

use crate::blender::BrushBlendParams;
use crate::brush::StrokePoint;
use crate::brush_studio::{
    builtin_brushes, BrushDescriptor, BrushLibrary, DynamicMapping, WillowBrushSettings,
    PACK_MAGIC, PACK_VERSION,
};
use crate::document::Document;
use crate::tile::{TileCoord, TileData, TILE_SIZE};
use crate::willow_brush::{
    rasterize_polygon_coverage, rasterize_willow_preview, WillowBrushParams, WillowContourBuilder,
    WillowFillMode, WindingRule, MAX_PREVIEW_DIMENSION, MIN_TRIGGER_DISPLACEMENT_PX,
};
use glam::Vec2;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "conipainter_test_v102_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn builtin(uuid: &str) -> BrushDescriptor {
    builtin_brushes()
        .into_iter()
        .find(|b| b.uuid == uuid)
        .expect("builtin brush")
}

fn flat_willow_desc(uuid: &str) -> BrushDescriptor {
    let mut d = builtin(uuid);
    d.willow.contour_smooth = 0.0;
    d.willow.edge_feather_px = 0.0;
    d.grain_enabled = false;
    d
}

fn sp(x: f32, y: f32, pressure: f32) -> StrokePoint {
    StrokePoint { x, y, pressure }
}

fn begin_willow(
    doc: &mut Document,
    desc: &BrushDescriptor,
    size: f32,
    opacity: f32,
    color: u32,
    first: StrokePoint,
) {
    doc.begin_stroke_v07(desc, size, opacity, color, first, 0.0, 0.0)
        .expect("begin willow stroke");
}

fn paint_willow(
    doc: &mut Document,
    desc: &BrushDescriptor,
    size: f32,
    opacity: f32,
    color: u32,
    pts: &[StrokePoint],
) -> (Option<u32>, Vec<TileCoord>) {
    begin_willow(doc, desc, size, opacity, color, pts[0]);
    for p in &pts[1..] {
        doc.stroke_to(*p);
    }
    doc.end_stroke_and_tiles()
}

fn fill_tile(doc: &mut Document, layer_id: u32, coord: TileCoord, rgba: [u8; 4], x_end: usize) {
    let idx = doc.layer_index(layer_id).unwrap();
    let tile = doc.layers[idx].get_tile_mut(coord);
    for y in 0..TILE_SIZE {
        for x in 0..x_end {
            let off = TileData::pixel_offset(x, y);
            tile.pixels[off..off + 4].copy_from_slice(&rgba);
        }
    }
}

fn layer_pixel(doc: &Document, layer_id: u32, x: u32, y: u32) -> [u8; 4] {
    let layer = doc.layer(layer_id).unwrap();
    let coord = TileCoord::new((x / TILE_SIZE as u32) as i32, (y / TILE_SIZE as u32) as i32);
    let Some(tile) = layer.tiles.get(&coord) else {
        return [0, 0, 0, 0];
    };
    let lx = (x as usize) % TILE_SIZE;
    let ly = (y as usize) % TILE_SIZE;
    let off = TileData::pixel_offset(lx, ly);
    [
        tile.pixels[off],
        tile.pixels[off + 1],
        tile.pixels[off + 2],
        tile.pixels[off + 3],
    ]
}

fn rect_pts(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<StrokePoint> {
    vec![
        sp(x0, y0, 1.0),
        sp(x1, y0, 1.0),
        sp(x1, y1, 1.0),
        sp(x0, y1, 1.0),
    ]
}

// ------------------------------------------------------------------ presets / descriptor

#[test]
fn frwl03_builtin_willow_presets_and_descriptor_roundtrip() {
    let brushes = builtin_brushes();
    assert_eq!(brushes.len(), 39);
    let expected = [
        ("builtin-willow-36", "经典柳叶剪影笔", "水墨", false, 0u32),
        ("builtin-willow-37", "发丝精细柳叶笔", "水墨", false, 1u32),
        ("builtin-willow-38", "水墨飞白柳叶笔", "水墨", false, 1u32),
        ("builtin-willow-39", "柳叶橡皮", "橡皮", true, 0u32),
    ];
    for (uuid, name, category, eraser, mode) in expected {
        let b = brushes.iter().find(|b| b.uuid == uuid).expect("willow preset");
        assert_eq!(b.name, name);
        assert_eq!(b.category, category);
        assert_eq!(b.is_eraser, eraser);
        assert!(b.willow.enabled, "{} must be a Willow preset", uuid);
        assert_eq!(b.willow.fill_mode, mode);
        assert!(b.willow.max_width_px > 0.0);
        assert!(b.willow.taper_sharpness >= 0.0 && b.willow.taper_sharpness <= 1.0);
        assert!(b.willow.contour_smooth >= 0.0 && b.willow.contour_smooth <= 1.0);
        assert!(b.willow.edge_feather_px >= 0.0 && b.willow.edge_feather_px <= 20.0);
        let round = BrushDescriptor::from_json(&b.to_json()).unwrap();
        assert_eq!(round.willow, b.willow);
    }

    // Old descriptor JSON without a willow block defaults to disabled.
    let mut value: serde_json::Value =
        serde_json::from_str(&builtin("builtin-willow-36").to_json()).unwrap();
    value.as_object_mut().unwrap().remove("willow");
    let legacy = BrushDescriptor::from_json(&value.to_string()).unwrap();
    assert_eq!(legacy.willow, WillowBrushSettings::default());
    assert!(!legacy.willow.enabled);

    // Out-of-range values are sanitized on load.
    let mut bad: serde_json::Value =
        serde_json::from_str(&builtin("builtin-willow-36").to_json()).unwrap();
    bad["willow"]["fill_mode"] = serde_json::json!(9);
    bad["willow"]["winding_rule"] = serde_json::json!(9);
    bad["willow"]["max_width_px"] = serde_json::json!(9999.0);
    bad["willow"]["taper_sharpness"] = serde_json::json!(-1.0);
    bad["willow"]["contour_smooth"] = serde_json::json!(2.0);
    bad["willow"]["edge_feather_px"] = serde_json::json!(100.0);
    let clean = BrushDescriptor::from_json(&bad.to_string()).unwrap();
    assert_eq!(clean.willow.fill_mode, 1);
    assert_eq!(clean.willow.winding_rule, 1);
    assert_eq!(clean.willow.max_width_px, 300.0);
    assert_eq!(clean.willow.taper_sharpness, 0.0);
    assert_eq!(clean.willow.contour_smooth, 1.0);
    assert_eq!(clean.willow.edge_feather_px, 20.0);
}

// ------------------------------------------------------------------ builder + rasterizer

#[test]
fn frwl01_wl02_contour_builder_modes_and_min_displacement() {
    let mut params = WillowBrushParams::default();
    params.mode = WillowFillMode::PressureProfile;
    params.max_width_px = 40.0;
    params.taper_sharpness = 0.6;
    params.contour_smooth = 0.0;
    let mut b = WillowContourBuilder::new(params.clone());
    b.push_point(Vec2::new(100.0, 100.0), 0.5);
    b.push_point(Vec2::new(100.2, 100.1), 0.5); // <0.5px duplicate filtered
    assert_eq!(b.raw_points().len(), 1);
    b.push_point(Vec2::new(101.0, 100.0), 0.5);
    b.push_point(Vec2::new(102.0, 100.0), 0.5);
    // Three points spanning only 2px <3px trigger displacement.
    assert!(!b.meets_min_displacement());
    assert_eq!(MIN_TRIGGER_DISPLACEMENT_PX, 3.0);
    assert_eq!(b.raw_points().len(), 3);

    let mut poly_builder = WillowContourBuilder::new(params.clone());
    for x in 0..=20 {
        poly_builder.push_point(Vec2::new(100.0 + x as f32 * 5.0, 200.0), 1.0);
    }
    assert!(poly_builder.meets_min_displacement());
    let poly = poly_builder.build_closed_polygon();
    assert_eq!(poly.len(), 21 * 2);
    // Straight horizontal spine: normal is (0,1), giving a symmetric leaf
    // which is widest in the middle and tapers to sharp tips.
    let n = 21usize;
    let width_at = |i: usize| (poly[i] - poly[2 * n - 1 - i]).length();
    let tip = width_at(0);
    let mid = width_at(n / 2);
    let near_tip = width_at(2);
    assert!(tip < 1e-3, "tip width {}", tip);
    assert!(mid > 25.0 && mid <= 40.0 + 1e-3, "mid width {}", mid);
    assert!(near_tip < mid * 0.6, "near tip {} vs mid {}", near_tip, mid);
    let mid_l = poly[n / 2];
    let mid_r = poly[2 * n - 1 - n / 2];
    assert!(
        (mid_l.y - 200.0 - (200.0 - mid_r.y)).abs() < 1e-4,
        "symmetric envelope"
    );

    // Mode A = smoothed gesture ring.
    params.mode = WillowFillMode::LassoEnvelope;
    params.contour_smooth = 0.0;
    let mut lasso = WillowContourBuilder::new(params);
    for (x, y) in [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0)] {
        lasso.push_point(Vec2::new(x, y), 1.0);
    }
    assert_eq!(
        lasso.build_closed_polygon(),
        vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(20.0, 20.0)
        ]
    );
}

#[test]
fn frwl01_winding_rules_ssaa_and_feather() {
    // Two nested same-orientation squares: NonZero fills the center,
    // EvenOdd leaves a hole.
    let mut ring = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(100.0, 0.0),
        Vec2::new(100.0, 100.0),
        Vec2::new(0.0, 100.0),
    ];
    ring.extend([
        Vec2::new(25.0, 25.0),
        Vec2::new(75.0, 25.0),
        Vec2::new(75.0, 75.0),
        Vec2::new(25.0, 75.0),
    ]);
    let nz = rasterize_polygon_coverage(&ring, 128, 128, WindingRule::NonZero, 0.0);
    let eo = rasterize_polygon_coverage(&ring, 128, 128, WindingRule::EvenOdd, 0.0);
    assert_eq!(nz.get(50, 50), 255);
    assert_eq!(nz.get(10, 10), 255);
    assert_eq!(nz.get(120, 120), 0);
    assert_eq!(eo.get(50, 50), 0);
    assert_eq!(eo.get(10, 10), 255);

    // Fractional diagonal edge produces intermediate coverage (4x SSAA).
    let tri = vec![
        Vec2::new(10.25, 10.25),
        Vec2::new(40.25, 10.25),
        Vec2::new(40.25, 40.25),
    ];
    let cov = rasterize_polygon_coverage(&tri, 64, 64, WindingRule::NonZero, 0.0);
    assert_eq!(cov.get(35, 15), 255);
    let partial = cov.pixels.iter().filter(|&&v| v > 0 && v < 255).count();
    assert!(partial > 20, "expected AA partial coverage pixels, got {}", partial);

    // Feather spreads coverage outside the hard edge.
    let sq = vec![
        Vec2::new(20.0, 20.0),
        Vec2::new(60.0, 20.0),
        Vec2::new(60.0, 60.0),
        Vec2::new(20.0, 60.0),
    ];
    let hard = rasterize_polygon_coverage(&sq, 96, 96, WindingRule::NonZero, 0.0);
    let soft = rasterize_polygon_coverage(&sq, 96, 96, WindingRule::NonZero, 6.0);
    assert_eq!(hard.get(18, 40), 0);
    assert!(soft.get(18, 40) > 0, "feather should bleed outside edge");
    assert!(hard.get(22, 40) > soft.get(22, 40));
}

#[test]
fn frwl01_preview_downscale_premultiplied_and_eraser_alpha() {
    let mut params = WillowBrushParams::default();
    params.contour_smooth = 0.0;
    let big = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(4096.0, 0.0),
        Vec2::new(4096.0, 4096.0),
        Vec2::new(0.0, 4096.0),
    ];
    let preview = rasterize_willow_preview(&big, &params, 0xFFFF_0000, 1.0, false, 4096, 4096, 7)
        .expect("preview");
    assert_eq!(preview.revision, 7);
    assert!(preview.tex_width <= MAX_PREVIEW_DIMENSION);
    assert!(preview.tex_height <= MAX_PREVIEW_DIMENSION);
    assert_eq!(
        preview.tex_width.max(preview.tex_height),
        MAX_PREVIEW_DIMENSION
    );
    assert_eq!(
        preview.pixels.len(),
        preview.tex_width as usize * preview.tex_height as usize * 4
    );
    // Premultiplied RGBA: RGB <= A everywhere, and center is filled.
    let mut filled = 0;
    for px in preview.pixels.chunks_exact(4) {
        assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        if px[3] > 0 {
            filled += 1;
        }
    }
    assert!(filled > 0);
    let c = ((preview.tex_height / 2) * preview.tex_width + preview.tex_width / 2) as usize * 4;
    assert_eq!(preview.pixels[c + 3], 255);
    assert_eq!(preview.pixels[c], 255);

    // Eraser preview is rendered as a semi-transparent highlight (0.45 alpha).
    let small = vec![
        Vec2::new(10.0, 10.0),
        Vec2::new(110.0, 10.0),
        Vec2::new(110.0, 110.0),
        Vec2::new(10.0, 110.0),
    ];
    let normal =
        rasterize_willow_preview(&small, &params, 0xFF00_8000, 1.0, false, 256, 256, 1).unwrap();
    let eraser =
        rasterize_willow_preview(&small, &params, 0xFF00_8000, 1.0, true, 256, 256, 1).unwrap();
    let sample = ((50 * normal.tex_width + 50) as usize) * 4;
    assert!(normal.pixels[sample + 3] >= 254);
    let ea = eraser.pixels[sample + 3] as f32 / 255.0;
    assert!((ea - 0.45).abs() < 0.03, "eraser preview alpha {}", ea);
}

// ------------------------------------------------------------------ document lifecycle

#[test]
fn frwl01_mode_a_preview_bake_undo_redo_and_cancel() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let desc = flat_willow_desc("builtin-willow-36");
    let pts = rect_pts(40.0, 40.0, 200.0, 200.0);
    let rev0 = doc.willow_revision;
    begin_willow(&mut doc, &desc, 48.0, 1.0, 0xFF00_00FF, pts[0]);
    // No tiles are written until touch-up.
    assert!(doc.layer(layer_id).unwrap().tiles.is_empty());
    doc.stroke_to(pts[1]);
    doc.stroke_to(pts[2]);
    let p_preview = doc.willow_preview().expect("live preview while dragging");
    assert!(doc.willow_revision > rev0);
    assert_eq!(p_preview.revision, doc.willow_revision);
    assert!(p_preview.pixels.iter().any(|&v| v > 0));
    doc.stroke_to(pts[3]);
    assert!(doc.layer(layer_id).unwrap().tiles.is_empty());
    assert_eq!(doc.history.undo_depth(), 0);

    let (ended_layer, touched) = doc.end_stroke_and_tiles();
    assert_eq!(ended_layer, Some(layer_id));
    assert!(!touched.is_empty());
    assert!(doc.willow_preview().is_none());
    assert_eq!(doc.history.undo_depth(), 1);
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), [0, 0, 255, 255]);
    assert_eq!(layer_pixel(&doc, layer_id, 20, 20)[3], 0);

    assert!(doc.undo());
    assert_eq!(doc.history.undo_depth(), 0);
    assert_eq!(doc.history.redo_depth(), 1);
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120)[3], 0);
    assert!(doc.redo());
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), [0, 0, 255, 255]);

    // Cancel discards in-flight preview with no tile mutation or undo entry.
    let depth = doc.history.undo_depth();
    let before = layer_pixel(&doc, layer_id, 120, 120);
    begin_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFFFF_0000,
        sp(30.0, 30.0, 1.0),
    );
    doc.stroke_to(sp(230.0, 30.0, 1.0));
    doc.stroke_to(sp(230.0, 230.0, 1.0));
    assert!(doc.willow_preview().is_some());
    let _ = doc.cancel_stroke();
    assert!(doc.willow_preview().is_none());
    assert_eq!(doc.history.undo_depth(), depth);
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), before);
}

#[test]
fn frwl03_min_displacement_discarded_on_touch_up() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let desc = flat_willow_desc("builtin-willow-36");
    begin_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_00FF,
        sp(100.0, 100.0, 1.0),
    );
    doc.stroke_to(sp(101.0, 100.0, 1.0));
    doc.stroke_to(sp(100.5, 100.8, 1.0));
    doc.stroke_to(sp(101.2, 100.3, 1.0));
    let (layer, touched) = doc.end_stroke_and_tiles();
    assert_eq!(layer, None);
    assert!(touched.is_empty());
    assert_eq!(doc.history.undo_depth(), 0);
    assert!(doc.layer(layer_id).unwrap().tiles.is_empty());
    assert!(doc.willow_preview().is_none());
}

#[test]
fn frwl02_mode_b_pressure_leaf_bake() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let mut desc = flat_willow_desc("builtin-willow-37");
    assert_eq!(desc.willow.fill_mode, 1);
    desc.willow.max_width_px = 40.0;
    let pts = vec![
        sp(50.0, 128.0, 1.0),
        sp(100.0, 128.0, 1.0),
        sp(150.0, 128.0, 1.0),
        sp(200.0, 128.0, 1.0),
    ];
    let (ended, _) = paint_willow(&mut doc, &desc, 40.0, 1.0, 0xFF00_0000, &pts);
    assert_eq!(ended, Some(layer_id));
    // Widest at the middle, absent outside the leaf envelope, tapered to tips.
    let mid = layer_pixel(&doc, layer_id, 125, 128);
    let above = layer_pixel(&doc, layer_id, 125, 105);
    let tip = layer_pixel(&doc, layer_id, 52, 128);
    assert_eq!(mid[3], 255, "midline should be filled");
    assert_eq!(above[3], 0, "outside leaf width must stay transparent");
    assert!(tip[3] < mid[3], "tip alpha {} vs mid {}", tip[3], mid[3]);
}

#[test]
fn frwl05_willow_eraser_destination_out_and_undo() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let coord = TileCoord::new(0, 0);
    fill_tile(&mut doc, layer_id, coord, [255, 0, 0, 255], TILE_SIZE);
    let desc = flat_willow_desc("builtin-willow-39");
    assert!(desc.is_eraser);
    assert!(desc.willow.enabled);
    let (ended, _) = paint_willow(
        &mut doc,
        &desc,
        36.0,
        1.0,
        0xFF00_0000,
        &rect_pts(80.0, 80.0, 170.0, 170.0),
    );
    assert_eq!(ended, Some(layer_id));
    assert_eq!(doc.history.undo_depth(), 1);
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), [0, 0, 0, 0]);
    assert_eq!(layer_pixel(&doc, layer_id, 10, 10), [255, 0, 0, 255]);
    assert!(doc.undo());
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), [255, 0, 0, 255]);
    assert!(doc.redo());
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), [0, 0, 0, 0]);
}

#[test]
fn frwl04_alpha_lock_preserves_alpha_and_blocks_eraser() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let coord = TileCoord::new(0, 0);
    fill_tile(&mut doc, layer_id, coord, [200, 0, 0, 128], TILE_SIZE);
    assert!(doc.set_layer_alpha_locked(layer_id, true));
    let depth = doc.history.undo_depth();
    let desc = flat_willow_desc("builtin-willow-36");
    let (ended, _) = paint_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_00FF,
        &rect_pts(60.0, 60.0, 180.0, 180.0),
    );
    assert_eq!(ended, Some(layer_id));
    assert_eq!(doc.history.undo_depth(), depth + 1);
    let px = layer_pixel(&doc, layer_id, 120, 120);
    assert_eq!(px[3], 128, "alpha lock must preserve base alpha");
    assert!(px[0] < 130, "red should fade toward blue, got {:?}", px);
    assert!(px[2] > 110, "blue should be deposited, got {:?}", px);
    // Outside the polygon stays untouched.
    assert_eq!(layer_pixel(&doc, layer_id, 10, 10), [200, 0, 0, 128]);

    // Alpha-locked eraser is a no-op (no history entry).
    let eraser = flat_willow_desc("builtin-willow-39");
    let depth2 = doc.history.undo_depth();
    let (ended, touched) = paint_willow(
        &mut doc,
        &eraser,
        36.0,
        1.0,
        0xFF00_0000,
        &rect_pts(80.0, 80.0, 170.0, 170.0),
    );
    assert_eq!(ended, None);
    assert!(touched.is_empty());
    assert_eq!(doc.history.undo_depth(), depth2);
    assert_eq!(layer_pixel(&doc, layer_id, 120, 120), px);
}

#[test]
fn frwl04_clipping_mask_isolates_willow_fill() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let base_id = doc.active_layer_id;
    // Base: opaque red on left half, transparent on right half.
    fill_tile(&mut doc, base_id, TileCoord::new(0, 0), [255, 0, 0, 255], 128);
    let clipped_id = doc.add_layer().unwrap();
    assert!(doc.set_layer_clipped(clipped_id, true));
    let depth = doc.history.undo_depth();
    let desc = flat_willow_desc("builtin-willow-36");
    let (ended, _) = paint_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_00FF,
        &rect_pts(20.0, 20.0, 220.0, 220.0),
    );
    assert_eq!(ended, Some(clipped_id));
    assert_eq!(doc.history.undo_depth(), depth + 1);
    assert_eq!(layer_pixel(&doc, clipped_id, 60, 120), [0, 0, 255, 255]);
    assert_eq!(layer_pixel(&doc, clipped_id, 190, 120)[3], 0);
    assert_eq!(layer_pixel(&doc, base_id, 60, 120), [255, 0, 0, 255]);
    assert!(doc.undo());
    assert_eq!(layer_pixel(&doc, clipped_id, 60, 120)[3], 0);

    // Hidden clipping base prevents the bake entirely.
    assert!(doc.redo());
    assert!(doc.set_layer_visibility(base_id, false));
    let depth2 = doc.history.undo_depth();
    let (ended, touched) = paint_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_FF00,
        &rect_pts(20.0, 20.0, 220.0, 220.0),
    );
    assert_eq!(ended, None);
    assert!(touched.is_empty());
    assert_eq!(doc.history.undo_depth(), depth2);
}

#[test]
fn frwl04_paper_grain_modulates_willow_coverage() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let mut desc = flat_willow_desc("builtin-willow-36");
    desc.grain_enabled = true;
    desc.grain_penetration = 0.6;
    desc.grain_blend_mode = 0;
    let (ended, _) = paint_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_0000,
        &rect_pts(20.0, 20.0, 230.0, 230.0),
    );
    assert_eq!(ended, Some(layer_id));
    let mut distinct = std::collections::HashSet::new();
    let mut min_a = 255u8;
    let mut max_a = 0u8;
    for y in (30..220).step_by(3) {
        for x in (30..220).step_by(3) {
            let a = layer_pixel(&doc, layer_id, x, y)[3];
            distinct.insert(a);
            min_a = min_a.min(a);
            max_a = max_a.max(a);
        }
    }
    assert!(max_a > 0, "grain stroke must paint");
    assert!(min_a < max_a, "paper grain should modulate alpha");
    assert!(distinct.len() > 3, "expected varied grain alpha, got {}", distinct.len());
    assert_eq!(layer_pixel(&doc, layer_id, 5, 5)[3], 0);
}

#[test]
fn frwl04_impasto_height_and_undo() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let desc = builtin("builtin-willow-36");
    assert!(desc.impasto_depth > 0.0);
    let (ended, _) = paint_willow(
        &mut doc,
        &desc,
        48.0,
        1.0,
        0xFF00_0000,
        &rect_pts(40.0, 40.0, 200.0, 200.0),
    );
    assert_eq!(ended, Some(layer_id));
    let idx = doc.layer_index(layer_id).unwrap();
    assert!(!doc.layers[idx].impasto_tiles.is_empty());
    let max_h = doc.layers[idx]
        .impasto_tiles
        .values()
        .flat_map(|t| t.heights.iter().copied())
        .fold(0.0f32, f32::max);
    assert!(max_h > 0.0, "Willow bake should deposit impasto height");
    assert!(doc.undo());
    let idx = doc.layer_index(layer_id).unwrap();
    assert!(doc.layers[idx].impasto_tiles.is_empty());
    assert!(doc.redo());
    let idx = doc.layer_index(layer_id).unwrap();
    assert!(!doc.layers[idx].impasto_tiles.is_empty());
}

// ------------------------------------------------------------------ legacy pack compatibility

#[derive(Serialize)]
struct LegacyMapping {
    pressure_weight: f32,
    speed_weight: f32,
    tilt_weight: f32,
    random_jitter: f32,
    min_value: f32,
}

impl From<DynamicMapping> for LegacyMapping {
    fn from(m: DynamicMapping) -> Self {
        Self {
            pressure_weight: m.pressure_weight,
            speed_weight: m.speed_weight,
            tilt_weight: m.tilt_weight,
            random_jitter: m.random_jitter,
            min_value: m.min_value,
        }
    }
}

#[derive(Serialize)]
struct LegacyBlend {
    resaturation: f32,
    bleed: f32,
    pickup_drag: f32,
    sample_all_layers: bool,
}

impl From<BrushBlendParams> for LegacyBlend {
    fn from(b: BrushBlendParams) -> Self {
        Self {
            resaturation: b.resaturation,
            bleed: b.bleed,
            pickup_drag: b.pickup_drag,
            sample_all_layers: b.sample_all_layers,
        }
    }
}

/// Exact v1.0.1 (pack version 3) bincode descriptor layout, without willow.
#[derive(Serialize)]
struct LegacyDescriptorV10 {
    uuid: String,
    name: String,
    category: String,
    is_built_in: bool,
    is_eraser: bool,
    dab_texture_id: u32,
    roundness: f32,
    base_angle_deg: f32,
    follow_stroke_dir: bool,
    default_size: f32,
    spacing_ratio: f32,
    scatter_radius: f32,
    count_per_step: u32,
    taper_start: f32,
    taper_end: f32,
    size_dynamics: LegacyMapping,
    opacity_dynamics: LegacyMapping,
    flow_dynamics: LegacyMapping,
    angle_jitter: f32,
    grain_enabled: bool,
    grain_penetration: f32,
    grain_blend_mode: u8,
    wet_edge_strength: f32,
    wet_edge_width: f32,
    hue_jitter: f32,
    saturation_jitter: f32,
    brightness_jitter: f32,
    blend_enabled: bool,
    blend: LegacyBlend,
    impasto_depth: f32,
}

#[derive(Serialize)]
struct LegacyTexture {
    texture_id: u32,
    pixels: Vec<u8>,
}

#[derive(Serialize)]
struct LegacyPayloadV10 {
    schema_version: u32,
    brushes: Vec<LegacyDescriptorV10>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<LegacyTexture>,
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[test]
fn frwl03_v101_pack_version_3_imports_losslessly_with_default_willow() {
    assert_eq!(PACK_VERSION, 4);
    let legacy = LegacyDescriptorV10 {
        uuid: "legacy-v10-1".to_string(),
        name: "旧版1.0.1画笔".to_string(),
        category: "油画".to_string(),
        is_built_in: false,
        is_eraser: false,
        dab_texture_id: 0,
        roundness: 0.8,
        base_angle_deg: 15.0,
        follow_stroke_dir: true,
        default_size: 20.0,
        spacing_ratio: 0.1,
        scatter_radius: 0.0,
        count_per_step: 1,
        taper_start: 0.1,
        taper_end: 0.2,
        size_dynamics: DynamicMapping::fixed(0.9).into(),
        opacity_dynamics: DynamicMapping::fixed(1.0).into(),
        flow_dynamics: DynamicMapping::fixed(0.8).into(),
        angle_jitter: 3.0,
        grain_enabled: true,
        grain_penetration: 0.42,
        grain_blend_mode: 1,
        wet_edge_strength: 0.0,
        wet_edge_width: 0.1,
        hue_jitter: 0.0,
        saturation_jitter: 0.0,
        brightness_jitter: 0.0,
        blend_enabled: true,
        blend: LegacyBlend {
            resaturation: 0.42,
            bleed: 0.63,
            pickup_drag: 0.77,
            sample_all_layers: true,
        },
        impasto_depth: 0.42,
    };
    let payload = LegacyPayloadV10 {
        schema_version: 1,
        brushes: vec![legacy],
        thumbnails: vec![Vec::new()],
        textures: vec![],
    };
    let raw = bincode::serialize(&payload).unwrap();
    let compressed = lz4_flex::compress_prepend_size(&raw);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(PACK_MAGIC);
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&(payload.brushes.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&crc32_ieee(&raw).to_le_bytes());
    bytes.extend_from_slice(&compressed);

    let dir = temp_dir("v10pack");
    let path = dir.join("v101.conibrush");
    fs::write(&path, &bytes).unwrap();
    let mut lib = BrushLibrary::load(Some(&dir));
    let imported = lib.import_pack(&path).expect("v1.0.1 pack must import");
    assert_eq!(imported, 1);
    let found = lib
        .all_brushes()
        .into_iter()
        .find(|b| b.name == "旧版1.0.1画笔")
        .expect("imported brush present");
    assert!(!found.willow.enabled);
    assert_eq!(found.willow, WillowBrushSettings::default());
    assert_eq!(found.impasto_depth, 0.42);
    assert!(found.blend_enabled);
    assert_eq!(found.blend.resaturation, 0.42);
    assert_eq!(found.blend.bleed, 0.63);
    assert_eq!(found.blend.pickup_drag, 0.77);
    assert!(found.blend.sample_all_layers);
    assert_eq!(found.grain_blend_mode, 1);
    assert_eq!(found.dab_texture_id, 0);

    // Re-export uses the new current pack version.
    let out = lib.export_pack_bytes(&[found.uuid.clone()]).unwrap();
    assert_eq!(
        u16::from_le_bytes([out[8], out[9]]),
        PACK_VERSION,
        "re-export uses pack version 4"
    );
    let _ = fs::remove_dir_all(&dir);
}
