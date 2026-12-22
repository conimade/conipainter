//! v0.8 pigment pickup & blending acceptance tests (FR-801..FR-803).

use crate::blender::{
    blender_descriptor, blender_presets_json, mix_premul, premul_from_argb,
    premul_to_straight_rgba, sample_layer_region, sample_tiles_bilinear, BlenderPresetId,
    BrushBlendParams, BrushReservoir,
};
use crate::brush::StrokePoint;
use crate::brush_studio::{
    builtin_brushes, BrushLibrary, PACK_MAGIC, PACK_VERSION,
};
use crate::document::Document;
use crate::layer::argb_to_rgba;
use crate::tile::{TileCoord, TileData, TILE_SIZE};
use glam::Vec4;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "conipainter_test_v08_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_pixel(doc: &mut Document, layer_index: usize, x: i32, y: i32, px: [u8; 4]) {
    let coord = TileCoord::from_canvas_px(x, y);
    let lx = (x - coord.x * TILE_SIZE as i32) as usize;
    let ly = (y - coord.y * TILE_SIZE as i32) as usize;
    let tile = doc.layers[layer_index].get_tile_mut(coord);
    let off = TileData::pixel_offset(lx, ly);
    tile.pixels[off..off + 4].copy_from_slice(&px);
}

fn pixel(doc: &Document, layer_index: usize, x: i32, y: i32) -> [u8; 4] {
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

fn layer_alpha_sum(doc: &Document, layer_index: usize) -> u64 {
    doc.layers[layer_index]
        .tiles
        .values()
        .map(|t| t.pixels.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>())
        .sum()
}

fn blend_stroke(
    doc: &mut Document,
    preset: BlenderPresetId,
    sample_all_layers: bool,
    size: f32,
    strength: f32,
    points: &[(f32, f32)],
) {
    let desc = blender_descriptor(preset, sample_all_layers);
    let p = StrokePoint {
        x: points[0].0,
        y: points[0].1,
        pressure: 1.0,
    };
    doc.begin_stroke_v07_with_blend(
        &desc, size, 1.0, 0xFF00FF00, p, 0.0, 0.0, strength,
    )
    .unwrap();
    for &(x, y) in &points[1..] {
        doc.stroke_to(StrokePoint {
            x,
            y,
            pressure: 1.0,
        });
    }
    doc.end_stroke();
}

#[test]
fn fr801_six_blender_presets_and_json() {
    assert_eq!(BlenderPresetId::ALL.len(), 6);
    let mut names = std::collections::HashSet::new();
    for p in BlenderPresetId::ALL {
        assert!(names.insert(p.name()), "duplicate name {}", p.name());
        assert!(!p.description().is_empty());
        assert!(p.default_size() >= 1.0 && p.default_size() <= 300.0);
        let params = p.params();
        assert!((0.0..=1.0).contains(&params.resaturation));
        assert!((0.0..=1.0).contains(&params.bleed));
        assert!((0.50..=0.99).contains(&params.pickup_drag));
        assert_eq!(BlenderPresetId::from_u32(p.as_u32()), Some(p));
        let desc = blender_descriptor(p, false);
        assert!(desc.blend_enabled);
        assert!(!desc.is_eraser);
        assert!(desc.spacing_ratio > 0.0);
    }
    assert_eq!(BlenderPresetId::from_u32(6), None);
    let json: Vec<serde_json::Value> =
        serde_json::from_str(&blender_presets_json()).expect("valid preset json");
    assert_eq!(json.len(), 6);
    assert_eq!(json[0]["name"], "只加水");
}

#[test]
fn fr801_reservoir_first_dab_and_strength() {
    let primary = premul_from_argb(0xFFFF0000);
    let blue = premul_from_argb(0xFF0000FF);
    let red = premul_from_argb(0xFFFF0000);
    let params = BrushBlendParams {
        resaturation: 0.0,
        bleed: 1.0,
        pickup_drag: 0.50,
        sample_all_layers: false,
    };
    let mut res = BrushReservoir::new(primary);
    // resaturation == 0: the very first dab must pick up the canvas colour.
    let first = res.step_mix(blue, &params, 1.0);
    assert!((first.z - 1.0).abs() < 1e-3, "first dab should be blue: {:?}", first);
    assert!(first.x < 1e-3);
    // A later dab on red canvas bleeds strongly towards red.
    let second = res.step_mix(red, &params, 1.0);
    assert!(second.x > 0.9, "bleed should move toward red: {:?}", second);

    // Strength scales how fast carried pigment fuses with the canvas.
    let mut weak = BrushReservoir::new(primary);
    let mut strong = BrushReservoir::new(primary);
    let drag = BrushBlendParams {
        pickup_drag: 0.99,
        ..params
    };
    let _ = weak.step_mix(blue, &drag, 1.0);
    let _ = strong.step_mix(blue, &drag, 1.0);
    let w = weak.step_mix_with_strength(red, &drag, 1.0, 0.01);
    let s = strong.step_mix_with_strength(red, &drag, 1.0, 1.0);
    assert!(s.x > w.x + 0.1, "strong={:?} weak={:?}", s, w);
}

#[test]
fn fr801_premultiplied_mixing_has_no_dark_halo() {
    let transparent = Vec4::ZERO;
    let white = Vec4::new(1.0, 1.0, 1.0, 1.0);
    for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let c = mix_premul(white, transparent, t);
        if c.w > 1e-4 {
            assert!(
                (c.x / c.w - 1.0).abs() < 1e-4,
                "white must not darken when mixed with transparent: {:?}",
                c
            );
        }
        let straight = premul_to_straight_rgba(c);
        if let Some([r, g, b, _]) = straight {
            assert!((r - 255.0).abs() < 0.5 && (g - 255.0).abs() < 0.5 && (b - 255.0).abs() < 0.5);
        }
    }
}

