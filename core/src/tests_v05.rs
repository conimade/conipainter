use crate::brush::StrokePoint;
use crate::brush_preset::{adjust_size_by_step, BrushId};
use crate::document::{Document, PAPER_WHITE};
use crate::engine::{self, EngineCmd};
use crate::stylus::{
    android_orientation_to_screen_angle, hover_cursor_geometry, load_stylus_settings,
    parse_packed_samples, save_stylus_settings_atomic, screen_angle_to_canvas_angle,
    tilt_mapping, PressureCurveLUT, StylusSample, StylusSettings, SAMPLE_STRIDE,
    TILT_THRESHOLD_RAD,
};
use crate::tile::TileCoord;
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::OnceLock;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "conipainter_v05_{}_{}_{}",
        tag,
        std::process::id(),
        nanos
    ));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[test]
fn pressure_curve_lut_linear_and_presets() {
    let linear = PressureCurveLUT::linear();
    assert_eq!(linear.table().len(), 256);
    assert!((linear.map(0.0) - 0.0).abs() < 1e-4);
    assert!((linear.map(1.0) - 1.0).abs() < 1e-4);
    for i in 0..=10 {
        let p = i as f32 / 10.0;
        assert!((linear.map(p) - p).abs() < 0.02, "linear p={p} -> {}", linear.map(p));
    }
    let soft = PressureCurveLUT::soft();
    let hard = PressureCurveLUT::hard();
    let mid_linear = linear.map(0.5);
    assert!(soft.map(0.5) > mid_linear);
    assert!(hard.map(0.5) < mid_linear);
    // Monotonic response and sanitized out-of-range inputs.
    let mut prev = 0.0;
    for i in 0..=255 {
        let v = soft.map(i as f32 / 255.0);
        assert!(v + 1e-4 >= prev);
        prev = v;
    }
    assert_eq!(soft.map(-2.0), soft.map(0.0));
    assert_eq!(soft.map(5.0), soft.map(1.0));
    assert!(soft.map(f32::NAN).is_finite());
    let bad = PressureCurveLUT::from_bezier((f32::NAN, 4.0), (-1.0, f32::INFINITY));
    for v in bad.table() {
        assert!(v.is_finite() && (0.0..=1.0).contains(v));
    }
    let settings = StylusSettings {
        pressure_p1: [0.42, 0.14],
        pressure_p2: [0.82, 0.55],
        ..StylusSettings::default()
    };
    let from_settings = settings.pressure_lut();
    for i in 0..=255 {
        let p = i as f32 / 255.0;
        assert!((from_settings.map(p) - hard.map(p)).abs() < 1e-6);
    }
}

#[test]
fn tilt_mapping_degrades_safely_at_zero() {
    let base_angle = 28f32.to_radians();
    let fallback = tilt_mapping(0.0, 0.3, 0.88, base_angle, BrushId::Pencil2B);
    assert!(!fallback.active);
    assert_eq!(fallback.aspect, 0.88);
    assert_eq!(fallback.angle_rad, base_angle);
    assert_eq!(fallback.radius_scale, 1.0);
    // Zero / NaN tilt on a round brush stays a singular-matrix-free circle.
    let circle = tilt_mapping(0.0, 0.0, 1.0, 0.0, BrushId::Pencil2B);
    assert_eq!(circle.aspect, 1.0);
    let nan = tilt_mapping(f32::NAN, f32::NAN, 0.88, base_angle, BrushId::Pencil2B);
    assert!(!nan.active);
    assert_eq!(nan.aspect, 0.88);
    // Tilt exactly at threshold does not trigger side shading.
    let at_threshold = tilt_mapping(TILT_THRESHOLD_RAD, 0.4, 0.88, base_angle, BrushId::Pencil2B);
    assert!(!at_threshold.active);
    // Tilt > 15 degrees stretches the 2B tip into a softer side-fringe ellipse.
    let tilted = tilt_mapping(TILT_THRESHOLD_RAD + 0.4, 0.9, 0.88, base_angle, BrushId::Pencil2B);
    assert!(tilted.active);
    assert!(tilted.aspect < 0.88);
    assert!((tilted.angle_rad - 0.9).abs() < 1e-5);
    assert!(tilted.radius_scale > 1.0);
    assert!(tilted.softness > 0.0);
    // Non-tilt presets ignore tilt entirely.
    let hard_round = tilt_mapping(1.2, 0.5, 1.0, 0.0, BrushId::HardRound);
    assert!(!hard_round.active);
    assert_eq!(hard_round.aspect, 1.0);
    // Hover geometry mirrors the tilt mapping.
    let (r, aspect, angle) =
        hover_cursor_geometry(0.0, 0.0, 8.0, 1.0, 0.0, BrushId::Pencil2B);
    assert_eq!(r, 8.0);
    assert_eq!(aspect, 1.0);
    assert_eq!(angle, 0.0);
    let (hr, haspect, hangle) =
        hover_cursor_geometry(1.1, 0.5, 8.0, 0.88, base_angle, BrushId::Pencil2B);
    assert!(hr > 8.0);
    assert!(haspect < 0.88);
    assert!((hangle - 0.5).abs() < 1e-5);
}

