package com.conipainter.app.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.LayerUi
import kotlin.math.roundToInt

data class PaperPreset(val label: String, val argb: Int)

val PaperPresets = listOf(
    PaperPreset("纯白", 0xFFFFFFFF.toInt()),
    PaperPreset("米黄", 0xFFF5EBD3.toInt()),
    PaperPreset("浅灰", 0xFFD8DCE2.toInt()),
    PaperPreset("深黑", 0xFF16171A.toInt())
)

fun paperPresetName(argb: Int): String =
    PaperPresets.firstOrNull { it.argb == argb }?.label ?: "自定义"

/** Centre-screen 1:1 diameter double-stroke (outer dark / inner white) ring. */
@Composable
fun BrushPreviewRing(sizePx: Float, effScale: Float, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val d = (sizePx * effScale.coerceAtLeast(0.001f)).coerceAtLeast(2f)
        val r = (d * 0.5f).coerceAtMost(size.minDimension * 0.5f - 2f)
        val c = Offset(size.width * 0.5f, size.height * 0.5f)
        drawCircle(Color(0xE6000000), radius = r, center = c, style = Stroke(width = 5.dp.toPx()))
        drawCircle(Color.White, radius = r, center = c, style = Stroke(width = 2.dp.toPx()))
    }
}

/**
 * Slim vertical parameter slider used on the left edge (compact, 28-34dp
 * column) and in the expanded tablet toolbar. Touch anywhere on the track to
 * jump the value; drag vertically to adjust live.
 */
@Composable
fun VerticalParamSlider(
    label: String,
    valueText: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    active: Boolean,
    accent: Color,
    onDragStart: () -> Unit,
    onValueChange: (Float) -> Unit,
    onDragEnd: () -> Unit,
    modifier: Modifier = Modifier
) {
    val minV = range.start
    val maxV = range.endInclusive
    val currentOnStart by rememberUpdatedState(onDragStart)
    val currentOnChange by rememberUpdatedState(onValueChange)
    val currentOnEnd by rememberUpdatedState(onDragEnd)

    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(
            label,
            color = if (active) accent else CpColors.TextSecondary,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1
        )
        Text(
            valueText,
            color = if (active) accent else CpColors.TextMuted,
            fontSize = 9.sp,
            maxLines = 1
        )
        Spacer(Modifier.height(2.dp))
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .pointerInput(minV, maxV) {
                    val pad = 12.dp.toPx()
                    fun valueAtY(y: Float): Float {
                        val usable = (size.height - 2f * pad).coerceAtLeast(1f)
                        val t = (1f - (y - pad) / usable).coerceIn(0f, 1f)
                        return minV + t * (maxV - minV)
                    }
                    // Track anywhere on the rail: touching jumps the value and
                    // dragging adjusts live. A plain custom drag is used (instead
                    // of detectDragGestures) so an ancestor that swallows stray
                    // canvas touches cannot cancel slop detection.
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        currentOnStart()
                        currentOnChange(valueAtY(down.position.y))
                        down.consume()
                        drag(down.id) { change ->
                            currentOnChange(valueAtY(change.position.y))
                            change.consume()
                        }
                        currentOnEnd()
                    }
                }
        ) {
            Canvas(Modifier.fillMaxSize()) {
                val cx = size.width * 0.5f
                val pad = 12.dp.toPx()
                val top = pad
                val bottom = size.height - pad
                val t = ((value - minV) / (maxV - minV).coerceAtLeast(1e-6f)).coerceIn(0f, 1f)
                val thumbY = bottom - t * (bottom - top)
                drawLine(
                    color = Color(0x33FFFFFF),
                    start = Offset(cx, top),
                    end = Offset(cx, bottom),
                    strokeWidth = 4.dp.toPx(),
                    cap = StrokeCap.Round
                )
                drawLine(
                    color = accent.copy(alpha = 0.85f),
                    start = Offset(cx, thumbY),
                    end = Offset(cx, bottom),
                    strokeWidth = 4.dp.toPx(),
                    cap = StrokeCap.Round
                )
                drawCircle(Color(0xFF0C0E12), radius = 8.5.dp.toPx(), center = Offset(cx, thumbY))
                drawCircle(if (active) accent else Color(0xFFF1F3F5), radius = 6.dp.toPx(), center = Offset(cx, thumbY))
                if (active) {
                    drawCircle(Color(0xFF0C0E12), radius = 2.4.dp.toPx(), center = Offset(cx, thumbY))
                }
            }
        }
    }
}

