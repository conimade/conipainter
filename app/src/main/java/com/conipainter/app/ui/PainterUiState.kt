package com.conipainter.app.ui

import android.content.Context
import android.os.SystemClock
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.GalleryExport
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

enum class ActiveSlider { None, Size, Opacity, BlendStrength, Stabilizer }

/**
 * Transient UI state shared by the compact (phone) and expanded (tablet)
 * screens. Persistent document state lives in the Rust engine and arrives
 * through EngineController snapshots.
 */
class PainterUiState(val controller: EngineController, val compact: Boolean) {
    companion object {
        const val COLOR_FLOAT_W = 240f
        const val COLOR_FLOAT_H = 314f
        const val LAYER_FLOAT_W = 280f
        const val LAYER_FLOAT_H = 440f
        const val PAPER_FLOAT_W = 360f
        const val PAPER_FLOAT_H = 540f
        const val IMPASTO_FLOAT_W = 300f
        const val IMPASTO_FLOAT_H = 400f
        const val SNAP_EDGE_DP = 24f
    }

    var activeSlider by mutableStateOf(ActiveSlider.None)
        private set
    /** Left-rail parameter whose horizontal drag popup is currently open. */
    var sliderPopup by mutableStateOf(ActiveSlider.None)
        private set
    private var liveSize by mutableFloatStateOf(24f)
    private var liveOpacity by mutableFloatStateOf(1f)
    private var liveBlendStrength by mutableFloatStateOf(0.5f)

    var colorPopupOpen by mutableStateOf(false)
    /** Compact: bottom layer drawer; tablet: right-side layer panel. */
    var layerPanelOpen by mutableStateOf(!compact)
    var exporting by mutableStateOf(false)
        private set

    // --- v0.2 stabilizer (per-canvas, persisted by the engine) ---
    var stabilizerPanelOpen by mutableStateOf(false)
    private var liveStabilizer by mutableFloatStateOf(0f)
    var stabilizerDragging by mutableStateOf(false)
        private set

    // --- v0.2 eyedropper / long-press magnifier ---
    var eyedropperMode by mutableStateOf(false)
    var loupeVisible by mutableStateOf(false)
    var loupeX by mutableFloatStateOf(0f)
    var loupeY by mutableFloatStateOf(0f)
    var loupeColor by mutableIntStateOf(0)
    var loupeOutside by mutableStateOf(false)

    // --- v0.2 rotation degree capsule / gesture toast ---
    var rotationOverlayDeg by mutableStateOf<Float?>(null)
    var gestureToast by mutableStateOf<String?>(null)

    // --- v0.3 brush library drawer ---
    var brushPanelOpen by mutableStateOf(false)

    // --- v0.8 blender drawer ---
    var blenderPanelOpen by mutableStateOf(false)

    // --- v0.9 real watercolor engine ---
    /** Expanded physical parameter card for the watercolor capsule. */
    var watercolorControlsOpen by mutableStateOf(false)
    /** Brush key whose auto "new watercolor layer" prompt was dismissed. */
    var watercolorPromptDismissedBrush by mutableStateOf<String?>(null)
    /** Incremented on each one-click dry to restart the 300 ms glow sweep. */
    var watercolorDryGlowSeq by mutableIntStateOf(0)

    fun dryWatercolor(): Boolean {
        val ok = controller.dryAllWatercolorLayers()
        if (ok) watercolorDryGlowSeq += 1
        return ok
    }

    // --- v0.3 ColorDrop drag-to-fill + 0.4s tolerance bar ---
    var colorDropActive by mutableStateOf(false)

    // --- v0.5 tablet & stylus (FR-503/504/505) ---
    /** True while a stylus is hovering, drawing, or inside the 350 ms cooldown. */
    var stylusActive by mutableStateOf(false)
    var stylusSettingsOpen by mutableStateOf(false)
    /** Pure-canvas fullscreen (180 ms fade) hides all chrome and system bars. */
    var fullscreen by mutableStateOf(false)
    /** Hardware keyboard Space held -> drag pans the viewport. */
    var spaceHeld by mutableStateOf(false)
    /** Floating (detached) colour wheel window. */
    var colorFloating by mutableStateOf(false)
    var colorFloatX by mutableFloatStateOf(0f)
    var colorFloatY by mutableFloatStateOf(0f)
    /** Floating (detached) layer panel window. */
    var layerFloating by mutableStateOf(false)
    var layerFloatX by mutableFloatStateOf(0f)
    var layerFloatY by mutableFloatStateOf(0f)
    /** v0.7 FR-702: Brush Studio full-screen (compact) / dialog (tablet). */
    var brushStudioOpen by mutableStateOf(false)
    var brushStudioUuid by mutableStateOf<String?>(null)