#[test]
fn fr801_cross_tile_sampling_is_seamless_and_clamped() {
    let mut doc = Document::new(512, 128, 0xFFFF_FFFF);
    for y in 56..72 {
        for x in 0..256 {
            set_pixel(&mut doc, 1, x, y, [255, 0, 0, 255]);
        }
        for x in 256..512 {
            set_pixel(&mut doc, 1, x, y, [0, 0, 255, 255]);
        }
    }
    let tiles = doc.layers[1].tiles.clone();
    let seam = sample_tiles_bilinear(&tiles, 256.0, 64.0, 512, 128);
    assert!(seam.w > 0.95, "seam sample must stay opaque: {:?}", seam);
    assert!(
        seam.x > 0.2 && seam.z > 0.2,
        "seam sample must blend both tiles, not black: {:?}",
        seam
    );
    let region = sample_layer_region(&tiles, 256.0, 64.0, 6.0, 512, 128);
    assert!(region.w > 0.95 && region.x > 0.2 && region.z > 0.2);

    // Canvas edge clamp: sampling outside the canvas must repeat the edge
    // colour instead of mixing in transparent black.
    let left = sample_tiles_bilinear(&tiles, -80.0, 64.0, 512, 128);
    assert!(left.x > 0.95 && left.z < 0.05 && left.w > 0.95);
    let right = sample_tiles_bilinear(&tiles, 900.0, 64.0, 512, 128);
    assert!(right.z > 0.95 && right.x < 0.05 && right.w > 0.95);
}

#[test]
fn fr802_blender_stroke_mixes_canvas_and_undo_is_lossless() {
    let mut doc = Document::new(256, 128, 0xFFFF_FFFF);
    for y in 40..88 {
        for x in 0..128 {
            set_pixel(&mut doc, 1, x, y, [255, 0, 0, 255]);
        }
        for x in 128..256 {
            set_pixel(&mut doc, 1, x, y, [0, 0, 255, 255]);
        }
    }
    let before = doc.composite_rgba();
    let before_right = pixel(&doc, 1, 140, 64);
    assert_eq!(before_right, [0, 0, 255, 255]);

    let points: Vec<(f32, f32)> = (0..=40).map(|i| (60.0 + i as f32 * 4.0, 64.0)).collect();
    blend_stroke(
        &mut doc,
        BlenderPresetId::SoftBlender,
        false,
        40.0,
        1.0,
        &points,
    );

    let after = doc.composite_rgba();
    assert_ne!(before, after, "blender must change pixels");
    let mixed = pixel(&doc, 1, 130, 64);
    assert!(
        mixed[0] > 20,
        "red pigment should be dragged into the blue half: {:?}",
        mixed
    );
    assert!(
        mixed[2] < 235,
        "blue should be diluted by the carried red pigment: {:?}",
        mixed
    );
    // The seam must become a smooth gradient rather than a hard step.
    let left = pixel(&doc, 1, 120, 64);
    assert!(left[0] > mixed[0] && left[2] < mixed[2]);

    assert!(doc.undo(), "blender stroke must push an undo step");
    assert_eq!(doc.composite_rgba(), before, "undo must restore exact pixels");
}