#[test]
fn packed_samples_and_orientation_conversion() {
    let mut packed = Vec::new();
    // 6 floats per sample, two complete samples + one incomplete.
    packed.extend_from_slice(&[10.0, 20.0, 1.5, -0.2, 4.0, 0.0]);
    packed.extend_from_slice(&[30.0, 40.0, 0.6, 0.4, -0.1, 1.0]);
    packed.extend_from_slice(&[50.0, 60.0, 0.2]);
    assert_eq!(packed.len(), SAMPLE_STRIDE * 2 + 3);
    let parsed = parse_packed_samples(&packed, 10);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].pressure, 1.0);
    assert_eq!(parsed[0].tilt_rad, 0.0);
    assert!(parsed[0].orientation_rad.is_finite());
    assert!(!parsed[0].is_predicted);
    assert!(parsed[1].is_predicted);
    assert_eq!(parsed[1].screen_x, 30.0);
    assert_eq!(parsed[1].pressure, 0.6);
    assert_eq!(parse_packed_samples(&packed, 0).len(), 0);
    // Orientation 0 points up (screen -y) in y-down coordinates.
    let up = android_orientation_to_screen_angle(0.0);
    assert!((up.cos()).abs() < 1e-5 && up.sin() < -0.99);
    let right = android_orientation_to_screen_angle(std::f32::consts::FRAC_PI_2);
    assert!((right.cos() - 1.0).abs() < 1e-5 && right.sin().abs() < 1e-5);
    // Viewport rotation subtracts from screen angles.
    let canvas = screen_angle_to_canvas_angle(0.5, 0.2);
    assert!((canvas - 0.3).abs() < 1e-5);
    assert!(screen_angle_to_canvas_angle(f32::NAN, f32::NAN).is_finite());
}

#[test]
fn predicted_dabs_never_pollute_canvas_or_history() {
    let mut doc = Document::new(256, 256, PAPER_WHITE);
    let preset = *BrushId::Pencil2B.preset();
    doc.begin_stroke_with_preset_tilt(
        preset,
        30.0,
        1.0,
        0xFF000000,
        StrokePoint { x: 40.0, y: 64.0, pressure: 1.0 },
        0.0,
        0.0,
    )
    .unwrap();
    doc.stroke_to(StrokePoint { x: 70.0, y: 64.0, pressure: 1.0 });
    let tiles_before = doc.layers[1].tile_count();
    let sample_before = doc.sample_canvas_argb(190, 64);
    let depth_before = doc.history.undo_depth();
    let samples = vec![
        (StrokePoint { x: 120.0, y: 64.0, pressure: 1.0 }, 0.0, 0.0),
        (StrokePoint { x: 190.0, y: 64.0, pressure: 0.9 }, 0.0, 0.0),
    ];
    let dabs_a = doc.predicted_dabs(&samples);
    let dabs_b = doc.predicted_dabs(&samples);
    assert!(!dabs_a.is_empty());
    assert_eq!(dabs_a.len(), dabs_b.len());
    assert_eq!(doc.layers[1].tile_count(), tiles_before);
    assert_eq!(doc.sample_canvas_argb(190, 64), sample_before);
    assert_eq!(doc.history.undo_depth(), depth_before);
    // Ending the stroke commits only the real samples.
    doc.end_stroke().unwrap();
    assert_eq!(doc.layers[1].tile_count(), tiles_before);
    assert_eq!(doc.sample_canvas_argb(190, 64), sample_before);
    assert_eq!(doc.history.undo_depth(), depth_before + 1);
}