    fun openBrushStudio(uuid: String) {
        brushStudioUuid = uuid
        brushStudioOpen = true
        brushPanelOpen = false
        paperPanelOpen = false
        impastoPanelOpen = false
        layerPanelOpen = false
        stabilizerPanelOpen = false
    }

    /** v1.0 FR-1001: impasto lighting console (tablet floating panel, compact drawer). */
    var impastoPanelOpen by mutableStateOf(false)
    var impastoFloating by mutableStateOf(false)
    var impastoFloatX by mutableFloatStateOf(0f)
    var impastoFloatY by mutableFloatStateOf(0f)

    fun detachImpastoPanel(x: Float, y: Float) {
        impastoFloating = true
        impastoPanelOpen = true
        impastoFloatX = x
        impastoFloatY = y
    }

    fun dockImpastoPanel() {
        impastoFloating = false
        impastoPanelOpen = true
    }

    /** v0.6 FR-602: paper console drawer (compact) / side panel or floating window (tablet). */
    var paperPanelOpen by mutableStateOf(false)
    var paperFloating by mutableStateOf(false)
    var paperFloatX by mutableFloatStateOf(0f)
    var paperFloatY by mutableFloatStateOf(0f)

    fun toggleFullscreen() {
        fullscreen = !fullscreen
        if (fullscreen) {
            closeSliderPopup()
            colorPopupOpen = false
            colorFloating = false
            stylusSettingsOpen = false
            paperPanelOpen = false
            impastoPanelOpen = false
            brushPanelOpen = false
            brushStudioOpen = false
        }
    }

    fun detachColorPanel(x: Float, y: Float) {
        colorFloating = true
        colorPopupOpen = true
        colorFloatX = x
        colorFloatY = y
    }

    fun dockColorPanel() {
        colorFloating = false
    }

    fun detachLayerPanel(x: Float, y: Float) {
        layerFloating = true
        layerFloatX = x
        layerFloatY = y
    }

    fun dockLayerPanel() {
        layerFloating = false
        layerPanelOpen = true
    }

    fun detachPaperPanel(x: Float, y: Float) {
        paperFloating = true
        paperPanelOpen = true
        paperFloatX = x
        paperFloatY = y
    }

    fun dockPaperPanel() {
        paperFloating = false
        paperPanelOpen = true
    }

    fun clampFloatingPanels(screenW: Float, screenH: Float) {
        if (colorFloating) {
            val maxX = (screenW - COLOR_FLOAT_W).coerceAtLeast(0f)
            val maxY = (screenH - COLOR_FLOAT_H).coerceAtLeast(0f)
            colorFloatX = colorFloatX.coerceIn(0f, maxX)
            colorFloatY = colorFloatY.coerceIn(0f, maxY)
        }
        if (layerFloating) {
            val maxX = (screenW - LAYER_FLOAT_W).coerceAtLeast(0f)
            val maxY = (screenH - LAYER_FLOAT_H).coerceAtLeast(0f)
            layerFloatX = layerFloatX.coerceIn(0f, maxX)
            layerFloatY = layerFloatY.coerceIn(0f, maxY)
        }
        if (paperFloating) {
            val maxX = (screenW - PAPER_FLOAT_W).coerceAtLeast(0f)
            val maxY = (screenH - PAPER_FLOAT_H).coerceAtLeast(0f)
            paperFloatX = paperFloatX.coerceIn(0f, maxX)
            paperFloatY = paperFloatY.coerceIn(0f, maxY)
        }
        if (impastoFloating) {
            val maxX = (screenW - IMPASTO_FLOAT_W).coerceAtLeast(0f)
            val maxY = (screenH - IMPASTO_FLOAT_H).coerceAtLeast(0f)
            impastoFloatX = impastoFloatX.coerceIn(0f, maxX)
            impastoFloatY = impastoFloatY.coerceIn(0f, maxY)
        }
    }

    fun snapColorPanelIfNearEdge(screenW: Float): Boolean {
        if (!colorFloating) return false
        val right = screenW - (colorFloatX + COLOR_FLOAT_W)
        if (colorFloatX < SNAP_EDGE_DP || right < SNAP_EDGE_DP) {
            colorFloating = false
            return true
        }
        return false
    }

    fun snapLayerPanelIfNearEdge(screenW: Float): Boolean {
        if (!layerFloating) return false
        val right = screenW - (layerFloatX + LAYER_FLOAT_W)
        if (layerFloatX < SNAP_EDGE_DP || right < SNAP_EDGE_DP) {
            layerFloating = false
            layerPanelOpen = true
            return true
        }
        return false
    }

