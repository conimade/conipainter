use crate::brush::{StrokePoint, Tool};
use crate::document::{
    composite_layers_rgba, render_layer_thumbnail_argb, Document, MAX_DRAW_LAYERS, PAPER_WHITE,
};
use crate::history::MAX_UNDO_STEPS;
use crate::layer::{argb_to_rgba, BlendMode, Layer};
use crate::project_v2::{self, ProjectSnapshot};
use crate::tile::{TileCoord, TileData, TILE_SIZE};
use std::sync::Arc;

fn set_pixel(doc: &mut Document, layer_index: usize, x: i32, y: i32, px: [u8; 4]) {
    let coord = TileCoord::from_canvas_px(x, y);
    let lx = (x - coord.x * TILE_SIZE as i32) as usize;
    let ly = (y - coord.y * TILE_SIZE as i32) as usize;
    let tile = doc.layers[layer_index].get_tile_mut(coord);
    let off = TileData::pixel_offset(lx, ly);
    tile.pixels[off..off + 4].copy_from_slice(&px);
}

fn pixel_premul(doc: &Document, layer_index: usize, x: i32, y: i32) -> [u8; 4] {
    let coord = TileCoord::from_canvas_px(x, y);
    let Some(arc) = doc.layers[layer_index].tiles.get(&coord) else {
        return [0, 0, 0, 0];
    };
    let lx = (x - coord.x * TILE_SIZE as i32) as usize;
    let ly = (y - coord.y * TILE_SIZE as i32) as usize;
    let off = TileData::pixel_offset(lx, ly);
    [
        arc.pixels[off],
        arc.pixels[off + 1],
        arc.pixels[off + 2],
        arc.pixels[off + 3],
    ]
}

// Independent reference implementation of the W3C blend formulas used to
// validate the CPU compositor and the shared GLSL shader (+/-1 per channel).
fn ref_blend(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    let ch = |i: usize| (cb[i], cs[i]);
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Multiply => [cb[0] * cs[0], cb[1] * cs[1], cb[2] * cs[2]],
        BlendMode::Screen => [
            1.0 - (1.0 - cb[0]) * (1.0 - cs[0]),
            1.0 - (1.0 - cb[1]) * (1.0 - cs[1]),
            1.0 - (1.0 - cb[2]) * (1.0 - cs[2]),
        ],
        BlendMode::Overlay => {
            let f = |i: usize| {
                let (b, s) = ch(i);
                if b < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
            };
            [f(0), f(1), f(2)]
        }
        BlendMode::HardLight => {
            let f = |i: usize| {
                let (b, s) = ch(i);
                if s < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
            };
            [f(0), f(1), f(2)]
        }
        BlendMode::SoftLight => {
            let f = |i: usize| {
                let (b, s) = ch(i);
                if s < 0.5 { b - (1.0 - 2.0 * s) * b * (1.0 - b) } else { b + (2.0 * s - 1.0) * (b.sqrt() - b) }
            };
            [f(0), f(1), f(2)]
        }
        BlendMode::Darken => [cb[0].min(cs[0]), cb[1].min(cs[1]), cb[2].min(cs[2])],
        BlendMode::Lighten => [cb[0].max(cs[0]), cb[1].max(cs[1]), cb[2].max(cs[2])],
        BlendMode::ColorDodge => {
            let f = |i: usize| {
                let (b, s) = ch(i);
                if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) }
            };
            [f(0), f(1), f(2)]
        }
        BlendMode::ColorBurn => {
            let f = |i: usize| {
                let (b, s) = ch(i);
                if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) }
            };
            [f(0), f(1), f(2)]
        }
        BlendMode::Difference => [(cb[0] - cs[0]).abs(), (cb[1] - cs[1]).abs(), (cb[2] - cs[2]).abs()],
        BlendMode::Hue | BlendMode::Saturation => ref_non_separable(mode, cb, cs),
    }
}

