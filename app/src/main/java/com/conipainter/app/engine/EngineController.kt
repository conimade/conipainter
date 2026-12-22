package com.conipainter.app.engine

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject

data class LayerUi(
    val id: Int,
    val name: String,
    val isVisible: Boolean,
    val isLocked: Boolean,
    val opacity: Float,
    val solidColor: Int,
    val isBackground: Boolean,
    val selected: Boolean,
    val tileCount: Int
)

data class UiMessage(val seq: Long, val text: String)

data class UiState(
    val canvasWidth: Int = 2048,
    val canvasHeight: Int = 2048,
    val dpi: Int = 300,
    val tool: Int = 0,
    val brushSize: Float = 24f,
    val brushOpacity: Float = 1f,
    val eraserSize: Float = 40f,
    val eraserOpacity: Float = 1f,
    val activeSize: Float = 24f,
    val activeOpacity: Float = 1f,
    val colorArgb: Int = 0xFF1E1E24.toInt(),
    val layers: List<LayerUi> = emptyList(),
    val activeLayerId: Int = 2,
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
    val undoDepth: Int = 0,
    val redoDepth: Int = 0,
    val zoom: Float = 1f,
    val rotationDeg: Float = 0f,
    val stabilizerLevel: Float = 0f,
    val effScale: Float = 0f,
    val panX: Float = 0f,
    val panY: Float = 0f,
    val viewW: Float = 0f,
    val viewH: Float = 0f,
    val projectName: String = "",
    val projectPath: String = "",
    val savedSeq: Long = 0,
    val lastSaveOk: Boolean = true,
    val messages: List<UiMessage> = emptyList(),
    val maxDrawLayers: Int = 10,
    val drawLayerCount: Int = 1,
    val loaded: Boolean = false
)

/**
 * Thin observable bridge over the Rust engine. A periodic poller in the UI
 * pulls nativeGetStateJson(); every command wrapper refreshes immediately so
 * button state reacts within the same frame.
 */
class EngineController {
    var state by mutableStateOf(UiState())
        private set

    private var adjustingLayerId: Int? = null

    fun refresh() {
        val json = try {
            ConiPainterJNI.nativeGetStateJson()
        } catch (_: Throwable) {
            null
        } ?: return
        if (json.length < 5) return
        try {
            state = parse(json)
        } catch (_: Throwable) {
            // Keep the previous snapshot if a partial reply is ever observed.
        }
    }

    private fun parse(json: String): UiState {
        val o = JSONObject(json)
        val layersJson = o.optJSONArray("layers") ?: JSONArray()
        val layers = ArrayList<LayerUi>(layersJson.length())
        for (i in 0 until layersJson.length()) {
            val l = layersJson.optJSONObject(i) ?: continue
            layers.add(
                LayerUi(
                    id = l.optInt("id"),
                    name = l.optString("name"),
                    isVisible = l.optBoolean("isVisible", true),
                    isLocked = l.optBoolean("isLocked", false),
                    opacity = l.optDouble("opacity", 1.0).toFloat(),
                    solidColor = l.optLong("solidColor", 0xFFFFFFFFL).toInt(),
                    isBackground = l.optBoolean("isBackground", false),
                    selected = l.optBoolean("selected", false),
                    tileCount = l.optInt("tileCount", 0)
                )
            )
        }
        val messagesJson = o.optJSONArray("messages") ?: JSONArray()
        val messages = ArrayList<UiMessage>(messagesJson.length())
        for (i in 0 until messagesJson.length()) {
            val m = messagesJson.optJSONObject(i) ?: continue
            messages.add(UiMessage(m.optLong("seq"), m.optString("text")))
        }
        return UiState(
            canvasWidth = o.optInt("canvasWidth", 2048),
            canvasHeight = o.optInt("canvasHeight", 2048),
            dpi = o.optInt("dpi", 300),
            tool = o.optInt("tool", 0),
            brushSize = o.optDouble("brushSize", 24.0).toFloat(),
            brushOpacity = o.optDouble("brushOpacity", 1.0).toFloat(),
            eraserSize = o.optDouble("eraserSize", 40.0).toFloat(),
            eraserOpacity = o.optDouble("eraserOpacity", 1.0).toFloat(),
            activeSize = o.optDouble("activeSize", 24.0).toFloat(),
            activeOpacity = o.optDouble("activeOpacity", 1.0).toFloat(),
            colorArgb = o.optLong("colorArgb").toInt(),
            layers = layers,
            activeLayerId = o.optInt("activeLayerId", 2),
            canUndo = o.optBoolean("canUndo", false),
            canRedo = o.optBoolean("canRedo", false),
            undoDepth = o.optInt("undoDepth", 0),
            redoDepth = o.optInt("redoDepth", 0),
            zoom = o.optDouble("zoom", 1.0).toFloat(),
            rotationDeg = o.optDouble("rotationDeg", 0.0).toFloat(),
            stabilizerLevel = o.optDouble("stabilizerLevel", 0.0).toFloat(),
            effScale = o.optDouble("effScale", 0.0).toFloat(),
            panX = o.optDouble("panX", 0.0).toFloat(),
            panY = o.optDouble("panY", 0.0).toFloat(),
            viewW = o.optDouble("viewW", 0.0).toFloat(),
            viewH = o.optDouble("viewH", 0.0).toFloat(),
            projectName = o.optString("projectName", ""),
            projectPath = o.optString("projectPath", ""),
            savedSeq = o.optLong("savedSeq", 0),
            lastSaveOk = o.optBoolean("lastSaveOk", true),
            messages = messages,
            maxDrawLayers = o.optInt("maxDrawLayers", 10),
            drawLayerCount = o.optInt("drawLayerCount", 1),
            loaded = true
        )
    }