    fun snapPaperPanelIfNearEdge(screenW: Float): Boolean {
        if (!paperFloating) return false
        val right = screenW - (paperFloatX + PAPER_FLOAT_W)
        if (paperFloatX < SNAP_EDGE_DP || right < SNAP_EDGE_DP) {
            paperFloating = false
            paperPanelOpen = true
            return true
        }
        return false
    }

    fun snapImpastoPanelIfNearEdge(screenW: Float): Boolean {
        if (!impastoFloating) return false
        val right = screenW - (impastoFloatX + IMPASTO_FLOAT_W)
        if (impastoFloatX < SNAP_EDGE_DP || right < SNAP_EDGE_DP) {
            impastoFloating = false
            impastoPanelOpen = true
            return true
        }
        return false
    }

    var colorDropX by mutableFloatStateOf(0f)
    var colorDropY by mutableFloatStateOf(0f)
    var colorDropToleranceMode by mutableStateOf(false)
    var colorDropTolerance by mutableFloatStateOf(0.2f)
    private var colorDropArgb by mutableIntStateOf(0xFF1E1E24.toInt())
    val colorDropColor: Int get() = colorDropArgb
    private var colorDropStartX = 0f
    private var colorDropInitialTol = 0.2f
    private var colorDropCanvasX = 0f
    private var colorDropCanvasY = 0f
    private var colorDropPreviewActive = false
    private var colorDropPreviewTol = -1f
    private var colorDropLastPreviewMs = 0L

    val sizeDisplay: Float
        get() = if (activeSlider == ActiveSlider.Size) liveSize else controller.state.activeSize
    val opacityDisplay: Float
        get() = if (activeSlider == ActiveSlider.Opacity) liveOpacity else controller.state.activeOpacity
    /** v0.8: the second toolbar slider becomes 混色力度 while BLENDER is active. */
    val blendStrengthDisplay: Float
        get() = if (activeSlider == ActiveSlider.BlendStrength) liveBlendStrength else controller.state.blenderStrength
    val blenderActive: Boolean
        get() = controller.state.tool == 4
    val stabilizerDisplay: Float
        get() = if (stabilizerDragging) liveStabilizer else controller.state.stabilizerLevel

    fun toggleSliderPopup(kind: ActiveSlider) {
        if (sliderPopup == kind) {
            closeSliderPopup()
            return
        }
        if (activeSlider != ActiveSlider.None) endSlider()
        if (stabilizerDragging) endStabilizer()
        sliderPopup = kind
    }

    fun closeSliderPopup() {
        if (activeSlider != ActiveSlider.None) endSlider()
        if (stabilizerDragging) endStabilizer()
        sliderPopup = ActiveSlider.None
    }

    fun beginSlider(kind: ActiveSlider) {
        val st = controller.state
        liveSize = st.activeSize
        liveOpacity = st.activeOpacity
        liveBlendStrength = st.blenderStrength
        activeSlider = kind
    }

    fun dragSize(v: Float) {
        if (activeSlider != ActiveSlider.Size) return
        // Quantize to whole pixels (1px step) across the 1..300px range.
        liveSize = v.coerceIn(1f, 300f).roundToInt().coerceIn(1, 300).toFloat()
        controller.setBrushParamsLive(liveSize, liveOpacity)
    }

    fun dragOpacity(v: Float) {
        if (activeSlider != ActiveSlider.Opacity) return
        // Quantize to whole percentages (1% step) across the 1..100% range.
        val pct = (v.coerceIn(0.01f, 1f) * 100f).roundToInt().coerceIn(1, 100)
        liveOpacity = pct / 100f
        controller.setBrushParamsLive(liveSize, liveOpacity)
    }

    fun dragBlendStrength(v: Float) {
        if (activeSlider != ActiveSlider.BlendStrength) return
        liveBlendStrength = v.coerceIn(0.01f, 1f)
        controller.setBlenderStrengthLive(liveBlendStrength)
    }

    fun endSlider() {
        if (activeSlider == ActiveSlider.None) return
        controller.refresh()
        activeSlider = ActiveSlider.None
    }

    fun beginStabilizer() {
        liveStabilizer = controller.state.stabilizerLevel
        stabilizerDragging = true
    }

    fun dragStabilizer(v: Float) {
        if (!stabilizerDragging) return
        // Quantize to whole percentages (1% step) across 0..100%.
        val pct = (v.coerceIn(0f, 1f) * 100f).roundToInt().coerceIn(0, 100)
        liveStabilizer = pct / 100f
        controller.setStabilizerLevelLive(liveStabilizer)
    }