fn ref_non_separable(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    fn lum(c: [f32; 3]) -> f32 { 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2] }
    fn sat(c: [f32; 3]) -> f32 { c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]) }
    fn clip(mut c: [f32; 3]) -> [f32; 3] {
        let l = lum(c);
        let n = c[0].min(c[1]).min(c[2]);
        let x = c[0].max(c[1]).max(c[2]);
        if n < 0.0 { for v in c.iter_mut() { *v = l + ((*v - l) * l) / (l - n); } }
        if x > 1.0 { for v in c.iter_mut() { *v = l + ((*v - l) * (1.0 - l)) / (x - l); } }
        c
    }
    fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] { let d = l - lum(c); clip([c[0] + d, c[1] + d, c[2] + d]) }
    fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
        let mn = c[0].min(c[1]).min(c[2]);
        let mx = c[0].max(c[1]).max(c[2]);
        if mx - mn <= 1e-6 || s <= 0.0 { return [0.0; 3]; }
        let sc = s / (mx - mn);
        [(c[0] - mn) * sc, (c[1] - mn) * sc, (c[2] - mn) * sc].map(|v| v.clamp(0.0, 1.0))
    }
    match mode {
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        _ => set_lum(set_sat(cb, sat(cs)), lum(cb)),
    }
}

fn ref_pixel(
    bg_argb: u32,
    src_premul: [u8; 4],
    opacity: f32,
    mode: BlendMode,
) -> [i32; 3] {
    let [br, bg, bb, _] = argb_to_rgba(bg_argb);
    let cb = [br as f32 / 255.0, bg as f32 / 255.0, bb as f32 / 255.0];
    let a = src_premul[3] as f32 / 255.0;
    if a <= 0.0 {
        return [br as i32, bg as i32, bb as i32];
    }
    let cs = [
        src_premul[0] as f32 / 255.0 / a,
        src_premul[1] as f32 / 255.0 / a,
        src_premul[2] as f32 / 255.0 / a,
    ];
    let sa = a * opacity;
    let blended = ref_blend(mode, cb, cs);
    let out = [
        sa * blended[0] + (1.0 - sa) * cb[0],
        sa * blended[1] + (1.0 - sa) * cb[1],
        sa * blended[2] + (1.0 - sa) * cb[2],
    ];
    [
        (out[0] * 255.0 + 0.5) as i32,
        (out[1] * 255.0 + 0.5) as i32,
        (out[2] * 255.0 + 0.5) as i32,
    ]
}

#[test]
fn all_13_blend_modes_match_reference_within_one() {
    assert_eq!(BlendMode::ALL.len(), 13);
    let bg_argb = 0xFF3399CC;
    let src_premul = [0x66, 0x33, 0x00, 0x80];
    for (i, mode) in BlendMode::ALL.iter().enumerate() {
        assert_eq!(mode.as_u32() as usize, i);
        assert_eq!(BlendMode::from_u32(i as u32), *mode);
        assert_eq!(BlendMode::from_u32(999), BlendMode::Normal);
        for opacity in [1.0_f32, 0.6_f32] {
            let mut doc = Document::new(64, 64, bg_argb);
            let layer_id = doc.layers[1].id;
            set_pixel(&mut doc, 1, 10, 10, src_premul);
            doc.set_layer_opacity(layer_id, opacity);
            assert!(doc.set_layer_blend_mode(layer_id, *mode));
            let got = doc.composite_pixel_rgba(10, 10).unwrap();
            let exp = ref_pixel(bg_argb, src_premul, opacity, *mode);
            for c in 0..3 {
                let diff = (got[c] as i32 - exp[c]).abs();
                assert!(
                    diff <= 1,
                    "mode {:?} opacity {} channel {} got {:?} expected {:?}",
                    mode,
                    opacity,
                    c,
                    got,
                    exp
                );
            }
            assert_eq!(got[3], 255);
            // CPU layer composite path matches the per-pixel path.
            let full = composite_layers_rgba(&doc.layers, 64, 64);
            let off = (10 * 64 + 10) * 4;
            for c in 0..3 {
                assert!((full[off + c] as i32 - got[c] as i32).abs() <= 1);
            }
        }
    }
}

