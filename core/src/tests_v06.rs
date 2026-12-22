//! v0.6 Paper Grain System tests (FR-601 .. FR-604).

use crate::brush::StrokePoint;
use crate::brush_preset::{BrushId, BrushPresetRegistry, BrushRegistryData};
use crate::document::{Document, PAPER_CREAM, PAPER_WHITE};
use crate::paper::{
    builtin_texture, default_brush_grain, generate_custom_paper_from_luma,
    generate_custom_paper_from_png, grain_mask, render_paper_preview, render_paper_thumbnail,
    texture_for, BrushGrainParams, PaperConfig, PaperId, PaperTexture, PAPER_PIXELS, PAPER_SIZE,
};
use crate::project_v2::{self, ProjectSnapshot};
use crate::tile::TileData;
use glam::Vec2;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::io::Write as _;
use std::sync::Arc;
use std::time::Instant;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "coni_v06_{}_{}_{}",
        tag,
        std::process::id(),
        project_v2::now_ms()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pixel(doc: &Document, layer_id: u32, x: i32, y: i32) -> [u8; 4] {
    let layer_idx = doc.layer_index(layer_id).unwrap();
    let layer = &doc.layers[layer_idx];
    let coord = crate::tile::TileCoord::new(x.div_euclid(256), y.div_euclid(256));
    let Some(arc) = layer.tiles.get(&coord) else {
        return [0, 0, 0, 0];
    };
    let lx = x.rem_euclid(256) as usize;
    let ly = y.rem_euclid(256) as usize;
    let off = TileData::pixel_offset(lx, ly);
    [
        arc.pixels[off],
        arc.pixels[off + 1],
        arc.pixels[off + 2],
        arc.pixels[off + 3],
    ]
}

fn tiles_fingerprint(doc: &Document, layer_id: u32) -> Vec<(crate::tile::TileCoord, Vec<u8>)> {
    let layer = &doc.layers[doc.layer_index(layer_id).unwrap()];
    let mut out: Vec<(crate::tile::TileCoord, Vec<u8>)> = layer
        .tiles
        .iter()
        .map(|(c, a)| (*c, a.pixels.to_vec()))
        .collect();
    out.sort_by_key(|(c, _)| *c);
    out
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn make_luma(width: usize, height: usize) -> Vec<u8> {
    let mut luma = vec![0u8; width * height];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            // Low-frequency lighting gradient + deterministic fine paper tooth.
            let gx = x as i32 * 50 / width.max(1) as i32 - 25;
            let gy = y as i32 * 34 / height.max(1) as i32 - 17;
            let noise = (((x * 31 + y * 17) % 19) as i32) - 9;
            luma[row + x] = (128 + gx + gy + noise).clamp(0, 255) as u8;
        }
    }
    luma
}