    // ------------------------------------------------------------ tools

    fun setTool(tool: Int) {
        // Each tool remembers its own size/opacity inside the engine; only
        // switch tool type and let the next snapshot report its parameters.
        ConiPainterJNI.nativeSetToolType(tool)
        refresh()
    }

    /** Live slider update without blocking on a state snapshot round-trip. */
    fun setBrushParamsLive(size: Float, opacity: Float) {
        ConiPainterJNI.nativeSetBrushParams(
            size.coerceIn(1f, 200f),
            opacity.coerceIn(0f, 1f),
            state.colorArgb
        )
    }

    fun setActiveSize(size: Float) {
        val clamped = size.coerceIn(1f, 200f)
        ConiPainterJNI.nativeSetBrushParams(clamped, state.activeOpacity, state.colorArgb)
        refresh()
    }

    fun setActiveOpacity(opacity: Float) {
        val clamped = opacity.coerceIn(0f, 1f)
        ConiPainterJNI.nativeSetBrushParams(state.activeSize, clamped, state.colorArgb)
        refresh()
    }

    fun setColor(argb: Int) {
        ConiPainterJNI.nativeSetBrushParams(state.activeSize, state.activeOpacity, argb or 0xFF000000.toInt())
        refresh()
    }

    // ------------------------------------------------------------ stabilizer

    /** Live update while dragging the 0-100% stabilizer slider. */
    fun setStabilizerLevelLive(level: Float) {
        ConiPainterJNI.nativeSetStabilizerLevel(level.coerceIn(0f, 1f))
    }

    fun setStabilizerLevel(level: Float) {
        setStabilizerLevelLive(level)
        refresh()
    }

    // ------------------------------------------------------------ eyedropper

    /**
     * Samples the composited on-screen colour at the given surface pixel.
     * Returns 0 when the point is outside the canvas.
     */
    fun sampleColorAtScreen(x: Float, y: Float): Int =
        ConiPainterJNI.nativeSampleColorAtScreen(x, y)

    // ------------------------------------------------------------ history

    fun undo(): Boolean {
        val ok = ConiPainterJNI.nativeUndo()
        refresh()
        return ok
    }

    fun redo(): Boolean {
        val ok = ConiPainterJNI.nativeRedo()
        refresh()
        return ok
    }

    // ------------------------------------------------------------ layers

    fun addLayer(): Int {
        val id = ConiPainterJNI.nativeAddLayer()
        refresh()
        return id
    }

    fun deleteLayer(id: Int): Boolean {
        val ok = ConiPainterJNI.nativeDeleteLayer(id)
        refresh()
        return ok
    }

    fun selectLayer(id: Int) {
        ConiPainterJNI.nativeSelectLayer(id)
        refresh()
    }

    fun setLayerVisibility(id: Int, visible: Boolean) {
        ConiPainterJNI.nativeSetLayerVisibility(id, visible)
        refresh()
    }

    /** Call once when a drag starts (or when the first change arrives). */
    fun beginLayerOpacity(id: Int) {
        if (adjustingLayerId == id) return
        if (adjustingLayerId != null) endLayerOpacity()
        adjustingLayerId = id
        ConiPainterJNI.nativeBeginLayerAdjust(id)
    }

    /** Live update during drag; no snapshot refresh to keep 60 fps dragging. */
    fun setLayerOpacityLive(id: Int, opacity: Float) {
        ConiPainterJNI.nativeSetLayerOpacity(id, opacity.coerceIn(0f, 1f))
    }

    /** Ends the drag and commits exactly one undo step. */
    fun endLayerOpacity() {
        if (adjustingLayerId == null) return
        adjustingLayerId = null
        ConiPainterJNI.nativeEndLayerAdjust()
        refresh()
    }

    fun setBackgroundColor(argb: Int) {
        ConiPainterJNI.nativeSetBackgroundColor(argb)
        refresh()
    }

    // ------------------------------------------------------------ viewport

    fun updateViewportFull(zoom: Float, rotationRad: Float, panX: Float, panY: Float) {
        ConiPainterJNI.nativeUpdateViewportFull(zoom, rotationRad, panX, panY)
    }

    fun resetViewport() {
        ConiPainterJNI.nativeResetViewport()
        refresh()
    }

    fun resetViewportFit() {
        ConiPainterJNI.nativeResetViewportFit()
        refresh()
    }
}