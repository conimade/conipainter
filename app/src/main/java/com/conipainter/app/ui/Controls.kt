package com.conipainter.app.ui

import android.os.SystemClock
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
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
import androidx.compose.material.icons.rounded.Menu
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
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
import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.zIndex
import androidx.compose.ui.geometry.Rect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext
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
import androidx.compose.ui.unit.Dp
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
 * Compact left-rail parameter button. Tapping opens the horizontal drag
 * popup instead of adjusting with a vertical slider.
 */
@Composable
fun LeftParamButton(
    label: String,
    valueText: String,
    active: Boolean,
    accent: Color,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    compact: Boolean = false
) {
    val shape = RoundedCornerShape(7.5.dp)
    Column(
        modifier
            .clip(shape)
            .background(if (active) CpColors.AccentDim else Color(0x12FFFFFF))
            .border(0.75.dp, if (active) accent.copy(alpha = 0.65f) else Color.Transparent, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 2.dp, vertical = if (compact) 3.75.dp else 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(
            label,
            color = if (active) accent else CpColors.TextSecondary,
            fontSize = if (compact) 7.5.sp else 8.25.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1
        )
        Spacer(Modifier.height(1.5.dp))
        Text(
            valueText,
            color = if (active) accent else CpColors.TextPrimary,
            fontSize = if (compact) 6.75.sp else 7.5.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1
        )
    }
}

/**
 * Horizontal drag slider shown when a left-rail parameter is tapped. The
 * caller supplies a card width of at least 35% of the screen width so finger
 * drags resolve fine 1px / 1% steps comfortably.
 */
@Composable
private fun HorizontalParamSlider(
    value: Float,
    range: ClosedFloatingPointRange<Float>,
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
    val currentValue by rememberUpdatedState(value)

    Canvas(
            modifier
                .height(48.dp)
                .pointerInput(minV, maxV, nonlinearSize) {
                    val pad = 18.dp.toPx()
                    fun valueAtX(x: Float): Float {
                        val usable = (size.width - 2f * pad).coerceAtLeast(1f)
                        val t = ((x - pad) / usable).coerceIn(0f, 1f)
                        return if (nonlinearSize) sizeSliderTToSize(t) else minV + t * (maxV - minV)
                    }
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        currentOnStart()
                        currentOnChange(valueAtX(down.position.x))
                        down.consume()
                        drag(down.id) { change ->
                            currentOnChange(valueAtX(change.position.x))
                            change.consume()
                        }
                        currentOnEnd()
                    }
                }
        ) {
            val pad = 18.dp.toPx()
            val left = pad
            val right = size.width - pad
            val cy = size.height * 0.5f
            val t = if (nonlinearSize) {
                sizeToSliderT(currentValue)
            } else {
                ((currentValue - minV) / (maxV - minV).coerceAtLeast(1e-6f)).coerceIn(0f, 1f)
            }
            val thumbX = left + t * (right - left)
            drawLine(
                color = Color(0x33FFFFFF),
                start = Offset(left, cy),
                end = Offset(right, cy),
                strokeWidth = 6.dp.toPx(),
                cap = StrokeCap.Round
            )
            drawLine(
                color = accent.copy(alpha = 0.85f),
                start = Offset(left, cy),
                end = Offset(thumbX, cy),
                strokeWidth = 6.dp.toPx(),
                cap = StrokeCap.Round
            )
            drawCircle(Color(0xFF0C0E12), radius = 12.dp.toPx(), center = Offset(thumbX, cy))
            drawCircle(accent, radius = 8.dp.toPx(), center = Offset(thumbX, cy))
            drawCircle(Color(0xFF0C0E12), radius = 3.dp.toPx(), center = Offset(thumbX, cy))
    }
}

/**
 * Modal horizontal-slider popup shared by compact and tablet layouts. Shown
 * after tapping 大小 / 透明 / 力度 / 防抖 on the left rail; dims the rest of
 * the UI and closes on outside tap or the X button.
 */
