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
    val contentRevision: Long = 0,
    /** v0.9 FR-903: dedicated watercolor layer marker. */
    val isWatercolor: Boolean = false,
    /** v0.9 FR-903: true while the layer still has active wet fluid tiles (💧湿润中). */
    val isWet: Boolean = false,
    /** v1.0 FR-1002: clipped to the base layer below (PSD clipping mask). */
    val isClipped: Boolean = false,
    /** v1.0 FR-1001: number of allocated impasto height tiles. */
    val impastoTileCount: Int = 0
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
    val maxDrawLayers: Int = 50,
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
    // v0.7 Brush Studio
    val activeBrushUuid: String? = null,
    val brushLibraryVersion: Long = 0L,
    val brushLibraryLoadError: Boolean = false,
    val v07Active: Boolean = false,
    // v0.8 pigment pickup & blenders
    val blenderPreset: Int = 0,
    val blenderStrength: Float = 0.5f,
    val blenderSampleAllLayers: Boolean = false,
    val blenderResaturation: Float = 0f,
    val blenderBleed: Float = 0.7f,
    val blenderPickupDrag: Float = 0.85f,
    val blenderPresets: List<BlenderPresetUi> = emptyList(),
    // v0.9 real watercolor engine
    val watercolorWetness: Float = 0.75f,
    val watercolorDiffusionSpeed: Float = 0.55f,
    val watercolorFringeIntensity: Float = 0.60f,
    val watercolorPaperAbsorbency: Float = 0.50f,
    val watercolorPigmentDensity: Float = 0.75f,
    val watercolorBrushSelected: Boolean = false,
    val activeWatercolorBrush: String? = null,
    val activeLayerIsWatercolor: Boolean = false,
    val activeLayerWet: Boolean = false,
    val anyWetLayer: Boolean = false,
    val needsWatercolorLayer: Boolean = false,
    val activeWetTileCount: Int = 0,
    // v1.0 FR-1001 impasto lighting console + FR-1003 spill diagnostics
    val impastoEnabled: Boolean = true,
    val impastoDepthScale: Float = 1f,
    val impastoGlossiness: Float = 0.45f,
    val impastoLightAzimuthDeg: Float = 135f,
    val impastoLightElevationDeg: Float = 55f,
    val impastoUndoSpillEnabled: Boolean = false,
    // v1.0.2 FR-WL02/FR-WL03 Willow Leaf (lasso fill) state
    val willowEnabled: Boolean = false,
    val willowFillMode: Int = 0,
    val willowWindingRule: Int = 0,
    val willowMaxWidthPx: Float = 48f,
    val willowTaperSharpness: Float = 0.60f,
    val willowContourSmooth: Float = 0.50f,
    val willowEdgeFeatherPx: Float = 0f,
    val willowIsEraser: Boolean = false,
    val loaded: Boolean = false
)

data class PaperInfoUi(
    val id: Int,
    val name: String,
    val builtin: Boolean
)

data class BrushItemUi(
    val uuid: String,
    val name: String,
    val category: String,
    val isBuiltIn: Boolean,
    val isEraser: Boolean,
    val isModified: Boolean,
    val groupId: String?,
    val defaultSize: Float,
    val thumbnailPngBase64: String,
    /** v1.0.2 FR-WL03: true when this preset is a Willow Leaf (lasso fill) brush. */
    val willowEnabled: Boolean = false
)

data class BrushGroupUi(
    val id: String,
    val name: String
)

data class BlenderPresetUi(
    val id: Int,
    val name: String,
    val description: String,
    val defaultSize: Float,
    val resaturation: Float,
    val bleed: Float,
    val pickupDrag: Float
)