#[test]
fn tilted_pencil_stroke_changes_footprint() {
    let mut flat = Document::new(256, 256, PAPER_WHITE);
    let mut tilted = Document::new(256, 256, PAPER_WHITE);
    let preset = *BrushId::Pencil2B.preset();
    let start = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
    flat.begin_stroke_with_preset_tilt(preset, 40.0, 1.0, 0xFF000000, start, 0.0, 0.0)
        .unwrap();
    tilted
        .begin_stroke_with_preset_tilt(preset, 40.0, 1.0, 0xFF000000, start, 1.05, 0.0)
        .unwrap();
    // The tilted ellipse stretches along orientation=0 (+x) much farther out.
    flat.end_stroke().unwrap();
    tilted.end_stroke().unwrap();
    let flat_tile = flat.layers[1].tiles.get(&TileCoord::new(0, 0));
    let tilted_tile = tilted.layers[1].tiles.get(&TileCoord::new(0, 0));
    assert!(flat_tile.is_some() && tilted_tile.is_some());
    let px = 128 + 26;
    let coord = TileCoord::from_canvas_px(px, 128);
    let lx = (px - coord.x * 256) as usize;
    let ly = (128 - coord.y * 256) as usize;
    let off = crate::tile::TileData::pixel_offset(lx, ly);
    let flat_tile = flat.layers[1].tiles.get(&TileCoord::new(0, 0)).unwrap();
    let tilted_tile = tilted.layers[1].tiles.get(&TileCoord::new(0, 0)).unwrap();
    assert_eq!(flat_tile.pixels[off + 3], 0);
    assert!(tilted_tile.pixels[off + 3] > 0);
}

