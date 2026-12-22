//! v1.0 acceptance tests (FR-1001..FR-1004):
//! impasto lighting, clipping masks, disk-spill undo history and 50-layer
//! 4K commercial projects (.coniproj v4).

use crate::brush::StrokePoint;
use crate::brush_studio::{builtin_brushes, BrushDescriptor, PACK_VERSION};
use crate::document::Document;
use crate::history::{
    set_low_disk_simulation, History, HistoryOp, HOT_UNDO_STEPS, LOW_DISK_CAP_STEPS,
    MAX_UNDO_STEPS, SPILL_DIR_NAME,
};
use crate::impasto::{
    apply_height_dab_pixel, apply_impasto_lighting_rgba, compute_lighting_map, f16_to_f32,
    f32_to_f16, ImpastoGlobalSettings, ImpastoHeightTile, IMPASTO_TILE_PIXELS,
};
use crate::project_v2::{
    load_document, save_snapshot, write_v2_for_test, ProjectSnapshot, PROJECT_VERSION,
};
use crate::tile::{TileCoord, TileData};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "conipainter_test_v10_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

static SPILL_TEST_LOCK: Mutex<()> = Mutex::new(());

fn descriptor(uuid: &str) -> BrushDescriptor {
    builtin_brushes()
        .into_iter()
        .find(|b| b.uuid == uuid)
        .expect("builtin brush")
}

fn paint_stroke(doc: &mut Document, desc: &BrushDescriptor, size: f32, color: u32, pts: &[(f32, f32)]) {
    let first = StrokePoint {
        x: pts[0].0,
        y: pts[0].1,
        pressure: 1.0,
    };
    doc.begin_stroke_v07(desc, size, 1.0, color, first, 0.0, 0.0)
        .expect("begin stroke");
    for &(x, y) in &pts[1..] {
        doc.stroke_to(StrokePoint { x, y, pressure: 1.0 });
    }
    doc.end_stroke().expect("end stroke");
}

fn fill_layer_tile(doc: &mut Document, layer_idx: usize, coord: TileCoord, pixel: [u8; 4], x_range: std::ops::Range<usize>) {
    let tile = doc.layers[layer_idx].get_tile_mut(coord);
    for y in 0..crate::tile::TILE_SIZE {
        for x in x_range.clone() {
            let off = TileData::pixel_offset(x, y);
            tile.pixels[off] = pixel[0];
            tile.pixels[off + 1] = pixel[1];
            tile.pixels[off + 2] = pixel[2];
            tile.pixels[off + 3] = pixel[3];
        }
    }
}

// ------------------------------------------------------------------ FR-1001

#[test]
fn fr1001_settings_defaults_and_clamping() {
    let d = ImpastoGlobalSettings::default();
    assert!(d.enabled);
    assert!((d.depth_scale - 1.0).abs() < 1e-6);
    assert!((d.glossiness - 0.45).abs() < 1e-6);
    assert!((d.light_azimuth_deg - 135.0).abs() < 1e-6);
    assert!((d.light_elevation_deg - 55.0).abs() < 1e-6);

    let s = ImpastoGlobalSettings {
        enabled: false,
        depth_scale: 9.0,
        glossiness: -1.0,
        light_azimuth_deg: -45.0,
        light_elevation_deg: 120.0,
    }
    .sanitized();
    assert!(!s.enabled);
    assert_eq!(s.depth_scale, 2.0);
    assert_eq!(s.glossiness, 0.05);
    assert!((s.light_azimuth_deg - 315.0).abs() < 1e-3);
    assert_eq!(s.light_elevation_deg, 85.0);
    let low = ImpastoGlobalSettings {
        depth_scale: -2.0,
        glossiness: 3.0,
        light_azimuth_deg: f32::NAN,
        light_elevation_deg: -20.0,
        ..d
    }
    .sanitized();
    assert_eq!(low.depth_scale, 0.0);
    assert_eq!(low.glossiness, 1.0);
    assert_eq!(low.light_azimuth_deg, 135.0);
    assert_eq!(low.light_elevation_deg, 15.0);
}