data class DynamicMappingUi(
    val pressureWeight: Float = 0f,
    val speedWeight: Float = 0f,
    val tiltWeight: Float = 0f,
    val randomJitter: Float = 0f,
    val minValue: Float = 0f
) {
    fun toJson(): JSONObject = JSONObject()
        .put("pressure_weight", pressureWeight.toDouble())
        .put("speed_weight", speedWeight.toDouble())
        .put("tilt_weight", tiltWeight.toDouble())
        .put("random_jitter", randomJitter.toDouble())
        .put("min_value", minValue.toDouble())

    companion object {
        fun from(o: JSONObject?): DynamicMappingUi {
            if (o == null) return DynamicMappingUi()
            return DynamicMappingUi(
                pressureWeight = o.optDouble("pressure_weight", 0.0).toFloat(),
                speedWeight = o.optDouble("speed_weight", 0.0).toFloat(),
                tiltWeight = o.optDouble("tilt_weight", 0.0).toFloat(),
                randomJitter = o.optDouble("random_jitter", 0.0).toFloat(),
                minValue = o.optDouble("min_value", 0.0).toFloat()
            )
        }
    }
}

/** v1.0.2 FR-WL03: Willow Leaf (lasso fill) exclusive descriptor parameters. */
data class WillowBrushSettingsUi(
    val enabled: Boolean = false,
    val fillMode: Int = 0,
    val windingRule: Int = 0,
    val maxWidthPx: Float = 48f,
    val taperSharpness: Float = 0.60f,
    val contourSmooth: Float = 0.50f,
    val edgeFeatherPx: Float = 0f
) {
    fun toJson(): JSONObject = JSONObject()
        .put("enabled", enabled)
        .put("fill_mode", fillMode.coerceIn(0, 1))
        .put("winding_rule", windingRule.coerceIn(0, 1))
        .put("max_width_px", maxWidthPx.coerceIn(1f, 300f).toDouble())
        .put("taper_sharpness", taperSharpness.coerceIn(0f, 1f).toDouble())
        .put("contour_smooth", contourSmooth.coerceIn(0f, 1f).toDouble())
        .put("edge_feather_px", edgeFeatherPx.coerceIn(0f, 20f).toDouble())

    companion object {
        fun from(o: JSONObject?): WillowBrushSettingsUi {
            if (o == null) return WillowBrushSettingsUi()
            return WillowBrushSettingsUi(
                enabled = o.optBoolean("enabled", false),
                fillMode = o.optInt("fill_mode", 0).coerceIn(0, 1),
                windingRule = o.optInt("winding_rule", 0).coerceIn(0, 1),
                maxWidthPx = o.optDouble("max_width_px", 48.0).toFloat().coerceIn(1f, 300f),
                taperSharpness = o.optDouble("taper_sharpness", 0.60).toFloat().coerceIn(0f, 1f),
                contourSmooth = o.optDouble("contour_smooth", 0.50).toFloat().coerceIn(0f, 1f),
                edgeFeatherPx = o.optDouble("edge_feather_px", 0.0).toFloat().coerceIn(0f, 20f)
            )
        }
    }
}

