//! v0.7 Brush Studio acceptance tests (FR-701..FR-704).

use crate::brush::StrokePoint;
use crate::brush_studio::{
    builtin_brushes, encode_rgba_png, BrushDescriptor, BrushLibrary, DynamicMapping,
    V07StrokeGenerator, CATEGORIES, CUSTOM_TEXTURE_SIZE, FIRST_CUSTOM_TEXTURE_ID,
    MAX_DAB_INSTANCES_PER_FRAME,
};
use crate::document::Document;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "conipainter_test_v07_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn white_dot_png(path: &PathBuf, size: usize, invert_test: bool) {
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5) / size as f32 - 0.5;
            let dy = (y as f32 + 0.5) / size as f32 - 0.5;
            let inside = dx * dx + dy * dy < 0.16;
            let v = if inside {
                if invert_test { 0 } else { 255 }
            } else if invert_test {
                255
            } else {
                0
            };
            let i = (y * size + x) * 4;
            rgba[i] = v;
            rgba[i + 1] = v;
            rgba[i + 2] = v;
            rgba[i + 3] = 255;
        }
    }
    let png = encode_rgba_png(size as u32, size as u32, &rgba).unwrap();
    fs::write(path, png).unwrap();
}

#[test]
fn fr701_35_builtin_brushes_categories_and_textures() {
    let brushes = builtin_brushes();
    // v1.0.2 adds 3 Willow Leaf presets + 1 Willow eraser preset.
    assert_eq!(brushes.len(), 39);
    let mut counts = std::collections::HashMap::new();
    let mut uuids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for b in &brushes {
        assert!(b.is_built_in, "{} must be built-in", b.uuid);
        assert!(uuids.insert(b.uuid.clone()), "duplicate uuid {}", b.uuid);
        assert!(names.insert(b.name.clone()), "duplicate name {}", b.name);
        *counts.entry(b.category.clone()).or_insert(0u32) += 1;
        assert!(!b.follow_stroke_dir || b.base_angle_deg >= 0.0);
        assert!(b.default_size >= 1.0 && b.default_size <= 300.0);
        assert!(b.spacing_ratio >= 0.02 && b.spacing_ratio <= 2.0);
        assert!(b.count_per_step >= 1 && b.count_per_step <= 16);
    }
    let expected = [
        ("素描", 5),
        ("水墨", 8),
        ("水彩", 5),
        ("油画", 5),
        ("粉彩", 5),
        ("喷枪", 4),
        ("特效", 4),
        ("橡皮", 3),
    ];
    assert_eq!(CATEGORIES.len(), 8);
    for (cat, n) in expected {
        assert_eq!(counts.get(cat).copied().unwrap_or(0), n, "category {}", cat);
    }
    assert!(brushes.iter().any(|b| b.dab_texture_id == 0));
    assert!(brushes.iter().any(|b| b.dab_texture_id == 101));
    assert!(brushes.iter().any(|b| b.dab_texture_id == 704));
    let erasers: Vec<_> = brushes.iter().filter(|b| b.is_eraser).collect();
    assert_eq!(erasers.len(), 3);
}

#[test]
fn fr702_dynamic_mapping_bounds() {
    let fixed = DynamicMapping::fixed(0.9);
    assert!((fixed.evaluate(0.0, 0.5, 0.5, 0.2) - 0.9).abs() < 1e-6);
    assert!((fixed.evaluate(1.0, 0.0, 0.0, 0.9) - 0.9).abs() < 1e-6);
    let p = DynamicMapping::pressure(0.5, 0.25);
    assert!((p.evaluate(1.0, 0.0, 0.0, 0.5) - 1.0).abs() < 1e-5);
    let low = p.evaluate(0.0, 0.0, 0.0, 0.5);
    assert!(low >= 0.25 - 1e-6 && low <= 1.0 + 1e-6);
    for b in builtin_brushes() {
        for mapping in [b.size_dynamics, b.opacity_dynamics, b.flow_dynamics] {
            for &pr in &[0.0f32, 0.5, 1.0] {
                let v = mapping.evaluate(pr, 0.8, 0.4, 0.3);
                assert!(v.is_finite());
                assert!(v >= mapping.min_value - 1e-5 && v <= 1.0001);
            }
        }
    }
}