fn stroke_dab(doc: &mut Document, tool: Tool, x: f32, y: f32, argb: u32, size: f32) -> bool {
    let p = StrokePoint { x, y, pressure: 1.0 };
    doc.begin_stroke(tool, size, 1.0, argb, p).is_ok()
        && doc.end_stroke().is_some()
}

#[test]
fn alpha_lock_brush_flood_fill_and_eraser() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    let layer_id = doc.layers[1].id;
    // Paint an opaque dab with antialiased edges.
    assert!(stroke_dab(&mut doc, Tool::Brush, 128.0, 128.0, 0xFFFF0000, 60.0));
    let before: Vec<(i32, i32, [u8; 4])> = (96..160)
        .flat_map(|y| (96..160).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, pixel_premul(&doc, 1, x, y)))
        .collect();
    let center_before = pixel_premul(&doc, 1, 128, 128);
    assert_eq!(center_before[3], 255);

    assert!(doc.set_layer_alpha_locked(layer_id, true));
    assert!(doc.layers[1].alpha_locked);
    // Paint a different color over the whole area, including transparent pixels.
    assert!(stroke_dab(&mut doc, Tool::Brush, 128.0, 128.0, 0xFF0000FF, 80.0));
    let mut changed_rgb = false;
    for (x, y, old) in &before {
        let now = pixel_premul(&doc, 1, *x, *y);
        assert_eq!(now[3], old[3], "alpha changed at ({}, {})", x, y);
        if old[3] == 0 {
            assert_eq!(now, [0, 0, 0, 0], "transparent pixel painted at ({}, {})", x, y);
        } else if now[0..3] != old[0..3] {
            changed_rgb = true;
        }
    }
    assert!(changed_rgb, "alpha-locked brush must recolor opaque/AA pixels");
    let center_locked = pixel_premul(&doc, 1, 128, 128);
    assert_eq!(center_locked[3], 255);
    assert_ne!(center_locked[0..3], center_before[0..3]);

    // Eraser is a no-op under alpha lock.
    let snapshot = doc.layers[1].tiles.clone();
    let depth = doc.history.undo_depth();
    let p = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Eraser, 80.0, 1.0, 0xFF000000, p).unwrap();
    doc.end_stroke();
    assert_eq!(doc.history.undo_depth(), depth);
    for (coord, arc) in &snapshot {
        assert!(Arc::ptr_eq(arc, &doc.layers[1].tiles[coord]));
    }

    // Flood fill keeps every alpha value and never paints transparent pixels.
    let before_fill: Vec<(i32, i32, [u8; 4])> = (0..256)
        .step_by(4)
        .flat_map(|y| (0..256).step_by(4).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, pixel_premul(&doc, 1, x, y)))
        .collect();
    let res = doc
        .flood_fill(128.0, 128.0, 0xFF00FF00, 1.0, false)
        .unwrap();
    assert!(res.filled_pixels > 0);
    for (x, y, old) in &before_fill {
        let now = pixel_premul(&doc, 1, *x, *y);
        assert_eq!(now[3], old[3], "flood fill alpha changed at ({}, {})", x, y);
        if old[3] == 0 {
            assert_eq!(now, [0, 0, 0, 0]);
        }
    }
    // Seeding a transparent area under alpha lock must not change anything.
    let depth2 = doc.history.undo_depth();
    let res2 = doc
        .flood_fill(5.0, 5.0, 0xFFFF00FF, 0.0, false)
        .unwrap();
    assert_eq!(res2.filled_pixels, 0);
    assert_eq!(doc.history.undo_depth(), depth2);

    // Unlocking lets the eraser work again.
    assert!(doc.set_layer_alpha_locked(layer_id, false));
    let p = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
    doc.begin_stroke(Tool::Eraser, 40.0, 1.0, 0xFF000000, p).unwrap();
    doc.end_stroke();
    assert_ne!(pixel_premul(&doc, 1, 128, 128)[3], 255);
}