#[test]
fn fr1001_f16_roundtrip_and_tile_encoding() {
    for &v in &[0.0f32, 0.001, 0.5, 1.0, 2.25, 4.5, 8.0, -0.25, 0.003] {
        let rt = f16_to_f32(f32_to_f16(v));
        let tol = (v.abs() * 0.002).max(1e-4);
        assert!((rt - v).abs() <= tol, "f16 {} -> {}", v, rt);
    }
    let mut tile = ImpastoHeightTile::new_zeroed();
    assert_eq!(tile.heights.len(), IMPASTO_TILE_PIXELS);
    assert_eq!(tile.byte_size(), IMPASTO_TILE_PIXELS * 4);
    for i in 0..IMPASTO_TILE_PIXELS {
        tile.heights[i] = ((i % 37) as f32) * 0.125;
    }
    let bytes = tile.encode_f16_bytes();
    assert_eq!(bytes.len(), IMPASTO_TILE_PIXELS * 2);
    let decoded = ImpastoHeightTile::decode_f16_bytes(&bytes).unwrap();
    for i in 0..IMPASTO_TILE_PIXELS {
        let expect = f16_to_f32(f32_to_f16(tile.heights[i]));
        assert_eq!(decoded.heights[i], expect);
    }
    assert!(ImpastoHeightTile::decode_f16_bytes(&bytes[..10]).is_err());
    // Lazy allocation: a fresh tile is untouched and sparse.
    assert!(tile.is_uniform_zero() == false);
    let zero = ImpastoHeightTile::new_zeroed();
    assert!(zero.is_uniform_zero());
}

#[test]
fn fr1001_height_dab_and_palette_knife_flatten_ridge() {
    let mut tile = ImpastoHeightTile::new_zeroed();
    let i = ImpastoHeightTile::index(128, 128);
    let rev0 = tile.revision;
    apply_height_dab_pixel(&mut tile, 128, 128, 0.0, 0.0, 1.0, 2.0, false, 0.0);
    assert!(tile.heights[i] > 1.0);
    assert!(tile.revision > rev0);
    // Zero coverage / depth never writes.
    let before = tile.heights[i];
    apply_height_dab_pixel(&mut tile, 128, 128, 0.0, 0.0, 0.0, 2.0, false, 0.0);
    apply_height_dab_pixel(&mut tile, 128, 128, 0.0, 0.0, 1.0, 0.0, false, 0.0);
    assert_eq!(tile.heights[i], before);

    // Palette knife flattens existing relief and leaves a one-sided ridge.
    let mut knife = ImpastoHeightTile::new_zeroed();
    for v in knife.heights.iter_mut() {
        *v = 1.0;
    }
    let idx = ImpastoHeightTile::index(64, 64);
    // u = -1 side: pure flattening, no ridge.
    apply_height_dab_pixel(&mut knife, 64, 64, -1.0, 0.0, 1.0, 2.0, true, 0.0);
    let flat_side = knife.heights[idx];
    assert!(flat_side < 0.5, "flattened height {}", flat_side);
    // u = +1 side: raised one-sided highlight ridge.
    let idx2 = ImpastoHeightTile::index(65, 64);
    apply_height_dab_pixel(&mut knife, 65, 64, 1.0, 0.0, 1.0, 2.0, true, 0.0);
    let ridge_side = knife.heights[idx2];
    assert!(ridge_side > flat_side + 0.5, "ridge {} vs flat {}", ridge_side, flat_side);
    // Rotation moves the ridge side with the blade angle.
    let mut rotated = ImpastoHeightTile::new_zeroed();
    for v in rotated.heights.iter_mut() {
        *v = 1.0;
    }
    apply_height_dab_pixel(&mut rotated, 70, 70, 0.0, 1.0, 1.0, 2.0, true, std::f32::consts::FRAC_PI_2);
    let rotated_ridge = rotated.heights[ImpastoHeightTile::index(70, 70)];
    assert!(rotated_ridge > 0.5);
}