#[test]
fn stylus_settings_atomic_roundtrip_and_fallback() {
    let dir = temp_dir("settings");
    let mut settings = StylusSettings::default();
    settings.pressure_p1 = [0.42, 0.14];
    settings.pressure_p2 = [0.82, 0.55];
    settings.palm_mode = 1;
    settings.side_button_action = 1;
    settings.hover_cursor_enabled = false;
    assert!(save_stylus_settings_atomic(&dir, &settings));
    assert!(!dir.join("stylus_settings.json.tmp").exists());
    let loaded = load_stylus_settings(&dir);
    assert_eq!(loaded, settings);
    // Corrupt file falls back to defaults, never panics.
    std::fs::write(dir.join("stylus_settings.json"), "{not json").unwrap();
    assert_eq!(load_stylus_settings(&dir), StylusSettings::default());
    // Out-of-range fields sanitize on load and save.
    std::fs::write(
        dir.join("stylus_settings.json"),
        r#"{"pressureP1":[-1,2],"pressureP2":[9,"x"],"palmMode":99,"sideButtonAction":99,"hoverCursorEnabled":true}"#,
    )
    .ok();
    let dir2 = temp_dir("settings2");
    let def = StylusSettings::default();
    let mut dirty = def.clone();
    dirty.palm_mode = 9;
    dirty.side_button_action = 9;
    dirty.pressure_p1 = [-4.0, f32::NAN];
    assert!(save_stylus_settings_atomic(&dir2, &dirty));
    let clean = load_stylus_settings(&dir2);
    assert_eq!(clean.palm_mode, 0);
    assert_eq!(clean.side_button_action, 0);
    assert!(clean.pressure_p1[0] >= 0.0 && clean.pressure_p1[0] <= 1.0);
    assert!(clean.pressure_p1[1].is_finite());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn adjust_size_step_clamps_and_scales() {
    assert!((adjust_size_by_step(10.0, 1.0) - 11.0).abs() < 1e-5);
    assert!((adjust_size_by_step(10.0, -1.0) - 9.0).abs() < 1e-5);
    assert_eq!(adjust_size_by_step(300.0, 5.0), 300.0);
    assert_eq!(adjust_size_by_step(1.0, -5.0), 1.0);
    assert_eq!(adjust_size_by_step(f32::NAN, 1.0), 2.0);
    assert!((adjust_size_by_step(5.0, f32::NAN) - 5.0).abs() < 1e-5);
}

fn engine_test_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[test]
fn engine_v05_commands_update_snapshot_and_restore_eraser_tip() {
    let _guard = engine_test_lock().lock();
    let dir = temp_dir("engine");
    engine::set_storage_dir(dir.to_string_lossy().to_string());
    let doc = Document::new(256, 256, PAPER_WHITE);
    engine::start_engine_with_doc(doc, None, "v05测试".to_string(), 0);
    engine::send_cmd(EngineCmd::SurfaceChanged {
        width: 256,
        height: 256,
    });

    let query = || -> Value {
        let json = engine::send_sync(|reply| EngineCmd::QueryState { reply })
            .unwrap_or_else(|| "{}".to_string());
        serde_json::from_str(&json).unwrap_or(Value::Null)
    };

    // Pressure curve.
    engine::send_cmd(EngineCmd::SetPressureCurve {
        p1x: 0.42,
        p1y: 0.14,
        p2x: 0.82,
        p2y: 0.55,
    });
    let st = query();
    assert!((st["pressureP1X"].as_f64().unwrap() - 0.42).abs() < 1e-4);
    assert!((st["pressureP2Y"].as_f64().unwrap() - 0.55).abs() < 1e-4);

    // Stylus settings.
    engine::send_cmd(EngineCmd::SetStylusSettings {
        palm_mode: 1,
        side_button_action: 2,
        hover_cursor_enabled: false,
    });
    let st = query();
    assert_eq!(st["palmMode"].as_u64(), Some(1));
    assert_eq!(st["sideButtonAction"].as_u64(), Some(2));
    assert_eq!(st["hoverCursorEnabled"].as_bool(), Some(false));

    // Keyboard [ / ] brush size adjustment.
    engine::send_cmd(EngineCmd::SelectBrushPreset { brush_id: 0 });
    engine::send_cmd(EngineCmd::AdjustBrushSizeByStep(1.0));
    let st = query();
    let size_after = st["brushSize"].as_f64().unwrap();
    assert!((size_after - 17.6).abs() < 1e-3, "size_after={size_after}");

    // Hover coordinates clamp and toggle without panicking.
    engine::send_cmd(EngineCmd::Hover {
        hovering: true,
        x: -50.0,
        y: 20.0,
        tilt_rad: 0.6,
        orientation_rad: 0.3,
    });
    let _ = query();
    engine::send_cmd(EngineCmd::Hover {
        hovering: false,
        x: 0.0,
        y: 0.0,
        tilt_rad: 0.0,
        orientation_rad: 0.0,
    });

    // Flipped eraser tip: temporary eraser preset, then restore previous brush.
    engine::send_cmd(EngineCmd::SelectBrushPreset { brush_id: 0 });
    engine::send_cmd(EngineCmd::SetToolType(0));
    let down = vec![StylusSample {
        screen_x: 80.0,
        screen_y: 80.0,
        pressure: 0.7,
        tilt_rad: 0.0,
        orientation_rad: 0.0,
        is_predicted: false,
    }];
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 0,
        samples: down,
        is_eraser_tip: true,
    });
    let st = query();
    assert_eq!(st["tool"].as_u64(), Some(1));
    assert_eq!(st["brushPreset"].as_u64(), Some(BrushId::HardEraser as u64));

    // Real + predicted batch keeps predicted overlay transient.
    let move_batch = vec![
        StylusSample {
            screen_x: 100.0,
            screen_y: 80.0,
            pressure: 0.7,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            is_predicted: false,
        },
        StylusSample {
            screen_x: 120.0,
            screen_y: 80.0,
            pressure: 0.7,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            is_predicted: true,
        },
    ];
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 1,
        samples: move_batch,
        is_eraser_tip: true,
    });
    let _ = query();
    // Next real batch clears the predicted overlay.
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 1,
        samples: vec![StylusSample {
            screen_x: 110.0,
            screen_y: 80.0,
            pressure: 0.7,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            is_predicted: false,
        }],
        is_eraser_tip: true,
    });
    let st = query();
    assert_eq!(st["predictedActive"].as_bool(), Some(false));

    engine::send_cmd(EngineCmd::StylusBatch {
        action: 2,
        samples: vec![StylusSample {
            screen_x: 115.0,
            screen_y: 80.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            is_predicted: false,
        }],
        is_eraser_tip: true,
    });
    let st = query();
    assert_eq!(st["tool"].as_u64(), Some(0));
    assert_eq!(st["brushPreset"].as_u64(), Some(0));

    // Predicted overlay toggles true only while a prediction exists.
    engine::send_cmd(EngineCmd::SelectBrushPreset { brush_id: 0 });
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 0,
        samples: vec![StylusSample {
            screen_x: 60.0,
            screen_y: 120.0,
            pressure: 0.8,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            is_predicted: false,
        }],
        is_eraser_tip: false,
    });
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 1,
        samples: vec![
            StylusSample {
                screen_x: 70.0,
                screen_y: 120.0,
                pressure: 0.8,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                is_predicted: false,
            },
            StylusSample {
                screen_x: 90.0,
                screen_y: 120.0,
                pressure: 0.8,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                is_predicted: true,
            },
        ],
        is_eraser_tip: false,
    });
    let st = query();
    assert_eq!(st["predictedActive"].as_bool(), Some(true));
    engine::send_cmd(EngineCmd::StylusBatch {
        action: 2,
        samples: Vec::new(),
        is_eraser_tip: false,
    });
    let st = query();
    assert_eq!(st["predictedActive"].as_bool(), Some(false));

    engine::shutdown_engine();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn brush_studio_update_active_brush_syncs_single_source() {
    use crate::brush_studio::BrushDescriptor;
    let _guard = engine_test_lock().lock();
    let dir = temp_dir("studio_sync");
    engine::set_storage_dir(dir.to_string_lossy().to_string());
    let doc = Document::new(256, 256, PAPER_WHITE);
    engine::start_engine_with_doc(doc, None, "studio同步测试".to_string(), 0);

    let uuid = "builtin-sketch-01".to_string();
    assert!(engine::send_sync(|reply| EngineCmd::SelectBrushByUuid {
        uuid: uuid.clone(),
        reply
    })
    .unwrap_or(false));

    let json = engine::send_sync(|reply| EngineCmd::QueryBrushDescriptorJson {
        uuid: uuid.clone(),
        reply,
    })
    .unwrap_or_default();
    let mut desc = BrushDescriptor::from_json(&json).unwrap();
    // Simulate Brush Studio edits across grain, wet edge and pressure curve.
    desc.grain_enabled = true;
    desc.grain_penetration = 0.77;
    desc.wet_edge_strength = 0.64;
    desc.wet_edge_width = 0.31;
    desc.size_dynamics.pressure_weight = 0.91;
    desc.size_dynamics.min_value = 0.18;
    desc.opacity_dynamics.speed_weight = -0.42;
    desc.sanitize();

    assert!(engine::send_cmd(EngineCmd::UpdateActiveBrush(desc.clone())));
    // Barrier: QueryActiveBrushJson is processed after UpdateActiveBrush.
    let active_json = engine::send_sync(|reply| EngineCmd::QueryActiveBrushJson { reply })
        .unwrap_or_default();
    let active = BrushDescriptor::from_json(&active_json).unwrap();
    let expected = BrushDescriptor::from_json(&desc.to_json()).unwrap();
    assert_eq!(active, expected);
    assert!(active.grain_enabled);
    assert!((active.grain_penetration - 0.77).abs() < 1e-5);
    assert!((active.wet_edge_strength - 0.64).abs() < 1e-5);
    assert!((active.wet_edge_width - 0.31).abs() < 1e-5);
    assert!((active.size_dynamics.pressure_weight - 0.91).abs() < 1e-5);
    assert!((active.size_dynamics.min_value - 0.18).abs() < 1e-5);
    assert!((active.opacity_dynamics.speed_weight + 0.42).abs() < 1e-5);

    // JSON path used by Brush Studio finish also refreshes active_brush.
    let mut second = active.clone();
    second.wet_edge_strength = 0.12;
    second.grain_enabled = false;
    assert!(engine::send_sync(|reply| EngineCmd::UpdateBrushDescriptorJson {
        uuid: uuid.clone(),
        json: second.to_json(),
        reply
    })
    .unwrap_or(false));
    let active_json = engine::send_sync(|reply| EngineCmd::QueryActiveBrushJson { reply })
        .unwrap_or_default();
    let active2 = BrushDescriptor::from_json(&active_json).unwrap();
    assert!(!active2.grain_enabled);
    assert!((active2.wet_edge_strength - 0.12).abs() < 1e-5);

    engine::shutdown_engine();
    let _ = std::fs::remove_dir_all(&dir);
}