@Composable
fun ParamSliderPopupHost(
    ui: PainterUiState,
    cardWidth: Dp,
    modifier: Modifier = Modifier
) {
    val target = ui.sliderPopup
    if (target == ActiveSlider.None) return

    val label = when (target) {
        ActiveSlider.Size -> "画笔大小"
        ActiveSlider.Opacity -> "透明度"
        ActiveSlider.BlendStrength -> "混色力度"
        ActiveSlider.Stabilizer -> "防抖"
        ActiveSlider.None -> ""
    }
    val valueText = when (target) {
        ActiveSlider.Size -> "${ui.sizeDisplay.roundToInt()}px"
        ActiveSlider.Opacity -> "${(ui.opacityDisplay * 100f).roundToInt()}%"
        ActiveSlider.BlendStrength -> "${(ui.blendStrengthDisplay * 100f).roundToInt()}%"
        ActiveSlider.Stabilizer -> "${(ui.stabilizerDisplay * 100f).roundToInt()}%"
        ActiveSlider.None -> ""
    }
    val value = when (target) {
        ActiveSlider.Size -> ui.sizeDisplay
        ActiveSlider.Opacity -> ui.opacityDisplay
        ActiveSlider.BlendStrength -> ui.blendStrengthDisplay
        ActiveSlider.Stabilizer -> ui.stabilizerDisplay
        ActiveSlider.None -> 0f
    }
    val range = when (target) {
        ActiveSlider.Size -> 1f..300f
        ActiveSlider.Opacity -> 0.01f..1f
        ActiveSlider.BlendStrength -> 0.01f..1f
        ActiveSlider.Stabilizer -> 0f..1f
        ActiveSlider.None -> 0f..1f
    }
    val accent = when (target) {
        ActiveSlider.Size -> CpColors.Accent
        ActiveSlider.Opacity -> CpColors.Amber
        ActiveSlider.BlendStrength -> CpColors.Rose
        ActiveSlider.Stabilizer -> CpColors.Rose
        ActiveSlider.None -> CpColors.Accent
    }

    Box(modifier.fillMaxSize().blockCanvasTouches()) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Color(0x66000000))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null
                ) { ui.closeSliderPopup() }
        )
        Surface(
            modifier = Modifier
                .align(Alignment.Center)
                .width(cardWidth)
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null
                ) {},
            shape = RoundedCornerShape(18.dp),
            color = CpColors.PanelElevated,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 20.dp
        ) {
            Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        label,
                        color = CpColors.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1
                    )
                    Spacer(Modifier.weight(1f))
                    Text(
                        valueText,
                        color = accent,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1
                    )
                    Spacer(Modifier.width(4.dp))
                    IconButton(
                        onClick = { ui.closeSliderPopup() },
                        modifier = Modifier.size(30.dp)
                    ) {
                        Icon(
                            Icons.Rounded.Close,
                            contentDescription = "关闭调节",
                            tint = CpColors.TextSecondary,
                            modifier = Modifier.size(17.dp)
                        )
                    }
                }
                HorizontalParamSlider(
                    value = value,
                    range = range,
                    accent = accent,
                    onDragStart = {
                        when (target) {
                            ActiveSlider.Size -> ui.beginSlider(ActiveSlider.Size)
                            ActiveSlider.Opacity -> ui.beginSlider(ActiveSlider.Opacity)
                            ActiveSlider.BlendStrength -> ui.beginSlider(ActiveSlider.BlendStrength)
                            ActiveSlider.Stabilizer -> ui.beginStabilizer()
                            ActiveSlider.None -> Unit
                        }
                    },
                    onValueChange = { v ->
                        when (target) {
                            ActiveSlider.Size -> ui.dragSize(v)
                            ActiveSlider.Opacity -> ui.dragOpacity(v)
                            ActiveSlider.BlendStrength -> ui.dragBlendStrength(v)
                            ActiveSlider.Stabilizer -> ui.dragStabilizer(v)
                            ActiveSlider.None -> Unit
                        }
                    },
                    onDragEnd = {
                        when (target) {
                            ActiveSlider.Size,
                            ActiveSlider.Opacity,
                            ActiveSlider.BlendStrength -> ui.endSlider()
                            ActiveSlider.Stabilizer -> ui.endStabilizer()
                            ActiveSlider.None -> Unit
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                    nonlinearSize = target == ActiveSlider.Size
                )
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
 * v0.4: content-adaptive thumbnails, blend-mode picker with live preview,
 * quick action capsule, drag-handle reorder and two-finger Alpha lock swipe.
 */
private val BlendModeNames = arrayOf(
    "正常", "正片叠底", "滤色", "叠加", "柔光", "强光",
    "变暗", "变亮", "颜色减淡", "颜色加深", "差值", "色相", "饱和度"
)

private fun blendModeLabel(mode: Int): String =
    BlendModeNames.getOrElse(mode) { BlendModeNames[0] }

@Composable
private fun LayerThumbnail(layer: LayerUi, controller: EngineController, sizeDp: Int) {
    val requestPx = (sizeDp * 2).coerceIn(32, 96)
    var bitmap by remember(layer.id) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(layer.id, layer.contentRevision, layer.solidColor, layer.isBackground) {
        val pixels = withContext(Dispatchers.Default) {
            if (layer.isBackground) {
                IntArray(requestPx * requestPx) { layer.solidColor }
            } else {
                controller.renderLayerThumbnail(layer.id, requestPx)
            }
        }
        bitmap = if (pixels != null && pixels.size == requestPx * requestPx) {
            val bmp = withContext(Dispatchers.Default) {
                Bitmap.createBitmap(pixels, requestPx, requestPx, Bitmap.Config.ARGB_8888)
            }
            bmp.asImageBitmap()
        } else {
            null
        }
    }
    val shape = RoundedCornerShape(7.dp)
    Box(
        Modifier
            .size(sizeDp.dp)
            .clip(shape)
            .border(1.dp, Color(0x40FFFFFF), shape)
            .background(Color(0xFF202430)),
        contentAlignment = Alignment.Center
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val cell = 5.dp.toPx().coerceAtLeast(2f)
            val dark = if (layer.alphaLocked) Color(0xFF27364A) else Color(0xFF2B2F38)
            val light = if (layer.alphaLocked) Color(0xFF3D5578) else Color(0xFF3A404D)
            var row = 0
            var y = 0f
            while (y < size.height) {
                var col = 0
                var x = 0f
                while (x < size.width) {
                    drawRect(if ((row + col) % 2 == 0) dark else light, Offset(x, y), Size(cell, cell))
                    x += cell
                    col++
                }
                y += cell
                row++
            }
            bitmap?.let { bmp ->
                drawImage(
                    image = bmp,
                    srcSize = IntSize(bmp.width, bmp.height),
                    dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                    filterQuality = FilterQuality.Medium
                )
            }
        }
        if (layer.isBackground) {
            Icon(
                Icons.Rounded.Lock,
                contentDescription = "背景纸层已锁定",
                tint = Color(0xFF1F2937),
                modifier = Modifier
                    .size(15.dp)
                    .background(Color(0xCCFFFFFF), CircleShape)
                    .padding(2.dp)
            )
        }
        if (layer.alphaLocked && !layer.isBackground) {
            Box(
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(1.dp)
                    .size(13.dp)
                    .clip(CircleShape)
                    .background(Color(0xFF3B82F6)),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    Icons.Rounded.Lock,
                    contentDescription = "Alpha 已锁定",
                    tint = Color.White,
                    modifier = Modifier.size(8.dp)
                )
            }
        }
    }
}

