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
    val tileCount: Int,
    val blendMode: Int = 0,
    val alphaLocked: Boolean = false,
    val contentRevision: Long = 0
)

data class UiMessage(val seq: Long, val text: String)

data class BrushPresetUi(
    val id: Int,
    val name: String,
    val isEraser: Boolean,
    val size: Float,
    val opacity: Float,
    val defaultSize: Float,
    val defaultOpacity: Float
)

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
    val brushPreset: Int = 0,
    val brushPresets: List<BrushPresetUi> = emptyList(),
    val fillTolerance: Float = 0.2f,
    val fillSampleAllLayers: Boolean = true,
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
    val maxDrawLayers: Int = 30,
    val drawLayerCount: Int = 1,
    // v0.5 stylus & tablet
    val pressureP1X: Float = 1f / 3f,
    val pressureP1Y: Float = 1f / 3f,
    val pressureP2X: Float = 2f / 3f,
    val pressureP2Y: Float = 2f / 3f,
    val palmMode: Int = 0,
    val sideButtonAction: Int = 0,
    val hoverCursorEnabled: Boolean = true,
    val predictedActive: Boolean = false,
    // v0.6 paper grain system
    val activePaper: Int = 2,
    val paperScale: Float = 1f,
    val paperContrast: Float = 1f,
    val paperBrightness: Float = 0f,
    val paperAngleDeg: Float = 0f,
    val paperInvert: Boolean = false,
    val showPaperRelief: Boolean = true,
    val customPaperAvailable: Boolean = false,
    val papers: List<PaperInfoUi> = emptyList(),
    val grainEnabled: Boolean = false,
    val grainPenetration: Float = 0.55f,
    val grainPressureWeight: Float = 0.6f,
    val loaded: Boolean = false
)

