package com.conipainter.app.engine

import android.view.Surface

/**
 * JNI contract between the Kotlin UI layer and the Rust core library
 * (libconipainter_core.so). Every method is implemented in core/src/jni_bridge.rs.
 */
object ConiPainterJNI {
    init {
        System.loadLibrary("conipainter_core")
    }

    @JvmStatic external fun nativeSetStorageDir(dir: String)

    @JvmStatic external fun nativeInitEngine(width: Int, height: Int, bgColor: Int)
    @JvmStatic external fun nativeOnSurfaceCreated(surface: Surface)
    @JvmStatic external fun nativeOnSurfaceChanged(viewWidth: Int, viewHeight: Int)
    @JvmStatic external fun nativeOnSurfaceDestroyed()
    @JvmStatic external fun nativeOnVsync(frameTimeNanos: Long)
    @JvmStatic external fun nativeDestroyEngine()

    @JvmStatic external fun nativeOnTouchEvent(
        action: Int, x: Float, y: Float, pressure: Float, timestampMs: Long
    )

    @JvmStatic external fun nativeUpdateViewportTransform(scale: Float, translateX: Float, translateY: Float)
    @JvmStatic external fun nativeResetViewport()

    @JvmStatic external fun nativeSetToolType(toolType: Int)
    @JvmStatic external fun nativeSetBrushParams(sizePx: Float, opacity: Float, argbColor: Int)

    @JvmStatic external fun nativeAddLayer(): Int
    @JvmStatic external fun nativeDeleteLayer(layerId: Int): Boolean
    @JvmStatic external fun nativeSelectLayer(layerId: Int)
    @JvmStatic external fun nativeSetLayerVisibility(layerId: Int, visible: Boolean)
    @JvmStatic external fun nativeSetLayerOpacity(layerId: Int, opacity: Float)
    @JvmStatic external fun nativeBeginLayerAdjust(layerId: Int)
    @JvmStatic external fun nativeEndLayerAdjust()
    @JvmStatic external fun nativeSetBackgroundColor(argbColor: Int)

    @JvmStatic external fun nativeUndo(): Boolean
    @JvmStatic external fun nativeRedo(): Boolean
    @JvmStatic external fun nativeSaveProject(filePath: String): Boolean
    @JvmStatic external fun nativeLoadProject(filePath: String): Boolean
    @JvmStatic external fun nativeExportPng(outputPath: String): Boolean
    @JvmStatic external fun nativeFlushAutosave(): Boolean
    @JvmStatic external fun nativeOnTrimMemory(level: Int)

    @JvmStatic external fun nativeGetStateJson(): String?
}