@Composable
private fun BlendModeDropdown(layer: LayerUi, controller: EngineController) {
    var open by remember(layer.id) { mutableStateOf(false) }
    val listState = rememberLazyListState()
    Box {
        Row(
            Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0x1FFFFFFF))
                .border(1.dp, Color(0x1FFFFFFF), RoundedCornerShape(8.dp))
                .clickable(enabled = !layer.isBackground) {
                    open = true
                }
                .padding(start = 6.dp, end = 2.dp, top = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                blendModeLabel(layer.blendMode),
                color = CpColors.TextPrimary,
                fontSize = 9.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1
            )
            Icon(
                Icons.Rounded.ExpandMore,
                contentDescription = "选择混合模式",
                tint = CpColors.TextSecondary,
                modifier = Modifier.size(14.dp)
            )
        }
        DropdownMenu(
            expanded = open,
            onDismissRequest = {
                open = false
                controller.cancelLayerBlendPreview(layer.id)
            },
            containerColor = CpColors.PanelElevated
        ) {
            Box(Modifier.width(150.dp).height(292.dp)) {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(vertical = 4.dp)
                ) {
                    items(BlendModeNames.size) { idx ->
                        val highlighted = listState.firstVisibleItemIndex == idx
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .height(38.dp)
                                .background(if (highlighted) CpColors.AccentDim else Color.Transparent)
                                .clickable {
                                    controller.setLayerBlendMode(layer.id, idx)
                                    open = false
                                }
                                .padding(horizontal = 10.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                blendModeLabel(idx),
                                color = if (highlighted) Color(0xFFCCFBF1) else CpColors.TextPrimary,
                                fontSize = 12.sp,
                                fontWeight = if (highlighted) FontWeight.SemiBold else FontWeight.Normal,
                                modifier = Modifier.weight(1f)
                            )
                            if (idx == layer.blendMode) {
                                Icon(
                                    Icons.Rounded.Check,
                                    contentDescription = "当前混合模式",
                                    tint = CpColors.Accent,
                                    modifier = Modifier.size(14.dp)
                                )
                            }
                        }
                    }
                }
            }
        }
    }
    LaunchedEffect(open) {
        if (open) {
            val initial = layer.blendMode.coerceIn(0, BlendModeNames.size - 1)
            listState.scrollToItem(initial)
            snapshotFlow { listState.firstVisibleItemIndex }.collectLatest { idx ->
                if (idx in BlendModeNames.indices) {
                    controller.previewLayerBlendMode(layer.id, idx)
                }
            }
        }
    }
}

