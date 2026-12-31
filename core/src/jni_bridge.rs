//! JNI contract for com.conipainter.app.engine.ConiPainterJNI.
//! Every function is a thin, non-blocking bridge: rendering, history and
//! serialization all live on the Rust engine threads.

use crate::engine::{self, EngineCmd};
use jni::objects::{JFloatArray, JObject, JObjectArray, JString};
use jni::sys::{
    jboolean, jbyteArray, jfloat, jfloatArray, jint, jintArray, jlong, jstring, JNI_FALSE,
    JNI_TRUE,
};
use jni::JNIEnv;

#[inline]
fn jbool(v: bool) -> jboolean {
    if v {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

fn path_from_jstring(env: &mut JNIEnv, value: &JString) -> Option<String> {
    env.get_string(value).ok().map(|s| s.into())
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetStorageDir(
    mut env: JNIEnv,
    _this: JObject,
    dir: JString,
) {
    if let Some(path) = path_from_jstring(&mut env, &dir) {
        engine::set_storage_dir(path);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeInitEngine(
    _env: JNIEnv,
    _this: JObject,
    width: jint,
    height: jint,
    bg_color: jint,
) {
    engine::start_engine(width, height, bg_color as u32);
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDestroyEngine(
    _env: JNIEnv,
    _this: JObject,
) {
    engine::shutdown_engine();
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnSurfaceCreated(
    env: JNIEnv,
    _this: JObject,
    surface: JObject,
) {
    let raw = unsafe {
        ndk_sys::ANativeWindow_fromSurface(env.get_raw() as *mut _, surface.as_raw() as *mut _)
    };
    if raw.is_null() {
        log::error!("ANativeWindow_fromSurface returned null");
        return;
    }
    // Ownership of the acquired ANativeWindow reference moves to the render
    // thread, which releases it when the Renderer is dropped.
    if !engine::send_cmd(EngineCmd::SurfaceCreated {
        window: raw as usize,
    }) {
        unsafe {
            ndk_sys::ANativeWindow_release(raw);
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnSurfaceChanged(
    _env: JNIEnv,
    _this: JObject,
    view_width: jint,
    view_height: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SurfaceChanged {
        width: view_width,
        height: view_height,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnSurfaceDestroyed(
    _env: JNIEnv,
    _this: JObject,
) {
    // Blocking handshake: guarantees the render thread has released the EGL
    // surface and ANativeWindow before SurfaceHolder destroys it.
    let _ = engine::send_sync(|reply| EngineCmd::SurfaceDestroyed { reply });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnVsync(
    _env: JNIEnv,
    _this: JObject,
    _frame_time_nanos: jlong,
) {
    let _ = engine::send_cmd(EngineCmd::Vsync);
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnTouchEvent(
    _env: JNIEnv,
    _this: JObject,
    action: jint,
    x: jfloat,
    y: jfloat,
    pressure: jfloat,
    timestamp_ms: jlong,
) {
    let _ = engine::send_cmd(EngineCmd::Touch {
        action: action as u8,
        x,
        y,
        pressure,
        timestamp_ms: timestamp_ms as u64,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUpdateViewportTransform(
    _env: JNIEnv,
    _this: JObject,
    scale: jfloat,
    translate_x: jfloat,
    translate_y: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::UpdateViewport {
        zoom: scale,
        pan_x: translate_x,
        pan_y: translate_y,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeResetViewport(
    _env: JNIEnv,
    _this: JObject,
) {
    let _ = engine::send_cmd(EngineCmd::ResetViewport);
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetToolType(
    _env: JNIEnv,
    _this: JObject,
    tool_type: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SetToolType(tool_type as u8));
}

/// v1.0.2 FR-WL03: Willow Leaf (lasso fill) exclusive Brush Studio params.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetWillowBrushParams(
    _env: JNIEnv,
    _this: JObject,
    enabled: jboolean,
    fill_mode: jint,
    winding_rule: jint,
    max_width_px: jfloat,
    taper_sharpness: jfloat,
    contour_smooth: jfloat,
    edge_feather_px: jfloat,
    is_eraser: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetWillowBrushParams {
        enabled: enabled != 0,
        fill_mode: fill_mode.max(0) as u32,
        winding_rule: winding_rule.max(0) as u32,
        max_width_px,
        taper_sharpness,
        contour_smooth,
        edge_feather_px,
        is_eraser: is_eraser != 0,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBrushParams(
    _env: JNIEnv,
    _this: JObject,
    size_px: jfloat,
    opacity: jfloat,
    argb_color: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SetBrushParams {
        size: size_px,
        opacity,
        argb: argb_color as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSelectBlenderPreset(
    _env: JNIEnv,
    _this: JObject,
    blender_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SelectBlenderPreset {
        preset: blender_id.max(0) as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBrushBlendParams(
    _env: JNIEnv,
    _this: JObject,
    resaturation: jfloat,
    bleed: jfloat,
    pickup_drag: jfloat,
    sample_all_layers: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetBrushBlendParams {
        resaturation,
        bleed,
        pickup_drag,
        sample_all_layers: sample_all_layers == JNI_TRUE,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBrushBlendEnabled(
    _env: JNIEnv,
    _this: JObject,
    enabled: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetBrushBlendEnabled {
        enabled: enabled == JNI_TRUE,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBlenderStrength(
    _env: JNIEnv,
    _this: JObject,
    strength: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::SetBlenderStrength(strength));
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeAddLayer(
    _env: JNIEnv,
    _this: JObject,
) -> jint {
    engine::send_sync(|reply| EngineCmd::AddLayer { reply }).unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDeleteLayer(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::DeleteLayer {
            id: layer_id as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSelectLayer(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SelectLayer {
        id: layer_id as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetLayerVisibility(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    visible: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetLayerVisibility {
        id: layer_id as u32,
        visible: visible != JNI_FALSE,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetLayerOpacity(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    opacity: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::SetLayerOpacity {
        id: layer_id as u32,
        opacity,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeBeginLayerAdjust(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::BeginLayerOpacity {
        id: layer_id as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeEndLayerAdjust(
    _env: JNIEnv,
    _this: JObject,
) {
    let _ = engine::send_cmd(EngineCmd::EndLayerOpacity);
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBackgroundColor(
    _env: JNIEnv,
    _this: JObject,
    argb_color: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SetBackgroundColor(argb_color as u32));
}


#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetLayerBlendMode(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    blend_mode: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::SetLayerBlendMode {
            id: layer_id.max(0) as u32,
            mode: blend_mode.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativePreviewLayerBlendMode(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    blend_mode: jint,
) {
    let _ = engine::send_cmd(EngineCmd::PreviewLayerBlendMode {
        id: layer_id.max(0) as u32,
        mode: blend_mode.max(0) as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeCancelLayerBlendPreview(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::CancelLayerBlendPreview {
        id: layer_id.max(0) as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetLayerAlphaLocked(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    locked: jboolean,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::SetLayerAlphaLocked {
            id: layer_id.max(0) as u32,
            locked: locked != JNI_FALSE,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeMoveLayer(
    _env: JNIEnv,
    _this: JObject,
    from_index: jint,
    to_index: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::MoveLayer {
            from_index: from_index.max(0) as u32,
            to_index: to_index.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDuplicateLayer(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jint {
    engine::send_sync(|reply| EngineCmd::DuplicateLayer {
        id: layer_id.max(0) as u32,
        reply,
    })
    .unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeMergeLayerDown(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::MergeLayerDown {
            id: layer_id.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeMergeVisibleLayers(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(engine::send_sync(|reply| EngineCmd::MergeVisibleLayers { reply }).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeClearLayer(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::ClearLayer {
            id: layer_id.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRenderLayerThumbnail(
    env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    size_px: jint,
) -> jintArray {
    let pixels = engine::send_sync(|reply| EngineCmd::RenderLayerThumbnail {
        layer_id: layer_id.max(0) as u32,
        size_px: size_px.max(0) as u32,
        reply,
    })
    .unwrap_or_default();
    if pixels.is_empty() {
        return std::ptr::null_mut();
    }
    let arr = match env.new_int_array(pixels.len() as i32) {
        Ok(a) => a,
        Err(_) => return std::ptr::null_mut(),
    };
    if env.set_int_array_region(&arr, 0, &pixels).is_err() {
        return std::ptr::null_mut();
    }
    arr.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUndo(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(engine::send_sync(|reply| EngineCmd::Undo { reply }).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRedo(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(engine::send_sync(|reply| EngineCmd::Redo { reply }).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSaveProject(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::SaveProject { path, reply }).unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeLoadProject(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::LoadProject { path, reply }).unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExportPng(
    mut env: JNIEnv,
    _this: JObject,
    output_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &output_path) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ExportPng { path, reply }).unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExportPsd(
    mut env: JNIEnv,
    _this: JObject,
    output_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &output_path) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ExportPsd { path, reply }).unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeFlushAutosave(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(engine::send_sync(|reply| EngineCmd::FlushAutosave { reply }).unwrap_or(false))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnTrimMemory(
    _env: JNIEnv,
    _this: JObject,
    level: jint,
) {
    let _ = engine::send_cmd(EngineCmd::TrimMemory { level });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetStateJson(
    env: JNIEnv,
    _this: JObject,
) -> jstring {
    let json = engine::send_sync(|reply| EngineCmd::QueryState { reply })
        .unwrap_or_else(|| "{}".to_string());
    match env.new_string(&json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

// ---------------------------------------------------------------- v0.2 JNI

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUpdateViewportFull(
    _env: JNIEnv,
    _this: JObject,
    scale: jfloat,
    rotation_rad: jfloat,
    translate_x: jfloat,
    translate_y: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::UpdateViewportFull {
        zoom: scale,
        rotation: rotation_rad,
        pan_x: translate_x,
        pan_y: translate_y,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeResetViewportFit(
    _env: JNIEnv,
    _this: JObject,
) {
    let _ = engine::send_cmd(EngineCmd::ResetViewportFit);
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetStabilizerLevel(
    _env: JNIEnv,
    _this: JObject,
    level: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::SetStabilizerLevel(level));
}

/// Returns straight ARGB8888 sampled from the composite FBO (3x3 mean), or 0
/// when the point is outside the canvas.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSampleColorAtScreen(
    _env: JNIEnv,
    _this: JObject,
    screen_x: jfloat,
    screen_y: jfloat,
) -> jint {
    engine::send_sync(|reply| EngineCmd::SampleColor {
        x: screen_x,
        y: screen_y,
        reply,
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeNewProjectPath(
    env: JNIEnv,
    _this: JObject,
) -> jstring {
    let path = engine::storage_dir().map(|dir| {
        crate::project_v2::new_project_path(&dir)
            .to_string_lossy()
            .to_string()
    });
    jstring_or_null(&env, path)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeCreateNewCanvas(
    mut env: JNIEnv,
    _this: JObject,
    width: jint,
    height: jint,
    dpi: jint,
    bg_color: jint,
    file_path: JString,
    name: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return JNI_FALSE;
    };
    let Some(name) = path_from_jstring(&mut env, &name) else {
        return JNI_FALSE;
    };
    let width = width.clamp(64, 4096) as u32;
    let height = height.clamp(64, 4096) as u32;
    let dpi = dpi.clamp(36, 600) as u32;
    let doc = crate::document::Document::new_with_dpi(width, height, bg_color as u32, dpi);
    let created = crate::project_v2::now_ms();
    let snapshot = crate::project_v2::ProjectSnapshot::from_document(&doc, &name, created);
    if let Err(err) = crate::project_v2::save_snapshot(std::path::Path::new(&path), &snapshot) {
        log::error!("create project failed: {}", err);
        return JNI_FALSE;
    }
    engine::start_engine_with_doc(doc, Some(std::path::PathBuf::from(&path)), name, created);
    JNI_TRUE
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOpenProject(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return JNI_FALSE;
    };
    let p = std::path::PathBuf::from(&path);
    match engine::load_project_any(&p) {
        Ok((doc, meta)) => {
            let name = meta
                .as_ref()
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "v0.1 作品".to_string());
            let created = meta
                .as_ref()
                .map(|m| m.created_at_ms)
                .unwrap_or_else(crate::project_v2::now_ms);
            engine::start_engine_with_doc(doc, Some(p), name, created);
            JNI_TRUE
        }
        Err(err) => {
            log::error!("open project failed: {}", err);
            JNI_FALSE
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeCloseProject(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    if !engine::is_running() {
        return JNI_TRUE;
    }
    let ok = engine::send_sync(|reply| EngineCmd::CloseProject { reply }).is_some();
    engine::shutdown_engine();
    jbool(ok)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExtractThumbnailJpeg(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jbyteArray {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return std::ptr::null_mut();
    };
    match crate::project_v2::read_thumbnail(std::path::Path::new(&path)) {
        Ok(bytes) => match env.byte_array_from_slice(&bytes) {
            Ok(arr) => arr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeReadProjectMeta(
    env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jstring {
    let mut env = env;
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return std::ptr::null_mut();
    };
    let json = crate::project_v2::read_project_meta(std::path::Path::new(&path))
        .ok()
        .map(|meta| meta.to_json());
    jstring_or_null(&env, json)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRenameProject(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
    name: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return JNI_FALSE;
    };
    let Some(name) = path_from_jstring(&mut env, &name) else {
        return JNI_FALSE;
    };
    jbool(
        crate::project_v2::rename_project(std::path::Path::new(&path), &name).is_ok(),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDuplicateProject(
    mut env: JNIEnv,
    _this: JObject,
    src_path: JString,
    dst_path: JString,
    name: JString,
) -> jboolean {
    let Some(src) = path_from_jstring(&mut env, &src_path) else {
        return JNI_FALSE;
    };
    let Some(dst) = path_from_jstring(&mut env, &dst_path) else {
        return JNI_FALSE;
    };
    let name = path_from_jstring(&mut env, &name).unwrap_or_default();
    jbool(
        crate::project_v2::duplicate_project(
            std::path::Path::new(&src),
            std::path::Path::new(&dst),
            &name,
        )
        .is_ok(),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExportProjectPng(
    mut env: JNIEnv,
    _this: JObject,
    project_path: JString,
    output_path: JString,
) -> jboolean {
    let Some(project) = path_from_jstring(&mut env, &project_path) else {
        return JNI_FALSE;
    };
    let Some(output) = path_from_jstring(&mut env, &output_path) else {
        return JNI_FALSE;
    };
    jbool(
        crate::project_v2::export_project_png(
            std::path::Path::new(&project),
            std::path::Path::new(&output),
        )
        .is_ok(),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExportProjectPsd(
    mut env: JNIEnv,
    _this: JObject,
    project_path: JString,
    output_path: JString,
) -> jboolean {
    let Some(project) = path_from_jstring(&mut env, &project_path) else {
        return JNI_FALSE;
    };
    let Some(output) = path_from_jstring(&mut env, &output_path) else {
        return JNI_FALSE;
    };
    let result = crate::psd::export_project_psd(
        std::path::Path::new(&project),
        std::path::Path::new(&output),
    );
    if let Err(err) = &result {
        log::error!("export project psd failed: {}", err);
    }
    jbool(result.is_ok())
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeImportPsdToProject(
    mut env: JNIEnv,
    _this: JObject,
    psd_path: JString,
    project_path: JString,
    name: JString,
) -> jboolean {
    let Some(psd) = path_from_jstring(&mut env, &psd_path) else {
        return JNI_FALSE;
    };
    let Some(project) = path_from_jstring(&mut env, &project_path) else {
        return JNI_FALSE;
    };
    let Some(name) = path_from_jstring(&mut env, &name) else {
        return JNI_FALSE;
    };
    let result = crate::psd::import_psd_to_project(
        std::path::Path::new(&psd),
        std::path::Path::new(&project),
        &name,
    );
    if let Err(err) = &result {
        log::error!("import psd failed: {}", err);
    }
    jbool(result.is_ok())
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeMigrateLegacyAutosave(
    mut env: JNIEnv,
    _this: JObject,
    storage_dir: JString,
) -> jstring {
    let Some(dir) = path_from_jstring(&mut env, &storage_dir) else {
        return std::ptr::null_mut();
    };
    let created = crate::project_v2::migrate_legacy_autosave(std::path::Path::new(&dir))
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().to_string());
    jstring_or_null(&env, created)
}

// ---------------------------------------------------------------- v0.3 JNI

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSelectBrushPreset(
    _env: JNIEnv,
    _this: JObject,
    brush_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SelectBrushPreset {
        brush_id: brush_id.max(0) as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetBrushPresetParams(
    env: JNIEnv,
    _this: JObject,
    brush_id: jint,
) -> jfloatArray {
    let params = engine::send_sync(|reply| EngineCmd::GetBrushPresetParams {
        brush_id: brush_id.max(0) as u32,
        reply,
    })
    .unwrap_or_default();
    let arr = match env.new_float_array(params.len() as i32) {
        Ok(a) => a,
        Err(_) => return std::ptr::null_mut(),
    };
    if !params.is_empty() {
        let _ = env.set_float_array_region(&arr, 0, &params);
    }
    arr.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeResetBrushPreset(
    _env: JNIEnv,
    _this: JObject,
    brush_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::ResetBrushPreset {
        brush_id: brush_id.max(0) as u32,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetFillOptions(
    _env: JNIEnv,
    _this: JObject,
    tolerance: jfloat,
    sample_all_layers: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetFillOptions {
        tolerance,
        sample_all_layers: sample_all_layers != JNI_FALSE,
    });
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeFloodFillAtCanvas(
    _env: JNIEnv,
    _this: JObject,
    canvas_x: jfloat,
    canvas_y: jfloat,
    argb_color: jint,
    tolerance: jfloat,
    sample_all_layers: jboolean,
) -> jint {
    engine::send_sync(|reply| EngineCmd::FloodFillAtCanvas {
        canvas_x,
        canvas_y,
        argb: argb_color as u32,
        tolerance,
        sample_all_layers: sample_all_layers != JNI_FALSE,
        reply,
    })
    .unwrap_or(-1)
}

// ---------------------------------------------------------------- v0.5 stylus JNI

fn read_float_array(env: &mut JNIEnv, arr: &JFloatArray, max_len: usize) -> Vec<f32> {
    let len = env.get_array_length(arr).unwrap_or(0).max(0) as usize;
    let count = len.min(max_len);
    if count == 0 {
        return Vec::new();
    }
    let mut buf = vec![0.0f32; count];
    if env.get_float_array_region(arr, 0, &mut buf).is_err() {
        return Vec::new();
    }
    buf
}

/// FR-501: batched historical + predicted stylus samples.
/// v1.0.3 accepts 7 f32 per sample (legacy 6 fields plus timestamp_ms) and
/// remains backward-compatible with the legacy 6-float packed array.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnStylusBatchEvent(
    mut env: JNIEnv,
    _this: JObject,
    action: jint,
    packed_samples: JFloatArray,
    sample_count: jint,
    is_eraser_tip: jboolean,
) {
    use crate::stylus::{parse_packed_samples, parse_packed_timed_samples, TIMED_SAMPLE_STRIDE};
    let count = sample_count.max(0) as usize;
    let floats = read_float_array(&mut env, &packed_samples, count * TIMED_SAMPLE_STRIDE);
    let action = action.clamp(0, 3) as u8;
    let eraser = is_eraser_tip != JNI_FALSE;
    if count > 0 && floats.len() >= count * TIMED_SAMPLE_STRIDE {
        let samples = parse_packed_timed_samples(&floats, count);
        let _ = engine::send_cmd(EngineCmd::StylusBatchTimed {
            action,
            samples,
            is_eraser_tip: eraser,
        });
    } else {
        let samples = parse_packed_samples(&floats, count);
        let _ = engine::send_cmd(EngineCmd::StylusBatch {
            action,
            samples,
            is_eraser_tip: eraser,
        });
    }
}

/// FR-504: hover cursor position / tilt state. Disabled cursors are simply
/// ignored by the renderer; the state is still stored.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeOnHoverEvent(
    _env: JNIEnv,
    _this: JObject,
    is_hovering: jboolean,
    screen_x: jfloat,
    screen_y: jfloat,
    tilt_rad: jfloat,
    orientation_rad: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::Hover {
        hovering: is_hovering != JNI_FALSE,
        x: screen_x,
        y: screen_y,
        tilt_rad,
        orientation_rad,
    });
}

/// FR-502: update the two cubic Bezier pressure-curve control points.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetPressureCurve(
    _env: JNIEnv,
    _this: JObject,
    p1x: jfloat,
    p1y: jfloat,
    p2x: jfloat,
    p2y: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::SetPressureCurve { p1x, p1y, p2x, p2y });
}

/// FR-505: keyboard [ / ] brush-size adjustment.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeAdjustBrushSizeByStep(
    _env: JNIEnv,
    _this: JObject,
    delta_step: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::AdjustBrushSizeByStep(delta_step));
}

/// FR-503/504: palm rejection mode, side-button mapping and hover toggle.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetStylusSettings(
    _env: JNIEnv,
    _this: JObject,
    palm_mode: jint,
    side_button_action: jint,
    hover_cursor_enabled: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::SetStylusSettings {
        palm_mode: palm_mode.clamp(0, 1) as u8,
        side_button_action: side_button_action.clamp(0, 3) as u8,
        hover_cursor_enabled: hover_cursor_enabled != JNI_FALSE,
    });
}

// ---------------------------------------------------------------- v0.6 JNI (paper grain system)

/// FR-601/FR-602: switch the active paper (0..14 built-in, 100 custom).
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetActivePaper(
    _env: JNIEnv,
    _this: JObject,
    paper_id: jint,
) {
    let _ = engine::send_cmd(EngineCmd::SetActivePaper(paper_id.max(0) as u32));
}

/// FR-602: update scale / contrast / brightness / rotation / invert / relief.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUpdatePaperParams(
    _env: JNIEnv,
    _this: JObject,
    scale: jfloat,
    contrast: jfloat,
    brightness: jfloat,
    angle_deg: jfloat,
    invert: jboolean,
    show_relief: jboolean,
) {
    let _ = engine::send_cmd(EngineCmd::UpdatePaperParams {
        scale,
        contrast,
        brightness,
        angle_deg,
        invert: invert != JNI_FALSE,
        show_relief: show_relief != JNI_FALSE,
    });
}

/// FR-602: per-brush paper grain linkage.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetBrushGrainParams(
    _env: JNIEnv,
    _this: JObject,
    enabled: jboolean,
    penetration: jfloat,
    pressure_weight: jfloat,
) {
    let _ = engine::send_cmd(EngineCmd::SetBrushGrainParams {
        enabled: enabled != JNI_FALSE,
        penetration,
        pressure_weight,
    });
}

/// FR-604: decode/import a photo as a seamless 512x512 custom paper.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeImportCustomPaper(
    mut env: JNIEnv,
    _this: JObject,
    image_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &image_path) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ImportCustomPaper { path, reply })
            .unwrap_or(false),
    )
}

/// FR-601: grayscale relief thumbnail for the paper library grid.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRenderPaperThumbnail(
    env: JNIEnv,
    _this: JObject,
    paper_id: jint,
    size_px: jint,
) -> jintArray {
    let pixels = engine::send_sync(|reply| EngineCmd::RenderPaperThumbnail {
        paper_id: paper_id.max(0) as u32,
        size_px: size_px.clamp(16, 128) as u32,
        reply,
    })
    .unwrap_or_default();
    int_array_or_null(&env, &pixels)
}

/// FR-602: 120dp live macro preview (light / medium / heavy pressure).
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRenderPaperPreview(
    env: JNIEnv,
    _this: JObject,
    width_px: jint,
    height_px: jint,
) -> jintArray {
    let pixels = engine::send_sync(|reply| EngineCmd::RenderPaperPreview {
        width_px: width_px.clamp(64, 1024) as u32,
        height_px: height_px.clamp(48, 512) as u32,
        reply,
    })
    .unwrap_or_default();
    int_array_or_null(&env, &pixels)
}

// ---------------------------------------------------------------- v0.7 Brush Studio JNI

fn read_string_array(env: &mut JNIEnv, arr: &JObjectArray) -> Vec<String> {
    let len = env.get_array_length(arr).unwrap_or(0).max(0) as usize;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        if let Ok(obj) = env.get_object_array_element(arr, i as i32) {
            let js = JString::from(obj);
            if let Ok(s) = env.get_string(&js) {
                out.push(s.into());
            };
        }
    }
    out
}

/// FR-701: activate a brush from the v0.7 library.
#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSelectBrush(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
) -> jboolean {
    let Some(uuid) = path_from_jstring(&mut env, &brush_uuid) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::SelectBrushByUuid { uuid, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetSelectedBrushUuid(
    env: JNIEnv,
    _this: JObject,
) -> jstring {
    let uuid = engine::send_sync(|reply| EngineCmd::GetSelectedBrushUuid { reply })
        .unwrap_or_default();
    jstring_or_null(&env, Some(uuid))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetAllBrushesJson(
    env: JNIEnv,
    _this: JObject,
) -> jstring {
    let json = engine::send_sync(|reply| EngineCmd::QueryAllBrushesJson { reply })
        .unwrap_or_else(|| "[]".to_string());
    jstring_or_null(&env, Some(json))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetBrushGroupsJson(
    env: JNIEnv,
    _this: JObject,
) -> jstring {
    let json = engine::send_sync(|reply| EngineCmd::QueryBrushGroupsJson { reply })
        .unwrap_or_else(|| "[]".to_string());
    jstring_or_null(&env, Some(json))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetBrushDescriptorJson(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
) -> jstring {
    let Some(uuid) = path_from_jstring(&mut env, &brush_uuid) else {
        return jstring_or_null(&env, None);
    };
    let json = engine::send_sync(|reply| EngineCmd::QueryBrushDescriptorJson { uuid, reply })
        .unwrap_or_default();
    if json.is_empty() {
        jstring_or_null(&env, None)
    } else {
        jstring_or_null(&env, Some(json))
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUpdateBrushDescriptorJson(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
    json_payload: JString,
) -> jboolean {
    let (Some(uuid), Some(json)) = (
        path_from_jstring(&mut env, &brush_uuid),
        path_from_jstring(&mut env, &json_payload),
    ) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::UpdateBrushDescriptorJson { uuid, json, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeUpdateActiveBrushJson(
    mut env: JNIEnv,
    _this: JObject,
    json_payload: JString,
) -> jboolean {
    let Some(json) = path_from_jstring(&mut env, &json_payload) else {
        return JNI_FALSE;
    };
    let Ok(desc) = crate::brush_studio::BrushDescriptor::from_json(&json) else {
        return JNI_FALSE;
    };
    let queued = engine::send_cmd(EngineCmd::UpdateActiveBrush(desc));
    jbool(queued)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDuplicateBrush(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
) -> jstring {
    let Some(uuid) = path_from_jstring(&mut env, &brush_uuid) else {
        return jstring_or_null(&env, None);
    };
    let new_uuid = engine::send_sync(|reply| EngineCmd::DuplicateBrush { uuid, reply })
        .unwrap_or_default();
    if new_uuid.is_empty() {
        jstring_or_null(&env, None)
    } else {
        jstring_or_null(&env, Some(new_uuid))
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeResetBuiltInBrush(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
) -> jboolean {
    let Some(uuid) = path_from_jstring(&mut env, &brush_uuid) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ResetBuiltInBrush { uuid, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDeleteCustomBrush(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
) -> jboolean {
    let Some(uuid) = path_from_jstring(&mut env, &brush_uuid) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::DeleteCustomBrush { uuid, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeImportCustomDabShape(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
    image_path: JString,
) -> jboolean {
    let (Some(uuid), Some(path)) = (
        path_from_jstring(&mut env, &brush_uuid),
        path_from_jstring(&mut env, &image_path),
    ) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ImportCustomDabShape {
            uuid,
            path,
            invert: false,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeImportCustomDabShapeWithInvert(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
    image_path: JString,
    invert: jboolean,
) -> jboolean {
    let (Some(uuid), Some(path)) = (
        path_from_jstring(&mut env, &brush_uuid),
        path_from_jstring(&mut env, &image_path),
    ) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::ImportCustomDabShape {
            uuid,
            path,
            invert: invert != JNI_FALSE,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeExportBrushPack(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuids: JObjectArray,
    output_path: JString,
) -> jboolean {
    let Some(path) = path_from_jstring(&mut env, &output_path) else {
        return JNI_FALSE;
    };
    let uuids = read_string_array(&mut env, &brush_uuids);
    jbool(
        engine::send_sync(|reply| EngineCmd::ExportBrushPack {
            uuids,
            path,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeImportBrushPack(
    mut env: JNIEnv,
    _this: JObject,
    file_path: JString,
) -> jint {
    let Some(path) = path_from_jstring(&mut env, &file_path) else {
        return -1;
    };
    if let Some(count) = engine::send_sync(|reply| EngineCmd::ImportBrushPack { path: path.clone(), reply }) {
        return count;
    }
    // No canvas is open yet (e.g. the app was launched via a .conibrush VIEW
    // intent from the gallery). Import straight into the on-disk library so
    // the next engine start picks the brushes up without touching any data.
    let Some(dir) = engine::storage_dir() else {
        return -1;
    };
    let mut lib = crate::brush_studio::BrushLibrary::load(Some(dir.as_path()));
    match lib.import_pack(std::path::Path::new(&path)) {
        Ok(count) => {
            if lib.save() {
                count as jint
            } else {
                -1
            }
        }
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeCreateBrushGroup(
    mut env: JNIEnv,
    _this: JObject,
    name: JString,
) -> jstring {
    let Some(name) = path_from_jstring(&mut env, &name) else {
        return jstring_or_null(&env, None);
    };
    let id = engine::send_sync(|reply| EngineCmd::CreateBrushGroup { name, reply })
        .unwrap_or_default();
    jstring_or_null(&env, Some(id))
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeRenameBrushGroup(
    mut env: JNIEnv,
    _this: JObject,
    group_id: JString,
    name: JString,
) -> jboolean {
    let (Some(id), Some(name)) = (
        path_from_jstring(&mut env, &group_id),
        path_from_jstring(&mut env, &name),
    ) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::RenameBrushGroup { id, name, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDeleteBrushGroup(
    mut env: JNIEnv,
    _this: JObject,
    group_id: JString,
) -> jboolean {
    let Some(id) = path_from_jstring(&mut env, &group_id) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::DeleteBrushGroup { id, reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeAssignBrushGroup(
    mut env: JNIEnv,
    _this: JObject,
    brush_uuid: JString,
    group_id: JString,
) -> jboolean {
    let (Some(uuid), Some(group_id)) = (
        path_from_jstring(&mut env, &brush_uuid),
        path_from_jstring(&mut env, &group_id),
    ) else {
        return JNI_FALSE;
    };
    jbool(
        engine::send_sync(|reply| EngineCmd::AssignBrushGroup {
            uuid,
            group_id,
            reply,
        })
        .unwrap_or(false),
    )
}

// ---------------------------------------------------------------- v0.9 real watercolor

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeAddWatercolorLayer(
    _env: JNIEnv,
    _this: JObject,
) -> jint {
    engine::send_sync(|reply| EngineCmd::AddWatercolorLayer { reply }).unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetWatercolorParams(
    _env: JNIEnv,
    _this: JObject,
    wetness: jfloat,
    diffusion_speed: jfloat,
    fringe_intensity: jfloat,
    paper_absorbency: jfloat,
) -> jboolean {
    let current = engine::send_sync(|reply| EngineCmd::GetWatercolorParams { reply })
        .unwrap_or_else(|| vec![0.75, 0.55, 0.60, 0.50, 0.75]);
    let pigment_density = current.get(4).copied().unwrap_or(0.75);
    jbool(
        engine::send_sync(|reply| EngineCmd::SetWatercolorParams {
            wetness,
            diffusion_speed,
            fringe_intensity,
            paper_absorbency,
            pigment_density,
            reply,
        })
        .map(|_| true)
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetWatercolorParamsFull(
    _env: JNIEnv,
    _this: JObject,
    wetness: jfloat,
    diffusion_speed: jfloat,
    fringe_intensity: jfloat,
    paper_absorbency: jfloat,
    pigment_density: jfloat,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::SetWatercolorParams {
            wetness,
            diffusion_speed,
            fringe_intensity,
            paper_absorbency,
            pigment_density,
            reply,
        })
        .map(|_| true)
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDryActiveWatercolorLayer(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::DryActiveWatercolorLayer { reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeDryAllWatercolorLayers(
    _env: JNIEnv,
    _this: JObject,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::DryAllWatercolorLayers { reply })
            .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeIsLayerWet(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::IsLayerWet {
            layer_id: layer_id.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeIsWatercolorLayer(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::IsWatercolorLayer {
            layer_id: layer_id.max(0) as u32,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSelectWatercolorBrush(
    _env: JNIEnv,
    _this: JObject,
    brush_index: jint,
) -> jboolean {
    let Some(brush) = crate::watercolor::WatercolorBrushId::from_u32(brush_index.max(0) as u32)
    else {
        return JNI_FALSE;
    };
    let uuid = brush.builtin_uuid().to_string();
    jbool(
        engine::send_sync(|reply| EngineCmd::SelectBrushByUuid { uuid, reply })
            .unwrap_or(false),
    )
}

// ---------------------------------------------------------------- v1.0 impasto, clipping, disk-spill history

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetImpastoGlobalSettings(
    _env: JNIEnv,
    _this: JObject,
    enabled: jboolean,
    depth_scale: jfloat,
    glossiness: jfloat,
    azimuth_deg: jfloat,
    elevation_deg: jfloat,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::SetImpastoGlobalSettings {
            enabled: enabled != JNI_FALSE,
            depth_scale,
            glossiness,
            light_azimuth_deg: azimuth_deg,
            light_elevation_deg: elevation_deg,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeSetLayerClipped(
    _env: JNIEnv,
    _this: JObject,
    layer_id: jint,
    clipped: jboolean,
) -> jboolean {
    jbool(
        engine::send_sync(|reply| EngineCmd::SetLayerClipped {
            id: layer_id.max(0) as u32,
            clipped: clipped != JNI_FALSE,
            reply,
        })
        .unwrap_or(false),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_conipainter_app_engine_ConiPainterJNI_nativeGetUndoRedoHistoryCount(
    env: JNIEnv,
    _this: JObject,
) -> jintArray {
    let stats = engine::send_sync(|reply| EngineCmd::GetHistoryStats { reply })
        .unwrap_or_else(|| vec![0, 0, 0, 0, 0]);
    let counts = vec![
        stats.first().copied().unwrap_or(0) as i32,
        stats.get(1).copied().unwrap_or(0) as i32,
    ];
    int_array_or_null(&env, &counts)
}

fn int_array_or_null(env: &JNIEnv, pixels: &[i32]) -> jintArray {
    if pixels.is_empty() {
        return std::ptr::null_mut();
    }
    let arr = match env.new_int_array(pixels.len() as i32) {
        Ok(a) => a,
        Err(_) => return std::ptr::null_mut(),
    };
    if env.set_int_array_region(&arr, 0, pixels).is_err() {
        return std::ptr::null_mut();
    }
    arr.into_raw()
}

fn jstring_or_null(env: &JNIEnv, value: Option<String>) -> jstring {
    match value {
        Some(text) => match env.new_string(text) {
            Ok(s) => s.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        None => std::ptr::null_mut(),
    }
}