data class BrushDescriptorUi(
    val uuid: String,
    val name: String,
    val category: String,
    val isBuiltIn: Boolean,
    val isEraser: Boolean,
    val dabTextureId: Int,
    val roundness: Float,
    val baseAngleDeg: Float,
    val followStrokeDir: Boolean,
    val defaultSize: Float,
    val spacingRatio: Float,
    val scatterRadius: Float,
    val countPerStep: Int,
    val taperStart: Float,
    val taperEnd: Float,
    val sizeDynamics: DynamicMappingUi,
    val opacityDynamics: DynamicMappingUi,
    val flowDynamics: DynamicMappingUi,
    val angleJitter: Float,
    val grainEnabled: Boolean,
    val grainPenetration: Float,
    val grainBlendMode: Int,
    val wetEdgeStrength: Float,
    val wetEdgeWidth: Float,
    val hueJitter: Float,
    val saturationJitter: Float,
    val brightnessJitter: Float,
    // v0.8 混色物理
    val blendEnabled: Boolean = false,
    val blendResaturation: Float = 0.35f,
    val blendBleed: Float = 0.7f,
    val blendPickupDrag: Float = 0.85f,
    val blendSampleAllLayers: Boolean = false,
    // v1.0.2 柳叶笔 (lasso fill)
    val willow: WillowBrushSettingsUi = WillowBrushSettingsUi()
) {
    fun toJson(): JSONObject = JSONObject()
        .put("uuid", uuid)
        .put("name", name)
        .put("category", category)
        .put("is_built_in", isBuiltIn)
        .put("is_eraser", isEraser)
        .put("dab_texture_id", dabTextureId)
        .put("roundness", roundness.toDouble())
        .put("base_angle_deg", baseAngleDeg.toDouble())
        .put("follow_stroke_dir", followStrokeDir)
        .put("default_size", defaultSize.toDouble())
        .put("spacing_ratio", spacingRatio.toDouble())
        .put("scatter_radius", scatterRadius.toDouble())
        .put("count_per_step", countPerStep)
        .put("taper_start", taperStart.toDouble())
        .put("taper_end", taperEnd.toDouble())
        .put("size_dynamics", sizeDynamics.toJson())
        .put("opacity_dynamics", opacityDynamics.toJson())
        .put("flow_dynamics", flowDynamics.toJson())
        .put("angle_jitter", angleJitter.toDouble())
        .put("grain_enabled", grainEnabled)
        .put("grain_penetration", grainPenetration.toDouble())
        .put("grain_blend_mode", grainBlendMode)
        .put("wet_edge_strength", wetEdgeStrength.toDouble())
        .put("wet_edge_width", wetEdgeWidth.toDouble())
        .put("hue_jitter", hueJitter.toDouble())
        .put("saturation_jitter", saturationJitter.toDouble())
        .put("brightness_jitter", brightnessJitter.toDouble())
        .put("blend_enabled", blendEnabled)
        .put(
            "blend",
            JSONObject()
                .put("resaturation", blendResaturation.toDouble())
                .put("bleed", blendBleed.toDouble())
                .put("pickup_drag", blendPickupDrag.toDouble())
                .put("sample_all_layers", blendSampleAllLayers)
        )
        .put("willow", willow.toJson())

    companion object {
        fun fromJson(json: String): BrushDescriptorUi? = try {
            val o = JSONObject(json)
            BrushDescriptorUi(
                uuid = o.optString("uuid"),
                name = o.optString("name"),
                category = o.optString("category"),
                isBuiltIn = o.optBoolean("is_built_in", false),
                isEraser = o.optBoolean("is_eraser", false),
                dabTextureId = o.optInt("dab_texture_id", 0),
                roundness = o.optDouble("roundness", 1.0).toFloat(),
                baseAngleDeg = o.optDouble("base_angle_deg", 0.0).toFloat(),
                followStrokeDir = o.optBoolean("follow_stroke_dir", false),
                defaultSize = o.optDouble("default_size", 12.0).toFloat(),
                spacingRatio = o.optDouble("spacing_ratio", 0.1).toFloat(),
                scatterRadius = o.optDouble("scatter_radius", 0.0).toFloat(),
                countPerStep = o.optInt("count_per_step", 1),
                taperStart = o.optDouble("taper_start", 0.0).toFloat(),
                taperEnd = o.optDouble("taper_end", 0.0).toFloat(),
                sizeDynamics = DynamicMappingUi.from(o.optJSONObject("size_dynamics")),
                opacityDynamics = DynamicMappingUi.from(o.optJSONObject("opacity_dynamics")),
                flowDynamics = DynamicMappingUi.from(o.optJSONObject("flow_dynamics")),
                angleJitter = o.optDouble("angle_jitter", 0.0).toFloat(),
                grainEnabled = o.optBoolean("grain_enabled", false),
                grainPenetration = o.optDouble("grain_penetration", 0.5).toFloat(),
                grainBlendMode = o.optInt("grain_blend_mode", 0).coerceIn(0, 1),
                wetEdgeStrength = o.optDouble("wet_edge_strength", 0.0).toFloat(),
                wetEdgeWidth = o.optDouble("wet_edge_width", 0.1).toFloat(),
                hueJitter = o.optDouble("hue_jitter", 0.0).toFloat(),
                saturationJitter = o.optDouble("saturation_jitter", 0.0).toFloat(),
                brightnessJitter = o.optDouble("brightness_jitter", 0.0).toFloat(),
                blendEnabled = o.optBoolean("blend_enabled", false),
                blendResaturation = (o.optJSONObject("blend")?.optDouble("resaturation", 0.35) ?: 0.35).toFloat(),
                blendBleed = (o.optJSONObject("blend")?.optDouble("bleed", 0.7) ?: 0.7).toFloat(),
                blendPickupDrag = (o.optJSONObject("blend")?.optDouble("pickup_drag", 0.85) ?: 0.85).toFloat(),
                blendSampleAllLayers = o.optJSONObject("blend")?.optBoolean("sample_all_layers", false) ?: false,
                willow = WillowBrushSettingsUi.from(o.optJSONObject("willow"))
            )
        } catch (_: Throwable) {
            null
        }
    }
}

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
                    contentRevision = l.optLong("contentRevision", 0L),
                    isWatercolor = l.optBoolean("isWatercolor", false),
                    isWet = l.optBoolean("isWet", false),
                    isClipped = l.optBoolean("isClipped", false),
                    impastoTileCount = l.optInt("impastoTileCount", 0)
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
        val blenderJson = o.optJSONArray("blenderPresets") ?: JSONArray()
        val blenderPresets = ArrayList<BlenderPresetUi>(blenderJson.length())
        for (i in 0 until blenderJson.length()) {
            val b = blenderJson.optJSONObject(i) ?: continue
            blenderPresets.add(
                BlenderPresetUi(
                    id = b.optInt("id"),
                    name = b.optString("name"),
                    description = b.optString("description"),
                    defaultSize = b.optDouble("defaultSize", 56.0).toFloat(),
                    resaturation = b.optDouble("resaturation", 0.0).toFloat(),
                    bleed = b.optDouble("bleed", 0.7).toFloat(),
                    pickupDrag = b.optDouble("pickupDrag", 0.85).toFloat()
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
            maxDrawLayers = o.optInt("maxDrawLayers", 50),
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
            activeBrushUuid = if (o.isNull("activeBrushUuid")) null else o.optString("activeBrushUuid", "").takeIf { it.isNotBlank() },
            brushLibraryVersion = o.optLong("brushLibraryVersion", 0L),
            brushLibraryLoadError = o.optBoolean("brushLibraryLoadError", false),
            v07Active = o.optBoolean("v07Active", false),
            blenderPreset = o.optInt("blenderPreset", 0),
            blenderStrength = o.optDouble("blenderStrength", 0.5).toFloat(),
            blenderSampleAllLayers = o.optBoolean("blenderSampleAllLayers", false),
            blenderResaturation = o.optDouble("blenderResaturation", 0.0).toFloat(),
            blenderBleed = o.optDouble("blenderBleed", 0.7).toFloat(),
            blenderPickupDrag = o.optDouble("blenderPickupDrag", 0.85).toFloat(),
            blenderPresets = blenderPresets,
            watercolorWetness = o.optDouble("watercolorWetness", 0.75).toFloat(),
            watercolorDiffusionSpeed = o.optDouble("watercolorDiffusionSpeed", 0.55).toFloat(),
            watercolorFringeIntensity = o.optDouble("watercolorFringeIntensity", 0.60).toFloat(),
            watercolorPaperAbsorbency = o.optDouble("watercolorPaperAbsorbency", 0.50).toFloat(),
            watercolorPigmentDensity = o.optDouble("watercolorPigmentDensity", 0.75).toFloat(),
            watercolorBrushSelected = o.optBoolean("watercolorBrushSelected", false),
            activeWatercolorBrush = if (o.isNull("activeWatercolorBrush")) null
                else o.optString("activeWatercolorBrush", "").takeIf { it.isNotBlank() },
            activeLayerIsWatercolor = o.optBoolean("activeLayerIsWatercolor", false),
            activeLayerWet = o.optBoolean("activeLayerWet", false),
            anyWetLayer = o.optBoolean("anyWetLayer", false),
            needsWatercolorLayer = o.optBoolean("needsWatercolorLayer", false),
            activeWetTileCount = o.optInt("activeWetTileCount", 0),
            impastoEnabled = o.optBoolean("impastoEnabled", true),
            impastoDepthScale = o.optDouble("impastoDepthScale", 1.0).toFloat(),
            impastoGlossiness = o.optDouble("impastoGlossiness", 0.45).toFloat(),
            impastoLightAzimuthDeg = o.optDouble("impastoLightAzimuthDeg", 135.0).toFloat(),
            impastoLightElevationDeg = o.optDouble("impastoLightElevationDeg", 55.0).toFloat(),
            impastoUndoSpillEnabled = o.optBoolean("impastoUndoSpillEnabled", false),
            willowEnabled = o.optBoolean("willowEnabled", false),
            willowFillMode = o.optInt("willowFillMode", 0).coerceIn(0, 1),
            willowWindingRule = o.optInt("willowWindingRule", 0).coerceIn(0, 1),
            willowMaxWidthPx = o.optDouble("willowMaxWidthPx", 48.0).toFloat().coerceIn(1f, 300f),
            willowTaperSharpness = o.optDouble("willowTaperSharpness", 0.60).toFloat().coerceIn(0f, 1f),
            willowContourSmooth = o.optDouble("willowContourSmooth", 0.50).toFloat().coerceIn(0f, 1f),
            willowEdgeFeatherPx = o.optDouble("willowEdgeFeatherPx", 0.0).toFloat().coerceIn(0f, 20f),
            willowIsEraser = o.optBoolean("willowIsEraser", false),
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
            size.coerceIn(1f, 300f),
            opacity.coerceIn(0f, 1f),
            state.colorArgb
        )
    }

    fun setActiveSize(size: Float) {
        val clamped = size.coerceIn(1f, 300f)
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

    // ------------------------------------------------------------ v0.8 blenders

    /** FR-801: activates one of the 6 blenders and switches to toolType 4. */
    fun selectBlenderPreset(blenderId: Int) {
        ConiPainterJNI.nativeSelectBlenderPreset(blenderId)
        refresh()
    }

    /** FR-801: live toolbar 混色力度 without waiting for a snapshot. */
    fun setBlenderStrengthLive(strength: Float) {
        ConiPainterJNI.nativeSetBlenderStrength(strength.coerceIn(0.01f, 1f))
    }

    fun setBlenderStrength(strength: Float) {
        setBlenderStrengthLive(strength)
        refresh()
    }

    /** FR-802: Brush Studio 混色物理 live sliders. */
    fun setBrushBlendParamsLive(
        resaturation: Float,
        bleed: Float,
        pickupDrag: Float,
        sampleAllLayers: Boolean
    ) {
        ConiPainterJNI.nativeSetBrushBlendParams(
            resaturation.coerceIn(0f, 1f),
            bleed.coerceIn(0f, 1f),
            pickupDrag.coerceIn(0.5f, 0.99f),
            sampleAllLayers
        )
    }

    fun setBrushBlendEnabled(enabled: Boolean) {
        ConiPainterJNI.nativeSetBrushBlendEnabled(enabled)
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

    // ------------------------------------------------------------ v0.9 real watercolor

    fun addWatercolorLayer(): Int {
        val id = try {
            ConiPainterJNI.nativeAddWatercolorLayer()
        } catch (_: Throwable) {
            -1
        }
        refresh()
        return id
    }

    fun setWatercolorParamsLive(
        wetness: Float,
        diffusionSpeed: Float,
        fringeIntensity: Float,
        paperAbsorbency: Float
    ) {
        try {
            ConiPainterJNI.nativeSetWatercolorParams(
                wetness.coerceIn(0.05f, 1f),
                diffusionSpeed.coerceIn(0f, 1f),
                fringeIntensity.coerceIn(0f, 1f),
                paperAbsorbency.coerceIn(0.1f, 1f)
            )
        } catch (_: Throwable) {
        }
    }

    fun setWatercolorParams(
        wetness: Float,
        diffusionSpeed: Float,
        fringeIntensity: Float,
        paperAbsorbency: Float,
        pigmentDensity: Float = state.watercolorPigmentDensity
    ) {
        try {
            ConiPainterJNI.nativeSetWatercolorParamsFull(
                wetness.coerceIn(0.05f, 1f),
                diffusionSpeed.coerceIn(0f, 1f),
                fringeIntensity.coerceIn(0f, 1f),
                paperAbsorbency.coerceIn(0.1f, 1f),
                pigmentDensity.coerceIn(0.1f, 1f)
            )
        } catch (_: Throwable) {
        }
        refresh()
    }

    fun dryActiveWatercolorLayer(): Boolean {
        val ok = try {
            ConiPainterJNI.nativeDryActiveWatercolorLayer()
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    fun dryAllWatercolorLayers(): Boolean {
        val ok = try {
            ConiPainterJNI.nativeDryAllWatercolorLayers()
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    fun isLayerWet(layerId: Int): Boolean = try {
        ConiPainterJNI.nativeIsLayerWet(layerId)
    } catch (_: Throwable) {
        false
    }

    fun isWatercolorLayer(layerId: Int): Boolean = try {
        ConiPainterJNI.nativeIsWatercolorLayer(layerId)
    } catch (_: Throwable) {
        false
    }

    fun selectWatercolorBrush(brushIndex: Int): Boolean {
        val ok = try {
            ConiPainterJNI.nativeSelectWatercolorBrush(brushIndex)
        } catch (_: Throwable) {
            false
        }
        if (ok) refresh()
        return ok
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

    /** FR-1002: toggles PSD clipping mask mode for a layer. */
    fun setLayerClipped(id: Int, clipped: Boolean): Boolean {
        val ok = try {
            ConiPainterJNI.nativeSetLayerClipped(id, clipped)
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    // ------------------------------------------------------------ v1.0 impasto lighting console

    /** FR-1001: live virtual light / depth / gloss update while dragging. */
    fun setImpastoGlobalSettingsLive(
        enabled: Boolean,
        depthScale: Float,
        glossiness: Float,
        azimuthDeg: Float,
        elevationDeg: Float
    ) {
        try {
            ConiPainterJNI.nativeSetImpastoGlobalSettings(
                enabled,
                depthScale.coerceIn(0f, 2f),
                glossiness.coerceIn(0.05f, 1f),
                ((azimuthDeg % 360f) + 360f) % 360f,
                elevationDeg.coerceIn(15f, 85f)
            )
        } catch (_: Throwable) {
        }
    }

    fun setImpastoGlobalSettings(
        enabled: Boolean,
        depthScale: Float,
        glossiness: Float,
        azimuthDeg: Float,
        elevationDeg: Float
    ): Boolean {
        val ok = try {
            ConiPainterJNI.nativeSetImpastoGlobalSettings(enabled, depthScale, glossiness, azimuthDeg, elevationDeg)
        } catch (_: Throwable) {
            false
        }
        refresh()
        return ok
    }

    /** FR-1003: [undo depth, redo depth] from the native history. */
    fun getUndoRedoHistoryCount(): IntArray = try {
        ConiPainterJNI.nativeGetUndoRedoHistoryCount()
    } catch (_: Throwable) {
        intArrayOf(0, 0)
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

    /** v1.0.2 FR-WL02/FR-WL03: live Willow Leaf (lasso fill) exclusive params. */
    fun setWillowBrushParamsLive(
        enabled: Boolean,
        fillMode: Int,
        windingRule: Int,
        maxWidthPx: Float,
        taperSharpness: Float,
        contourSmooth: Float,
        edgeFeatherPx: Float,
        isEraser: Boolean
    ) {
        try {
            ConiPainterJNI.nativeSetWillowBrushParams(
                enabled,
                fillMode.coerceIn(0, 1),
                windingRule.coerceIn(0, 1),
                maxWidthPx.coerceIn(1f, 300f),
                taperSharpness.coerceIn(0f, 1f),
                contourSmooth.coerceIn(0f, 1f),
                edgeFeatherPx.coerceIn(0f, 20f),
                isEraser
            )
        } catch (_: Throwable) {
        }
    }

    fun setWillowBrushParams(
        enabled: Boolean,
        fillMode: Int,
        windingRule: Int,
        maxWidthPx: Float,
        taperSharpness: Float,
        contourSmooth: Float,
        edgeFeatherPx: Float,
        isEraser: Boolean
    ) {
        setWillowBrushParamsLive(
            enabled, fillMode, windingRule, maxWidthPx,
            taperSharpness, contourSmooth, edgeFeatherPx, isEraser
        )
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

    // ------------------------------------------------------------ v0.7 Brush Studio & .conibrush

    /** 35 built-ins + custom brushes with cached 128px waveform PNGs. */
    var brushItems by mutableStateOf<List<BrushItemUi>>(emptyList())
        private set
    var brushGroups by mutableStateOf<List<BrushGroupUi>>(emptyList())
        private set
    var brushSelectedUuid by mutableStateOf<String?>(null)
        private set
    var brushLibraryTick by mutableStateOf(0L)
        private set
    /** Bumped after an import/share so library views refresh. */
    var brushImportEpoch by mutableStateOf(0)

    fun refreshBrushLibrary() {
        try {
            ConiPainterJNI.nativeGetAllBrushesJson()?.let { json ->
                if (json.isNotBlank()) {
                    val arr = JSONArray(json)
                    val items = ArrayList<BrushItemUi>(arr.length())
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        items.add(
                            BrushItemUi(
                                uuid = o.optString("uuid"),
                                name = o.optString("name"),
                                category = o.optString("category"),
                                isBuiltIn = o.optBoolean("isBuiltIn", false),
                                isEraser = o.optBoolean("isEraser", false),
                                isModified = o.optBoolean("isModified", false),
                                groupId = if (o.isNull("groupId")) null else o.optString("groupId").takeIf { it.isNotBlank() },
                                defaultSize = o.optDouble("defaultSize", 12.0).toFloat(),
                                thumbnailPngBase64 = o.optString("thumbnailPngBase64", ""),
                                willowEnabled = o.optBoolean("willowEnabled", false)
                            )
                        )
                    }
                    brushItems = items
                }
            }
        } catch (_: Throwable) {
        }
        try {
            ConiPainterJNI.nativeGetBrushGroupsJson()?.let { json ->
                if (json.isNotBlank()) {
                    val arr = JSONArray(json)
                    val groups = ArrayList<BrushGroupUi>(arr.length())
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        groups.add(BrushGroupUi(o.optString("id"), o.optString("name")))
                    }
                    brushGroups = groups
                }
            }
        } catch (_: Throwable) {
        }
        try {
            brushSelectedUuid = ConiPainterJNI.nativeGetSelectedBrushUuid()
        } catch (_: Throwable) {
        }
        brushLibraryTick++
    }

    fun selectBrushUuid(uuid: String): Boolean {
        val ok = try {
            ConiPainterJNI.nativeSelectBrush(uuid)
        } catch (_: Throwable) {
            false
        }
        if (ok) {
            brushSelectedUuid = uuid
            refresh()
        }
        return ok
    }

    fun getBrushDescriptorJson(uuid: String): String? = try {
        ConiPainterJNI.nativeGetBrushDescriptorJson(uuid)
    } catch (_: Throwable) {
        null
    }

    fun updateBrushDescriptorJson(uuid: String, json: String): Boolean {
        val ok = try {
            ConiPainterJNI.nativeUpdateBrushDescriptorJson(uuid, json)
        } catch (_: Throwable) {
            false
        }
        if (ok) {
            refreshBrushLibrary()
            refresh()
        }
        return ok
    }

    /** v1.0.3 FR-1034: live single-source active brush sync from Brush Studio. */
    fun updateActiveBrushJson(json: String): Boolean {
        val ok = try {
            ConiPainterJNI.nativeUpdateActiveBrushJson(json)
        } catch (_: Throwable) {
            false
        }
        if (ok) refresh()
        return ok
    }

    fun duplicateBrush(uuid: String): String? {
        val newUuid = try {
            ConiPainterJNI.nativeDuplicateBrush(uuid)
        } catch (_: Throwable) {
            null
        }
        refreshBrushLibrary()
        return newUuid
    }

    fun resetBuiltInBrush(uuid: String): Boolean {
        val ok = try {
            ConiPainterJNI.nativeResetBuiltInBrush(uuid)
        } catch (_: Throwable) {
            false
        }
        if (ok) {
            refreshBrushLibrary()
            refresh()
        }
        return ok
    }

    fun deleteCustomBrush(uuid: String): Boolean {
        val ok = try {
            ConiPainterJNI.nativeDeleteCustomBrush(uuid)
        } catch (_: Throwable) {
            false
        }
        if (ok) {
            refreshBrushLibrary()
            refresh()
        }
        return ok
    }

    fun importCustomDabShape(uuid: String, imagePath: String, invert: Boolean): Boolean {
        val ok = try {
            ConiPainterJNI.nativeImportCustomDabShapeWithInvert(uuid, imagePath, invert)
        } catch (_: Throwable) {
            try {
                ConiPainterJNI.nativeImportCustomDabShape(uuid, imagePath)
            } catch (_: Throwable) {
                false
            }
        }
        if (ok) refreshBrushLibrary()
        return ok
    }

    fun exportBrushPack(uuids: List<String>, outputPath: String): Boolean = try {
        ConiPainterJNI.nativeExportBrushPack(uuids.toTypedArray(), outputPath)
    } catch (_: Throwable) {
        false
    }

    fun importBrushPack(filePath: String): Int = try {
        ConiPainterJNI.nativeImportBrushPack(filePath)
    } catch (_: Throwable) {
        -1
    }

    fun createBrushGroup(name: String): String? = try {
        ConiPainterJNI.nativeCreateBrushGroup(name)
    } catch (_: Throwable) {
        null
    }?.also { refreshBrushLibrary() }

    fun renameBrushGroup(id: String, name: String): Boolean = try {
        ConiPainterJNI.nativeRenameBrushGroup(id, name)
    } catch (_: Throwable) {
        false
    }.also { if (it) refreshBrushLibrary() }

    fun deleteBrushGroup(id: String): Boolean = try {
        ConiPainterJNI.nativeDeleteBrushGroup(id)
    } catch (_: Throwable) {
        false
    }.also { if (it) refreshBrushLibrary() }

    fun assignBrushGroup(uuid: String, groupId: String?): Boolean = try {
        ConiPainterJNI.nativeAssignBrushGroup(uuid, groupId ?: "")
    } catch (_: Throwable) {
        false
    }.also { if (it) refreshBrushLibrary() }

    fun exportPngToPath(path: String): Boolean = try {
        ConiPainterJNI.nativeExportPng(path)
    } catch (_: Throwable) {
        false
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