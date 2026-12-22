//! v0.9 Real Watercolor Engine acceptance tests (FR-901..FR-903).

use crate::brush::StrokePoint;
use crate::brush_studio::{builtin_brushes, BrushDescriptor};
use crate::document::{composite_layers_rgba, Document};
use crate::project_v2::{load_document, save_snapshot, ProjectSnapshot};
use crate::tile::{TileCoord, TILE_SIZE};
use crate::watercolor::{
    natural_dry_seconds, simulate_layer_watercolor, WatercolorBrushId, WatercolorBrushParams,
    WatercolorLayerData, MAX_ACTIVE_WET_TILES, WATER_PIXEL_THRESHOLD,
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "conipainter_test_v09_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn descriptor(uuid: &str) -> BrushDescriptor {
    builtin_brushes()
        .into_iter()
        .find(|b| b.uuid == uuid)
        .expect("builtin brush")
}

fn paint_wc(
    doc: &mut Document,
    brush: WatercolorBrushId,
    color: u32,
    size: f32,
    points: &[(f32, f32)],
) {
    let desc = descriptor(brush.builtin_uuid());
    let first = StrokePoint {
        x: points[0].0,
        y: points[0].1,
        pressure: 1.0,
    };
    doc.begin_stroke_v07(&desc, size, 1.0, color, first, 0.0, 0.0)
        .expect("begin watercolor stroke");
    for &(x, y) in &points[1..] {
        doc.stroke_to(StrokePoint {
            x,
            y,
            pressure: 1.0,
        });
    }
    doc.end_stroke().expect("watercolor stroke committed");
}

fn watercolor_layer_index(doc: &Document, id: u32) -> usize {
    doc.layer_index(id).unwrap()
}

fn layer_alpha_sum(doc: &Document, layer_id: u32) -> u64 {
    let idx = watercolor_layer_index(doc, layer_id);
    doc.layers[idx]
        .tiles
        .values()
        .map(|t| t.pixels.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>())
        .sum()
}

fn tick_seconds(doc: &mut Document, seconds: f32) {
    let dt = 1.0 / 30.0;
    let steps = (seconds / dt).ceil() as usize;
    for _ in 0..steps {
        doc.tick_watercolor(dt);
    }
}

#[test]
fn fr901_five_builtin_real_watercolor_brushes_in_watercolor_category() {
    assert_eq!(WatercolorBrushId::ALL.len(), 5);
    let expected = [
        ("builtin-wc-11", "湿润晕染"),
        ("builtin-wc-12", "水痕洗染"),
        ("builtin-wc-13", "盐粒结晶"),
        ("builtin-wc-14", "干刷飞白"),
        ("builtin-wc-15", "清水稀释"),
    ];
    let brushes = builtin_brushes();
    for (uuid, name) in expected {
        let b = brushes.iter().find(|b| b.uuid == uuid).expect(uuid);
        assert_eq!(b.category, "水彩");
        assert_eq!(b.name, name);
        assert!(b.is_built_in);
        assert!(!b.is_eraser);
        assert!(WatercolorBrushId::from_builtin_uuid(uuid).is_some());
    }
    assert_eq!(
        brushes.iter().filter(|b| b.category == "水彩").count(),
        5
    );
    assert!(!WatercolorBrushId::ClearWater.deposits_pigment());
    assert!(WatercolorBrushId::WetWash.deposits_pigment());
}