#[test]
fn fr702_deterministic_xoshiro_and_budget() {
    let desc = builtin_brushes()
        .into_iter()
        .find(|b| b.category == "特效")
        .unwrap();
    let mut splatter = desc.clone();
    splatter.scatter_radius = 1.5;
    splatter.count_per_step = 8;
    splatter.hue_jitter = 0.2;
    let p0 = StrokePoint {
        x: 10.0,
        y: 10.0,
        pressure: 0.7,
    };
    let run = |seed: u64| {
        let mut gen = V07StrokeGenerator::new(&splatter, 40.0, 0.9, 0xFF203040, seed, p0, 0.0, 0.0);
        let mut out = gen.initial_dabs(p0, 0.0, 0.0);
        for i in 1..=40 {
            out.extend(gen.push_point(
                StrokePoint {
                    x: 10.0 + i as f32 * 2.5,
                    y: 10.0 + (i as f32 * 0.3).sin() * 3.0,
                    pressure: 0.7,
                },
                0.0,
                0.0,
                8.0,
            ));
        }
        out.extend(gen.finish_dabs());
        out
    };
    let a = run(12345);
    let b = run(12345);
    let c = run(54321);
    assert!(!a.is_empty());
    assert_eq!(a, b, "same stroke seed must be deterministic");
    assert_ne!(a, c, "different seeds should differ");
    assert!(a.iter().any(|d| d.color_argb != 0xFF203040));
    let single_push = {
        let mut gen =
            V07StrokeGenerator::new(&splatter, 40.0, 0.9, 0xFF203040, 7, p0, 0.0, 0.0);
        let _ = gen.initial_dabs(p0, 0.0, 0.0);
        gen.push_point(
            StrokePoint {
                x: 900.0,
                y: 10.0,
                pressure: 0.9,
            },
            0.0,
            0.0,
            1.0,
        )
    };
    assert!(single_push.len() <= MAX_DAB_INSTANCES_PER_FRAME);
    assert!(MAX_DAB_INSTANCES_PER_FRAME == 1500);
}

#[test]
fn fr702_v07_stroke_rasterizer_and_eraser() {
    let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
    let mut pencil = builtin_brushes()
        .into_iter()
        .find(|b| b.uuid == "builtin-sketch-01")
        .unwrap();
    pencil.grain_enabled = false;
    let p = StrokePoint {
        x: 40.0,
        y: 128.0,
        pressure: 0.8,
    };
    let touched = doc
        .begin_stroke_v07(&pencil, 8.0, 1.0, 0xFF000000, p, 0.0, 0.0)
        .unwrap();
    assert!(!touched.is_empty());
    let mut last = Vec::new();
    for i in 1..=30 {
        last.extend(doc.stroke_to(StrokePoint {
            x: 40.0 + i as f32 * 5.0,
            y: 128.0,
            pressure: 0.85,
        }));
    }
    assert!(doc.is_stroking());
    assert!(doc.end_stroke().is_some());
    assert!(!last.is_empty());
    let painted = doc.composite_rgba();
    let idx = (128 * 256 + 128) * 4;
    let mut band_min = 255u8;
    for x in 60..176 {
        for y in 120..137 {
            band_min = band_min.min(painted[(y * 256 + x) * 4]);
        }
    }
    assert!(
        band_min < 80,
        "pencil stroke should paint dark pixels (min red in stroke band = {})",
        band_min
    );

    // Determinism across identical documents (per-document seed sequence).
    let mut doc_b = Document::new(256, 256, 0xFFFF_FFFF);
    doc_b
        .begin_stroke_v07(&pencil, 8.0, 1.0, 0xFF000000, p, 0.0, 0.0)
        .unwrap();
    for i in 1..=30 {
        doc_b.stroke_to(StrokePoint {
            x: 40.0 + i as f32 * 5.0,
            y: 128.0,
            pressure: 0.85,
        });
    }
    doc_b.end_stroke();
    assert_eq!(doc.composite_rgba(), doc_b.composite_rgba());

    // Eraser DstOut.
    let eraser = builtin_brushes().into_iter().find(|b| b.is_eraser).unwrap();
    let e = StrokePoint {
        x: 110.0,
        y: 128.0,
        pressure: 1.0,
    };
    doc.begin_stroke_v07(&eraser, 30.0, 1.0, 0xFF000000, e, 0.0, 0.0)
        .unwrap();
    for i in 1..=20 {
        doc.stroke_to(StrokePoint {
            x: 110.0 + i as f32 * 3.0,
            y: 128.0,
            pressure: 1.0,
        });
    }
    doc.end_stroke();
    let erased = doc.composite_rgba();
    let bg = 255u8;
    assert!(
        erased[idx] > painted[idx] || erased[idx] >= bg - 30,
        "eraser should remove paint: before={} after={}",
        painted[idx],
        erased[idx]
    );
}

