package com.conipainter.app.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.LayerUi
import com.conipainter.app.engine.UiState
import kotlin.math.PI
import kotlin.math.roundToInt
import kotlin.math.sin

/** FR-901: the 5 built-in Real Watercolor brushes in their canonical order. */
data class WatercolorBrushUi(val index: Int, val key: String, val name: String, val en: String)

val REAL_WATERCOLOR_BRUSHES = listOf(
    WatercolorBrushUi(0, "wet_wash", "湿润晕染", "Wet Wash"),
    WatercolorBrushUi(1, "fringe", "水痕洗染", "Fringe Brush"),
    WatercolorBrushUi(2, "salt", "盐粒结晶", "Salt Texture"),
    WatercolorBrushUi(3, "dry_brush", "干刷飞白", "Dry Brush"),
    WatercolorBrushUi(4, "clear_water", "清水稀释", "Clear Water")
)

/**
 * v0.9 FR-902/903 toolbar capsule: [水量] [扩散] [边缘沉淀] [吹干画布💨].
 * Shown whenever a Real Watercolor brush is active or the current layer is a
 * watercolor layer / still wet.
 */
@Composable
fun WatercolorToolbarCapsule(
    controller: EngineController,
    state: UiState,
    ui: PainterUiState,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
    onDry: () -> Unit
) {
    val wetPulse by rememberInfiniteTransition(label = "wc-wet-pulse").animateFloat(
        initialValue = 0.55f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(900, easing = LinearEasing),
            repeatMode = RepeatMode.Reverse
        ),
        label = "wc-wet-alpha"
    )
    Row(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(CpColors.PanelSoft)
            .border(1.dp, Color(0x332DD4BF), RoundedCornerShape(14.dp))
            .padding(horizontal = 6.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        WatercolorChip(
            "水量 ${(state.watercolorWetness * 100f).roundToInt()}%",
            Color(0xFF60A5FA)
        ) { ui.watercolorControlsOpen = !ui.watercolorControlsOpen }
        if (!compact) {
            WatercolorChip(
                "扩散 ${(state.watercolorDiffusionSpeed * 100f).roundToInt()}%",
                Color(0xFF38BDF8)
            ) { ui.watercolorControlsOpen = !ui.watercolorControlsOpen }
        }
        WatercolorChip(
            "沉淀 ${(state.watercolorFringeIntensity * 100f).roundToInt()}%",
            Color(0xFFA78BFA)
        ) { ui.watercolorControlsOpen = !ui.watercolorControlsOpen }
        val wetNow = state.anyWetLayer || state.activeLayerWet
        Row(
            Modifier
                .clip(RoundedCornerShape(9.dp))
                .background(
                    if (wetNow) Color(0xFFFB923C).copy(alpha = 0.20f * wetPulse + 0.10f)
                    else Color(0x14FFFFFF)
                )
                .border(
                    1.dp,
                    if (wetNow) Color(0x66FDBA74) else Color(0x22FFFFFF),
                    RoundedCornerShape(9.dp)
                )
                .clickable(onClick = onDry)
                .padding(horizontal = 8.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                if (wetNow) "吹干画布💨" else "吹干💨",
                color = if (wetNow) Color(0xFFFED7AA) else CpColors.TextMuted,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1
            )
        }
    }
}

@Composable
private fun WatercolorChip(label: String, accent: Color, onClick: () -> Unit) {
    Row(
        Modifier
            .clip(RoundedCornerShape(9.dp))
            .background(accent.copy(alpha = 0.14f))
            .clickable(onClick = onClick)
            .padding(horizontal = 7.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = accent, fontSize = 11.sp, fontWeight = FontWeight.Medium, maxLines = 1)
    }
}

/**
 * v0.9 FR-902 live physical sliders: Wetness / Diffusion / Fringe / Absorbency
 * (plus pigment density for full FR-902 parameter coverage).
 */
