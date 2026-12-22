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
    @JvmStatic external fun nativeUpdateViewportFull(scale: Float, rotationRad: Float, translateX: Float, translateY: Float)
    @JvmStatic external fun nativeResetViewport()
    @JvmStatic external fun nativeResetViewportFit()

    @JvmStatic external fun nativeSetStabilizerLevel(level: Float)
    @JvmStatic external fun nativeSampleColorAtScreen(screenX: Float, screenY: Float): Int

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
    @JvmStatic external fun nativeExportPsd(outputPath: String): Boolean
    @JvmStatic external fun nativeFlushAutosave(): Boolean
    @JvmStatic external fun nativeOnTrimMemory(level: Int)

    @JvmStatic external fun nativeGetStateJson(): String?

    // ---------------------------------------------------------- v0.2 gallery

    @JvmStatic external fun nativeNewProjectPath(): String?
    @JvmStatic external fun nativeCreateNewCanvas(
        width: Int, height: Int, dpi: Int, bgColor: Int, filePath: String, name: String
    ): Boolean
    @JvmStatic external fun nativeOpenProject(filePath: String): Boolean
    @JvmStatic external fun nativeCloseProject(): Boolean
    @JvmStatic external fun nativeExtractThumbnailJpeg(projectPath: String): ByteArray?
    @JvmStatic external fun nativeReadProjectMeta(projectPath: String): String?
    @JvmStatic external fun nativeRenameProject(projectPath: String, name: String): Boolean
    @JvmStatic external fun nativeDuplicateProject(srcPath: String, dstPath: String, name: String): Boolean
    @JvmStatic external fun nativeExportProjectPng(projectPath: String, outputPath: String): Boolean
    @JvmStatic external fun nativeExportProjectPsd(projectPath: String, outputPath: String): Boolean
    @JvmStatic external fun nativeImportPsdToProject(psdPath: String, projectPath: String, name: String): Boolean
    @JvmStatic external fun nativeMigrateLegacyAutosave(storageDir: String): String?

    // ---------------------------------------------------------- v0.3 brushes & fill

    @JvmStatic external fun nativeSelectBrushPreset(brushId: Int)
    @JvmStatic external fun nativeGetBrushPresetParams(brushId: Int): FloatArray
    @JvmStatic external fun nativeResetBrushPreset(brushId: Int)
    @JvmStatic external fun nativeSetFillOptions(tolerance: Float, sampleAllLayers: Boolean)
    @JvmStatic external fun nativeFloodFillAtCanvas(
        canvasX: Float,
        canvasY: Float,
        argbColor: Int,
        tolerance: Float,
        sampleAllLayers: Boolean
    ): Int

    // ---------------------------------------------------------- v0.4 layers & blend modes

    @JvmStatic external fun nativeSetLayerBlendMode(layerId: Int, blendMode: Int): Boolean
    @JvmStatic external fun nativePreviewLayerBlendMode(layerId: Int, blendMode: Int)
    @JvmStatic external fun nativeCancelLayerBlendPreview(layerId: Int)
    @JvmStatic external fun nativeSetLayerAlphaLocked(layerId: Int, locked: Boolean): Boolean
    @JvmStatic external fun nativeMoveLayer(fromIndex: Int, toIndex: Int): Boolean
    @JvmStatic external fun nativeDuplicateLayer(layerId: Int): Int
    @JvmStatic external fun nativeMergeLayerDown(layerId: Int): Boolean
    @JvmStatic external fun nativeMergeVisibleLayers(): Boolean
    @JvmStatic external fun nativeClearLayer(layerId: Int): Boolean
    @JvmStatic external fun nativeRenderLayerThumbnail(layerId: Int, sizePx: Int): IntArray?

    // ---------------------------------------------------------- v0.5 stylus & tablet

    /**
     * FR-501: batched historical + predicted stylus samples.
     * packedSamples: 6 floats per sample [x, y, pressure, tilt, orientation, isPredicted].
     */
    @JvmStatic external fun nativeOnStylusBatchEvent(
        action: Int,
        packedSamples: FloatArray,
        sampleCount: Int,
        isEraserTip: Boolean
    )

    /** FR-504: stylus hover state in surface pixels + radians. */
    @JvmStatic external fun nativeOnHoverEvent(
        isHovering: Boolean,
        screenX: Float,
        screenY: Float,
        tiltRad: Float,
        orientationRad: Float
    )

    /** FR-502: cubic Bezier pressure curve control points. */
    @JvmStatic external fun nativeSetPressureCurve(p1x: Float, p1y: Float, p2x: Float, p2y: Float)

    /** FR-505: keyboard [ / ] brush size step. */
    @JvmStatic external fun nativeAdjustBrushSizeByStep(deltaStep: Float)

    /** FR-503/504: palm rejection mode (0 smart / 1 stylus-only), side button action, hover cursor. */
    @JvmStatic external fun nativeSetStylusSettings(
        palmMode: Int,
        sideButtonAction: Int,
        hoverCursorEnabled: Boolean
    )
}