@Composable
fun LayerPanel(
    controller: EngineController,
    compact: Boolean,
    onClose: (() -> Unit)?,
    modifier: Modifier = Modifier
) {
    val state = controller.state
    val context = LocalContext.current
    val haptic = LocalHapticFeedback.current
    val drawLayers = state.layers.filter { !it.isBackground }
    val selected = state.layers.firstOrNull { it.selected }
        ?: state.layers.firstOrNull { !it.isBackground }
    val full = state.drawLayerCount >= state.maxDrawLayers
    val canMergeVisible = state.layers.count { !it.isBackground && it.isVisible } >= 2
    val scrollState = rememberScrollState()
    var addMenuOpen by remember { mutableStateOf(false) }

    var panelTopInRoot by remember { mutableFloatStateOf(0f) }
    val rowBounds = remember { mutableStateMapOf<Int, Rect>() }
    var dragLayerId by remember { mutableStateOf<Int?>(null) }
    var dragStartRootY by remember { mutableFloatStateOf(0f) }
    var dragStartTopInRoot by remember { mutableFloatStateOf(0f) }
    var dragDeltaY by remember { mutableFloatStateOf(0f) }
    var dragTargetIndex by remember { mutableIntStateOf(-1) }

    fun toggleAlphaLock(layer: LayerUi) {
        val next = !layer.alphaLocked
        val ok = controller.setLayerAlphaLocked(layer.id, next)
        if (ok) {
            try {
                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
            } catch (_: Throwable) {
            }
            Toast.makeText(
                context,
                if (next) "已开启 Alpha 锁定" else "已关闭 Alpha 锁定",
                Toast.LENGTH_SHORT
            ).show()
        }
    }

    fun toggleClip(layer: LayerUi) {
        if (layer.isBackground) return
        val next = !layer.isClipped
        val ok = controller.setLayerClipped(layer.id, next)
        if (ok) {
            try {
                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
            } catch (_: Throwable) {
            }
            Toast.makeText(
                context,
                if (next) "已创建剪贴蒙版 ↳" else "已取消剪贴蒙版",
                Toast.LENGTH_SHORT
            ).show()
        } else {
            Toast.makeText(
                context,
                if (next) "无法剪贴：需要下方基底图层，且链长不超过 15 层" else "无法取消剪贴",
                Toast.LENGTH_SHORT
            ).show()
        }
    }

    fun computeTarget(pointerYInRoot: Float): Int {
        val id = dragLayerId ?: return -1
        val remaining = drawLayers.filter { it.id != id }
        var slot = 0
        for (layer in remaining) {
            val rect = rowBounds[layer.id] ?: continue
            if (pointerYInRoot > rect.top + rect.height * 0.5f) slot++
        }
        return slot.coerceIn(0, remaining.size)
    }

    fun finishDrag() {
        val id = dragLayerId ?: return
        val oldDisplay = drawLayers.indexOfFirst { it.id == id }
        val targetDisplay = dragTargetIndex
        dragLayerId = null
        dragDeltaY = 0f
        dragTargetIndex = -1
        if (oldDisplay >= 0 && targetDisplay >= 0 && targetDisplay != oldDisplay) {
            val total = state.layers.size
            val fromDoc = total - 1 - oldDisplay
            val toDoc = total - 1 - targetDisplay
            controller.moveLayer(fromDoc, toDoc)
        }
    }

    fun insertionLineRootY(): Float {
        val id = dragLayerId ?: return panelTopInRoot
        val remaining = drawLayers.filter { it.id != id }
        if (remaining.isEmpty()) return rowBounds[id]?.top ?: panelTopInRoot
        if (dragTargetIndex <= 0) {
            return rowBounds[remaining.first().id]?.top ?: panelTopInRoot
        }
        if (dragTargetIndex >= remaining.size) {
            return rowBounds[remaining.last().id]?.bottom ?: panelTopInRoot
        }
        return rowBounds[remaining[dragTargetIndex].id]?.top ?: panelTopInRoot
    }

    val dragLayer = dragLayerId?.let { id -> state.layers.firstOrNull { it.id == id } }

    Box(
        modifier
            .fillMaxSize()
            .onGloballyPositioned { panelTopInRoot = it.positionInRoot().y }
    ) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 14.dp, end = 4.dp, top = 8.dp, bottom = 5.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("图层", color = CpColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.width(5.dp))
                Text(
                    "(${state.drawLayerCount}/${state.maxDrawLayers})",
                    color = CpColors.TextMuted,
                    fontSize = 11.sp
                )
                Spacer(Modifier.weight(1f))
                Row(
                    Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(if (canMergeVisible) Color(0x263B82F6) else Color(0x12FFFFFF))
                        .clickable { controller.mergeVisibleLayers() }
                        .padding(horizontal = 7.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        "合并可见",
                        color = if (canMergeVisible) Color(0xFF93C5FD) else CpColors.TextMuted,
                        fontSize = 10.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1
                    )
                }
                Spacer(Modifier.width(4.dp))
                Box {
                    Box(
                        Modifier
                            .size(28.dp)
                            .clip(RoundedCornerShape(9.dp))
                            .background(if (full) Color(0x12FFFFFF) else CpColors.AccentDim)
                            .clickable { addMenuOpen = true },
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            Icons.Rounded.Add,
                            contentDescription = "新建图层菜单",
                            tint = if (full) CpColors.TextMuted else CpColors.Accent,
                            modifier = Modifier.size(17.dp)
                        )
                    }
                    DropdownMenu(
                        expanded = addMenuOpen,
                        onDismissRequest = { addMenuOpen = false },
                        containerColor = CpColors.PanelElevated
                    ) {
                        DropdownMenuItem(
                            text = { Text("新建图层", color = CpColors.TextPrimary) },
                            onClick = {
                                addMenuOpen = false
                                controller.addLayer()
                            }
                        )
                        DropdownMenuItem(
                            text = {
                                Text(
                                    "新建水彩层（💧）",
                                    color = if (full) CpColors.TextMuted else Color(0xFFCCFBF1)
                                )
                            },
                            enabled = !full,
                            onClick = {
                                addMenuOpen = false
                                controller.addWatercolorLayer()
                            }
                        )
                    }
                }
                if (onClose != null) {
                    IconButton(onClick = onClose, modifier = Modifier.size(32.dp)) {
                        Icon(
                            if (compact) Icons.Rounded.Close else Icons.Rounded.ExpandMore,
                            contentDescription = if (compact) "收起图层面板" else "折叠图层面板",
                            tint = CpColors.TextSecondary,
                            modifier = Modifier.size(18.dp)
                        )
                    }
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))

            val sel = selected
            val canDuplicate = sel != null && !sel.isBackground && !full
            val selIndex = if (sel != null) state.layers.indexOfFirst { it.id == sel.id } else -1
            val below = if (selIndex >= 0) state.layers.getOrNull(selIndex + 1) else null
            val canMergeDown = sel != null && !sel.isBackground && below != null &&
                !below.isBackground && below.isVisible
            val canClear = sel != null && !sel.isBackground
            val canDelete = sel != null && !sel.isBackground && state.drawLayerCount > 1
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                CapsuleAction("复制", canDuplicate) {
                    if (sel != null) controller.duplicateLayer(sel.id)
                }
                CapsuleAction("向下合并", canMergeDown) {
                    if (sel != null) controller.mergeLayerDown(sel.id)
                }
                CapsuleAction(
                    if (sel?.alphaLocked == true) "已锁Alpha" else "Alpha锁",
                    enabled = sel != null && !sel.isBackground,
                    active = sel?.alphaLocked == true,
                    activeColor = Color(0xFF3B82F6)
                ) {
                    if (sel != null && !sel.isBackground) toggleAlphaLock(sel)
                }
                CapsuleAction(
                    if (sel?.isClipped == true) "剪贴蒙版 ↳ 已启用" else "剪贴蒙版 ↳",
                    enabled = sel != null && !sel.isBackground &&
                        (sel.isClipped || (selIndex >= 0 && selIndex + 1 < state.layers.size)),
                    active = sel?.isClipped == true,
                    activeColor = CpColors.Amber
                ) {
                    if (sel != null && !sel.isBackground) toggleClip(sel)
                }
                CapsuleAction("清空", canClear) {
                    if (sel != null) controller.clearLayer(sel.id)
                }
                CapsuleAction("删除", canDelete) {
                    if (sel != null) controller.deleteLayer(sel.id)
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x14FFFFFF)))

            Column(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(scrollState)
                    .padding(horizontal = 8.dp, vertical = 4.dp)
            ) {
                state.layers.forEach { layer ->
                    key(layer.id) {
                        LayerRow(
                            layer = layer,
                            controller = controller,
                            ghosted = dragLayerId == layer.id,
                            onBounds = { rowBounds[layer.id] = it },
                            onDragStart = { startRootY ->
                                dragLayerId = layer.id
                                dragStartRootY = startRootY
                                dragStartTopInRoot = rowBounds[layer.id]?.top ?: startRootY
                                dragDeltaY = 0f
                                dragTargetIndex = drawLayers.indexOfFirst { it.id == layer.id }.coerceAtLeast(0)
                            },
                            onDrag = { dy ->
                                dragDeltaY += dy
                                dragTargetIndex = computeTarget(dragStartRootY + dragDeltaY)
                            },
                            onDragEnd = { finishDrag() },
                            onToggleAlphaLock = {
                                // FR-1002: two-finger right swipe toggles clipping
                                // when Alpha lock is already on; otherwise it
                                // toggles Alpha lock.
                                if (layer.alphaLocked) toggleClip(layer) else toggleAlphaLock(layer)
                            }
                        )
                        Spacer(Modifier.height(5.dp))
                    }
                }
                Spacer(Modifier.height(6.dp))
            }
        }

        if (dragLayer != null && dragTargetIndex >= 0) {
            val lineLocalY = insertionLineRootY() - panelTopInRoot
            Box(
                Modifier
                    .fillMaxWidth()
                    .zIndex(1f)
                    .offset { IntOffset(0, lineLocalY.roundToInt()) }
                    .padding(horizontal = 8.dp)
                    .height(3.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(CpColors.Accent)
            )
            val floatLocalY = dragStartTopInRoot - panelTopInRoot + dragDeltaY
            Box(
                Modifier
                    .fillMaxWidth()
                    .zIndex(2f)
                    .offset { IntOffset(0, floatLocalY.roundToInt()) }
                    .padding(horizontal = 10.dp)
            ) {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = CpColors.PanelElevated,
                    border = BorderStroke(1.dp, CpColors.Accent.copy(alpha = 0.75f)),
                    shadowElevation = 14.dp
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        LayerThumbnail(dragLayer, controller, 38)
                        Spacer(Modifier.width(8.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                dragLayer.name,
                                color = CpColors.TextPrimary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                "${blendModeLabel(dragLayer.blendMode)} · ${(dragLayer.opacity * 100f).roundToInt()}%",
                                color = CpColors.TextSecondary,
                                fontSize = 10.sp,
                                maxLines = 1
                            )
                        }
                        Icon(
                            Icons.Rounded.Menu,
                            contentDescription = "正在拖动",
                            tint = CpColors.Accent,
                            modifier = Modifier.size(18.dp)
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CapsuleAction(
    label: String,
    enabled: Boolean,
    active: Boolean = false,
    activeColor: Color = CpColors.Accent,
    onClick: () -> Unit
) {
    val bg = when {
        active -> activeColor.copy(alpha = 0.22f)
        enabled -> Color(0x1FFFFFFF)
        else -> Color(0x0DFFFFFF)
    }
    val fg = when {
        active -> Color(0xFF93C5FD)
        enabled -> CpColors.TextPrimary
        else -> CpColors.TextMuted
    }
    Box(
        Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(bg)
            .border(1.dp, if (active) activeColor.copy(alpha = 0.6f) else Color(0x1AFFFFFF), RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 7.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(label, color = fg, fontSize = 10.5.sp, fontWeight = FontWeight.Medium, maxLines = 1)
    }
}

private fun Modifier.twoFingerSwipeRight(
    thresholdDp: Int = 40,
    onSwipe: () -> Unit
): Modifier = pointerInput(thresholdDp) {
    val threshold = thresholdDp.dp.toPx()
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false)
        var tracking = false
        var startX = 0f
        var startY = 0f
        var triggered = false
        while (true) {
            val event = awaitPointerEvent()
            val pressed = event.changes.filter { it.pressed }
            if (pressed.isEmpty()) break
            if (!triggered) {
                if (pressed.size >= 2) {
                    val avgX = pressed.map { it.position.x }.average().toFloat()
                    val avgY = pressed.map { it.position.y }.average().toFloat()
                    if (!tracking) {
                        tracking = true
                        startX = avgX
                        startY = avgY
                    }
                    val dx = avgX - startX
                    val dy = avgY - startY
                    if (dx > threshold && abs(dy) < threshold * 1.6f) {
                        triggered = true
                        event.changes.forEach { if (it.pressed) it.consume() }
                        onSwipe()
                    }
                } else {
                    tracking = false
                }
            } else {
                event.changes.forEach { if (it.pressed) it.consume() }
            }
        }
    }
}

@Composable
private fun LayerRow(
    layer: LayerUi,
    controller: EngineController,
    ghosted: Boolean,
    onBounds: (Rect) -> Unit,
    onDragStart: (Float) -> Unit,
    onDrag: (Float) -> Unit,
    onDragEnd: () -> Unit,
    onToggleAlphaLock: () -> Unit
) {
    val shape = RoundedCornerShape(12.dp)
    var draggingOpacity by remember { mutableStateOf(false) }
    var dragValue by remember { mutableFloatStateOf(layer.opacity) }
    val shownOpacity = if (layer.selected && draggingOpacity) dragValue else layer.opacity
    var handleTopInRoot by remember { mutableFloatStateOf(0f) }
    val currentToggleAlpha by rememberUpdatedState(onToggleAlphaLock)
    val currentDragStart by rememberUpdatedState(onDragStart)
    val currentDrag by rememberUpdatedState(onDrag)
    val currentDragEnd by rememberUpdatedState(onDragEnd)

    Column(
        Modifier
            .fillMaxWidth()
            .onGloballyPositioned { onBounds(it.boundsInRoot()) }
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
                if (layer.selected && !layer.isBackground) CpColors.Accent.copy(alpha = 0.65f)
                else Color(0x14FFFFFF),
                shape
            )
            .graphicsLayer { alpha = if (ghosted) 0.22f else 1f }
            .then(
                if (!layer.isBackground) {
                    Modifier.twoFingerSwipeRight { currentToggleAlpha() }
                } else Modifier
            )
            .then(
                if (!layer.isBackground) {
                    Modifier.clickable { controller.selectLayer(layer.id) }
                } else Modifier
            )
            .padding(start = if (layer.isClipped) 19.dp else 3.dp, end = 4.dp, top = 5.dp, bottom = 5.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (layer.isClipped) {
                Text(
                    "↳",
                    color = CpColors.Amber,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(end = 1.dp)
                )
            }
            IconButton(
                onClick = { controller.setLayerVisibility(layer.id, !layer.isVisible) },
                modifier = Modifier.size(28.dp)
            ) {
                Icon(
                    if (layer.isVisible) Icons.Rounded.Visibility else Icons.Rounded.VisibilityOff,
                    contentDescription = if (layer.isVisible) "隐藏图层" else "显示图层",
                    tint = if (layer.isVisible) CpColors.TextPrimary else CpColors.TextMuted,
                    modifier = Modifier.size(17.dp)
                )
            }
            Spacer(Modifier.width(2.dp))
            LayerThumbnail(layer, controller, 38)
            Spacer(Modifier.width(6.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        layer.name,
                        color = if (layer.isVisible) CpColors.TextPrimary else CpColors.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = if (layer.selected && !layer.isBackground) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false)
                    )
                    if (layer.isWatercolor) {
                        Spacer(Modifier.width(3.dp))
                        WatercolorLayerBadge(layer) { controller.dryActiveWatercolorLayer() }
                    }
                    if (layer.selected && !layer.isBackground) {
                        Spacer(Modifier.width(2.dp))
                        Icon(
                            Icons.Rounded.Check,
                            contentDescription = "当前图层",
                            tint = CpColors.Accent,
                            modifier = Modifier.size(13.dp)
                        )
                    }
                }
                if (layer.isBackground) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("底色:", color = CpColors.TextMuted, fontSize = 9.5.sp)
                        Spacer(Modifier.width(3.dp))
                        PaperColorChip(
                            current = layer.solidColor,
                            onPick = { controller.setBackgroundColor(it) }
                        )
                    }
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            if (layer.isVisible) "不透明度 ${(shownOpacity * 100f).roundToInt()}%"
                            else "已隐藏 · ${(shownOpacity * 100f).roundToInt()}%",
                            color = CpColors.TextSecondary,
                            fontSize = 9.5.sp,
                            maxLines = 1
                        )
                        if (layer.alphaLocked) {
                            Spacer(Modifier.width(4.dp))
                            Text(
                                "Alpha锁定",
                                color = Color(0xFF93C5FD),
                                fontSize = 8.5.sp,
                                maxLines = 1
                            )
                        }
                        if (layer.isClipped) {
                            Spacer(Modifier.width(4.dp))
                            Text(
                                "剪贴蒙版",
                                color = CpColors.Amber,
                                fontSize = 8.5.sp,
                                maxLines = 1
                            )
                        }
                        if (layer.impastoTileCount > 0) {
                            Spacer(Modifier.width(4.dp))
                            Text(
                                "厚涂",
                                color = Color(0xFFFDE68A),
                                fontSize = 8.5.sp,
                                maxLines = 1
                            )
                        }
                    }
                }
            }
            if (!layer.isBackground) {
                Spacer(Modifier.width(4.dp))
                BlendModeDropdown(layer, controller)
                Spacer(Modifier.width(2.dp))
                Box(
                    Modifier
                        .size(24.dp)
                        .onGloballyPositioned { handleTopInRoot = it.positionInRoot().y }
                        .clip(RoundedCornerShape(6.dp))
                        .background(Color(0x14FFFFFF))
                        .pointerInput(layer.id) {
                            detectDragGesturesAfterLongPress(
                                onDragStart = { offset ->
                                    currentDragStart(handleTopInRoot + offset.y)
                                },
                                onDrag = { change, dragAmount ->
                                    change.consume()
                                    currentDrag(dragAmount.y)
                                },
                                onDragEnd = { currentDragEnd() },
                                onDragCancel = { currentDragEnd() }
                            )
                        },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        Icons.Rounded.Menu,
                        contentDescription = "长按拖动排序",
                        tint = CpColors.TextSecondary,
                        modifier = Modifier.size(17.dp)
                    )
                }
            }
            if (layer.isBackground) {
                Box(
                    Modifier
                        .size(24.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(Color(0x14FFFFFF)),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        Icons.Rounded.Lock,
                        contentDescription = "背景纸层已锁定",
                        tint = CpColors.Amber,
                        modifier = Modifier.size(14.dp)
                    )
                }
            }
        }
        if (!layer.isBackground && layer.selected) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 34.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("不透明度", color = CpColors.TextSecondary, fontSize = 9.sp)
                Slider(
                    value = shownOpacity.coerceIn(0f, 1f),
                    onValueChange = { v ->
                        if (!draggingOpacity) {
                            draggingOpacity = true
                            dragValue = layer.opacity
                            controller.beginLayerOpacity(layer.id)
                        }
                        dragValue = v
                        controller.setLayerOpacityLive(layer.id, v)
                    },
                    onValueChangeFinished = {
                        if (draggingOpacity) {
                            draggingOpacity = false
                            controller.endLayerOpacity()
                        }
                    },
                    valueRange = 0f..1f,
                    modifier = Modifier.weight(1f).height(24.dp).padding(horizontal = 4.dp),
                    colors = SliderDefaults.colors(
                        thumbColor = CpColors.Accent,
                        activeTrackColor = CpColors.Accent,
                        inactiveTrackColor = Color(0x33FFFFFF),
                        activeTickColor = Color.Transparent,
                        inactiveTickColor = Color.Transparent
                    )
                )
                Text(
                    "${(shownOpacity * 100f).roundToInt()}%",
                    color = CpColors.TextPrimary,
                    fontSize = 9.5.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.width(30.dp)
                )
            }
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