@Composable
fun WatercolorSlidersCard(
    controller: EngineController,
    state: UiState,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
    onClose: (() -> Unit)? = null
) {
    var wetness by remember(state.watercolorWetness) { mutableFloatStateOf(state.watercolorWetness) }
    var diffusion by remember(state.watercolorDiffusionSpeed) { mutableFloatStateOf(state.watercolorDiffusionSpeed) }
    var fringe by remember(state.watercolorFringeIntensity) { mutableFloatStateOf(state.watercolorFringeIntensity) }
    var absorbency by remember(state.watercolorPaperAbsorbency) { mutableFloatStateOf(state.watercolorPaperAbsorbency) }
    var pigment by remember(state.watercolorPigmentDensity) { mutableFloatStateOf(state.watercolorPigmentDensity) }

    fun push() {
        controller.setWatercolorParamsLive(wetness, diffusion, fringe, absorbency)
        controller.setWatercolorParams(wetness, diffusion, fringe, absorbency, pigment)
    }

    Column(
        modifier
            .clip(RoundedCornerShape(16.dp))
            .background(CpColors.Panel)
            .border(1.dp, CpColors.Stroke, RoundedCornerShape(16.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("💧 真实水彩物理参数", color = CpColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.weight(1f))
            if (onClose != null) {
                Text(
                    "收起",
                    color = CpColors.TextSecondary,
                    fontSize = 10.sp,
                    modifier = Modifier.clickable { onClose() }.padding(4.dp)
                )
            }
        }
        WatercolorSliderRow("水量", wetness, 0.05f..1f, "${(wetness * 100f).roundToInt()}%", Color(0xFF60A5FA)) {
            wetness = it
            push()
        }
        WatercolorSliderRow("扩散", diffusion, 0f..1f, "${(diffusion * 100f).roundToInt()}%", Color(0xFF38BDF8)) {
            diffusion = it
            push()
        }
        WatercolorSliderRow("边缘沉淀", fringe, 0f..1f, "${(fringe * 100f).roundToInt()}%", Color(0xFFA78BFA)) {
            fringe = it
            push()
        }
        WatercolorSliderRow("纸张吸水", absorbency, 0.1f..1f, "${(absorbency * 100f).roundToInt()}%", Color(0xFFFBBF24)) {
            absorbency = it
            push()
        }
        WatercolorSliderRow("颜料浓度", pigment, 0.1f..1f, "${(pigment * 100f).roundToInt()}%", Color(0xFFFB7185)) {
            pigment = it
            push()
        }
        if (compact) {
            Spacer(Modifier.height(2.dp))
            Text(
                "自然蒸发约 ${(12f + 13f * ((absorbency - 0.1f) / 0.9f).coerceIn(0f, 1f)).roundToInt()} 秒 · 吹干后转为透明罩染",
                color = CpColors.TextMuted,
                fontSize = 9.sp
            )
        }
    }
}

@Composable
private fun WatercolorSliderRow(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    valueText: String,
    accent: Color,
    onChange: (Float) -> Unit
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = CpColors.TextSecondary, fontSize = 10.sp, modifier = Modifier.width(52.dp), maxLines = 1)
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            valueRange = range,
            modifier = Modifier.weight(1f).height(26.dp),
            colors = SliderDefaults.colors(
                thumbColor = accent,
                activeTrackColor = accent,
                inactiveTrackColor = Color(0x33FFFFFF),
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent
            )
        )
        Text(valueText, color = accent, fontSize = 10.sp, modifier = Modifier.width(38.dp), maxLines = 1)
    }
}

/** FR-901 phone lower 5-brush strip + 吹干画布 button. */
@Composable
fun WatercolorBrushStrip(
    controller: EngineController,
    state: UiState,
    onDry: () -> Unit,
    modifier: Modifier = Modifier
) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp))
            .background(CpColors.Panel)
            .border(1.dp, CpColors.Stroke, RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp))
            .padding(horizontal = 8.dp, vertical = 5.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("真实水彩 (5款)", color = CpColors.TextPrimary, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.weight(1f))
            if (state.anyWetLayer || state.activeLayerWet) {
                Text(
                    "💧 湿润流动中",
                    color = Color(0xFF60A5FA),
                    fontSize = 10.sp,
                    modifier = Modifier.padding(end = 6.dp)
                )
            }
            Row(
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(Color(0x22FB923C))
                    .clickable(onClick = onDry)
                    .padding(horizontal = 7.dp, vertical = 4.dp)
            ) {
                Text("吹干💨", color = Color(0xFFFED7AA), fontSize = 10.sp, fontWeight = FontWeight.SemiBold)
            }
        }
        Spacer(Modifier.height(4.dp))
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            REAL_WATERCOLOR_BRUSHES.forEach { b ->
                val selected = state.activeWatercolorBrush == b.key
                Box(
                    Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(if (selected) CpColors.AccentDim else Color(0x14FFFFFF))
                        .border(
                            1.dp,
                            if (selected) CpColors.Accent.copy(alpha = 0.7f) else Color(0x1AFFFFFF),
                            RoundedCornerShape(9.dp)
                        )
                        .clickable { controller.selectWatercolorBrush(b.index) }
                        .padding(horizontal = 8.dp, vertical = 5.dp)
                ) {
                    Text(
                        b.name,
                        color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary,
                        fontSize = 10.5.sp,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = 1
                    )
                }
            }
        }
    }
}