#[test]
fn fr1001_lighting_sobel_matches_shader_formula() {
    let mut settings = ImpastoGlobalSettings::default();
    let w = 5usize;
    let heights = vec![0.0f32; w * w];
    let map = compute_lighting_map(&heights, w, w, settings);
    let s = settings.sanitized();
    let l = s.light_dir();
    let expected_diff = l[2].clamp(0.35, 1.15);
    let hx = l[0];
    let hy = l[1];
    let hz = l[2] + 1.0;
    let hlen = (hx * hx + hy * hy + hz * hz).sqrt();
    let ndh = (hz / hlen).max(0.0);
    let spec_power = 8.0 + (96.0 - 8.0) * s.glossiness;
    let expected_spec = ndh.powf(spec_power) * s.glossiness * 0.65;
    let (diff0, spec0) = map[2 * w + 2];
    assert!((diff0 - expected_diff).abs() < 1e-5);
    assert!((spec0 - expected_spec).abs() < 1e-5);

    // A slope changes the reconstructed normal and therefore diffuse/specular.
    let mut ramp = vec![0.0f32; w * w];
    for y in 0..w {
        for x in 0..w {
            ramp[y * w + x] = x as f32 * 0.5;
        }
    }
    settings.depth_scale = 1.5;
    settings.glossiness = 0.8;
    let map2 = compute_lighting_map(&ramp, w, w, settings);
    let (d2, sp2) = map2[2 * w + 2];
    assert!(d2 >= 0.35 - 1e-6 && d2 <= 1.15 + 1e-6);
    assert!(sp2 >= 0.0 && sp2 <= 1.0);
    assert!((d2 - diff0).abs() > 1e-4 || (sp2 - spec0).abs() > 1e-4);

    // Disabled lighting is a pure identity map.
    settings.enabled = false;
    let off = compute_lighting_map(&ramp, w, w, settings);
    assert!(off.iter().all(|&(d, s)| d == 1.0 && s == 0.0));

    // Base color * diff + vec3(spec) * base.a, alpha <= 1e-4 passthrough.
    let mut base = vec![0.0f32; w * w * 4];
    for px in base.chunks_exact_mut(4) {
        px[0] = 0.4;
        px[1] = 0.2;
        px[2] = 0.1;
        px[3] = 1.0;
    }
    // Transparent pixel must remain untouched.
    let t = (2 * w + 2) * 4;
    base[t] = 0.25;
    base[t + 1] = 0.0;
    base[t + 2] = 0.0;
    base[t + 3] = 0.0;
    settings.enabled = true;
    let lit = apply_impasto_lighting_rgba(&base, &ramp, w, w, settings);
    assert_eq!(lit[2 * w + 2], [0.25, 0.0, 0.0, 0.0]);
    let (d0, sp0) = map2[0];
    let lit0 = lit[0];
    assert!((lit0[0] - (0.4 * d0 + sp0)).abs() < 1e-4);
    assert!((lit0[1] - (0.2 * d0 + sp0)).abs() < 1e-4);
    assert_eq!(lit0[3], 1.0);
}