#[test]
fn fr803_sample_all_layers_paints_blank_layer() {
    // Bottom draw layer is red; a new blank layer above is active.
    let mut doc = Document::new(256, 128, 0xFFFF_FFFF);
    for y in 40..88 {
        for x in 40..216 {
            set_pixel(&mut doc, 1, x, y, [255, 0, 0, 255]);
        }
    }
    doc.add_layer();
    assert_eq!(doc.layers.len(), 3);
    assert_eq!(doc.active_layer_id, doc.layers[2].id);
    assert_eq!(layer_alpha_sum(&doc, 2), 0);

    let points: Vec<(f32, f32)> = (0..=20).map(|i| (80.0 + i as f32 * 4.0, 64.0)).collect();
    blend_stroke(
        &mut doc,
        BlenderPresetId::SoftBlender,
        true,
        36.0,
        1.0,
        &points,
    );
    let picked = pixel(&doc, 2, 120, 64);
    assert!(
        picked[3] > 0 && picked[0] > 0,
        "sample_all_layers should paint the lower layer's colour onto the blank layer: {:?}",
        picked
    );

    // With sample_all_layers off, a blank layer has nothing to pick up and
    // must stay untouched (the UI shows a hint in this case).
    let mut doc2 = Document::new(256, 128, 0xFFFF_FFFF);
    for y in 40..88 {
        for x in 40..216 {
            set_pixel(&mut doc2, 1, x, y, [255, 0, 0, 255]);
        }
    }
    doc2.add_layer();
    blend_stroke(
        &mut doc2,
        BlenderPresetId::SoftBlender,
        false,
        36.0,
        1.0,
        &points,
    );
    assert_eq!(
        layer_alpha_sum(&doc2, 2),
        0,
        "blank active layer must stay empty when sample_all_layers is off"
    );
}

#[test]
fn fr803_alpha_lock_contains_blending() {
    let mut doc = Document::new(256, 128, 0xFFFF_FFFF);
    for y in 44..84 {
        for x in 100..156 {
            let px = if x < 128 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            set_pixel(&mut doc, 1, x, y, px);
        }
    }
    doc.layers[1].alpha_locked = true;

    // Stroke completely outside the locked artwork: nothing may appear.
    let outside: Vec<(f32, f32)> = (0..=30).map(|i| (20.0 + i as f32 * 6.0, 20.0)).collect();
    blend_stroke(
        &mut doc,
        BlenderPresetId::SmudgeFinger,
        false,
        28.0,
        1.0,
        &outside,
    );
    assert_eq!(pixel(&doc, 1, 60, 20)[3], 0, "alpha lock must block new pixels");
    assert_eq!(pixel(&doc, 1, 200, 20)[3], 0);

    // Stroke across the locked artwork: RGB blends, alpha is preserved.
    let across: Vec<(f32, f32)> = (0..=30).map(|i| (96.0 + i as f32 * 2.4, 64.0)).collect();
    blend_stroke(
        &mut doc,
        BlenderPresetId::SmudgeFinger,
        false,
        28.0,
        1.0,
        &across,
    );
    let moved = pixel(&doc, 1, 130, 64);
    assert_eq!(moved[3], 255, "alpha lock must keep alpha 255");
    assert!(moved[0] > 10, "red pigment should blend into the blue area: {:?}", moved);
    for y in 44..84 {
        assert_eq!(pixel(&doc, 1, 100, y)[3], 255);
        assert_eq!(pixel(&doc, 1, 156, y)[3], 0, "outside alpha must stay 0");
    }
}