#[test]
fn fifteen_builtin_papers_are_lazy_seamless_512_gl_r8_maps() {
    assert_eq!(PaperId::BUILTIN.len(), 15);
    assert_eq!(PaperId::ALL.len(), 16);
    assert_eq!(PaperId::from_u32(0), Some(PaperId::ColdPressWatercolor));
    assert_eq!(PaperId::from_u32(14), Some(PaperId::Stonehenge));
    assert_eq!(PaperId::from_u32(15), None);
    assert_eq!(PaperId::from_u32(100), Some(PaperId::CustomImported));
    assert_eq!(PaperId::from_u32(101), None);
    assert_eq!(PAPER_PIXELS, PAPER_SIZE * PAPER_SIZE);
    assert_eq!(PAPER_PIXELS, 256 * 1024, "GL_R8 512x512 is 256 KiB");

    let mut hashes = HashSet::new();
    for id in PaperId::BUILTIN {
        let a = builtin_texture(id).expect("builtin paper generates lazily");
        let b = builtin_texture(id).expect("cached");
        assert!(Arc::ptr_eq(&a, &b), "built-in papers are cached lazily");
        assert_eq!(a.pixels.len(), PAPER_PIXELS);
        assert_eq!(a.pixels.len() * 1, 256 * 1024);
        let min = *a.pixels.iter().min().unwrap();
        let max = *a.pixels.iter().max().unwrap();
        assert!(max - min >= 140, "{:?} too flat: {}..{}", id, min, max);
        // Seam continuity: wrapped edge jump is comparable to interior texel jump.
        let mut seam = 0f32;
        let mut inner = 0f32;
        for i in 0..PAPER_SIZE {
            seam += (a.height_at_texel(0, i) - a.height_at_texel(PAPER_SIZE - 1, i)).abs();
            inner += (a.height_at_texel(128, i) - a.height_at_texel(129, i)).abs();
        }
        assert!(
            seam <= inner * 2.5 + 0.05,
            "{:?} seam {} vs inner {}",
            id,
            seam,
            inner
        );
        hashes.insert(hash_bytes(&a.pixels));
    }
    assert_eq!(hashes.len(), 15, "all 15 built-in papers must be distinct");
    assert!(builtin_texture(PaperId::CustomImported).is_none());
    assert!(texture_for(PaperId::CustomImported, None).is_some());
    for id in PaperId::ALL {
        assert!(!id.name().is_empty());
    }
}

#[test]
fn paper_config_defaults_clamps_and_world_uv_continuity() {
    let cfg = PaperConfig::default();
    assert_eq!(cfg.active_paper, PaperId::FineSketchPaper);
    assert_eq!(cfg.scale, 1.0);
    assert_eq!(cfg.contrast, 1.0);
    assert_eq!(cfg.brightness, 0.0);
    assert_eq!(cfg.angle_deg, 0.0);
    assert!(!cfg.invert);
    assert!(cfg.show_paper_relief);

    let mut bad = PaperConfig {
        active_paper: PaperId::LinenCanvas,
        scale: 99.0,
        contrast: -3.0,
        brightness: 9.0,
        angle_deg: -90.0,
        invert: true,
        show_paper_relief: false,
    };
    bad.sanitize();
    assert_eq!(bad.scale, 4.0);
    assert_eq!(bad.contrast, 0.1);
    assert_eq!(bad.brightness, 0.5);
    assert!((bad.angle_deg - 270.0).abs() < 1e-4);
    assert!(bad.invert);
    assert!(!bad.show_paper_relief);

    let mut nan = PaperConfig {
        scale: f32::NAN,
        contrast: f32::INFINITY,
        brightness: f32::NAN,
        angle_deg: f32::NAN,
        ..PaperConfig::default()
    };
    nan.sanitize();
    assert_eq!(nan.scale, 1.0);
    assert_eq!(nan.contrast, 1.0);
    assert_eq!(nan.brightness, 0.0);
    assert_eq!(nan.angle_deg, 0.0);

    // FR-603 world-space UV: 256/512/1024 canvas positions map continuously
    // across the 512*scale tile boundary.
    let cfg = PaperConfig {
        active_paper: PaperId::ColdPressWatercolor,
        scale: 2.0,
        ..PaperConfig::default()
    };
    let tile_px = 512.0 * cfg.scale;
    let p = Vec2::new(tile_px - 0.5, 300.0);
    let uv_a = cfg.world_to_paper_uv(p);
    let uv_b = cfg.world_to_paper_uv(Vec2::new(p.x + tile_px, p.y));
    assert!((uv_a.x - (uv_b.x - 1.0)).abs() < 1e-5);
    assert!((uv_a.y - uv_b.y).abs() < 1e-5);
    let tex = builtin_texture(PaperId::ColdPressWatercolor).unwrap();
    let h_a = tex.sample_adjusted_uv(uv_a, &cfg);
    let h_b = tex.sample_adjusted_uv(uv_b, &cfg);
    assert!((h_a - h_b).abs() < 1e-5, "tile wrap must be seamless");
    // Small step across the tile seam is continuous (no jump).
    let h_left = tex.sample_adjusted_uv(
        cfg.world_to_paper_uv(Vec2::new(tile_px - 0.1, 300.0)),
        &cfg,
    );
    let h_right = tex.sample_adjusted_uv(
        cfg.world_to_paper_uv(Vec2::new(tile_px + 0.1, 300.0)),
        &cfg,
    );
    assert!((h_left - h_right).abs() < 0.08, "seam jump {}", (h_left - h_right).abs());

    // Rotation: Mat2::from_angle(-90deg) maps +x canvas to -y paper UV.
    let rot = PaperConfig {
        angle_deg: 90.0,
        ..PaperConfig::default()
    };
    let uv = rot.world_to_paper_uv(Vec2::new(1.0, 0.0));
    assert!(uv.x.abs() < 1e-6);
    assert!((uv.y + 1.0 / 512.0).abs() < 1e-6);

    // Invert / contrast / brightness sampling matches shader math.
    let fine = builtin_texture(PaperId::FineSketchPaper).unwrap();
    let uv = Vec2::new(0.234, 0.678);
    let h = fine.sample_uv(uv);
    let inv = PaperConfig {
        invert: true,
        ..PaperConfig::default()
    };
    assert!((fine.sample_adjusted_uv(uv, &inv) - (1.0 - h)).abs() < 1e-6);
    let boost = PaperConfig {
        contrast: 2.0,
        brightness: 0.1,
        ..PaperConfig::default()
    };
    let expect = ((h - 0.5) * 2.0 + 0.5 + 0.1).clamp(0.0, 1.0);
    assert!((fine.sample_adjusted_uv(uv, &boost) - expect).abs() < 1e-6);
}