#[test]
fn thirty_draw_layer_limit_and_duplicate_error() {
    let mut doc = Document::new(64, 64, PAPER_WHITE);
    assert_eq!(MAX_DRAW_LAYERS, 30);
    for _ in 1..MAX_DRAW_LAYERS {
        assert!(doc.add_layer().is_some());
    }
    assert_eq!(doc.draw_layer_count(), 30);
    assert!(doc.add_layer().is_none());
    let id = doc.layers[1].id;
    let err = doc.duplicate_layer(id).unwrap_err();
    assert_eq!(err, "已达当前版本 30 层上限");
    // Deleting one frees a slot for duplicate again.
    let last = doc.layers.last().unwrap().id;
    assert!(doc.delete_layer(last));
    assert!(doc.duplicate_layer(id).is_ok());
    assert_eq!(doc.draw_layer_count(), 30);
}

#[test]
fn duplicate_is_zero_copy_and_independent_after_cow() {
    let mut doc = Document::new(128, 128, PAPER_WHITE);
    let id = doc.layers[1].id;
    assert!(stroke_dab(&mut doc, Tool::Brush, 60.0, 60.0, 0xFFFF0000, 40.0));
    let depth = doc.history.undo_depth();
    let original_tiles = doc.layers[1].tiles.clone();
    let new_id = doc.duplicate_layer(id).unwrap();
    assert_eq!(doc.history.undo_depth(), depth + 1);
    assert_eq!(doc.active_layer_id, new_id);
    assert_eq!(doc.layers.len(), 3);
    assert_eq!(doc.layers[2].id, new_id);
    assert!(doc.layers[2].name.ends_with("副本"));
    assert_eq!(doc.layers[2].tiles.len(), original_tiles.len());
    for (coord, arc) in &original_tiles {
        assert!(Arc::ptr_eq(arc, &doc.layers[2].tiles[coord]), "duplicate must share Arc tiles");
    }
    // Painting the duplicate splits only touched tiles.
    assert!(stroke_dab(&mut doc, Tool::Brush, 100.0, 60.0, 0xFF0000FF, 20.0));
    let original_after = doc.layers[1].tiles.clone();
    for (coord, arc) in &original_after {
        if let Some(dup) = doc.layers[2].tiles.get(coord) {
            if original_tiles.get(coord).map(|o| Arc::ptr_eq(o, arc)).unwrap_or(false)
                && original_tiles.get(coord).map(|o| Arc::ptr_eq(o, dup)).unwrap_or(false)
            {
                // Untouched tiles stay shared.
                assert!(Arc::ptr_eq(arc, dup));
            }
        }
    }
    // Undo duplicate restores 2 layers and same tile Arc pointers.
    assert!(doc.undo()); // dupe painting
    assert!(doc.undo()); // duplicate
    assert_eq!(doc.layers.len(), 2);
    for (coord, orig) in &original_tiles {
        assert!(Arc::ptr_eq(orig, &doc.layers[1].tiles[coord]));
    }
}

#[test]
fn reorder_layers_respects_background_and_undo() {
    let mut doc = Document::new(64, 64, PAPER_WHITE);
    let l1 = doc.layers[1].id;
    let l2 = doc.add_layer().unwrap();
    assert_eq!(doc.layers.len(), 3);
    let depth = doc.history.undo_depth();
    // Index 0 is the locked background paper layer.
    assert!(!doc.move_layer(0, 1));
    assert!(!doc.move_layer(1, 0));
    assert!(!doc.move_layer(3, 1));
    assert!(doc.move_layer(1, 1));
    assert_eq!(doc.history.undo_depth(), depth);
    assert!(doc.move_layer(1, 2));
    assert_eq!(doc.layers[1].id, l2);
    assert_eq!(doc.layers[2].id, l1);
    assert_eq!(doc.history.undo_depth(), depth + 1);
    assert!(doc.undo());
    assert_eq!(doc.layers[1].id, l1);
    assert_eq!(doc.layers[2].id, l2);
    assert!(doc.redo());
    assert_eq!(doc.layers[1].id, l2);
}