#[test]
fn fr902_parameters_clamp_and_dry_window_12_to_25_seconds() {
    let p = WatercolorBrushParams {
        wetness: 99.0,
        diffusion_speed: -3.0,
        fringe_intensity: 4.0,
        paper_absorbency: 0.0,
        pigment_density: 0.0,
    }
    .sanitized();
    assert_eq!(p.wetness, 1.0);
    assert_eq!(p.diffusion_speed, 0.0);
    assert_eq!(p.fringe_intensity, 1.0);
    assert_eq!(p.paper_absorbency, 0.1);
    assert_eq!(p.pigment_density, 0.1);
    for a in [0.1, 0.3, 0.55, 0.8, 1.0] {
        let mut q = WatercolorBrushParams::default();
        q.paper_absorbency = a;
        let secs = natural_dry_seconds(&q);
        assert!((12.0..=25.0).contains(&secs), "absorbency {} -> {}", a, secs);
    }
    let low = WatercolorBrushParams {
        paper_absorbency: 0.1,
        ..WatercolorBrushParams::default()
    };
    let high = WatercolorBrushParams {
        paper_absorbency: 1.0,
        ..WatercolorBrushParams::default()
    };
    assert!(natural_dry_seconds(&low) < natural_dry_seconds(&high));
}

#[test]
fn fr902_diffusion_flows_preferentially_into_paper_valleys() {
    let mut wc = WatercolorLayerData::new();
    let coord = TileCoord::new(0, 0);
    let mut tile = crate::watercolor::WetFluidTile::new();
    // Fill a central band with water, uniform pigment everywhere wet.
    for y in 100..156 {
        for x in 100..156 {
            let i = y * TILE_SIZE + x;
            tile.water_map[i] = 0.5;
            tile.wet_pigment[i * 4..i * 4 + 4].copy_from_slice(&[100, 50, 20, 120]);
        }
    }
    wc.wet_tiles.insert(coord, tile);
    wc.active_coords.insert(coord);
    wc.tile_birth.insert(coord, 1);
    // Left half low valleys, right half high peaks, equal initial water.
    let mut heights = vec![0.5f32; TILE_SIZE * TILE_SIZE];
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            heights[y * TILE_SIZE + x] = if x < TILE_SIZE / 2 { 0.15 } else { 0.85 };
        }
    }
    wc.paper_heights
        .insert(coord, heights.into_boxed_slice().into());
    let params = WatercolorBrushParams {
        wetness: 0.75,
        diffusion_speed: 1.0,
        fringe_intensity: 0.0,
        paper_absorbency: 1.0,
        pigment_density: 0.8,
    };
    let mut layer_tiles = HashMap::new();
    for _ in 0..12 {
        simulate_layer_watercolor(
            &mut wc,
            &mut layer_tiles,
            &params,
            None,
            &crate::paper::PaperConfig::default(),
            1.0 / 30.0,
        );
    }
    let tile = &wc.wet_tiles[&coord];
    let left: f32 = (120..136)
        .map(|y| tile.water_map[y * TILE_SIZE + 127])
        .sum();
    let right: f32 = (120..136)
        .map(|y| tile.water_map[y * TILE_SIZE + 128])
        .sum();
    assert!(
        left > right,
        "water should flow into low valleys: left={} right={}",
        left,
        right
    );
}

#[test]
fn fr902_wet_boundary_evaporates_faster_and_pulls_fringe_pigment() {
    let coord = TileCoord::new(0, 0);
    let build = || {
        let mut wc = WatercolorLayerData::new();
        let mut tile = crate::watercolor::WetFluidTile::new();
        for y in 100..156 {
            for x in 100..156 {
                let i = y * TILE_SIZE + x;
                tile.water_map[i] = 0.8;
                tile.wet_pigment[i * 4..i * 4 + 4].copy_from_slice(&[80, 40, 20, 100]);
            }
        }
        wc.wet_tiles.insert(coord, tile);
        wc.tile_birth.insert(coord, 1);
        wc
    };
    let mut no_fringe = build();
    let mut strong_fringe = build();
    let p_none = WatercolorBrushParams {
        fringe_intensity: 0.0,
        diffusion_speed: 0.0,
        ..WatercolorBrushParams::default()
    };
    let p_strong = WatercolorBrushParams {
        fringe_intensity: 1.0,
        diffusion_speed: 0.0,
        ..p_none
    };
    let mut tiles = HashMap::new();
    let cfg = crate::paper::PaperConfig::default();
    for _ in 0..30 {
        simulate_layer_watercolor(&mut no_fringe, &mut tiles, &p_none, None, &cfg, 1.0 / 30.0);
        simulate_layer_watercolor(&mut strong_fringe, &mut tiles, &p_strong, None, &cfg, 1.0 / 30.0);
    }
    let a = &no_fringe.wet_tiles[&coord];
    let b = &strong_fringe.wet_tiles[&coord];
    // Boundary pixel vs interior pixel water: boundary evaporates faster.
    let boundary_i = 100 * TILE_SIZE + 128;
    let interior_i = 128 * TILE_SIZE + 128;
    assert!(b.water_map[boundary_i] < b.water_map[interior_i]);
    // Strong fringe concentrates more pigment on the boundary relative to interior.
    let b_boundary_ratio = b.wet_pigment[boundary_i * 4 + 3] as f32 / b.wet_pigment[interior_i * 4 + 3].max(1) as f32;
    let a_boundary_ratio = a.wet_pigment[boundary_i * 4 + 3] as f32 / a.wet_pigment[interior_i * 4 + 3].max(1) as f32;
    assert!(
        b_boundary_ratio > a_boundary_ratio,
        "fringe should enrich boundary: strong={} none={}",
        b_boundary_ratio,
        a_boundary_ratio
    );
}