    fun endStabilizer() {
        if (!stabilizerDragging) return
        controller.refresh()
        stabilizerDragging = false
    }

    // --- eyedropper helpers (called from PainterSurfaceView) ---

    fun showLoupe(x: Float, y: Float, argb: Int) {
        loupeX = x
        loupeY = y
        loupeVisible = true
        loupeOutside = argb == 0 || (argb ushr 24) == 0
        if (!loupeOutside) loupeColor = argb
    }

    fun hideLoupe() {
        loupeVisible = false
        loupeOutside = false
    }

    fun startEyedropper() {
        eyedropperMode = true
    }

    fun toggleEyedropper() {
        val next = !eyedropperMode
        eyedropperMode = next
        if (!next) hideLoupe()
    }

    /** Confirms a picked colour and automatically returns to the brush. */
    fun confirmPick(argb: Int) {
        if (argb != 0 && (argb ushr 24) != 0) {
            controller.setColor(argb)
            controller.setTool(0)
        }
        eyedropperMode = false
        hideLoupe()
    }

    // --- ColorDrop drag-to-fill helpers (called from ColorBall gesture) ---

    fun beginColorDrop(x: Float, y: Float, argb: Int) {
        colorDropActive = true
        colorDropToleranceMode = false
        colorDropX = x
        colorDropY = y
        colorDropArgb = argb or 0xFF000000.toInt()
        colorDropPreviewActive = false
        colorDropPreviewTol = -1f
        colorDropTolerance = controller.state.fillTolerance.coerceIn(0f, 1f)
    }

    fun moveColorDrop(x: Float, y: Float) {
        colorDropX = x
        colorDropY = y
    }

    fun isOverCanvas(xPx: Float, yPx: Float, widthPx: Float, heightPx: Float, density: Float): Boolean {
        val left = (if (compact) 42f else 64f) * density
        val right = if (!compact && layerPanelOpen) 280f * density else 0f
        val top = (48f + 34f) * density
        val bottom = (if (compact) 56f + 34f else 16f) * density
        return xPx >= left && xPx <= widthPx - right && yPx >= top && yPx <= heightPx - bottom
    }

    fun activateColorDropTolerance(startX: Float, canvasX: Float, canvasY: Float) {
        if (!colorDropActive) return
        colorDropToleranceMode = true
        colorDropStartX = startX
        colorDropInitialTol = controller.state.fillTolerance.coerceIn(0f, 1f)
        colorDropTolerance = colorDropInitialTol
        colorDropCanvasX = canvasX
        colorDropCanvasY = canvasY
        colorDropPreviewActive = false
        colorDropPreviewTol = -1f
        colorDropLastPreviewMs = 0L
    }

    fun updateColorDropTolerance(screenX: Float, screenWidthPx: Float) {
        if (!colorDropToleranceMode) return
        val span = (screenWidthPx * 0.72f).coerceAtLeast(120f)
        val tol = (colorDropInitialTol + (screenX - colorDropStartX) / span).coerceIn(0f, 1f)
        colorDropTolerance = tol
        val now = SystemClock.uptimeMillis()
        if (now - colorDropLastPreviewMs < 80L) return
        if (kotlin.math.abs(tol - colorDropPreviewTol) < 0.004f) return
        applyColorDropPreview(tol)
    }

    private fun applyColorDropPreview(tol: Float) {
        colorDropLastPreviewMs = SystemClock.uptimeMillis()
        if (colorDropPreviewActive) {
            controller.undo()
        }
        val before = controller.state.undoDepth
        val sampleAll = controller.state.fillSampleAllLayers
        val result = controller.floodFillAtCanvas(
            colorDropCanvasX, colorDropCanvasY, colorDropArgb, tol, sampleAll
        )
        colorDropPreviewActive = result >= 0 && controller.state.undoDepth > before
        colorDropPreviewTol = tol
    }

    /** Called on finger release in tolerance-adjust mode. Leaves one fill on the undo stack. */
    fun confirmColorDropTolerance() {
        if (!colorDropToleranceMode) return
        if (!colorDropPreviewActive || kotlin.math.abs(colorDropPreviewTol - colorDropTolerance) >= 0.004f) {
            applyColorDropPreview(colorDropTolerance)
        }
        resetColorDrop()
    }

    /** Immediate ColorDrop drop at the given canvas position. */
    fun dropColorFill(canvasX: Float, canvasY: Float) {
        val st = controller.state
        val tol = if (colorDropToleranceMode) colorDropTolerance else st.fillTolerance
        controller.floodFillAtCanvas(
            canvasX, canvasY, colorDropArgb, tol, st.fillSampleAllLayers
        )
        resetColorDrop()
    }