data class PaperInfoUi(
    val id: Int,
    val name: String,
    val builtin: Boolean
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

    /** Bumped after a custom paper import so previews/thumbnails refresh. */
    var paperImportEpoch by mutableStateOf(0)
        private set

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
                    tileCount = l.optInt("tileCount", 0),
                    blendMode = l.optInt("blendMode", 0),
                    alphaLocked = l.optBoolean("alphaLocked", false),
                    contentRevision = l.optLong("contentRevision", 0L)
                )
            )
        }
        val presetsJson = o.optJSONArray("brushPresets") ?: JSONArray()
        val presets = ArrayList<BrushPresetUi>(presetsJson.length())
        for (i in 0 until presetsJson.length()) {
            val p = presetsJson.optJSONObject(i) ?: continue
            presets.add(
                BrushPresetUi(
                    id = p.optInt("id"),
                    name = p.optString("name"),
                    isEraser = p.optBoolean("isEraser", false),
                    size = p.optDouble("size", 16.0).toFloat(),
                    opacity = p.optDouble("opacity", 1.0).toFloat(),
                    defaultSize = p.optDouble("defaultSize", 16.0).toFloat(),
                    defaultOpacity = p.optDouble("defaultOpacity", 1.0).toFloat()
                )
            )
        }
        val messagesJson = o.optJSONArray("messages") ?: JSONArray()
        val messages = ArrayList<UiMessage>(messagesJson.length())
        for (i in 0 until messagesJson.length()) {
            val m = messagesJson.optJSONObject(i) ?: continue
            messages.add(UiMessage(m.optLong("seq"), m.optString("text")))
        }
        val paperObj = o.optJSONObject("paper")
        val papersJson = paperObj?.optJSONArray("papers") ?: JSONArray()
        val papers = ArrayList<PaperInfoUi>(papersJson.length())
        for (i in 0 until papersJson.length()) {
            val p = papersJson.optJSONObject(i) ?: continue
            papers.add(
                PaperInfoUi(
                    id = p.optInt("id"),
                    name = p.optString("name"),
                    builtin = p.optBoolean("builtin", true)
                )
            )
        }
        val grainObj = o.optJSONObject("brushGrain")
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
            brushPreset = o.optInt("brushPreset", 0),
            brushPresets = presets,
            fillTolerance = o.optDouble("fillTolerance", 0.2).toFloat(),
            fillSampleAllLayers = o.optBoolean("fillSampleAllLayers", true),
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
            maxDrawLayers = o.optInt("maxDrawLayers", 30),
            drawLayerCount = o.optInt("drawLayerCount", 1),
            pressureP1X = o.optDouble("pressureP1X", 1.0 / 3.0).toFloat(),
            pressureP1Y = o.optDouble("pressureP1Y", 1.0 / 3.0).toFloat(),
            pressureP2X = o.optDouble("pressureP2X", 2.0 / 3.0).toFloat(),
            pressureP2Y = o.optDouble("pressureP2Y", 2.0 / 3.0).toFloat(),
            palmMode = o.optInt("palmMode", 0),
            sideButtonAction = o.optInt("sideButtonAction", 0),
            hoverCursorEnabled = o.optBoolean("hoverCursorEnabled", true),
            predictedActive = o.optBoolean("predictedActive", false),
            activePaper = paperObj?.optInt("activePaper", 2) ?: 2,
            paperScale = (paperObj?.optDouble("scale", 1.0) ?: 1.0).toFloat(),
            paperContrast = (paperObj?.optDouble("contrast", 1.0) ?: 1.0).toFloat(),
            paperBrightness = (paperObj?.optDouble("brightness", 0.0) ?: 0.0).toFloat(),
            paperAngleDeg = (paperObj?.optDouble("angleDeg", 0.0) ?: 0.0).toFloat(),
            paperInvert = paperObj?.optBoolean("invert", false) ?: false,
            showPaperRelief = paperObj?.optBoolean("showPaperRelief", true) ?: true,
            customPaperAvailable = paperObj?.optBoolean("customAvailable", false) ?: false,
            papers = papers,
            grainEnabled = grainObj?.optBoolean("enabled", false) ?: false,
            grainPenetration = (grainObj?.optDouble("penetration", 0.55) ?: 0.55).toFloat(),
            grainPressureWeight = (grainObj?.optDouble("pressureWeight", 0.6) ?: 0.6).toFloat(),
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

    // ------------------------------------------------------------ v0.3 brush library

    fun selectBrushPreset(brushId: Int) {
        ConiPainterJNI.nativeSelectBrushPreset(brushId)
        refresh()
    }

    fun getBrushPresetParams(brushId: Int): FloatArray {
        val arr = try {
            ConiPainterJNI.nativeGetBrushPresetParams(brushId)
        } catch (_: Throwable) {
            null
        }
        return if (arr != null && arr.size >= 2) arr else floatArrayOf(16f, 1f)
    }

    fun resetBrushPreset(brushId: Int) {
        try {
            ConiPainterJNI.nativeResetBrushPreset(brushId)
        } catch (_: Throwable) {
            // Older native library fallback: restore defaults via params call.
            val preset = state.brushPresets.firstOrNull { it.id == brushId }
            if (preset != null) {
                val previous = state.brushPreset
                val prevTool = state.tool
                ConiPainterJNI.nativeSelectBrushPreset(brushId)
                ConiPainterJNI.nativeSetBrushParams(preset.defaultSize, preset.defaultOpacity, state.colorArgb)
                ConiPainterJNI.nativeSelectBrushPreset(previous)
                ConiPainterJNI.nativeSetToolType(prevTool)
            }
        }
        refresh()
    }

    // ------------------------------------------------------------ v0.3 flood fill

    fun setFillOptionsLive(tolerance: Float, sampleAllLayers: Boolean) {
        try {
            ConiPainterJNI.nativeSetFillOptions(tolerance.coerceIn(0f, 1f), sampleAllLayers)
        } catch (_: Throwable) {
        }
    }

    fun setFillOptions(tolerance: Float, sampleAllLayers: Boolean) {
        setFillOptionsLive(tolerance, sampleAllLayers)
        refresh()
    }

    fun floodFillAtCanvas(
        canvasX: Float,
        canvasY: Float,
        argbColor: Int,
        tolerance: Float,
        sampleAllLayers: Boolean
    ): Int {
        val result = try {
            ConiPainterJNI.nativeFloodFillAtCanvas(
                canvasX,
                canvasY,
                argbColor or 0xFF000000.toInt(),
                tolerance.coerceIn(0f, 1f),
                sampleAllLayers
            )
        } catch (_: Throwable) {
            -1
        }
        refresh()
        return result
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

    // ------------------------------------------------------------ v0.4 layers

    fun setLayerBlendMode(id: Int, mode: Int): Boolean {
        val ok = ConiPainterJNI.nativeSetLayerBlendMode(id, mode)
        refresh()
        return ok
    }

    /** Live dropdown-scroll preview (no history entry until confirmed). */
    fun previewLayerBlendMode(id: Int, mode: Int) {
        try {
            ConiPainterJNI.nativePreviewLayerBlendMode(id, mode)
        } catch (_: Throwable) {
        }
    }

    /** Restores the original blend mode when the picker is dismissed. */
    fun cancelLayerBlendPreview(id: Int) {
        try {
            ConiPainterJNI.nativeCancelLayerBlendPreview(id)
        } catch (_: Throwable) {
        }
    }

    fun setLayerAlphaLocked(id: Int, locked: Boolean): Boolean {
        val ok = try {
            ConiPainterJNI.nativeSetLayerAlphaLocked(id, locked)
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    /** Indices are bottom -> top document indices (background is 0). */
    fun moveLayer(fromIndex: Int, toIndex: Int): Boolean {
        val ok = try {
            ConiPainterJNI.nativeMoveLayer(fromIndex, toIndex)
        } catch (_: Throwable) {
            false
        }
        if (ok) refresh()
        return ok
    }

    fun duplicateLayer(id: Int): Int {
        val newId = try {
            ConiPainterJNI.nativeDuplicateLayer(id)
        } catch (_: Throwable) {
            -1
        }
        refresh()
        return newId
    }

    fun mergeLayerDown(id: Int): Boolean {
        val ok = try {
            ConiPainterJNI.nativeMergeLayerDown(id)
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    fun mergeVisibleLayers(): Boolean {
        val ok = try {
            ConiPainterJNI.nativeMergeVisibleLayers()
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    fun clearLayer(id: Int): Boolean {
        val ok = try {
            ConiPainterJNI.nativeClearLayer(id)
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    /** Cropped, centered straight-ARGB thumbnail (sizePx * sizePx). */
    fun renderLayerThumbnail(id: Int, sizePx: Int): IntArray? = try {
        ConiPainterJNI.nativeRenderLayerThumbnail(id, sizePx)
    } catch (_: Throwable) {
        null
    }

    // ------------------------------------------------------------ v0.5 stylus & tablet

    fun sendStylusBatch(
        action: Int,
        packedSamples: FloatArray,
        sampleCount: Int,
        isEraserTip: Boolean
    ) {
        try {
            ConiPainterJNI.nativeOnStylusBatchEvent(action, packedSamples, sampleCount, isEraserTip)
        } catch (_: Throwable) {
        }
    }

    fun sendHover(
        isHovering: Boolean,
        screenX: Float,
        screenY: Float,
        tiltRad: Float,
        orientationRad: Float
    ) {
        try {
            ConiPainterJNI.nativeOnHoverEvent(isHovering, screenX, screenY, tiltRad, orientationRad)
        } catch (_: Throwable) {
        }
    }

    /** Live drag update: no snapshot query so the curve editor stays 60 fps. */
    fun setPressureCurveLive(p1x: Float, p1y: Float, p2x: Float, p2y: Float) {
        try {
            ConiPainterJNI.nativeSetPressureCurve(p1x, p1y, p2x, p2y)
        } catch (_: Throwable) {
        }
    }

    fun setPressureCurve(p1x: Float, p1y: Float, p2x: Float, p2y: Float) {
        setPressureCurveLive(p1x, p1y, p2x, p2y)
        refresh()
    }

    fun adjustBrushSizeByStep(deltaStep: Float) {
        try {
            ConiPainterJNI.nativeAdjustBrushSizeByStep(deltaStep)
        } catch (_: Throwable) {
        }
        refresh()
    }

    fun setStylusSettings(palmMode: Int, sideButtonAction: Int, hoverCursorEnabled: Boolean) {
        try {
            ConiPainterJNI.nativeSetStylusSettings(
                palmMode.coerceIn(0, 1),
                sideButtonAction.coerceIn(0, 3),
                hoverCursorEnabled
            )
        } catch (_: Throwable) {
        }
        refresh()
    }

    // ------------------------------------------------------------ v0.6 paper grain system

    fun setActivePaper(paperId: Int) {
        try {
            ConiPainterJNI.nativeSetActivePaper(paperId)
        } catch (_: Throwable) {
        }
        refresh()
    }

    /** Live slider/toggle update: no snapshot round-trip so drags stay 60 fps. */
    fun updatePaperParamsLive(
        scale: Float,
        contrast: Float,
        brightness: Float,
        angleDeg: Float,
        invert: Boolean,
        showRelief: Boolean
    ) {
        try {
            ConiPainterJNI.nativeUpdatePaperParams(
                scale.coerceIn(0.25f, 4f),
                contrast.coerceIn(0.1f, 2f),
                brightness.coerceIn(-0.5f, 0.5f),
                ((angleDeg % 360f) + 360f) % 360f,
                invert,
                showRelief
            )
        } catch (_: Throwable) {
        }
    }

    fun updatePaperParams(
        scale: Float,
        contrast: Float,
        brightness: Float,
        angleDeg: Float,
        invert: Boolean,
        showRelief: Boolean
    ) {
        updatePaperParamsLive(scale, contrast, brightness, angleDeg, invert, showRelief)
        refresh()
    }

    fun setBrushGrainParamsLive(enabled: Boolean, penetration: Float, pressureWeight: Float) {
        try {
            ConiPainterJNI.nativeSetBrushGrainParams(
                enabled,
                penetration.coerceIn(0f, 1f),
                pressureWeight.coerceIn(0f, 1f)
            )
        } catch (_: Throwable) {
        }
    }

    fun setBrushGrainParams(enabled: Boolean, penetration: Float, pressureWeight: Float) {
        setBrushGrainParamsLive(enabled, penetration, pressureWeight)
        refresh()
    }

    /** Synchronous native import; call from Dispatchers.IO. */
    fun importCustomPaper(imagePath: String): Boolean = try {
        ConiPainterJNI.nativeImportCustomPaper(imagePath)
    } catch (_: Throwable) {
        false
    }

    /** Call on the main thread after importCustomPaper returns. */
    fun onCustomPaperImported(ok: Boolean) {
        if (ok) paperImportEpoch++
        refresh()
    }

    private val builtinPaperThumbs = HashMap<Pair<Int, Int>, IntArray>()

    fun renderPaperThumbnail(paperId: Int, sizePx: Int): IntArray? {
        if (paperId != 100) {
            builtinPaperThumbs[paperId to sizePx]?.let { return it }
        }
        val arr = try {
            ConiPainterJNI.nativeRenderPaperThumbnail(paperId, sizePx)
        } catch (_: Throwable) {
            null
        } ?: return null
        if (paperId != 100) builtinPaperThumbs[paperId to sizePx] = arr
        return arr
    }

    fun renderPaperPreview(widthPx: Int, heightPx: Int): IntArray? = try {
        ConiPainterJNI.nativeRenderPaperPreview(widthPx, heightPx)
    } catch (_: Throwable) {
        null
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