#[test]
fn fr702_taper_grain_modes_and_color_jitter() {
    for mode in [0u8, 1u8] {
        let mut doc = Document::new(192, 192, 0xFFFF_FFFF);
        let mut brush = builtin_brushes()
            .into_iter()
            .find(|b| b.uuid == "builtin-sketch-02")
            .unwrap();
        brush.grain_enabled = true;
        brush.grain_blend_mode = mode;
        brush.grain_penetration = 0.45;
        brush.taper_start = 0.35;
        brush.taper_end = 0.35;
        brush.hue_jitter = 0.2;
        brush.brightness_jitter = 0.15;
        let p = StrokePoint {
            x: 30.0,
            y: 96.0,
            pressure: 0.65,
        };
        doc.begin_stroke_v07(&brush, 14.0, 0.95, 0xFF205060, p, 0.0, 0.0)
            .unwrap();
        for i in 1..=25 {
            doc.stroke_to(StrokePoint {
                x: 30.0 + i as f32 * 5.0,
                y: 96.0 + (i as f32 * 0.4).sin() * 6.0,
                pressure: 0.65,
            });
        }
        assert!(doc.end_stroke().is_some());
        let pixels = doc.composite_rgba();
        let changed = (0..192 * 192).any(|i| pixels[i * 4 + 3] > 0 && pixels[i * 4] < 250);
        assert!(changed, "grain blend mode {} should paint", mode);
    }
}

#[test]
fn fr701_library_override_reset_copy_groups_and_corrupt_fallback() {
    let dir = temp_dir("library");
    let mut lib = BrushLibrary::load(Some(&dir));
    assert_eq!(lib.all_brushes().len(), 39);
    let mut d = lib.get("builtin-sketch-01").unwrap();
    d.default_size = 12.0;
    lib.update(d).unwrap();
    assert!(lib.is_modified("builtin-sketch-01"));
    assert!((lib.get("builtin-sketch-01").unwrap().default_size - 12.0).abs() < 1e-6);
    assert!(lib.save());
    let mut lib2 = BrushLibrary::load(Some(&dir));
    assert!(lib2.is_modified("builtin-sketch-01"));
    assert!((lib2.get("builtin-sketch-01").unwrap().default_size - 12.0).abs() < 1e-6);
    assert!(lib2.reset_builtin("builtin-sketch-01"));
    assert!(!lib2.is_modified("builtin-sketch-01"));

    let copy = lib.duplicate("builtin-sketch-01").unwrap();
    assert!(!copy.is_built_in);
    assert!(copy.uuid.starts_with("custom-"));
    assert_eq!(lib.all_brushes().len(), 40);
    let mut renamed = copy.clone();
    renamed.name = "我的铅笔".to_string();
    lib.update(renamed).unwrap();
    assert_eq!(lib.get(&copy.uuid).unwrap().name, "我的铅笔");
    let group = lib.create_group("速写");
    assert!(lib.assign_group(&copy.uuid, Some(&group.id)));
    assert!(lib.group_assignments_contains(&copy.uuid));
    assert!(lib.delete_custom(&copy.uuid));
    assert_eq!(lib.all_brushes().len(), 39);
    assert!(lib.data.group_assignments.get(&copy.uuid).is_none());
    assert!(lib.write_pack(&[], &dir.join("empty.conibrush")).is_err());

    let corrupt_path = dir.join("brush_library.json");
    fs::write(&corrupt_path, "{ not valid json").unwrap();
    let mut fallback = BrushLibrary::load(Some(&dir));
    assert_eq!(fallback.all_brushes().len(), 39);
    assert!(fallback.load_error);
    assert_eq!(fs::read_to_string(&corrupt_path).unwrap(), "{ not valid json");
    // Explicit save backs up the corrupt file instead of silently losing it.
    let _ = fallback.duplicate("builtin-sketch-01").unwrap();
    assert!(fallback.save());
    let bak = dir.join("brush_library.json.bak");
    assert!(bak.exists());
    assert_eq!(fs::read_to_string(&bak).unwrap(), "{ not valid json");
    let _ = fs::remove_dir_all(&dir);
}