#[test]
fn fr902_wet_pigment_mixes_and_bakes_as_transparent_glaze_over_dry() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let layer_id = doc.add_watercolor_layer().unwrap();
    let white_before = doc.composite_rgba();

    // First: blue glaze, allowed to dry naturally/bake.
    paint_wc(
        &mut doc,
        WatercolorBrushId::WetWash,
        0xFF20_40E0,
        40.0,
        &[(256.0, 256.0), (270.0, 256.0)],
    );
    assert!(doc.is_layer_wet(layer_id));
    let wet_sum = layer_alpha_sum(&doc, layer_id);
    assert!(wet_sum > 0);
    assert!(doc.bake_watercolor_layer(layer_id));
    assert!(!doc.is_layer_wet(layer_id));
    let dry1 = layer_alpha_sum(&doc, layer_id);
    assert!(dry1 > 0);
    let base_vis = composite_layers_rgba(&doc.layers, doc.width, doc.height);
    assert_ne!(base_vis, white_before);

    // Second: yellow wet pigment over the dry blue layer while it is still wet.
    paint_wc(
        &mut doc,
        WatercolorBrushId::WetWash,
        0xFFF0_D020,
        40.0,
        &[(256.0, 256.0), (270.0, 256.0)],
    );
    assert!(doc.is_layer_wet(layer_id));
    let stacked_vis = composite_layers_rgba(&doc.layers, doc.width, doc.height);
    assert_ne!(stacked_vis, base_vis);
    // Auto-bake keeps the exact visible composite.
    doc.bake_all_watercolor();
    assert!(!doc.is_layer_wet(layer_id));
    let baked_vis = composite_layers_rgba(&doc.layers, doc.width, doc.height);
    assert_eq!(stacked_vis, baked_vis);
    let dry2 = layer_alpha_sum(&doc, layer_id);
    assert!(dry2 >= dry1, "glaze over dry must not erase the base");
}

#[test]
fn fr902_clear_water_adds_pure_water_film_without_pigment() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let layer_id = doc.add_watercolor_layer().unwrap();
    let desc = descriptor("builtin-wc-15");
    doc.begin_stroke_v07(
        &desc,
        50.0,
        1.0,
        0xFF00_0000,
        StrokePoint {
            x: 256.0,
            y: 256.0,
            pressure: 1.0,
        },
        0.0,
        0.0,
    )
    .unwrap();
    doc.end_stroke();
    assert!(doc.is_layer_wet(layer_id));
    let wc = &doc.watercolor[&layer_id];
    assert!(!wc.wet_tiles.is_empty());
    assert!(wc
        .wet_tiles
        .values()
        .all(|t| t.water_map.iter().any(|&w| w > WATER_PIXEL_THRESHOLD)));
    assert!(wc
        .wet_tiles
        .values()
        .all(|t| t.wet_pigment.iter().all(|&b| b == 0)));
    assert_eq!(layer_alpha_sum(&doc, layer_id), 0);
    doc.bake_all_watercolor();
    assert_eq!(layer_alpha_sum(&doc, layer_id), 0);
    assert_eq!(doc.composite_rgba(), Document::new(512, 512, 0xFFFF_FFFF).composite_rgba());
}