/** Round foreground-color indicator / HSV popup entry point (40dp). */
@Composable
fun ColorBall(colorArgb: Int, onClick: () -> Unit, modifier: Modifier = Modifier, sizeDp: Int = 40) {
    Box(
        modifier
            .size(sizeDp.dp)
            .clip(CircleShape)
            .background(Color(0xFF0C0E12))
            .border(2.dp, Color(0xCCFFFFFF), CircleShape)
            .padding(4.dp)
            .clip(CircleShape)
            .background(Color(colorArgb))
            .semantics { contentDescription = "打开颜色选择器" }
            .clickable(onClick = onClick)
    )
}

/**
 * Layer list shared by the compact bottom drawer and the expanded right-side
 * panel. Order is top layer first; the locked background paper layer is last.
 */
@Composable
fun LayerPanel(
    controller: EngineController,
    compact: Boolean,
    onClose: (() -> Unit)?,
    modifier: Modifier = Modifier
) {
    val state = controller.state
    Column(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text("图层", color = CpColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.width(8.dp))
            Text(
                "${state.drawLayerCount}/${state.maxDrawLayers}",
                color = CpColors.TextMuted,
                fontSize = 11.sp
            )
            Spacer(Modifier.weight(1f))
            val full = state.drawLayerCount >= state.maxDrawLayers
            Row(
                Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (full) Color(0x1AFFFFFF) else CpColors.AccentDim)
                    .clickable { controller.addLayer() }
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Icon(
                    Icons.Rounded.Add,
                    contentDescription = "新建图层",
                    tint = if (full) CpColors.TextMuted else CpColors.Accent,
                    modifier = Modifier.size(16.dp)
                )
                Spacer(Modifier.width(2.dp))
                Text(
                    "新建",
                    color = if (full) CpColors.TextMuted else Color(0xFFCCFBF1),
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )
            }
            if (onClose != null) {
                IconButton(onClick = onClose, modifier = Modifier.size(36.dp)) {
                    Icon(
                        if (compact) Icons.Rounded.Close else Icons.Rounded.ExpandMore,
                        contentDescription = if (compact) "收起图层面板" else "折叠图层面板",
                        tint = CpColors.TextSecondary,
                        modifier = Modifier.size(20.dp)
                    )
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
        LazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            items(state.layers, key = { it.id }) { layer ->
                key(layer.id) {
                    LayerRow(layer = layer, controller = controller)
                }
            }
        }
        val selected = state.layers.firstOrNull { it.selected }
        val canDelete = selected != null && !selected.isBackground && state.drawLayerCount > 1
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            val deleteEnabled = canDelete
            Row(
                Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (deleteEnabled) Color(0x26F87171) else Color(0x12FFFFFF))
                    .clickable {
                        val sel = controller.state.layers.firstOrNull { it.selected }
                        if (sel != null) controller.deleteLayer(sel.id)
                    }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Icon(
                    Icons.Rounded.Delete,
                    contentDescription = "删除图层",
                    tint = if (deleteEnabled) CpColors.Danger else CpColors.TextMuted,
                    modifier = Modifier.size(16.dp)
                )
                Spacer(Modifier.width(4.dp))
                Text(
                    "删除图层",
                    color = if (deleteEnabled) CpColors.Danger else CpColors.TextMuted,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )
            }
            Spacer(Modifier.weight(1f))
            if (selected != null && !selected.isBackground) {
                Text("已选：${selected.name}", color = CpColors.TextMuted, fontSize = 11.sp)
            }
        }
    }
}