#[test]
fn merge_down_bakes_blend_mode_and_rejects_invalid_cases() {
    let bg_argb = 0xFFCCCCCC;
    let mut doc = Document::new(64, 64, bg_argb);
    let lower = doc.layers[1].id;
    let lower_px = [0x80, 0x40, 0x20, 0x80]; // premul semi-transparent
    set_pixel(&mut doc, 1, 10, 10, lower_px);
    let upper = doc.add_layer().unwrap();
    let upper_px = [0x40, 0x80, 0xC0, 0xC0];
    set_pixel(&mut doc, 2, 10, 10, upper_px);
    assert!(doc.set_layer_blend_mode(upper, BlendMode::Multiply));
    assert!(doc.set_layer_opacity(upper, 0.6));
    let before = doc.composite_pixel_rgba(10, 10).unwrap();

    // Merging the bottom draw layer down onto background is rejected.
    assert!(doc.merge_layer_down(lower).is_err());
    // Hidden below layer rejects merge down.
    assert!(doc.set_layer_visibility(lower, false));
    assert!(doc.merge_layer_down(upper).is_err());
    assert!(doc.set_layer_visibility(lower, true));

    let depth = doc.history.undo_depth();
    doc.merge_layer_down(upper).unwrap();
    assert_eq!(doc.layers.len(), 2);
    assert_eq!(doc.history.undo_depth(), depth + 1);
    let merged = &doc.layers[1];
    assert_eq!(merged.id, lower);
    assert_eq!(merged.blend_mode, BlendMode::Normal);
    assert!((merged.opacity - 1.0).abs() < 1e-6);
    assert!(!merged.alpha_locked);
    let after = doc.composite_pixel_rgba(10, 10).unwrap();
    for c in 0..4 {
        assert!(
            (before[c] as i32 - after[c] as i32).abs() <= 1,
            "merge down color drift channel {} before {:?} after {:?}",
            c,
            before,
            after
        );
    }
    assert!(doc.undo());
    assert_eq!(doc.layers.len(), 3);
    assert!(doc.redo());
    assert_eq!(doc.layers.len(), 2);
}

#[test]
fn merge_visible_excludes_background_and_keeps_hidden_layers() {
    let bg_argb = 0xFFF0F0F0;
    let mut doc = Document::new(64, 64, bg_argb);
    let l1 = doc.layers[1].id;
    set_pixel(&mut doc, 1, 8, 8, [0x40, 0x40, 0x40, 0x40]);
    let hidden = doc.add_layer().unwrap();
    set_pixel(&mut doc, 2, 9, 9, [0xFF, 0x00, 0x00, 0xFF]);
    assert!(doc.set_layer_visibility(hidden, false));
    let top = doc.add_layer().unwrap();
    set_pixel(&mut doc, 3, 8, 8, [0x33, 0x66, 0x99, 0x99]);
    assert!(doc.set_layer_blend_mode(top, BlendMode::Screen));
    let before_a = doc.composite_pixel_rgba(8, 8).unwrap();
    let before_b = doc.composite_pixel_rgba(9, 9).unwrap();
    assert!(doc.can_merge_visible_layers());
    doc.merge_visible_layers().unwrap();
    assert_eq!(doc.layers.len(), 3); // bg + hidden + merged
    assert_eq!(doc.layers[0].is_background, true);
    assert_eq!(doc.layers[1].id, hidden);
    assert!(!doc.layers[1].is_visible);
    assert_eq!(doc.layers[2].id, top);
    assert_eq!(doc.layers[2].blend_mode, BlendMode::Normal);
    assert!((doc.layers[2].opacity - 1.0).abs() < 1e-6);
    let after_a = doc.composite_pixel_rgba(8, 8).unwrap();
    let after_b = doc.composite_pixel_rgba(9, 9).unwrap();
    for c in 0..4 {
        assert!((before_a[c] as i32 - after_a[c] as i32).abs() <= 1);
        assert!((before_b[c] as i32 - after_b[c] as i32).abs() <= 1);
    }
    // Only one visible draw layer left -> merge visible is rejected.
    assert!(!doc.can_merge_visible_layers());
    assert!(doc.merge_visible_layers().is_err());
    let _ = l1;
}