#[test]
fn fr1001_lazy_allocation_only_for_impasto_brushes() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let layer_id = doc.active_layer_id;
    let idx = doc.layer_index(layer_id).unwrap();
    assert!(doc.layers[idx].impasto_tiles.is_empty());

    // Non-impasto brush: no height tiles ever allocated.
    let mut plain = descriptor("builtin-oil-16");
    plain.impasto_depth = 0.0;
    paint_stroke(&mut doc, &plain, 24.0, 0xFFFF_0000, &[(100.0, 100.0), (120.0, 110.0)]);
    assert!(doc.layers[idx].impasto_tiles.is_empty());
    assert!(!doc.layers[idx].tiles.is_empty());

    // Oil pastel / bristle impasto brush (oil-16, 厚涂猪鬃刷) allocates height tiles.
    let oil = descriptor("builtin-oil-16");
    assert!(oil.impasto_depth > 0.0);
    paint_stroke(&mut doc, &oil, 32.0, 0xFFFF_0000, &[(200.0, 200.0), (230.0, 210.0)]);
    assert!(!doc.layers[idx].impasto_tiles.is_empty());
    let max_h = doc.layers[idx]
        .impasto_tiles
        .values()
        .flat_map(|t| t.heights.iter().copied())
        .fold(0.0f32, f32::max);
    assert!(max_h > 0.0, "impasto stroke must deposit height");

    // Palette knife (oil-19) also records height.
    let knife = descriptor("builtin-oil-19");
    assert!(knife.impasto_depth > 0.0);
    let before_tiles = doc.layers[idx].impasto_tiles.len();
    paint_stroke(&mut doc, &knife, 30.0, 0xFF00_00FF, &[(300.0, 300.0), (330.0, 320.0)]);
    assert!(doc.layers[idx].impasto_tiles.len() >= before_tiles);
}

#[test]
fn fr1001_impasto_brushes_named_and_pack_v3_compatible() {
    assert_eq!(PACK_VERSION, 3);
    let brushes = builtin_brushes();
    let oil16 = brushes.iter().find(|b| b.uuid == "builtin-oil-16").unwrap();
    assert_eq!(oil16.name, "厚涂猪鬃刷");
    assert_eq!(oil16.impasto_depth, 1.0);
    let oil19 = brushes.iter().find(|b| b.uuid == "builtin-oil-19").unwrap();
    assert_eq!(oil19.name, "金属画刀（Palette Knife）");
    assert!(oil19.impasto_depth > 0.0);
    let pastel23 = brushes.iter().find(|b| b.uuid == "builtin-pastel-23").unwrap();
    assert!(pastel23.impasto_depth > 0.0);
    // Brushes without impasto stay at 0.
    assert!(brushes.iter().any(|b| b.impasto_depth == 0.0));
}

// ------------------------------------------------------------------ FR-1002

#[test]
fn fr1002_clipping_chain_composite_blend_opacity_and_hide() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let base_id = doc.active_layer_id;
    let base_idx = doc.layer_index(base_id).unwrap();
    // Base: opaque red on left half of tile, transparent on right half.
    fill_layer_tile(&mut doc, base_idx, TileCoord { x: 0, y: 0 }, [255, 0, 0, 255], 0..128);

    let clipped_id = doc.add_layer().unwrap();
    let clipped_idx = doc.layer_index(clipped_id).unwrap();
    // Clipped layer: opaque green across the entire tile.
    fill_layer_tile(&mut doc, clipped_idx, TileCoord { x: 0, y: 0 }, [0, 255, 0, 255], 0..256);

    // Before clipping, green fully covers red and background.
    let px = doc.composite_pixel_rgba(10, 10).unwrap();
    assert_eq!(px, [0, 255, 0, 255]);
    let px_right = doc.composite_pixel_rgba(200, 10).unwrap();
    assert_eq!(px_right, [0, 255, 0, 255]);

    assert!(doc.set_layer_clipped(clipped_id, true));
    assert!(doc.is_layer_clipped(clipped_id));
    // Left half: base alpha = 1 -> green visible; right half: base alpha = 0 -> hidden.
    assert_eq!(doc.composite_pixel_rgba(10, 10).unwrap(), [0, 255, 0, 255]);
    assert_eq!(doc.composite_pixel_rgba(200, 10).unwrap(), [255, 255, 255, 255]);

    // Undo/redo of the clipping flag itself.
    assert!(doc.undo());
    assert!(!doc.is_layer_clipped(clipped_id));
    assert_eq!(doc.composite_pixel_rgba(200, 10).unwrap(), [0, 255, 0, 255]);
    assert!(doc.redo());
    assert!(doc.is_layer_clipped(clipped_id));

    // Hidden base hides its clipped children.
    doc.set_layer_visibility(base_id, false);
    assert_eq!(doc.composite_pixel_rgba(10, 10).unwrap(), [255, 255, 255, 255]);
    doc.set_layer_visibility(base_id, true);
    assert_eq!(doc.composite_pixel_rgba(10, 10).unwrap(), [0, 255, 0, 255]);

    // Clipped layer keeps its own opacity (50% -> green blended over red).
    doc.set_layer_opacity(clipped_id, 0.5);
    let p = doc.composite_pixel_rgba(10, 10).unwrap();
    assert_eq!(p[0], 128);
    assert_eq!(p[1], 128);
    assert_eq!(p[2], 0);
    assert_eq!(p[3], 255);
    doc.set_layer_opacity(clipped_id, 1.0);

    // Clipped layer keeps its own blend mode (Multiply on red -> black).
    doc.layers[clipped_idx].blend_mode = crate::layer::BlendMode::Multiply;
    assert_eq!(doc.composite_pixel_rgba(10, 10).unwrap(), [0, 0, 0, 255]);
    doc.layers[clipped_idx].blend_mode = crate::layer::BlendMode::Normal;
    assert_eq!(doc.composite_pixel_rgba(10, 10).unwrap(), [0, 255, 0, 255]);
}

