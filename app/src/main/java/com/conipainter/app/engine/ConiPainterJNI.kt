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

    // ---------------------------------------------------------- v1.0.2 Willow Leaf Brush

    /** FR-WL02/FR-WL03: Willow Leaf (lasso fill) exclusive Brush Studio params. */
    @JvmStatic external fun nativeSetWillowBrushParams(
        enabled: Boolean,
        fillMode: Int,
        windingRule: Int,
        maxWidthPx: Float,
        taperSharpness: Float,
        contourSmooth: Float,
        edgeFeatherPx: Float,
        isEraser: Boolean
    )

    // ---------------------------------------------------------- v0.8 blenders

    /** FR-801: select one of the 6 blender presets (also switches toolType to 4). */
    @JvmStatic external fun nativeSelectBlenderPreset(blenderId: Int)

    /** FR-802: live 混色物理 sliders (resaturation / bleed / drag / all layers). */
    @JvmStatic external fun nativeSetBrushBlendParams(
        resaturation: Float,
        bleed: Float,
        pickupDrag: Float,
        sampleAllLayers: Boolean
    )

    /** FR-802: enable/disable pigment pickup for the selected Brush Studio brush. */
    @JvmStatic external fun nativeSetBrushBlendEnabled(enabled: Boolean)

    /** FR-801: toolbar 混色力度 (0.01 ~ 1.0, shown as 1% ~ 100%). */
    @JvmStatic external fun nativeSetBlenderStrength(strength: Float)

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
     * packedSamples: 7 floats per sample [x, y, pressure, tilt, orientation, isPredicted, timestampMs].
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

    // ---------------------------------------------------------- v0.6 paper grain system

    /** FR-601/FR-602: one-tap paper switch (0..14 built-in, 100 custom). */
    @JvmStatic external fun nativeSetActivePaper(paperId: Int)

    /** FR-602: live paper scale / contrast / brightness / rotation / invert / relief. */
    @JvmStatic external fun nativeUpdatePaperParams(
        scale: Float,
        contrast: Float,
        brightness: Float,
        angleDeg: Float,
        invert: Boolean,
        showRelief: Boolean
    )

    /** FR-602: per-brush paper grain linkage. */
    @JvmStatic external fun nativeSetBrushGrainParams(
        enabled: Boolean,
        penetration: Float,
        pressureWeight: Float
    )

    /** FR-604: import a temporary PNG as a seamless 512x512 custom paper. */
    @JvmStatic external fun nativeImportCustomPaper(imagePath: String): Boolean

    /** FR-601: grayscale relief thumbnail (sizePx * sizePx straight ARGB). */
    @JvmStatic external fun nativeRenderPaperThumbnail(paperId: Int, sizePx: Int): IntArray?

    /** FR-602: 120dp live light/medium/heavy pressure macro preview. */
    @JvmStatic external fun nativeRenderPaperPreview(widthPx: Int, heightPx: Int): IntArray?

    // ---------------------------------------------------------- v0.7 Brush Studio & .conibrush

    @JvmStatic external fun nativeSelectBrush(brushUuid: String): Boolean
    @JvmStatic external fun nativeGetSelectedBrushUuid(): String?
    @JvmStatic external fun nativeGetAllBrushesJson(): String?
    @JvmStatic external fun nativeGetBrushGroupsJson(): String?
    @JvmStatic external fun nativeGetBrushDescriptorJson(brushUuid: String): String?
    @JvmStatic external fun nativeUpdateBrushDescriptorJson(brushUuid: String, jsonPayload: String): Boolean
    @JvmStatic external fun nativeUpdateActiveBrushJson(jsonPayload: String): Boolean
    @JvmStatic external fun nativeDuplicateBrush(brushUuid: String): String?
    @JvmStatic external fun nativeResetBuiltInBrush(brushUuid: String): Boolean
    @JvmStatic external fun nativeDeleteCustomBrush(brushUuid: String): Boolean
    @JvmStatic external fun nativeImportCustomDabShape(brushUuid: String, imagePath: String): Boolean
    @JvmStatic external fun nativeImportCustomDabShapeWithInvert(
        brushUuid: String,
        imagePath: String,
        invert: Boolean
    ): Boolean
    @JvmStatic external fun nativeExportBrushPack(brushUuids: Array<String>, outputPath: String): Boolean
    @JvmStatic external fun nativeImportBrushPack(filePath: String): Int
    @JvmStatic external fun nativeCreateBrushGroup(name: String): String?
    @JvmStatic external fun nativeRenameBrushGroup(groupId: String, name: String): Boolean
    @JvmStatic external fun nativeDeleteBrushGroup(groupId: String): Boolean
    @JvmStatic external fun nativeAssignBrushGroup(brushUuid: String, groupId: String): Boolean

    // ---------------------------------------------------------- v0.9 real watercolor engine

    /** FR-901/903: create a dedicated watercolor physics layer, returns layer id or -1. */
    @JvmStatic external fun nativeAddWatercolorLayer(): Int

    /** FR-902: live watercolor physics parameters (wetness/diffusion/fringe/absorbency). */
    @JvmStatic external fun nativeSetWatercolorParams(
        wetness: Float,
        diffusionSpeed: Float,
        fringeIntensity: Float,
        paperAbsorbency: Float
    )

    /** FR-902: pigment density helper (0.1..1.0) for full physics control. */
    @JvmStatic external fun nativeSetWatercolorParamsFull(
        wetness: Float,
        diffusionSpeed: Float,
        fringeIntensity: Float,
        paperAbsorbency: Float,
        pigmentDensity: Float
    ): Boolean

    /** FR-903: one-click dry/bake the active watercolor layer. */
    @JvmStatic external fun nativeDryActiveWatercolorLayer(): Boolean

    /** FR-903: bake every still-wet watercolor layer. */
    @JvmStatic external fun nativeDryAllWatercolorLayers(): Boolean

    /** FR-903: whether a layer still has active flowing wet tiles. */
    @JvmStatic external fun nativeIsLayerWet(layerId: Int): Boolean

    /** FR-903: whether a layer is a dedicated watercolor layer. */
    @JvmStatic external fun nativeIsWatercolorLayer(layerId: Int): Boolean

    /** FR-901: select one of the 5 Real Watercolor brush presets (0..4). */
    @JvmStatic external fun nativeSelectWatercolorBrush(brushIndex: Int): Boolean

    // ---------------------------------------------------------------- v1.0 impasto / clipping / disk-spill undo
    @JvmStatic external fun nativeSetImpastoGlobalSettings(
        enabled: Boolean,
        depthScale: Float,
        glossiness: Float,
        azimuthDeg: Float,
        elevationDeg: Float
    ): Boolean
    @JvmStatic external fun nativeSetLayerClipped(layerId: Int, clipped: Boolean): Boolean
    @JvmStatic external fun nativeGetUndoRedoHistoryCount(): IntArray

}