trait LibTestExt {
    fn group_assignments_contains(&self, uuid: &str) -> bool;
}
impl LibTestExt for BrushLibrary {
    fn group_assignments_contains(&self, uuid: &str) -> bool {
        self.data.group_assignments.contains_key(uuid)
    }
}

#[test]
fn fr703_custom_dab_import_luminosity_invert_and_softening() {
    let dir = temp_dir("dab");
    let mut lib = BrushLibrary::load(Some(&dir));
    let copy = lib.duplicate("builtin-sketch-01").unwrap();
    let img = dir.join("tip.png");
    white_dot_png(&img, 128, false);
    let id_normal = lib
        .import_custom_dab_shape(&copy.uuid, &img, false)
        .unwrap();
    assert!(id_normal >= FIRST_CUSTOM_TEXTURE_ID);
    let normal = lib.custom_texture_pixels(id_normal).unwrap();
    assert_eq!(normal.len(), CUSTOM_TEXTURE_SIZE * CUSTOM_TEXTURE_SIZE);
    let center = normal[(CUSTOM_TEXTURE_SIZE / 2) * CUSTOM_TEXTURE_SIZE + CUSTOM_TEXTURE_SIZE / 2];
    let corner = normal[0];
    assert!(center > 200, "white center -> ink center, got {}", center);
    assert!(corner < 40, "black corner -> transparent, got {}", corner);
    // Edge softening should produce intermediate values around the circle edge.
    let mid_count = normal.iter().filter(|&&v| v > 30 && v < 225).count();
    assert!(mid_count > 100, "edge softening produced too few soft pixels");

    let img_inv = dir.join("tip_inv.png");
    white_dot_png(&img_inv, 128, true);
    let id_inv = lib
        .import_custom_dab_shape(&copy.uuid, &img_inv, false)
        .unwrap();
    let inverted = lib.custom_texture_pixels(id_inv).unwrap();
    let c2 = inverted[(CUSTOM_TEXTURE_SIZE / 2) * CUSTOM_TEXTURE_SIZE + CUSTOM_TEXTURE_SIZE / 2];
    let corner2 = inverted[0];
    assert!(c2 < 40 && corner2 > 200, "inverted image mapping");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fr704_pack_export_size_roundtrip_and_corruption_isolation() {
    let dir = temp_dir("pack");
    let mut lib = BrushLibrary::load(Some(&dir));
    let img = dir.join("tip.png");
    white_dot_png(&img, 128, false);
    let mut exported_uuids = Vec::new();
    for i in 0..10 {
        let base = builtin_brushes()[i].uuid.clone();
        let copy = lib.duplicate(&base).unwrap();
        let mut updated = copy.clone();
        updated.name = format!("自定义笔刷 {}", i + 1);
        lib.update(updated.clone()).unwrap();
        if i == 0 {
            lib.import_custom_dab_shape(&copy.uuid, &img, false).unwrap();
        }
        exported_uuids.push(copy.uuid);
    }
    let exported_descs: Vec<BrushDescriptor> = exported_uuids
        .iter()
        .map(|u| lib.get(u).unwrap())
        .collect();
    let pack_path = dir.join("ten.conibrush");
    lib.write_pack(&exported_uuids, &pack_path).unwrap();
    let pack_bytes = fs::read(&pack_path).unwrap();
    assert_eq!(&pack_bytes[0..8], b"CONIBRSH");
    assert!(
        pack_bytes.len() < 500 * 1024,
        "10-brush pack with 256x256 custom tip exceeded 500KB: {} bytes",
        pack_bytes.len()
    );

    let fresh_dir = temp_dir("pack_fresh");
    let mut fresh = BrushLibrary::load(Some(&fresh_dir));
    let imported = fresh.import_pack(&pack_path).unwrap();
    assert_eq!(imported, 10);
    assert_eq!(fresh.data.custom_brushes.len(), 10);
    let imported_descs: Vec<BrushDescriptor> = exported_uuids
        .iter()
        .map(|u| fresh.get(u).unwrap())
        .collect();
    assert_eq!(imported_descs, exported_descs, "re-import must be identical");
    let tex_id = imported_descs[0].dab_texture_id;
    assert_eq!(
        fresh.custom_texture_pixels(tex_id).unwrap().as_slice(),
        lib.custom_texture_pixels(tex_id).unwrap().as_slice()
    );

    // Corrupt CRC / truncated / wrong magic must fail without polluting library.
    let before = fresh.data.clone();
    let mut bad_crc = pack_bytes.clone();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 0x5A;
    let p_crc = fresh_dir.join("bad_crc.conibrush");
    fs::write(&p_crc, &bad_crc).unwrap();
    assert!(fresh.import_pack(&p_crc).is_err());
    assert_eq!(fresh.data, before);

    let mut bad_magic = pack_bytes.clone();
    bad_magic[0] = b'X';
    let p_magic = fresh_dir.join("bad_magic.conibrush");
    fs::write(&p_magic, &bad_magic).unwrap();
    assert!(fresh.import_pack(&p_magic).is_err());
    assert_eq!(fresh.data, before);

    let p_trunc = fresh_dir.join("trunc.conibrush");
    fs::write(&p_trunc, &pack_bytes[..pack_bytes.len() / 2]).unwrap();
    assert!(fresh.import_pack(&p_trunc).is_err());
    assert_eq!(fresh.data, before);
    assert_eq!(fresh.all_brushes().len(), 49);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&fresh_dir);
}