#[test]
fn fr803_transparent_edges_stay_neutral() {
    let mut doc = Document::new(256, 128, 0xFFFF_FFFF);
    // 50% alpha white stored premultiplied (128,128,128,128).
    for y in 56..72 {
        for x in 112..144 {
            set_pixel(&mut doc, 1, x, y, [128, 128, 128, 128]);
        }
    }
    let points: Vec<(f32, f32)> = (0..=10).map(|i| (120.0 + i as f32 * 2.0, 64.0)).collect();
    blend_stroke(
        &mut doc,
        BlenderPresetId::JustAddWater,
        false,
        26.0,
        1.0,
        &points,
    );
    let px = pixel(&doc, 1, 136, 64);
    assert!(px[3] > 0, "blending should leave pigment at the soft edge");
    let a = px[3] as f32 / 255.0;
    let straight = [
        px[0] as f32 / a,
        px[1] as f32 / a,
        px[2] as f32 / a,
    ];
    let min = straight.iter().cloned().fold(255.0f32, f32::min);
    assert!(
        min > 180.0,
        "soft transparent edge must not darken (straight={:?}, raw={:?})",
        straight,
        px
    );
}

#[test]
fn fr801_strength_and_pickup_drag_bounds_are_sanitized() {
    let mut p = BrushBlendParams {
        resaturation: f32::NAN,
        bleed: 9.0,
        pickup_drag: -3.0,
        sample_all_layers: true,
    };
    p.sanitize();
    assert!((p.resaturation - 0.35).abs() < 1e-6);
    assert!((p.bleed - 1.0).abs() < 1e-6);
    assert!((p.pickup_drag - 0.50).abs() < 1e-6);
    assert!(p.sample_all_layers);
}