#[test]
fn fr902_natural_evaporation_stays_in_absorbency_window() {
    let mut times = Vec::new();
    for absorbency in [0.1f32, 1.0f32] {
        let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
        let layer_id = doc.add_watercolor_layer().unwrap();
        doc.set_watercolor_params(WatercolorBrushParams {
            wetness: 0.78,
            diffusion_speed: 0.4,
            fringe_intensity: 0.5,
            paper_absorbency: absorbency,
            pigment_density: 0.75,
        });
        paint_wc(
            &mut doc,
            WatercolorBrushId::WetWash,
            0xFF80_3010,
            30.0,
            &[(256.0, 256.0)],
        );
        assert!(doc.is_layer_wet(layer_id));
        let dt = 1.0 / 30.0;
        let mut elapsed = 0.0f32;
        let mut was_wet_after_10 = false;
        while doc.is_layer_wet(layer_id) && elapsed < 40.0 {
            doc.tick_watercolor(dt);
            elapsed += dt;
            if (elapsed - 10.0).abs() < dt * 0.6 {
                was_wet_after_10 = doc.is_layer_wet(layer_id);
            }
        }
        assert!(!doc.is_layer_wet(layer_id), "should dry naturally");
        assert!(doc.active_wet_tile_count() == 0);
        assert!(layer_alpha_sum(&doc, layer_id) > 0, "pigment stays after drying");
        if absorbency <= 0.1 {
            assert!(was_wet_after_10, "0.1 absorbency must still be wet around 10s (elapsed={})", elapsed);
        }
        times.push(elapsed);
    }
    assert!(
        times[0] < times[1],
        "higher absorbency dries slower: {:?}",
        times
    );
    assert!((11.0..=27.0).contains(&times[0]), "low absorbency time {}", times[0]);
    assert!((11.0..=32.0).contains(&times[1]), "high absorbency time {}", times[1]);
}

#[test]
fn fr903_active_wet_tiles_are_capped_at_24() {
    let mut doc = Document::new(2048, 1024, 0xFFFF_FFFF);
    let layer_id = doc.add_watercolor_layer().unwrap();
    let desc = descriptor("builtin-wc-11");
    // Paint a long horizontal sweep crossing all 8 tile columns on multiple rows.
    for row in 0..3 {
        let y = 128.0 + row as f32 * 300.0;
        doc.begin_stroke_v07(
            &desc,
            220.0,
            1.0,
            0xFF20_4080,
            StrokePoint { x: 20.0, y, pressure: 1.0 },
            0.0,
            0.0,
        )
        .unwrap();
        for step in 1..=16 {
            doc.stroke_to(StrokePoint {
                x: 20.0 + step as f32 * 125.0,
                y,
                pressure: 1.0,
            });
        }
        doc.end_stroke();
        let count = doc.watercolor[&layer_id].wet_tile_count();
        assert!(
            count <= MAX_ACTIVE_WET_TILES,
            "wet tile count {} exceeds cap",
            count
        );
    }
    doc.tick_watercolor(1.0 / 30.0);
    assert!(doc.watercolor[&layer_id].wet_tile_count() <= MAX_ACTIVE_WET_TILES);
    assert!(doc.active_wet_tile_count() <= MAX_ACTIVE_WET_TILES);
}