@Composable
private fun LayerRow(layer: LayerUi, controller: EngineController) {
    val shape = RoundedCornerShape(12.dp)
    var dragging by remember { mutableStateOf(false) }
    var dragValue by remember { mutableFloatStateOf(layer.opacity) }
    val shownOpacity = if (dragging) dragValue else layer.opacity
    val rowClickable = if (layer.isBackground) Modifier else Modifier.clickable { controller.selectLayer(layer.id) }

    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(
                when {
                    layer.selected && !layer.isBackground -> Color(0x262DD4BF)
                    layer.isBackground -> Color(0x0FFFFFFF)
                    else -> Color(0x0DFFFFFF)
                }
            )
            .border(
                1.dp,
                if (layer.selected && !layer.isBackground) CpColors.Accent.copy(alpha = 0.65f) else Color(0x14FFFFFF),
                shape
            )
            .then(rowClickable)
            .padding(start = 4.dp, end = 8.dp, top = 6.dp, bottom = 6.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(
                onClick = { controller.setLayerVisibility(layer.id, !layer.isVisible) },
                modifier = Modifier.size(34.dp)
            ) {
                Icon(
                    if (layer.isVisible) Icons.Rounded.Visibility else Icons.Rounded.VisibilityOff,
                    contentDescription = if (layer.isVisible) "隐藏图层" else "显示图层",
                    tint = if (layer.isVisible) CpColors.TextPrimary else CpColors.TextMuted,
                    modifier = Modifier.size(19.dp)
                )
            }
            Column(Modifier.weight(1f).padding(start = 2.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        layer.name,
                        color = if (layer.isVisible) CpColors.TextPrimary else CpColors.TextSecondary,
                        fontSize = 13.sp,
                        fontWeight = if (layer.selected && !layer.isBackground) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (layer.isBackground) {
                        Spacer(Modifier.width(4.dp))
                        Icon(
                            Icons.Rounded.Lock,
                            contentDescription = "已锁定",
                            tint = CpColors.Amber,
                            modifier = Modifier.size(13.dp)
                        )
                    }
                }
                if (layer.isBackground) {
                    Text(
                        "背景纸层 · 不可绘制",
                        color = CpColors.TextMuted,
                        fontSize = 10.sp
                    )
                } else {
                    Text(
                        "不透明度 ${(shownOpacity * 100f).roundToInt()}% ${if (layer.tileCount == 0) "· 空" else ""}",
                        color = CpColors.TextSecondary,
                        fontSize = 10.sp
                    )
                }
            }
            if (layer.isBackground) {
                PaperColorChip(current = layer.solidColor, onPick = { controller.setBackgroundColor(it) })
            } else if (layer.selected) {
                Box(
                    Modifier
                        .size(8.dp)
                        .clip(CircleShape)
                        .background(CpColors.Accent)
                )
            }
        }
        if (!layer.isBackground) {
            Slider(
                value = shownOpacity.coerceIn(0f, 1f),
                onValueChange = { v ->
                    if (!dragging) {
                        dragging = true
                        dragValue = layer.opacity
                        controller.beginLayerOpacity(layer.id)
                    }
                    dragValue = v
                    controller.setLayerOpacityLive(layer.id, v)
                },
                onValueChangeFinished = {
                    if (dragging) {
                        dragging = false
                        controller.endLayerOpacity()
                    }
                },
                valueRange = 0f..1f,
                modifier = Modifier.fillMaxWidth().padding(start = 4.dp, top = 6.dp, bottom = 0.dp).height(26.dp),
                colors = SliderDefaults.colors(
                    thumbColor = CpColors.Accent,
                    activeTrackColor = CpColors.Accent,
                    inactiveTrackColor = Color(0x33FFFFFF),
                    activeTickColor = Color.Transparent,
                    inactiveTickColor = Color.Transparent
                )
            )
        }
    }
}

@Composable
private fun PaperColorChip(current: Int, onPick: (Int) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    val activePreset = PaperPresets.firstOrNull { it.argb == current }
    Box {
        Row(
            Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0x1AFFFFFF))
                .clickable { expanded = true }
                .padding(start = 6.dp, end = 4.dp, top = 5.dp, bottom = 5.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                Modifier
                    .size(16.dp)
                    .clip(RoundedCornerShape(4.dp))
                    .background(Color(current))
                    .border(1.dp, Color(0x66FFFFFF), RoundedCornerShape(4.dp))
            )
            Spacer(Modifier.width(4.dp))
            Text(
                activePreset?.label ?: "自定义",
                color = CpColors.TextPrimary,
                fontSize = 11.sp,
                maxLines = 1
            )
            Icon(
                Icons.Rounded.ExpandMore,
                contentDescription = "选择纸张底色",
                tint = CpColors.TextSecondary,
                modifier = Modifier.size(16.dp)
            )
        }
        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            containerColor = CpColors.PanelElevated
        ) {
            PaperPresets.forEach { preset ->
                DropdownMenuItem(
                    text = {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Box(
                                Modifier
                                    .size(18.dp)
                                    .clip(RoundedCornerShape(5.dp))
                                    .background(Color(preset.argb))
                                    .border(1.dp, Color(0x66FFFFFF), RoundedCornerShape(5.dp))
                            )
                            Spacer(Modifier.width(10.dp))
                            Text(
                                preset.label,
                                color = CpColors.TextPrimary,
                                fontSize = 13.sp
                            )
                        }
                    },
                    trailingIcon = {
                        if (preset.argb == current) {
                            Icon(
                                Icons.Rounded.Check,
                                contentDescription = "当前纸张",
                                tint = CpColors.Accent,
                                modifier = Modifier.size(16.dp)
                            )
                        }
                    },
                    onClick = {
                        expanded = false
                        onPick(preset.argb)
                    }
                )
            }
        }
    }
}
