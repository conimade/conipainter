//! JNI contract for com.conipainter.app.engine.ConiPainterJNI.
//! Every function is a thin, non-blocking bridge: rendering, history and
//! serialization all live on the Rust engine threads.

use crate::engine::{self, EngineCmd};
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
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