#[test]
fn brush_grain_defaults_and_threshold_physics() {
    let pencil = default_brush_grain(BrushId::Pencil2B);
    assert!(pencil.grain_enabled);
    assert!((pencil.grain_penetration - 0.55).abs() < 1e-6);
    let wash = default_brush_grain(BrushId::WatercolorWash);
    assert!(wash.grain_enabled);
    assert!((wash.grain_penetration - 0.55).abs() < 1e-6);
    let gpen = default_brush_grain(BrushId::GPen);
    assert!(!gpen.grain_enabled, "G-pen must stay pure sharp black ink");
    assert!(!default_brush_grain(BrushId::HardEraser).grain_enabled);

    // Height ramp texture (x = 0..255 height).
    let pixels: Vec<u8> = (0..PAPER_PIXELS).map(|i| (i % PAPER_SIZE) as u8).collect();
    let ramp = PaperTexture::from_pixels(pixels).unwrap();

    let params = BrushGrainParams {
        grain_enabled: true,
        grain_penetration: 0.55,
        pressure_to_grain: 0.65,
    };
    let mut light_sum = 0.0;
    let mut heavy_sum = 0.0;
    for x in (0..PAPER_SIZE).step_by(8) {
        let uv = Vec2::new((x as f32 + 0.5) / PAPER_SIZE as f32, 0.25);
        let h = ramp.sample_uv(uv);
        light_sum += grain_mask(h, 0.20, &params);
        heavy_sum += grain_mask(h, 0.95, &params);
    }
    assert!(
        heavy_sum > light_sum * 1.35,
        "heavy pressure must fill valleys: light={} heavy={}",
        light_sum,
        heavy_sum
    );

    // Monotonic in paper height for a fixed pressure.
    let mut prev = -1.0;
    for i in 0..=40 {
        let h = i as f32 / 40.0;
        let m = grain_mask(h, 0.5, &params);
        assert!(m + 1e-6 >= prev, "mask must increase with height");
        assert!((0.0..=1.0).contains(&m));
        prev = m;
    }

    // Disabled grain and G-pen always return full ink coverage.
    assert_eq!(grain_mask(0.0, 0.5, &BrushGrainParams::disabled()), 1.0);
    assert_eq!(grain_mask(0.0, 0.0, &default_brush_grain(BrushId::GPen)), 1.0);

    // effectiveInk clamped to 0.02..1.0 (peaks-only vs fills-everything).
    let peaks_only = BrushGrainParams {
        grain_enabled: true,
        grain_penetration: 0.0,
        pressure_to_grain: 0.0,
    };
    let full = BrushGrainParams {
        grain_enabled: true,
        grain_penetration: 1.0,
        pressure_to_grain: 0.0,
    };
    assert!(grain_mask(0.5, 1.0, &peaks_only) < 0.01);
    assert!(grain_mask(0.5, 1.0, &full) > 0.99);
}