#[test]
fn fr903_undo_during_wet_diffusion_cancels_simulation_without_residue() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let layer_id = doc.add_watercolor_layer().unwrap();
    let before_tiles = doc.layer(layer_id).unwrap().tiles.len();
    assert_eq!(before_tiles, 0);
    paint_wc(
        &mut doc,
        WatercolorBrushId::WetWash,
        0xFF30_80F0,
        44.0,
        &[(200.0, 240.0), (300.0, 260.0)],
    );
    assert!(doc.is_layer_wet(layer_id));
    tick_seconds(&mut doc, 1.0);
    let spread = layer_alpha_sum(&doc, layer_id);
    assert!(spread > 0);
    assert!(doc.undo(), "undo watercolor stroke");
    assert!(!doc.is_layer_wet(layer_id), "undo must cancel wet simulation");
    assert_eq!(layer_alpha_sum(&doc, layer_id), 0);
    assert!(doc.layer(layer_id).unwrap().tiles.is_empty());
    // Further ticks must not resurrect or spread any residual wet field.
    let changes = doc.tick_watercolor(1.0 / 30.0);
    assert!(changes.is_empty());
    assert_eq!(layer_alpha_sum(&doc, layer_id), 0);
    // Redo restores the watercolor stroke state.
    assert!(doc.redo());
    assert!(layer_alpha_sum(&doc, layer_id) > 0);
}

#[test]
fn fr903_layer_switch_and_save_auto_bake_wet_state() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let wc_id = doc.add_watercolor_layer().unwrap();
    paint_wc(
        &mut doc,
        WatercolorBrushId::FringeBrush,
        0xFFA0_3020,
        46.0,
        &[(220.0, 256.0), (290.0, 256.0)],
    );
    assert!(doc.is_layer_wet(wc_id));
    let vis_wet = doc.composite_rgba();
    let normal_id = doc.add_layer().unwrap();
    assert_ne!(normal_id, wc_id);
    assert!(!doc.is_layer_wet(wc_id), "switching/adding layer auto-bakes");
    assert_eq!(doc.composite_rgba(), vis_wet);

    doc.select_layer(wc_id);
    paint_wc(
        &mut doc,
        WatercolorBrushId::WetWash,
        0xFF30_3060,
        40.0,
        &[(270.0, 256.0)],
    );
    assert!(doc.is_layer_wet(wc_id));
    let vis_before_save = doc.composite_rgba();
    assert!(doc.bake_all_watercolor() > 0);
    assert!(!doc.is_layer_wet(wc_id));
    let snap = ProjectSnapshot::from_document(&doc, "v09-test", 1);
    let dir = temp_dir("save");
    let path = dir.join("test.coniproj");
    save_snapshot(&path, &snap).expect("save project");
    let (loaded, meta) = load_document(&path).expect("load project");
    assert_eq!(meta.name, "v09-test");
    assert_eq!(loaded.composite_rgba(), vis_before_save);
    assert!(!loaded.has_active_watercolor());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fr903_full_screen_dry_bake_budget() {
    let mut doc = Document::new(2048, 2048, 0xFFFF_FFFF);
    let layer_id = doc.add_watercolor_layer().unwrap();
    let desc = descriptor("builtin-wc-11");
    // Wet tiles across the full canvas row + dry paint across the rest.
    for row in 0..3 {
        let y = 100.0 + row as f32 * 128.0;
        doc.begin_stroke_v07(
            &desc,
            160.0,
            1.0,
            0xFF40_2040,
            StrokePoint { x: 100.0, y, pressure: 1.0 },
            0.0,
            0.0,
        )
        .unwrap();
        for step in 1..=8 {
            doc.stroke_to(StrokePoint {
                x: 100.0 + step as f32 * 240.0,
                y,
                pressure: 1.0,
            });
        }
        doc.end_stroke();
    }
    let start = std::time::Instant::now();
    let baked = doc.bake_watercolor_layer(layer_id);
    let elapsed = start.elapsed();
    assert!(baked);
    let budget_ms = if cfg!(debug_assertions) { 500 } else { 30 };
    assert!(
        elapsed.as_millis() < budget_ms,
        "full-screen bake took {:?} (budget {} ms)",
        elapsed,
        budget_ms
    );
}