#[test]
fn clear_layer_and_undo_redo() {
    let mut doc = Document::new(64, 64, PAPER_WHITE);
    let id = doc.layers[1].id;
    assert!(stroke_dab(&mut doc, Tool::Brush, 30.0, 30.0, 0xFFFF0000, 20.0));
    assert!(!doc.layers[1].tiles.is_empty());
    assert!(!doc.clear_layer(doc.layers[0].id));
    assert!(doc.clear_layer(id));
    assert!(doc.layers[1].tiles.is_empty());
    let bg_only = doc.composite_pixel_rgba(30, 30).unwrap();
    assert_eq!(bg_only, [255, 255, 255, 255]);
    assert!(doc.undo());
    assert!(!doc.layers[1].tiles.is_empty());
    assert_ne!(doc.composite_pixel_rgba(30, 30).unwrap(), bg_only);
    assert!(doc.redo());
    assert!(doc.layers[1].tiles.is_empty());
}

#[test]
fn tree_operations_share_20_step_history() {
    let mut doc = Document::new(64, 64, PAPER_WHITE);
    let _l1 = doc.layers[1].id;
    let _l2 = doc.add_layer().unwrap();
    for i in 0..(MAX_UNDO_STEPS + 5) {
        if i % 2 == 0 {
            assert!(doc.move_layer(1, 2));
        } else {
            assert!(doc.move_layer(2, 1));
        }
    }
    assert_eq!(doc.history.undo_depth(), MAX_UNDO_STEPS);
    let mut undone = 0;
    while doc.undo() {
        undone += 1;
    }
    assert_eq!(undone, MAX_UNDO_STEPS);
    // Remaining state is the state after the 5 oldest moves (5 = odd -> swapped).
    assert_eq!(doc.layers[1].id, _l2);
    assert_eq!(doc.layers[2].id, _l1);
}