#[test]
fn paper_grain_rasterizes_into_strokes_and_history_is_immutable() {
    let point = StrokePoint {
        x: 128.0,
        y: 128.0,
        pressure: 0.5,
    };
    let grain_params = BrushGrainParams {
        grain_enabled: true,
        grain_penetration: 0.55,
        pressure_to_grain: 1.0,
    };
    let hardness = *BrushId::HardRound.preset();

    let paint = |pressure: f32| -> (u64, u32) {
        let mut doc = Document::new(256, 256, PAPER_WHITE);
        doc.paper = PaperConfig {
            active_paper: PaperId::ColdPressWatercolor,
            ..PaperConfig::default()
        };
        doc.brush_grain = grain_params;
        let mut p = point;
        p.pressure = pressure;
        doc.begin_stroke_with_preset(hardness, 80.0, 1.0, 0xFF000000, p)
            .unwrap();
        doc.end_stroke().unwrap();
        let mut sum = 0u64;
        let mut nonzero = 0u32;
        for y in 108..148 {
            for x in 108..148 {
                let a = pixel(&doc, 2, x, y)[3] as u64;
                sum += a;
                if a > 0 {
                    nonzero += 1;
                }
            }
        }
        (sum, nonzero)
    };
    let (light_sum, light_nz) = paint(0.15);
    let (heavy_sum, heavy_nz) = paint(0.95);
    assert!(
        (heavy_sum as f64) > (light_sum as f64) * 1.25,
        "light pressure should only ink peaks: {} vs {}",
        light_sum,
        heavy_sum
    );
    assert!(heavy_nz >= light_nz);

    // G-pen draws solid ink regardless of paper texture.
    let mut gpen = Document::new(256, 256, PAPER_WHITE);
    gpen.paper = PaperConfig {
        active_paper: PaperId::SandpaperFine,
        ..PaperConfig::default()
    };
    gpen.brush_grain = default_brush_grain(BrushId::GPen);
    gpen.begin_stroke_with_preset(
        *BrushId::GPen.preset(),
        40.0,
        1.0,
        0xFF000000,
        StrokePoint {
            x: 128.0,
            y: 128.0,
            pressure: 0.9,
        },
    )
    .unwrap();
    gpen.end_stroke().unwrap();
    let mut solid = 0;
    let mut total = 0;
    for dy in -4..=4 {
        for dx in -4..=4 {
            total += 1;
            if pixel(&gpen, 2, 128 + dx, 128 + dy)[3] == 255 {
                solid += 1;
            }
        }
    }
    assert_eq!(solid, total, "G-pen stays pure sharp black ink");

    // Historical strokes are dried pixels: switching paper or config never
    // alters old stroke tiles, and new strokes capture the new paper.
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    doc.paper = PaperConfig {
        active_paper: PaperId::ColdPressWatercolor,
        scale: 1.0,
        ..PaperConfig::default()
    };
    doc.brush_grain = grain_params;
    doc.begin_stroke_with_preset(
        *BrushId::GPen.preset(), // deterministic snapshot behavior with grain disabled
        30.0,
        1.0,
        0xFF112233,
        StrokePoint {
            x: 60.0,
            y: 60.0,
            pressure: 0.8,
        },
    )
    .unwrap();
    doc.end_stroke().unwrap();
    let before = tiles_fingerprint(&doc, 2);
    assert!(!before.is_empty());

    doc.paper = PaperConfig {
        active_paper: PaperId::LinenCanvas,
        scale: 3.4,
        contrast: 1.8,
        brightness: -0.2,
        angle_deg: 47.0,
        invert: true,
        show_paper_relief: false,
    };
    let after = tiles_fingerprint(&doc, 2);
    assert_eq!(before, after, "changing paper must not modify old strokes");

    // Active stroke keeps the paper snapshot it started with even if the
    // document paper changes mid-stroke.
    doc.brush_grain = grain_params;
    doc.paper = PaperConfig {
        active_paper: PaperId::ColdPressWatercolor,
        ..PaperConfig::default()
    };
    doc.begin_stroke_with_preset(
        *BrushId::Pencil2B.preset(),
        30.0,
        1.0,
        0xFF000000,
        StrokePoint {
            x: 150.0,
            y: 150.0,
            pressure: 0.7,
        },
    )
    .unwrap();
    let snap_paper = doc
        .stroke
        .as_ref()
        .and_then(|s| s.paper.as_ref())
        .expect("paper snapshot captured")
        .config
        .active_paper;
    assert_eq!(snap_paper, PaperId::ColdPressWatercolor);
    doc.paper.active_paper = PaperId::JapaneseWashi;
    let _ = doc.stroke_to(StrokePoint {
        x: 170.0,
        y: 150.0,
        pressure: 0.7,
    });
    let snap_after = doc
        .stroke
        .as_ref()
        .and_then(|s| s.paper.as_ref())
        .unwrap()
        .config
        .active_paper;
    assert_eq!(snap_after, PaperId::ColdPressWatercolor);
    doc.end_stroke();
}