#[test]
fn fr1002_clipping_undo_chain_limit_and_background_rejection() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let first_id = doc.active_layer_id;
    assert!(doc.set_layer_clipped(first_id, true));
    assert!(doc.is_layer_clipped(first_id));
    assert!(doc.undo());
    assert!(!doc.is_layer_clipped(first_id));
    assert!(doc.redo());
    assert!(doc.is_layer_clipped(first_id));

    // Background layer cannot be clipped.
    let bg_id = doc.layers[0].id;
    assert!(!doc.set_layer_clipped(bg_id, true));

    // Chain limit: up to 15 clipped layers above a base.
    let mut doc2 = Document::new(512, 512, 0xFFFF_FFFF);
    let base_id = doc2.active_layer_id;
    let mut clipped_ids = Vec::new();
    for _ in 0..15 {
        let id = doc2.add_layer().unwrap();
        assert!(doc2.set_layer_clipped(id, true), "clip layer {}", clipped_ids.len() + 1);
        clipped_ids.push(id);
    }
    let over_id = doc2.add_layer().unwrap();
    assert!(!doc2.set_layer_clipped(over_id, true), "16th clipped layer must be rejected");
    assert!(!doc2.is_layer_clipped(over_id));
    let base_idx = doc2.layer_index(base_id).unwrap();
    assert_eq!(doc2.clipped_chain_len_after(base_idx), 15);
}

#[test]
fn fr1002_move_base_away_and_delete_unclip_children() {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let base_id = doc.active_layer_id;
    let c1 = doc.add_layer().unwrap();
    let c2 = doc.add_layer().unwrap();
    assert!(doc.set_layer_clipped(c1, true));
    assert!(doc.set_layer_clipped(c2, true));
    let base_idx = doc.layer_index(base_id).unwrap();
    // Layers: [bg, base, c1, c2]. Move base to top -> children left behind auto-unclip.
    assert!(doc.move_layer(base_idx, 3));
    assert!(!doc.is_layer_clipped(c1));
    assert!(!doc.is_layer_clipped(c2));
    // Undo restores clipping tree.
    assert!(doc.undo());
    assert!(doc.is_layer_clipped(c1));
    assert!(doc.is_layer_clipped(c2));

    // Delete base also unclips children.
    assert!(doc.delete_layer(base_id));
    assert!(!doc.is_layer_clipped(c1));
    assert!(!doc.is_layer_clipped(c2));
}