    fun cancelColorDrop() {
        if (colorDropToleranceMode && colorDropPreviewActive) {
            controller.undo()
        }
        resetColorDrop()
    }

    private fun resetColorDrop() {
        colorDropActive = false
        colorDropToleranceMode = false
        colorDropPreviewActive = false
        colorDropPreviewTol = -1f
    }

    fun startExport(context: Context, scope: CoroutineScope) {
        startExportInternal(context, scope) { GalleryExport.exportPng(context, controller) }
    }

    fun startExportPsd(context: Context, scope: CoroutineScope) {
        startExportInternal(context, scope) { GalleryExport.exportPsd(context, controller) }
    }

    private fun startExportInternal(
        context: Context,
        scope: CoroutineScope,
        export: suspend () -> String?
    ) {
        if (exporting) return
        val free = context.filesDir.usableSpace
        if (free > 0L && free < GalleryExport.MIN_FREE_BYTES) {
            Toast.makeText(context, "存储空间不足 20MB，无法导出", Toast.LENGTH_SHORT).show()
            return
        }
        exporting = true
        scope.launch {
            val msg = export()
            exporting = false
            if (msg != null) Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
            controller.refresh()
        }
    }
}

/**
 * Swallows every pointer event that reaches this node so touches on bars,
 * panels, drawers and popup chrome never fall through to the SurfaceView.
 * Consumption happens in the Final pass, after every child gesture detector
 * has processed its Main pass, so nested sliders and buttons keep working
 * normally while stray touches never reach the canvas view underneath.
 */
/** Mirrors the Rust viewport inverse transform (screen px -> canvas px). */
/** Non-linear size slider mappings (mirror of Rust brush_preset helpers). */
fun sizeSliderTToSize(t: Float): Float {
    val tc = if (t.isFinite()) t.coerceIn(0f, 1f) else 0f
    return if (tc <= 0.5f) 1f + (tc / 0.5f) * 29f else 30f + ((tc - 0.5f) / 0.5f) * 270f
}

fun sizeToSliderT(size: Float): Float {
    val s = if (size.isFinite()) size.coerceIn(1f, 300f) else 1f
    return if (s <= 30f) ((s - 1f) / 29f) * 0.5f else 0.5f + ((s - 30f) / 270f) * 0.5f
}

/**
 * Converts a root/screen pixel coordinate to a canvas coordinate, returning
 * null when the point falls outside the canvas bounds (used by ColorDrop).
 */
fun screenToCanvasIfInside(
    controller: EngineController,
    sx: Float,
    sy: Float
): Pair<Float, Float>? {
    val st = controller.state
    val vw = if (st.viewW > 0f) st.viewW else return null
    val vh = if (st.viewH > 0f) st.viewH else return null
    val p = screenToCanvasPoint(
        st.zoom, st.rotationDeg, st.panX, st.panY, vw, vh,
        st.canvasWidth, st.canvasHeight, sx, sy
    )
    if (p.first < 0f || p.second < 0f || p.first >= st.canvasWidth || p.second >= st.canvasHeight) {
        return null
    }
    return p
}

fun screenToCanvasPoint(
    zoom: Float,
    rotationDeg: Float,
    panX: Float,
    panY: Float,
    viewW: Float,
    viewH: Float,
    canvasW: Int,
    canvasH: Int,
    sx: Float,
    sy: Float
): Pair<Float, Float> {
    val vw = if (viewW > 0f) viewW else canvasW.toFloat()
    val vh = if (viewH > 0f) viewH else canvasH.toFloat()
    val cw = canvasW.coerceAtLeast(1).toFloat()
    val ch = canvasH.coerceAtLeast(1).toFloat()
    val fit = kotlin.math.min(vw, vh) * 0.84f / kotlin.math.max(cw, ch)
    val eff = fit * zoom
    if (eff <= 1e-6f) return Pair(cw * 0.5f, ch * 0.5f)
    val rot = Math.toRadians(rotationDeg.toDouble()).toFloat()
    val ox = sx - vw * 0.5f - panX
    val oy = sy - vh * 0.5f - panY
    val c = kotlin.math.cos(-rot.toDouble()).toFloat()
    val s = kotlin.math.sin(-rot.toDouble()).toFloat()
    val rx = ox * c - oy * s
    val ry = ox * s + oy * c
    return Pair(rx / eff + cw * 0.5f, ry / eff + ch * 0.5f)
}

fun Modifier.blockCanvasTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Final)
            event.changes.forEach { it.consume() }
        }
    }
}