#[test]
fn fr802_brush_library_blend_fields_are_lossless_and_backward_compatible() {
    let dir = temp_dir("library");
    let mut lib = BrushLibrary::load(Some(&dir));
    let uuid = lib.all_brushes()[0].uuid.clone();
    let mut desc = lib.get(&uuid).unwrap();
    desc.blend_enabled = true;
    desc.blend = BrushBlendParams {
        resaturation: 0.12,
        bleed: 0.66,
        pickup_drag: 0.71,
        sample_all_layers: true,
    };
    lib.update(desc).unwrap();
    assert!(lib.save());

    let reloaded = BrushLibrary::load(Some(&dir));
    let d = reloaded.get(&uuid).unwrap();
    assert!(d.blend_enabled);
    assert!((d.blend.resaturation - 0.12).abs() < 1e-6);
    assert!((d.blend.bleed - 0.66).abs() < 1e-6);
    assert!((d.blend.pickup_drag - 0.71).abs() < 1e-6);
    assert!(d.blend.sample_all_layers);

    // Simulate a v0.7 file: strip the new keys from every descriptor.
    let path = dir.join(crate::brush_studio::LIBRARY_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let mut root: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut stripped = 0;
    for group in ["builtin_overrides", "custom_brushes"] {
        if let Some(map) = root.get_mut(group).and_then(|v| v.as_object_mut()) {
            for (_, desc) in map.iter_mut() {
                if let Some(obj) = desc.as_object_mut() {
                    obj.remove("blend_enabled");
                    obj.remove("blend");
                    stripped += 1;
                }
            }
        }
    }
    if let Some(arr) = root.get_mut("custom_brushes").and_then(|v| v.as_array_mut()) {
        for desc in arr.iter_mut() {
            if let Some(obj) = desc.as_object_mut() {
                obj.remove("blend_enabled");
                obj.remove("blend");
                stripped += 1;
            }
        }
    }
    assert!(stripped > 0);
    fs::write(&path, serde_json::to_string_pretty(&root).unwrap()).unwrap();

    let migrated = BrushLibrary::load(Some(&dir));
    assert!(!migrated.load_error, "v0.7 library must load without error");
    let d = migrated.get(&uuid).unwrap();
    assert!(!d.blend_enabled);
    assert!((d.blend.resaturation - 0.35).abs() < 1e-6);
    assert!((d.blend.bleed - 0.70).abs() < 1e-6);
    assert!((d.blend.pickup_drag - 0.85).abs() < 1e-6);
    assert!(!d.blend.sample_all_layers);
    for b in migrated.all_brushes() {
        assert!(b.blend.pickup_drag >= 0.5 && b.blend.pickup_drag <= 0.99);
    }
}

// ---------------------------------------------------------------------------
// v0.7 .conibrush pack compatibility
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct OldMapping {
    pressure_weight: f32,
    speed_weight: f32,
    tilt_weight: f32,
    random_jitter: f32,
    min_value: f32,
}

#[derive(Serialize)]
struct OldDescriptor {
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
    size_dynamics: OldMapping,
    opacity_dynamics: OldMapping,
    flow_dynamics: OldMapping,
    angle_jitter: f32,
    grain_enabled: bool,
    grain_penetration: f32,
    grain_blend_mode: u8,
    wet_edge_strength: f32,
    wet_edge_width: f32,
    hue_jitter: f32,
    saturation_jitter: f32,
    brightness_jitter: f32,
}

#[derive(Serialize)]
struct OldTexture {
    texture_id: u32,
    pixels: Vec<u8>,
}

#[derive(Serialize)]
struct OldPayload {
    schema_version: u32,
    brushes: Vec<OldDescriptor>,
    thumbnails: Vec<Vec<u8>>,
    textures: Vec<OldTexture>,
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
fn fr802_old_v07_brush_pack_still_imports() {
    let source = builtin_brushes().into_iter().next().unwrap();
    let map = |m: crate::brush_studio::DynamicMapping| OldMapping {
        pressure_weight: m.pressure_weight,
        speed_weight: m.speed_weight,
        tilt_weight: m.tilt_weight,
        random_jitter: m.random_jitter,
        min_value: m.min_value,
    };
    let old = OldDescriptor {
        uuid: "old-pack-01".into(),
        name: "旧版笔刷".into(),
        category: "素描".into(),
        is_built_in: false,
        is_eraser: false,
        dab_texture_id: source.dab_texture_id,
        roundness: source.roundness,
        base_angle_deg: source.base_angle_deg,
        follow_stroke_dir: source.follow_stroke_dir,
        default_size: 12.0,
        spacing_ratio: source.spacing_ratio,
        scatter_radius: source.scatter_radius,
        count_per_step: source.count_per_step,
        taper_start: source.taper_start,
        taper_end: source.taper_end,
        size_dynamics: map(source.size_dynamics),
        opacity_dynamics: map(source.opacity_dynamics),
        flow_dynamics: map(source.flow_dynamics),
        angle_jitter: source.angle_jitter,
        grain_enabled: source.grain_enabled,
        grain_penetration: source.grain_penetration,
        grain_blend_mode: source.grain_blend_mode,
        wet_edge_strength: source.wet_edge_strength,
        wet_edge_width: source.wet_edge_width,
        hue_jitter: source.hue_jitter,
        saturation_jitter: source.saturation_jitter,
        brightness_jitter: source.brightness_jitter,
    };
    let payload = OldPayload {
        schema_version: 1,
        brushes: vec![old],
        thumbnails: vec![vec![0u8; 8]],
        textures: Vec::new(),
    };
    let raw = bincode::serialize(&payload).unwrap();
    let crc = crc32_ieee(&raw);
    let compressed = lz4_flex::compress_prepend_size(&raw);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(PACK_MAGIC);
    bytes.extend_from_slice(&1u16.to_le_bytes()); // v0.7 pack version
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&crc.to_le_bytes());
    bytes.extend_from_slice(&compressed);

    let dir = temp_dir("pack");
    let path = dir.join("old.conibrush");
    fs::write(&path, &bytes).unwrap();
    let mut lib = BrushLibrary::load(Some(&dir));
    let imported = lib.import_pack(&path).expect("v0.7 pack must import");
    assert_eq!(imported, 1);
    let found = lib
        .all_brushes()
        .into_iter()
        .find(|b| b.name == "旧版笔刷")
        .expect("imported brush present");
    assert!(!found.blend_enabled);
    assert!((found.blend.resaturation - 0.35).abs() < 1e-6);
    assert_eq!(PACK_VERSION, 2);

    // The new exporter emits version 2 packs with blend fields.
    let pack_bytes = lib.export_pack_bytes(&[found.uuid]).unwrap();
    assert_eq!(u16::from_le_bytes([pack_bytes[8], pack_bytes[9]]), PACK_VERSION);
}

#[test]
fn fr802_argb_premul_roundtrip() {
    for argb in [0xFFFF_0000u32, 0x8000_FF00, 0x0000_00FF, 0x7F12_3456] {
        let [r, g, b, a] = argb_to_rgba(argb);
        let premul = premul_from_argb(argb);
        if let Some(s) = premul_to_straight_rgba(premul) {
            assert!((s[0] - r as f32).abs() < 1.0);
            assert!((s[1] - g as f32).abs() < 1.0);
            assert!((s[2] - b as f32).abs() < 1.0);
            assert!((s[3] - a as f32).abs() < 1.0);
        }
    }
}