/** Auto-prompt shown when one of the 5 Real Watercolor brushes is active on a normal layer. */
@Composable
fun WatercolorLayerPrompt(
    controller: EngineController,
    state: UiState,
    ui: PainterUiState,
    modifier: Modifier = Modifier
) {
    val brushKey = state.activeWatercolorBrush ?: return
    if (!state.needsWatercolorLayer || ui.watercolorPromptDismissedBrush == brushKey) return
    val brushName = REAL_WATERCOLOR_BRUSHES.firstOrNull { it.key == brushKey }?.name ?: "真实水彩"
    Row(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(CpColors.PanelElevated)
            .border(1.dp, Color(0x5538BDF8), RoundedCornerShape(14.dp))
            .padding(horizontal = 10.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text("💧 已选择「$brushName」", color = CpColors.TextPrimary, fontSize = 11.sp, maxLines = 1)
        Spacer(Modifier.width(8.dp))
        Box(
            Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(CpColors.AccentDim)
                .clickable {
                    controller.addWatercolorLayer()
                    ui.watercolorPromptDismissedBrush = null
                }
                .padding(horizontal = 8.dp, vertical = 5.dp)
        ) {
            Text("新建水彩层（💧）", color = Color(0xFFCCFBF1), fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
        }
        Spacer(Modifier.width(5.dp))
        Box(
            Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0x14FFFFFF))
                .clickable { ui.watercolorPromptDismissedBrush = brushKey }
                .padding(horizontal = 8.dp, vertical = 5.dp)
        ) {
            Text("保持当前层", color = CpColors.TextSecondary, fontSize = 10.sp)
        }
    }
}

/**
 * FR-903 300 ms "warm air sweep" micro-glow shown after 吹干画布 solidifies
 * all active wet pigment.
 */
@Composable
fun WatercolorDryGlowOverlay(seq: Int, modifier: Modifier = Modifier) {
    val progress = remember { Animatable(0f) }
    LaunchedEffect(seq) {
        if (seq > 0) {
            progress.snapTo(0f)
            progress.animateTo(1f, tween(300, easing = LinearEasing))
            progress.snapTo(0f)
        }
    }
    val p = progress.value
    if (p > 0f && p < 1f) {
        Canvas(modifier.fillMaxSize()) {
            val alpha = sin(p * PI).toFloat().coerceIn(0f, 1f)
            val band = size.width * 0.32f
            val cx = -band + (size.width + band * 2f) * p
            drawRect(
                brush = androidx.compose.ui.graphics.Brush.horizontalGradient(
                    colors = listOf(
                        Color.Transparent,
                        Color(0x66FDBA74),
                        Color(0x99FDE68A),
                        Color(0x66FDBA74),
                        Color.Transparent
                    ),
                    startX = cx - band,
                    endX = cx + band
                ),
                alpha = alpha
            )
        }
    }
}

/** Compact wet/dry layer status tag for the layer panel rows. */
@Composable
fun WatercolorLayerBadge(layer: LayerUi, onDry: () -> Unit) {
    if (!layer.isWatercolor) return
    val wet = layer.isWet
    Row(
        Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(if (wet) Color(0x263B82F6) else Color(0x26F59E0B))
            .clickable(enabled = wet) { onDry() }
            .padding(horizontal = 5.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(if (wet) "💧" else "☀", fontSize = 9.sp)
        Spacer(Modifier.width(2.dp))
        Text(
            if (wet) "湿润流动中" else "已干燥固化",
            color = if (wet) Color(0xFF93C5FD) else Color(0xFFFCD34D),
            fontSize = 8.5.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1
        )
    }
}