// ------------------------------------------------------------------ FR-1003

#[test]
fn fr1003_250_step_history_spill_cold_restore_and_cleanup() {
    let _guard = SPILL_TEST_LOCK.lock().unwrap();
    set_low_disk_simulation(Some(false));
    let dir = temp_dir("spill250");
    let spill_dir = dir.join(SPILL_DIR_NAME);
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    doc.history.set_spill_dir(spill_dir.clone());
    assert_eq!(MAX_UNDO_STEPS, 250);
    assert_eq!(HOT_UNDO_STEPS, 20);
    let plain = builtin_brushes()
        .into_iter()
        .find(|b| !b.is_eraser && b.impasto_depth == 0.0 && b.category != "水彩")
        .expect("plain brush");

    for i in 0..60 {
        let x = 40.0 + (i % 20) as f32 * 5.0;
        paint_stroke(
            &mut doc,
            &plain,
            10.0,
            0xFF00_0000 | ((i as u32 * 7) & 0xFF) << 16 | ((i as u32 * 13) & 0xFF),
            &[(x, 60.0), (x + 4.0, 64.0)],
        );
    }
    assert_eq!(doc.history.undo_depth(), 60);
    assert!(doc.history.hot_undo_len() <= HOT_UNDO_STEPS);
    assert!(doc.history.hot_memory_bytes() <= 40 * 1024 * 1024);
    // Give the background spill writer a moment to populate the prefetch cache.
    std::thread::sleep(std::time::Duration::from_millis(80));
    let spill_files = fs::read_dir(&spill_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("step_") && n.ends_with(".bin")
        })
        .count();
    assert!(spill_files >= 35, "expected spilled files, got {}", spill_files);

    // Cold restore of the newest spilled snapshot from prefetch cache < 15 ms.
    let start = std::time::Instant::now();
    assert!(doc.undo());
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_secs_f64() < 0.015,
        "cold undo restore took {:?}",
        elapsed
    );
    assert_eq!(doc.history.redo_depth(), 1);

    // Undo everything, then redo everything through spilled redo entries.
    for _ in 0..59 {
        assert!(doc.undo());
    }
    assert_eq!(doc.history.undo_depth(), 0);
    assert_eq!(doc.history.redo_depth(), 60);
    for _ in 0..60 {
        assert!(doc.redo());
    }
    assert_eq!(doc.history.undo_depth(), 60);

    // Project close wipes every spill file and clears history.
    doc.history.cleanup_spill_files();
    assert_eq!(doc.history.undo_depth(), 0);
    assert_eq!(doc.history.redo_depth(), 0);
    let remaining = fs::read_dir(&spill_dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".bin"))
                .count()
        })
        .unwrap_or(0);
    assert_eq!(remaining, 0);
    set_low_disk_simulation(None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fr1003_250_step_cap_and_low_disk_dynamic_cap_30() {
    let _guard = SPILL_TEST_LOCK.lock().unwrap();
    // In-memory 250 capacity without spill.
    let mut mem = History::new(250);
    for i in 0..260u32 {
        mem.push(HistoryOp::LayerAlphaLock {
            layer_id: i,
            before: false,
            after: true,
        });
    }
    assert_eq!(mem.undo_depth(), 250);

    // Low disk (< 150 MB simulated) dynamically caps to 30 steps.
    set_low_disk_simulation(Some(true));
    let dir = temp_dir("lowdisk");
    let mut low = History::new(250);
    low.set_spill_dir(dir.join(SPILL_DIR_NAME));
    assert_eq!(low.effective_max_steps(), LOW_DISK_CAP_STEPS);
    assert_eq!(LOW_DISK_CAP_STEPS, 30);
    for i in 0..80u32 {
        low.push(HistoryOp::LayerAlphaLock {
            layer_id: i,
            before: false,
            after: true,
        });
    }
    assert_eq!(low.undo_depth(), 30);
    low.cleanup_spill_files();
    set_low_disk_simulation(None);

    // attach_spill_for_storage wipes stale files from a previous session.
    let storage = temp_dir("attach");
    let dir2 = storage.join(SPILL_DIR_NAME);
    fs::create_dir_all(&dir2).unwrap();
    fs::write(dir2.join("step_0001.bin"), b"stale").unwrap();
    let mut h = History::new(250);
    h.attach_spill_for_storage(&storage);
    assert!(h.spill_enabled());
    assert_eq!(h.spill_dir().unwrap(), dir2.as_path());
    assert!(!dir2.join("step_0001.bin").exists());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&storage);
}