#[test]
fn custom_paper_generation_downsample_seamless_and_performance() {
    // 4000x3000 synthetic photo: auto center-crop + downsample, high-pass,
    // 64px seamless blend. Must finish under 400ms.
    let luma = make_luma(4000, 3000);
    let t0 = Instant::now();
    let tex = generate_custom_paper_from_luma(&luma, 4000, 3000).unwrap();
    let elapsed = t0.elapsed();
    assert_eq!(tex.pixels.len(), PAPER_PIXELS);
    let min = *tex.pixels.iter().min().unwrap();
    let max = *tex.pixels.iter().max().unwrap();
    assert!(max - min > 80, "height map must be normalized, {}..{}", min, max);
    if cfg!(not(debug_assertions)) {
        assert!(
            elapsed.as_millis() < 400,
            "custom paper generation took {}ms",
            elapsed.as_millis()
        );
    }
    let second = generate_custom_paper_from_luma(&luma, 4000, 3000).unwrap();
    assert_eq!(tex.pixels, second.pixels, "generation is deterministic");

    // Seamless wrap: edge discontinuity comparable to adjacent interior texels.
    let mut seam = 0f32;
    let mut inner = 0f32;
    for i in 0..PAPER_SIZE {
        seam += (tex.height_at_texel(0, i) - tex.height_at_texel(PAPER_SIZE - 1, i)).abs();
        inner += (tex.height_at_texel(255, i) - tex.height_at_texel(256, i)).abs();
    }
    assert!(
        seam <= inner * 3.0 + 0.02,
        "custom paper seam {} vs inner {}",
        seam,
        inner
    );

    // PNG import path (gallery crop is encoded as PNG by the Android layer).
    let dir = temp_dir("pngimport");
    let png_path = dir.join("paper.png");
    {
        let file = std::fs::File::create(&png_path).unwrap();
        let w = 320u32;
        let h = 240u32;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = (90 + ((x * 23 + y * 11) % 70) + (x * 30 / w)) as u8;
                rgb.extend_from_slice(&[v, v.saturating_sub(3), v]);
            }
        }
        writer.write_image_data(&rgb).unwrap();
        writer.finish().unwrap();
    }
    let from_png = generate_custom_paper_from_png(&png_path).unwrap();
    assert_eq!(from_png.pixels.len(), PAPER_PIXELS);
    assert!(from_png.pixels.iter().max().unwrap() - from_png.pixels.iter().min().unwrap() > 60);

    let bad = dir.join("bad.png");
    let mut f = std::fs::File::create(&bad).unwrap();
    f.write_all(b"not a png").unwrap();
    assert!(generate_custom_paper_from_png(&bad).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v06_project_v3_roundtrip_embeds_paper_and_custom_map() {
    let dir = temp_dir("v3");
    let p = dir.join("paper_art.coniproj");
    let mut doc = Document::new_with_dpi(512, 384, PAPER_CREAM, 300);
    doc.stabilizer_level = 0.3;
    doc.paper = PaperConfig {
        active_paper: PaperId::CustomImported,
        scale: 1.75,
        contrast: 1.4,
        brightness: -0.1,
        angle_deg: 37.0,
        invert: true,
        show_paper_relief: false,
    };
    let luma = make_luma(700, 700);
    let custom = generate_custom_paper_from_luma(&luma, 700, 700).unwrap();
    doc.custom_paper = Some(custom.clone());
    doc.begin_stroke_with_preset(
        *BrushId::Pencil2B.preset(),
        24.0,
        0.9,
        0xFF101010,
        StrokePoint {
            x: 120.0,
            y: 120.0,
            pressure: 0.6,
        },
    )
    .unwrap();
    doc.stroke_to(StrokePoint {
        x: 260.0,
        y: 180.0,
        pressure: 0.8,
    });
    doc.end_stroke().unwrap();

    let snap = ProjectSnapshot::from_document(&doc, "纸纹测试", 424242);
    project_v2::save_snapshot(&p, &snap).unwrap();
    assert!(!dir.join("paper_art.coniproj.tmp").exists());

    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(&bytes[0..8], b"CONIPROJ");
    assert_eq!(
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        4
    );
    assert_eq!(project_v2::PROJECT_VERSION, 4);

    // Thumbnail and metadata remain readable through the v3 paper block.
    let thumb = project_v2::read_thumbnail(&p).unwrap();
    assert!(thumb.len() > 100);
    assert_eq!(&thumb[0..2], &[0xFF, 0xD8]);
    let meta = project_v2::read_project_meta(&p).unwrap();
    assert_eq!(meta.name, "纸纹测试");

    let (loaded, meta2) = project_v2::load_document(&p).unwrap();
    assert_eq!(meta2.name, "纸纹测试");
    assert_eq!(loaded.paper, doc.paper, "PaperConfig must roundtrip exactly");
    let loaded_custom = loaded.custom_paper.as_ref().expect("embedded custom paper");
    assert_eq!(loaded_custom.pixels, custom.pixels);
    assert_eq!(loaded.composite_rgba(), doc.composite_rgba());

    // Rename rewrites metadata but preserves paper + custom height map.
    project_v2::rename_project(&p, "纸纹测试 改名").unwrap();
    let (renamed, meta3) = project_v2::load_document(&p).unwrap();
    assert_eq!(meta3.name, "纸纹测试 改名");
    assert_eq!(renamed.paper, doc.paper);
    assert_eq!(
      renamed.custom_paper.as_ref().unwrap().pixels,
      custom.pixels
    );
    assert_eq!(renamed.composite_rgba(), doc.composite_rgba());

    // Duplicate keeps paper state and pixels too.
    let copy = dir.join("copy.coniproj");
    project_v2::duplicate_project(&p, &copy, "副本").unwrap();
    let (dup, _) = project_v2::load_document(&copy).unwrap();
    assert_eq!(dup.paper, doc.paper);
    assert_eq!(dup.custom_paper.as_ref().unwrap().pixels, custom.pixels);
    assert_eq!(dup.composite_rgba(), doc.composite_rgba());

    // Truncated v3 file fails cleanly and read-only load never modifies bytes.
    let bad = dir.join("truncated.coniproj");
    let truncated = &bytes[..80];
    std::fs::write(&bad, truncated).unwrap();
    assert!(project_v2::load_document(&bad).is_err());
    assert_eq!(std::fs::read(&bad).unwrap(), truncated);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_v1_v2_projects_load_with_default_fine_sketch_paper() {
    let dir = temp_dir("compat");
    let mut doc = Document::new(320, 240, PAPER_WHITE);
    doc.begin_stroke_with_preset(
        *BrushId::HardRound.preset(),
        30.0,
        1.0,
        0xFF3366CC,
        StrokePoint {
            x: 80.0,
            y: 80.0,
            pressure: 1.0,
        },
    )
    .unwrap();
    doc.stroke_to(StrokePoint {
        x: 200.0,
        y: 140.0,
        pressure: 1.0,
    });
    doc.end_stroke().unwrap();
    let snap = ProjectSnapshot::from_document(&doc, "legacy", 111);
    let expected = doc.composite_rgba();

    // v0.4/v0.5 format (version 2, no paper block).
    let v2 = dir.join("v2.coniproj");
    project_v2::write_v2_for_test(&v2, &snap).unwrap();
    let bytes = std::fs::read(&v2).unwrap();
    assert_eq!(u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]), 2);
    let (loaded2, meta2) = project_v2::load_document(&v2).unwrap();
    assert_eq!(meta2.name, "legacy");
    assert_eq!(loaded2.paper, PaperConfig::default());
    assert_eq!(loaded2.paper.active_paper, PaperId::FineSketchPaper);
    assert!(loaded2.custom_paper.is_none());
    assert_eq!(loaded2.composite_rgba(), expected);
    assert!(project_v2::read_thumbnail(&v2).is_ok());
    assert!(project_v2::read_project_meta(&v2).is_ok());

    // Old files are read-only until explicitly rewritten: rename upgrades to
    // v3 with default paper while keeping pixel data lossless.
    let v2_bytes_before = std::fs::read(&v2).unwrap();
    let (reloaded2, _) = project_v2::load_document(&v2).unwrap();
    assert_eq!(reloaded2.composite_rgba(), expected);
    assert_eq!(std::fs::read(&v2).unwrap(), v2_bytes_before);
    project_v2::rename_project(&v2, "升级后的作品").unwrap();
    let bytes_upgraded = std::fs::read(&v2).unwrap();
    assert_eq!(
        u32::from_le_bytes([
            bytes_upgraded[8],
            bytes_upgraded[9],
            bytes_upgraded[10],
            bytes_upgraded[11]
        ]),
        4
    );
    let (upgraded, meta_up) = project_v2::load_document(&v2).unwrap();
    assert_eq!(meta_up.name, "升级后的作品");
    assert_eq!(upgraded.paper, PaperConfig::default());
    assert_eq!(upgraded.composite_rgba(), expected);

    // v0.2/v0.3 format (version 1).
    let v1 = dir.join("v1.coniproj");
    project_v2::write_v1_for_test(&v1, &snap).unwrap();
    let (loaded1, meta1) = project_v2::load_document(&v1).unwrap();
    assert_eq!(meta1.name, "legacy");
    assert_eq!(loaded1.paper, PaperConfig::default());
    assert!(loaded1.custom_paper.is_none());
    assert_eq!(loaded1.composite_rgba(), expected);
    assert!(project_v2::read_thumbnail(&v1).is_ok());
    assert!(project_v2::read_project_meta(&v1).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paper_thumbnails_and_live_preview_render_correctly() {
    let thumb = render_paper_thumbnail(PaperId::ColdPressWatercolor, None, 48);
    assert_eq!(thumb.len(), 48 * 48);
    assert!(thumb.iter().all(|p| (p >> 24) == 0xFF));
    let first = thumb[0];
    assert!(thumb.iter().any(|&p| p != first), "thumbnail must show relief");

    let tex = builtin_texture(PaperId::ColdPressWatercolor).unwrap();
    let cfg = PaperConfig {
        active_paper: PaperId::ColdPressWatercolor,
        ..PaperConfig::default()
    };
    let grain = default_brush_grain(BrushId::Pencil2B);
    let preview = render_paper_preview(&cfg, &tex, &grain, 360, 120);
    assert_eq!(preview.len(), 360 * 120);
    let again = render_paper_preview(&cfg, &tex, &grain, 360, 120);
    assert_eq!(preview, again, "preview is deterministic");

    // Three strokes at 25% / 55% / 90% pressure: heavy row inks more pixels.
    let ink_in_row_band = |y0: usize, y1: usize| -> usize {
        let mut count = 0;
        for y in y0..y1 {
            for x in 0..360 {
                let p = preview[y * 360 + x];
                let r = (p >> 16) & 0xFF;
                let g = (p >> 8) & 0xFF;
                let b = p & 0xFF;
                if r + g + b < 3 * 200 {
                    count += 1;
                }
            }
        }
        count
    };
    let light = ink_in_row_band(0, 40);
    let heavy = ink_in_row_band(80, 120);
    assert!(light > 0, "light pressure stroke should still catch paper peaks");
    assert!(heavy > light, "heavy pressure should ink more than light: {} vs {}", heavy, light);

    let rotated = PaperConfig {
        angle_deg: 45.0,
        ..cfg
    };
    let preview_rot = render_paper_preview(&rotated, &tex, &grain, 360, 120);
    assert_ne!(preview, preview_rot, "rotation must update live preview");
    let scaled = PaperConfig {
        scale: 2.5,
        ..cfg
    };
    let preview_scaled = render_paper_preview(&scaled, &tex, &grain, 360, 120);
    assert_ne!(preview, preview_scaled, "scale must update live preview");
}

#[test]
fn brush_grain_registry_backwards_compatible_with_v05_json() {
    // v0.5 settings files have no "grains" field: built-in defaults apply.
    let old_json = r#"{
        "sizes": [16, 8, 12, 64, 32, 40, 24, 24],
        "opacities": [1, 0.85, 1, 0.7, 0.8, 0.65, 1, 1],
        "selectedBrush": 0,
        "lastBrush": 0,
        "lastEraser": 6
    }"#;
    let data: BrushRegistryData = serde_json::from_str(old_json).unwrap();
    assert!(data.grains[BrushId::Pencil2B.index()].grain_enabled);
    assert!((data.grains[BrushId::Pencil2B.index()].grain_penetration - 0.55).abs() < 1e-6);
    assert!(data.grains[BrushId::WatercolorWash.index()].grain_enabled);
    assert!(!data.grains[BrushId::GPen.index()].grain_enabled);
    let mut reg = BrushPresetRegistry::from_data(data);
    assert_eq!(reg.params(BrushId::GPen), (12.0, 1.0));
    assert!(reg.grain(BrushId::Pencil2B).grain_enabled);
    assert!(!reg.grain(BrushId::GPen).grain_enabled);
    let custom = BrushGrainParams {
        grain_enabled: true,
        grain_penetration: 0.8,
        pressure_to_grain: 0.3,
    };
    reg.set_grain(BrushId::GPen, custom);
    let roundtrip = BrushPresetRegistry::from_data(reg.to_data());
    assert_eq!(roundtrip.grain(BrushId::GPen), custom.sanitized());
    assert_eq!(roundtrip.grain(BrushId::Pencil2B), default_brush_grain(BrushId::Pencil2B));
    reg.reset(BrushId::GPen);
    assert!(!reg.grain(BrushId::GPen).grain_enabled);
}
