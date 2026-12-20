package com.conipainter.app.ui

import android.content.Context
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.GalleryExport
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

enum class ActiveSlider { None, Size, Opacity }

/**
 * Transient UI state shared by the compact (phone) and expanded (tablet)
 * screens. Persistent document state lives in the Rust engine and arrives
 * through EngineController snapshots.
 */
class PainterUiState(val controller: EngineController, val compact: Boolean) {
    var activeSlider by mutableStateOf(ActiveSlider.None)
        private set
    private var liveSize by mutableFloatStateOf(24f)
    private var liveOpacity by mutableFloatStateOf(1f)

    var colorPopupOpen by mutableStateOf(false)
    /** Compact: bottom layer drawer; tablet: right-side layer panel. */
    var layerPanelOpen by mutableStateOf(!compact)
    var exporting by mutableStateOf(false)
        private set

    val sizeDisplay: Float
        get() = if (activeSlider == ActiveSlider.Size) liveSize else controller.state.activeSize
    val opacityDisplay: Float
        get() = if (activeSlider == ActiveSlider.Opacity) liveOpacity else controller.state.activeOpacity

    fun beginSlider(kind: ActiveSlider) {
        val st = controller.state
        liveSize = st.activeSize
        liveOpacity = st.activeOpacity
        activeSlider = kind
    }

    fun dragSize(v: Float) {
        if (activeSlider != ActiveSlider.Size) return
        liveSize = v.coerceIn(1f, 200f)
        controller.setBrushParamsLive(liveSize, liveOpacity)
    }

    fun dragOpacity(v: Float) {
        if (activeSlider != ActiveSlider.Opacity) return
        liveOpacity = v.coerceIn(0f, 1f)
        controller.setBrushParamsLive(liveSize, liveOpacity)
    }

    fun endSlider() {
        if (activeSlider == ActiveSlider.None) return
        controller.refresh()
        activeSlider = ActiveSlider.None
    }

    fun startExport(context: Context, scope: CoroutineScope) {
        if (exporting) return
        val free = context.filesDir.usableSpace
        if (free > 0L && free < GalleryExport.MIN_FREE_BYTES) {
            Toast.makeText(context, "存储空间不足 20MB，无法导出", Toast.LENGTH_SHORT).show()
            return
        }
        exporting = true
        scope.launch {
            val msg = GalleryExport.exportPng(context, controller)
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
fun Modifier.blockCanvasTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Final)
            event.changes.forEach { it.consume() }
        }
    }
}