#[test]
fn qa_100_brushes_with_waveform_previews_load_time() {
    let mut lib = BrushLibrary::new_in_memory();
    for i in 0..65 {
        let base = builtin_brushes()[i % builtin_brushes().len()].clone();
        let mut copy = base;
        copy.uuid = format!("qa-custom-{:03}", i);
        copy.name = format!("QA 笔刷 {}", i);
        copy.is_built_in = false;
        lib.data.custom_brushes.push(copy);
    }
    lib.normalize();
    assert_eq!(lib.all_brushes().len(), 104);
    let started = Instant::now();
    let json = lib.all_brushes_json();
    let elapsed = started.elapsed();
    assert!(json.len() > 1000);
    assert!(json.contains("thumbnailPngBase64"));
    // Warm-cache call must be < 5ms (100 brush switch budget).
    let t2 = Instant::now();
    let json2 = lib.all_brushes_json();
    assert_eq!(json.len(), json2.len());
    assert!(
        t2.elapsed().as_millis() < 5,
        "warm 100-brush JSON took {:?}",
        t2.elapsed()
    );
    eprintln!("100 brushes + waveform previews cold load: {:?}", elapsed);
    // Release (the shipped Android profile) must meet the 180 ms FR-701 budget;
    // unoptimized test builds get extra slack and parallel test threads can
    // contend for CPU.
    #[cfg(not(debug_assertions))]
    let cold_budget_ms = 180u128;
    #[cfg(debug_assertions)]
    let cold_budget_ms = 600u128;
    assert!(
        elapsed.as_millis() < cold_budget_ms,
        "100 brushes + waveform previews exceeded {}ms: {:?}",
        cold_budget_ms,
        elapsed
    );
}

