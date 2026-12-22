package com.conipainter.app.ui

import android.os.SystemClock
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
import androidx.compose.foundation.layout.statusBarsPadding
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
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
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
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.BrushPresetUi
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.LayerUi
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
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

/**
 * Centre-screen 1:1 diameter dual-ring preview: outer black / inner white
 * 1px anti-aliased strokes at the exact canvas-zoom scale, with a pixel label
 * next to the ring (FR-302 / wireframe 2.1).
 */
@Composable
fun BrushPreviewRing(sizePx: Float, effScale: Float, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val d = (sizePx * effScale.coerceAtLeast(0.001f)).coerceAtLeast(1.5f)
        val r = (d * 0.5f).coerceAtMost(size.minDimension * 0.5f - 2f).coerceAtLeast(0.5f)
        val c = Offset(size.width * 0.5f, size.height * 0.5f)
        // Outer black 1px stroke and inner white 1px stroke, anti-aliased.
        drawCircle(Color(0xE6000000), radius = r + 0.5f, center = c, style = Stroke(width = 1.5f))
        drawCircle(Color.White, radius = (r - 0.5f).coerceAtLeast(0.25f), center = c, style = Stroke(width = 1f))
        drawCircle(Color(0x66000000), radius = r, center = c, style = Stroke(width = 1f))

        // Pixel label beside the ring (e.g. "12 px").
        val label = "${sizePx.roundToInt()} px"
        val paint = android.graphics.Paint().apply {
            isAntiAlias = true
            textSize = 13.dp.toPx()
            typeface = android.graphics.Typeface.DEFAULT_BOLD
        }
        val textW = paint.measureText(label)
        val tx = (c.x + r + 10.dp.toPx()).coerceAtMost(size.width - textW - 4.dp.toPx()).coerceAtLeast(4.dp.toPx())
        val ty = c.y - r * 0.55f
        paint.color = 0xE6000000.toInt()
        paint.style = android.graphics.Paint.Style.STROKE
        paint.strokeWidth = 3.dp.toPx()
        drawContext.canvas.nativeCanvas.drawText(label, tx, ty, paint)
        paint.style = android.graphics.Paint.Style.FILL
        paint.color = 0xFFFFFFFF.toInt()
        drawContext.canvas.nativeCanvas.drawText(label, tx, ty, paint)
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
    modifier: Modifier = Modifier,
    nonlinearSize: Boolean = false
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
                .pointerInput(minV, maxV, nonlinearSize) {
                    val pad = 12.dp.toPx()
                    fun valueAtY(y: Float): Float {
                        val usable = (size.height - 2f * pad).coerceAtLeast(1f)
                        val t = (1f - (y - pad) / usable).coerceIn(0f, 1f)
                        return if (nonlinearSize) sizeSliderTToSize(t) else minV + t * (maxV - minV)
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
                val t = if (nonlinearSize) {
                    sizeToSliderT(value)
                } else {
                    ((value - minV) / (maxV - minV).coerceAtLeast(1e-6f)).coerceIn(0f, 1f)
                }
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

/**
 * Round foreground-colour indicator / HSV popup entry point (40dp).
 * When ui + controller are supplied, pressing and dragging the ball starts a
 * ColorDrop: releasing over the canvas fills the active layer, and holding
 * stationary for 0.4s over the canvas opens the live tolerance slider.
 */
@Composable
fun ColorBall(
    colorArgb: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    sizeDp: Int = 40,
    ui: PainterUiState? = null,
    controller: EngineController? = null
) {
    var originInRoot by remember { mutableStateOf(Offset.Zero) }
    val currentOnClick by rememberUpdatedState(onClick)
    val currentUi by rememberUpdatedState(ui)
    val currentController by rememberUpdatedState(controller)
    val currentColor by rememberUpdatedState(colorArgb)
    val view = LocalView.current

    val gesture = if (ui != null && controller != null) {
        Modifier
            .onGloballyPositioned { originInRoot = it.positionInRoot() }
            .pointerInput(Unit) {
                val slop = 8.dp.toPx()
                coroutineScope {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val uiRef = currentUi ?: return@awaitEachGesture
                        val ctl = currentController ?: return@awaitEachGesture
                        var dropActive = false
                        var moved = 0f
                        var lastX = originInRoot.x + down.position.x
                        var lastY = originInRoot.y + down.position.y
                        var lastMoveTime = SystemClock.uptimeMillis()
                        var timerDone = false
                        val timerJob = launch {
                            while (!timerDone && isActive) {
                                delay(40)
                                if (uiRef.colorDropToleranceMode) break
                                if (!dropActive) continue
                                if (SystemClock.uptimeMillis() - lastMoveTime >= 400L) {
                                    val pt = screenToCanvasIfInside(ctl, uiRef.colorDropX, uiRef.colorDropY)
                                    if (pt != null) {
                                        uiRef.activateColorDropTolerance(uiRef.colorDropX, pt.first, pt.second)
                                        break
                                    }
                                }
                            }
                        }
                        try {
                            drag(down.id) { change ->
                                val rx = originInRoot.x + change.position.x
                                val ry = originInRoot.y + change.position.y
                                moved += hypot(rx - lastX, ry - lastY)
                                lastX = rx
                                lastY = ry
                                if (!dropActive && moved > slop) {
                                    dropActive = true
                                    uiRef.beginColorDrop(rx, ry, currentColor)
                                    lastMoveTime = SystemClock.uptimeMillis()
                                }
                                if (dropActive) {
                                    if (uiRef.colorDropToleranceMode) {
                                        uiRef.updateColorDropTolerance(
                                            rx,
                                            view.width.toFloat().coerceAtLeast(1f)
                                        )
                                    } else {
                                        uiRef.moveColorDrop(rx, ry)
                                        lastMoveTime = SystemClock.uptimeMillis()
                                    }
                                    change.consume()
                                }
                            }
                        } finally {
                            timerDone = true
                            timerJob.cancel()
                        }
                        if (dropActive) {
                            if (uiRef.colorDropToleranceMode) {
                                uiRef.confirmColorDropTolerance()
                            } else {
                                val pt = screenToCanvasIfInside(ctl, uiRef.colorDropX, uiRef.colorDropY)
                                if (pt != null) {
                                    uiRef.dropColorFill(pt.first, pt.second)
                                } else {
                                    uiRef.cancelColorDrop()
                                }
                            }
                        } else {
                            currentOnClick()
                        }
                    }
                }
            }
    } else Modifier.clickable(onClick = onClick)

    Box(
        modifier
            .size(sizeDp.dp)
            .clip(CircleShape)
            .background(Color(0xFF0C0E12))
            .border(2.dp, Color(0xCCFFFFFF), CircleShape)
            .padding(4.dp)
            .clip(CircleShape)
            .background(Color(colorArgb))
            .semantics { contentDescription = "颜色球，可拖拽填色" }
            .then(gesture)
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

/** Vector/bitmap-like stroke waveform thumbnail for each built-in preset. */
@Composable
fun BrushStrokeThumbnail(presetId: Int, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        drawBrushThumbnail(presetId)
    }
}

private fun DrawScope.drawBrushThumbnail(presetId: Int) {
    val w = size.width
    val h = size.height
    if (w <= 2f || h <= 2f) return
    val cy = h * 0.5f
    val x0 = w * 0.10f
    val x1 = w * 0.90f
    val ink = Color(0xFFE8ECF2)
    val isEraser = presetId == 6 || presetId == 7
    if (isEraser) {
        val cell = 6.dp.toPx().coerceAtLeast(3f)
        val dark = Color(0xFF232733)
        val light = Color(0xFF343A49)
        var y = 0f
        var row = 0
        while (y < h) {
            var x = 0f
            var col = 0
            while (x < w) {
                drawRect(if ((row + col) % 2 == 0) dark else light, Offset(x, y), Size(cell, cell))
                x += cell
                col++
            }
            y += cell
            row++
        }
    }
    clipRect(0f, 0f, w, h) {
        when (presetId) {
            0 -> { // HardRound: crisp solid stroke
                drawLine(ink, Offset(x0, cy), Offset(x1, cy), strokeWidth = h * 0.30f, cap = StrokeCap.Round)
            }
            1 -> { // Pencil2B: grainy textured strokes
                for (i in 0 until 7) {
                    val oy = (i - 3) * h * 0.045f
                    val jitter = ((i * 7) % 5 - 2) * h * 0.02f
                    drawLine(
                        ink.copy(alpha = 0.34f + 0.05f * (i % 3)),
                        Offset(x0 + jitter, cy + oy),
                        Offset(x1 + jitter, cy - oy * 0.6f),
                        strokeWidth = h * 0.045f,
                        cap = StrokeCap.Round
                    )
                }
                for (i in 0 until 26) {
                    val t = i / 25f
                    val px = x0 + (x1 - x0) * t
                    val py = cy + ((i * 13) % 9 - 4) * h * 0.032f
                    drawCircle(ink.copy(alpha = 0.75f), radius = h * 0.024f, center = Offset(px, py))
                }
            }
            2 -> { // GPen: steep tapered ink stroke
                val segs = 28
                for (i in 0 until segs) {
                    val t0 = i / segs.toFloat()
                    val t1 = (i + 1) / segs.toFloat()
                    val ya = cy - h * 0.10f * t0
                    val yb = cy - h * 0.10f * t1
                    val width = (h * 0.34f) * (1f - 0.72f * t0).coerceAtLeast(0.12f)
                    drawLine(ink, Offset(x0 + (x1 - x0) * t0, ya), Offset(x0 + (x1 - x0) * t1, yb), strokeWidth = width, cap = StrokeCap.Round)
                }
            }
            3 -> { // SoftAirbrush: gaussian soft buildup
                for (i in 0 until 9) {
                    val spread = h * (0.12f + 0.055f * i)
                    drawLine(ink.copy(alpha = 0.055f), Offset(x0, cy), Offset(x1, cy), strokeWidth = spread * 2f, cap = StrokeCap.Round)
                }
                drawLine(ink.copy(alpha = 0.08f), Offset(x0, cy), Offset(x1, cy), strokeWidth = h * 0.20f, cap = StrokeCap.Round)
            }
            4 -> { // FlatMarker: angled flat nib with overlap darkening
                drawLine(ink.copy(alpha = 0.32f), Offset(x0, cy + h * 0.05f), Offset(x1, cy - h * 0.05f), strokeWidth = h * 0.34f, cap = StrokeCap.Butt)
                drawLine(ink.copy(alpha = 0.62f), Offset(x0 + w * 0.18f, cy + h * 0.08f), Offset(x1 - w * 0.05f, cy - h * 0.02f), strokeWidth = h * 0.24f, cap = StrokeCap.Butt)
            }
            5 -> { // WatercolorWash: soft wash + darker wet edge
                for (i in 0 until 8) {
                    val spread = h * (0.16f + 0.045f * i)
                    drawLine(Color(0xFF7DD3FC).copy(alpha = 0.055f), Offset(x0, cy), Offset(x1, cy), strokeWidth = spread * 2f, cap = StrokeCap.Round)
                }
                drawLine(Color(0xFF7DD3FC).copy(alpha = 0.65f), Offset(x0 + w * 0.05f, cy), Offset(x1 - w * 0.05f, cy), strokeWidth = h * 0.16f, cap = StrokeCap.Round)
                drawLine(Color(0xFFBAE6FD).copy(alpha = 0.85f), Offset(x0 + w * 0.08f, cy - h * 0.15f), Offset(x1 - w * 0.08f, cy - h * 0.15f), strokeWidth = h * 0.035f, cap = StrokeCap.Round)
                drawLine(Color(0xFFBAE6FD).copy(alpha = 0.85f), Offset(x0 + w * 0.08f, cy + h * 0.15f), Offset(x1 - w * 0.08f, cy + h * 0.15f), strokeWidth = h * 0.035f, cap = StrokeCap.Round)
            }
            6 -> { // HardEraser: hard flat erased band
                drawLine(Color(0xFF0E1014), Offset(x0, cy), Offset(x1, cy), strokeWidth = h * 0.32f, cap = StrokeCap.Butt)
            }
            7 -> { // SoftEraser: feathered erased band
                for (i in 0 until 8) {
                    val spread = h * (0.10f + 0.045f * i)
                    drawLine(Color(0xFF0E1014).copy(alpha = 0.14f), Offset(x0, cy), Offset(x1, cy), strokeWidth = spread * 2f, cap = StrokeCap.Round)
                }
            }
        }
    }
}

/** 8-preset brush library drawer/panel with stroke thumbnails and reset badges. */
@Composable
fun BrushLibraryPanel(
    controller: EngineController,
    compact: Boolean,
    onClose: () -> Unit,
    modifier: Modifier = Modifier
) {
    val state = controller.state
    val presets = state.brushPresets
    Column(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text("笔刷库", color = CpColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.width(8.dp))
            Text("${presets.size}款", color = CpColors.TextMuted, fontSize = 11.sp)
            Spacer(Modifier.weight(1f))
            Row(
                Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color(0x16FFFFFF))
                    .clickable(onClick = onClose)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Icon(
                    Icons.Rounded.ExpandMore,
                    contentDescription = "收起笔刷库",
                    tint = CpColors.TextSecondary,
                    modifier = Modifier.size(16.dp)
                )
                Spacer(Modifier.width(2.dp))
                Text("收起", color = CpColors.TextSecondary, fontSize = 12.sp, fontWeight = FontWeight.Medium)
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
        if (presets.isEmpty()) {
            Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) {
                Text("笔刷预设加载中…", color = CpColors.TextMuted, fontSize = 12.sp)
            }
        } else {
            Column(
                Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                presets.chunked(4).forEach { rowPresets ->
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        rowPresets.forEach { preset ->
                            BrushPresetCard(
                                preset = preset,
                                selected = preset.id == state.brushPreset && state.tool != 2 && state.tool != 3,
                                onSelect = { controller.selectBrushPreset(preset.id) },
                                onReset = { controller.resetBrushPreset(preset.id) },
                                modifier = Modifier.weight(1f)
                            )
                        }
                        repeat(4 - rowPresets.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun BrushPresetCard(
    preset: BrushPresetUi,
    selected: Boolean,
    onSelect: () -> Unit,
    onReset: () -> Unit,
    modifier: Modifier = Modifier
) {
    val shape = RoundedCornerShape(12.dp)
    val modified = abs(preset.size - preset.defaultSize) > 0.05f ||
        abs(preset.opacity - preset.defaultOpacity) > 0.005f
    Box(
        modifier
            .height(88.dp)
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x0DFFFFFF))
            .border(
                1.dp,
                if (selected) CpColors.Accent.copy(alpha = 0.75f) else Color(0x1AFFFFFF),
                shape
            )
            .clickable(onClick = onSelect)
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .padding(start = 5.dp, end = 5.dp, top = 6.dp, bottom = 5.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            BrushStrokeThumbnail(preset.id, Modifier.fillMaxWidth().height(36.dp))
            Spacer(Modifier.height(4.dp))
            Text(
                preset.name,
                color = if (selected) Color(0xFFCCFBF1) else CpColors.TextPrimary,
                fontSize = 10.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Text(
                "${preset.size.roundToInt()}px · ${(preset.opacity * 100f).roundToInt()}%",
                color = CpColors.TextMuted,
                fontSize = 8.sp,
                maxLines = 1
            )
        }
        Box(
            Modifier
                .align(Alignment.TopEnd)
                .padding(3.dp)
                .size(20.dp)
                .clip(CircleShape)
                .background(if (modified) Color(0x33FBBF24) else Color(0x1AFFFFFF))
                .clickable(onClick = onReset),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                Icons.Rounded.Refresh,
                contentDescription = "重置${preset.name}默认参数",
                tint = if (modified) CpColors.Amber else CpColors.TextMuted,
                modifier = Modifier.size(12.dp)
            )
        }
    }
}

/** Floating flood-fill property capsule: tolerance slider + sample-all-layers switch. */
@Composable
fun FillOptionsCapsule(
    controller: EngineController,
    modifier: Modifier = Modifier
) {
    val state = controller.state
    var tolerance by remember(state.tool, state.fillTolerance) {
        mutableFloatStateOf(state.fillTolerance.coerceIn(0f, 1f))
    }
    var sampleAll by remember(state.tool, state.fillSampleAllLayers) {
        mutableStateOf(state.fillSampleAllLayers)
    }
    Row(
        modifier
            .clip(RoundedCornerShape(14.dp))
            .background(CpColors.PanelSolid)
            .border(1.dp, CpColors.Stroke, RoundedCornerShape(14.dp))
            .padding(start = 10.dp, end = 6.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text("油漆桶", color = CpColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.width(8.dp))
        Text("容差", color = CpColors.TextSecondary, fontSize = 11.sp)
        Slider(
            value = tolerance,
            onValueChange = { v ->
                tolerance = v.coerceIn(0f, 1f)
                controller.setFillOptionsLive(tolerance, sampleAll)
            },
            onValueChangeFinished = { controller.setFillOptions(tolerance, sampleAll) },
            valueRange = 0f..1f,
            modifier = Modifier.width(112.dp).height(30.dp),
            colors = SliderDefaults.colors(
                thumbColor = CpColors.Accent,
                activeTrackColor = CpColors.Accent,
                inactiveTrackColor = Color(0x33FFFFFF),
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent
            )
        )
        Text(
            "${(tolerance * 100f).roundToInt()}%",
            color = CpColors.Accent,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.width(34.dp)
        )
        Spacer(Modifier.width(4.dp))
        Text("全层", color = CpColors.TextSecondary, fontSize = 11.sp)
        Switch(
            checked = sampleAll,
            onCheckedChange = { checked ->
                sampleAll = checked
                controller.setFillOptions(tolerance, sampleAll)
            },
            modifier = Modifier.scale(0.72f),
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color(0xFF04201C),
                checkedTrackColor = CpColors.Accent,
                uncheckedThumbColor = CpColors.TextSecondary,
                uncheckedTrackColor = Color(0x33FFFFFF),
                uncheckedBorderColor = Color.Transparent
            )
        )
    }
}

/** ColorDrop drag avatar and top 0~100% tolerance bar with live preview feedback. */
@Composable
fun ColorDropOverlay(ui: PainterUiState, modifier: Modifier = Modifier) {
    if (!ui.colorDropActive) return
    Box(modifier) {
        Canvas(Modifier.fillMaxSize()) {
            val c = Offset(ui.colorDropX, ui.colorDropY)
            val radius = 15.dp.toPx()
            drawCircle(
                Color(0x66000000),
                radius = radius + 4.dp.toPx(),
                center = Offset(c.x, c.y + 3.dp.toPx())
            )
            drawCircle(Color(ui.colorDropColor), radius = radius, center = c)
            drawCircle(Color.White, radius = radius, center = c, style = Stroke(2.dp.toPx()))
            drawCircle(
                Color(0x88FFFFFF),
                radius = radius * 0.32f,
                center = Offset(c.x - radius * 0.35f, c.y - radius * 0.35f)
            )
        }
        if (ui.colorDropToleranceMode) {
            val tol = ui.colorDropTolerance.coerceIn(0f, 1f)
            Column(
                Modifier
                    .align(Alignment.TopCenter)
                    .statusBarsPadding()
                    .padding(top = 8.dp)
                    .clip(RoundedCornerShape(16.dp))
                    .background(CpColors.PanelSolid)
                    .border(1.dp, CpColors.Stroke, RoundedCornerShape(16.dp))
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally
            ) {
                Row(
                    Modifier.width(220.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("容差阈值", color = CpColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.weight(1f))
                    Text(
                        "${(tol * 100f).roundToInt()}%",
                        color = CpColors.Accent,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Bold
                    )
                }
                Spacer(Modifier.height(5.dp))
                Canvas(Modifier.width(220.dp).height(8.dp)) {
                    val r = size.height * 0.5f
                    drawRoundRect(Color(0x33FFFFFF), cornerRadius = CornerRadius(r, r))
                    val fillW = size.width * tol
                    if (fillW > 0.5f) {
                        drawRoundRect(
                            CpColors.Accent,
                            size = Size(fillW.coerceAtLeast(r * 2f).coerceAtMost(size.width), size.height),
                            cornerRadius = CornerRadius(r, r)
                        )
                    }
                }
                Spacer(Modifier.height(4.dp))
                Text("左右滑动调节容差 · 松手确认填充", color = CpColors.TextMuted, fontSize = 10.sp)
            }
        }
    }
}