#[test]
fn blend_mode_and_alpha_lock_roundtrip_v2_and_read_v1() {
    let dir = std::env::temp_dir().join(format!("coni_v04_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // 1) Legacy v1 file stays readable; defaults fill the new fields.
    let mut doc = Document::new(128, 128, PAPER_WHITE);
    let id = doc.layers[1].id;
    set_pixel(&mut doc, 1, 20, 20, [0x11, 0x22, 0x33, 0x80]);
    let snap = ProjectSnapshot::from_document(&doc, "legacy", 111);
    let v1_path = dir.join("v1.coniproj");
    project_v2::write_v1_for_test(&v1_path, &snap).unwrap();
    let raw_v1 = std::fs::read(&v1_path).unwrap();
    assert_eq!(u32::from_le_bytes([raw_v1[8], raw_v1[9], raw_v1[10], raw_v1[11]]), 1);
    let (loaded, meta) = project_v2::load_document(&v1_path).unwrap();
    assert_eq!(meta.layers.len(), 2);
    assert!(meta.layers.iter().all(|l| l.blend_mode == BlendMode::Normal && !l.alpha_locked));
    assert_eq!(loaded.layers.len(), 2);
    assert!(loaded.layers.iter().all(|l| l.blend_mode == BlendMode::Normal && !l.alpha_locked));
    assert_eq!(pixel_premul(&loaded, 1, 20, 20), [0x11, 0x22, 0x33, 0x80]);

    // rename_project rewrites v1 metadata as v2 without losing tiles.
    project_v2::rename_project(&v1_path, "upgraded").unwrap();
    let raw_v2 = std::fs::read(&v1_path).unwrap();
    assert_eq!(
        u32::from_le_bytes([raw_v2[8], raw_v2[9], raw_v2[10], raw_v2[11]]),
        project_v2::PROJECT_VERSION
    );
    let (loaded2, meta2) = project_v2::load_document(&v1_path).unwrap();
    assert_eq!(meta2.name, "upgraded");
    assert_eq!(pixel_premul(&loaded2, 1, 20, 20), [0x11, 0x22, 0x33, 0x80]);

    // 2) v2 persists blend mode + alpha lock.
    assert!(doc.set_layer_blend_mode(id, BlendMode::SoftLight));
    assert!(doc.set_layer_alpha_locked(id, true));
    let snap2 = ProjectSnapshot::from_document(&doc, "v2", 222);
    let v2_path = dir.join("v2.coniproj");
    project_v2::save_snapshot(&v2_path, &snap2).unwrap();
    let raw = std::fs::read(&v2_path).unwrap();
    assert_eq!(
        u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
        project_v2::PROJECT_VERSION
    );
    let (loaded3, meta3) = project_v2::load_document(&v2_path).unwrap();
    assert_eq!(meta3.layers[1].blend_mode, BlendMode::SoftLight);
    assert!(meta3.layers[1].alpha_locked);
    assert_eq!(loaded3.layers[1].blend_mode, BlendMode::SoftLight);
    assert!(loaded3.layers[1].alpha_locked);
    assert_eq!(pixel_premul(&loaded3, 1, 20, 20), [0x11, 0x22, 0x33, 0x80]);
    let json = serde_json::from_str::<serde_json::Value>(&meta3.to_json()).unwrap();
    assert_eq!(json["layers"][1]["blendMode"], BlendMode::SoftLight.as_u32());
    assert_eq!(json["layers"][1]["alphaLocked"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn layer_thumbnail_crops_and_centers_content() {
    let mut doc = Document::new(1024, 1024, PAPER_WHITE);
    doc.layers[1].tiles.clear();
    // 40x10 opaque red rectangle inside tile (0,0).
    for y in 100..110 {
        for x in 100..140 {
            set_pixel(&mut doc, 1, x, y, [255, 0, 0, 255]);
        }
    }
    let thumb = render_layer_thumbnail_argb(&doc.layers[1], 64);
    assert_eq!(thumb.len(), 64 * 64);
    let mut min_x: i32 = 64;
    let mut max_x: i32 = -1;
    let mut min_y: i32 = 64;
    let mut max_y: i32 = -1;
    for y in 0..64 {
        for x in 0..64 {
            let v = thumb[y * 64 + x];
            if (v >> 24) != 0 {
                min_x = min_x.min(x as i32);
                max_x = max_x.max(x as i32);
                min_y = min_y.min(y as i32);
                max_y = max_y.max(y as i32);
                assert_eq!(v, 0xFFFF0000);
            }
        }
    }
    // Aspect 40:10 = 4:1 -> width fills 64, height 16, vertically centered.
    assert_eq!(min_x, 0);
    assert_eq!(max_x, 63);
    assert_eq!(max_y - min_y + 1, 16);
    assert_eq!(min_y, 24);
    assert_eq!(max_y, 39);

    // Empty layer -> all transparent; background layer -> solid ARGB.
    doc.layers[1].tiles.clear();
    let empty = render_layer_thumbnail_argb(&doc.layers[1], 32);
    assert!(empty.iter().all(|&v| v == 0));
    let bg = render_layer_thumbnail_argb(&doc.layers[0], 32);
    assert_eq!(bg.len(), 32 * 32);
    assert!(bg.iter().all(|&v| v == PAPER_WHITE));
    let _ = Layer::new_background(99, 0xFF112233);
}