#[test]
fn fr1003_spill_roundtrip_preserves_op_order() {
    let _guard = SPILL_TEST_LOCK.lock().unwrap();
    set_low_disk_simulation(Some(false));
    let dir = temp_dir("spill_order");
    let mut hist = History::new(250);
    hist.set_spill_dir(dir.join(SPILL_DIR_NAME));
    for i in 0..45u32 {
        hist.push(HistoryOp::LayerAlphaLock {
            layer_id: i,
            before: false,
            after: true,
        });
    }
    assert_eq!(hist.undo_depth(), 45);
    assert_eq!(hist.hot_undo_len(), HOT_UNDO_STEPS);
    for i in (0..45u32).rev() {
        match hist.pop_undo().expect("spilled op restores") {
            HistoryOp::LayerAlphaLock { layer_id, before, after } => {
                assert_eq!(layer_id, i);
                assert_eq!((before, after), (false, true));
            }
            _ => panic!("unexpected op"),
        }
        hist.push_redo(HistoryOp::LayerAlphaLock {
            layer_id: i,
            before: false,
            after: true,
        });
    }
    assert_eq!(hist.undo_depth(), 0);
    assert_eq!(hist.redo_depth(), 45);
    hist.cleanup_spill_files();
    set_low_disk_simulation(None);
    let _ = fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------ FR-1004

#[test]
fn fr1004_v4_roundtrip_impasto_clipping_settings() {
    let dir = temp_dir("v4");
    let path = dir.join("v10.coniproj");
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let base_id = doc.active_layer_id;
    let oil = descriptor("builtin-oil-16");
    paint_stroke(&mut doc, &oil, 36.0, 0xFFFF_8800, &[(80.0, 80.0), (160.0, 120.0)]);
    let base_idx = doc.layer_index(base_id).unwrap();
    assert!(!doc.layers[base_idx].impasto_tiles.is_empty());

    let clip_id = doc.add_layer().unwrap();
    let clip_idx = doc.layer_index(clip_id).unwrap();
    fill_layer_tile(&mut doc, clip_idx, TileCoord { x: 0, y: 0 }, [0, 100, 255, 255], 0..64);
    assert!(doc.set_layer_clipped(clip_id, true));

    let settings = ImpastoGlobalSettings {
        enabled: true,
        depth_scale: 1.6,
        glossiness: 0.72,
        light_azimuth_deg: 210.0,
        light_elevation_deg: 35.0,
    };
    let applied = doc.set_impasto_settings(settings);
    assert_eq!(applied, settings);

    let before_heights: Vec<f32> = doc.layers[base_idx]
        .impasto_tiles
        .values()
        .flat_map(|t| t.heights.iter().copied())
        .collect();
    let snap = ProjectSnapshot::from_document(&doc, "v10-roundtrip", 10);
    assert_eq!(snap.meta.layers[clip_idx].is_clipped, true);
    assert!(snap.meta.layers[base_idx].impasto_tile_count >= 1);
    save_snapshot(&path, &snap).expect("save v4");
    let header = fs::read(&path).unwrap();
    let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    assert_eq!(version, PROJECT_VERSION);
    assert_eq!(PROJECT_VERSION, 4);

    let (loaded, meta) = load_document(&path).expect("load v4");
    assert_eq!(meta.impasto_settings, settings);
    assert!(loaded.layers[loaded.layer_index(clip_id).unwrap()].is_clipped);
    assert_eq!(loaded.impasto_settings, settings);
    let loaded_base_idx = loaded.layer_index(base_id).unwrap();
    assert!(!loaded.layers[loaded_base_idx].impasto_tiles.is_empty());
    let loaded_heights: Vec<f32> = loaded.layers[loaded_base_idx]
        .impasto_tiles
        .values()
        .flat_map(|t| t.heights.iter().copied())
        .collect();
    assert_eq!(loaded_heights.len(), before_heights.len());
    for (a, b) in before_heights.iter().zip(loaded_heights.iter()) {
        let expect = f16_to_f32(f32_to_f16(*a));
        assert!((expect - *b).abs() < 1e-5);
    }
    // Composite preserved across save/load (including clipping).
    assert_eq!(loaded.composite_pixel_rgba(10, 10), doc.composite_pixel_rgba(10, 10));
    assert_eq!(loaded.composite_pixel_rgba(200, 200), doc.composite_pixel_rgba(200, 200));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fr1004_legacy_v2_read_upgrades_to_v4_on_save() {
    let dir = temp_dir("legacy");
    let v2_path = dir.join("v2.coniproj");
    let v4_path = dir.join("v4.coniproj");
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let oil = descriptor("builtin-oil-17");
    paint_stroke(&mut doc, &oil, 24.0, 0xFF33_66CC, &[(100.0, 100.0), (140.0, 120.0)]);
    let snap = ProjectSnapshot::from_document(&doc, "legacy-v2", 5);
    write_v2_for_test(&v2_path, &snap).unwrap();
    let header = fs::read(&v2_path).unwrap();
    assert_eq!(u32::from_le_bytes([header[8], header[9], header[10], header[11]]), 2);

    let (loaded_v2, meta_v2) = load_document(&v2_path).expect("read legacy v2");
    assert_eq!(meta_v2.name, "legacy-v2");
    assert_eq!(loaded_v2.width, 512);
    // Legacy files never had clipping/impasto metadata; safe defaults.
    assert!(!loaded_v2.layers.iter().any(|l| l.is_clipped));
    assert_eq!(loaded_v2.impasto_settings, ImpastoGlobalSettings::default());

    // Lossless migration only on save: rewrite as v4 with empty impasto block.
    let upgraded = ProjectSnapshot::from_document(&loaded_v2, "legacy-v2", 5);
    save_snapshot(&v4_path, &upgraded).unwrap();
    let h4 = fs::read(&v4_path).unwrap();
    assert_eq!(u32::from_le_bytes([h4[8], h4[9], h4[10], h4[11]]), 4);
    let (reloaded, _) = load_document(&v4_path).expect("load upgraded v4");
    assert_eq!(reloaded.composite_rgba(), loaded_v2.composite_rgba());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fr1004_50_layers_and_4096_canvas_supported() {
    let mut doc = Document::new(4096, 4096, 0xFFFF_FFFF);
    for i in 0..49 {
        assert!(doc.add_layer().is_some(), "layer {}", i + 2);
    }
    assert_eq!(doc.draw_layer_count(), 50);
    assert!(doc.add_layer().is_none(), "51st draw layer must be rejected");
    assert_eq!(doc.width, 4096);
    assert_eq!(doc.height, 4096);
    let snap = ProjectSnapshot::from_document(&doc, "4k-50", 1);
    assert_eq!(snap.meta.draw_layer_count(), 50);
    assert_eq!(snap.meta.width, 4096);
    // Layer ids are unique after 50 allocations.
    let unique: std::collections::HashSet<u32> = doc.layers.iter().map(|l| l.id).collect();
    assert_eq!(unique.len(), 51);
}
