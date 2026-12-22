package com.conipainter.app.ui

import android.view.MotionEvent
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.DragIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.UiState
import kotlin.math.hypot
import kotlin.math.max

/** Blue status-bar badge shown while a stylus is active (FR-503). */
@Composable
fun StylusBadge(modifier: Modifier = Modifier) {
    Row(
        modifier
            .clip(RoundedCornerShape(10.dp))
            .background(Color(0x333B82F6))
            .border(1.dp, Color(0x663B82F6), RoundedCornerShape(10.dp))
            .padding(horizontal = 8.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(
            Modifier
                .size(7.dp)
                .clip(RoundedCornerShape(4.dp))
                .background(Color(0xFF60A5FA))
        )
        Spacer(Modifier.width(5.dp))
        Text(
            "手写笔已连接",
            color = Color(0xFF93C5FD),
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1
        )
    }
}

/**
 * Draggable handle used by detached colour / layer windows. Calls back with
 * drag deltas in dp so window positions can be stored in layout units.
 */
@Composable
fun PanelDragHandle(
    title: String,
    onClose: (() -> Unit)?,
    onDragStart: () -> Unit,
    onDrag: (Float, Float) -> Unit,
    onDragEnd: () -> Unit,
    modifier: Modifier = Modifier
) {
    val density = LocalDensity.current
    val startCb = rememberUpdatedState(onDragStart)
    val dragCb = rememberUpdatedState(onDrag)
    val endCb = rememberUpdatedState(onDragEnd)
    Row(
        modifier
            .fillMaxWidth()
            .height(30.dp)
            .pointerInput(Unit) {
                detectDragGestures(
                    onDragStart = { startCb.value() },
                    onDragEnd = { endCb.value() },
                    onDragCancel = { endCb.value() },
                    onDrag = { change, dragAmount ->
                        change.consume()
                        dragCb.value(dragAmount.x / density.density, dragAmount.y / density.density)
                    }
                )
            }
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(
            Icons.Rounded.DragIndicator,
            contentDescription = "拖动面板",
            tint = CpColors.TextMuted,
            modifier = Modifier.size(16.dp)
        )
        Spacer(Modifier.width(5.dp))
        Text(taskLabel(title), color = CpColors.TextSecondary, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        Spacer(Modifier.weight(1f))
        if (onClose != null) {
            Box(
                Modifier
                    .size(24.dp)
                    .clip(RoundedCornerShape(7.dp))
                    .clickable(onClick = onClose),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    Icons.Rounded.Close,
                    contentDescription = "关闭",
                    tint = CpColors.TextSecondary,
                    modifier = Modifier.size(16.dp)
                )
            }
        }
    }
}

private fun taskLabel(title: String): String = title

@Composable
private fun SettingLabel(text: String) {
    Text(
        text,
        color = CpColors.TextSecondary,
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(bottom = 4.dp)
    )
}

@Composable
private fun ChoiceChip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    accent: Color = CpColors.Accent
) {
    val shape = RoundedCornerShape(9.dp)
    Box(
        modifier
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x16FFFFFF))
            .border(1.dp, if (selected) accent.copy(alpha = 0.7f) else CpColors.Stroke, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 7.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text,
            color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary,
            fontSize = 12.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1
        )
    }
}

/**
 * FR-502 tablet stylus settings card: pressure presets, 200dp x 200dp
 * two-handle cubic Bezier editor, pressure test-draw area, palm rejection
 * mode, side-button mapping and hover-cursor toggle.
 */
@Composable
fun StylusSettingsCard(
    controller: EngineController,
    state: UiState,
    onClose: () -> Unit,
    modifier: Modifier = Modifier
) {
    var p1x by remember { mutableFloatStateOf(state.pressureP1X) }
    var p1y by remember { mutableFloatStateOf(state.pressureP1Y) }
    var p2x by remember { mutableFloatStateOf(state.pressureP2X) }
    var p2y by remember { mutableFloatStateOf(state.pressureP2Y) }

    fun applyCurve(a: Float, b: Float, c: Float, d: Float, live: Boolean) {
        p1x = a.coerceIn(0f, 1f)
        p1y = b.coerceIn(0f, 1f)
        p2x = c.coerceIn(0f, 1f)
        p2y = d.coerceIn(0f, 1f)
        if (live) {
            controller.setPressureCurveLive(p1x, p1y, p2x, p2y)
        } else {
            controller.setPressureCurve(p1x, p1y, p2x, p2y)
        }
    }

    val palmMode = state.palmMode
    val sideAction = state.sideButtonAction
    val hover = state.hoverCursorEnabled
    val softSel = approx(p1x, 0.18f) && approx(p1y, 0.42f) && approx(p2x, 0.55f) && approx(p2y, 0.80f)
    val linearSel = approx(p1x, 1f / 3f) && approx(p1y, 1f / 3f) && approx(p2x, 2f / 3f) && approx(p2y, 2f / 3f)
    val hardSel = approx(p1x, 0.42f) && approx(p1y, 0.14f) && approx(p2x, 0.82f) && approx(p2y, 0.55f)

    Surface(
        modifier = modifier.width(356.dp),
        shape = RoundedCornerShape(16.dp),
        color = CpColors.PanelSolid,
        border = BorderStroke(1.dp, CpColors.Stroke),
        shadowElevation = 18.dp
    ) {
        Column(
            Modifier
                .padding(14.dp)
                .verticalScroll(rememberScrollState())
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "手写笔设置",
                    color = CpColors.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(Modifier.weight(1f))
                Box(
                    Modifier
                        .size(28.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onClose),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        Icons.Rounded.Close,
                        contentDescription = "关闭手写笔设置",
                        tint = CpColors.TextSecondary,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            SettingLabel("压力曲线")
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                ChoiceChip("轻柔", softSel, { applyCurve(0.18f, 0.42f, 0.55f, 0.80f, false) }, Modifier.weight(1f))
                ChoiceChip("线性", linearSel, { applyCurve(1f / 3f, 1f / 3f, 2f / 3f, 2f / 3f, false) }, Modifier.weight(1f))
                ChoiceChip("硬朗", hardSel, { applyCurve(0.42f, 0.14f, 0.82f, 0.55f, false) }, Modifier.weight(1f))
            }
            Spacer(Modifier.height(10.dp))
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                PressureCurveEditor(
                    p1x = p1x,
                    p1y = p1y,
                    p2x = p2x,
                    p2y = p2y,
                    onLive = { a, b, c, d -> applyCurve(a, b, c, d, true) },
                    onCommit = { a, b, c, d -> applyCurve(a, b, c, d, false) }
                )
            }
            Spacer(Modifier.height(10.dp))
            SettingLabel("压力测试绘制区（手写笔直接划线；手指可左右拖动模拟压力）")
            PressureTestArea(p1x, p1y, p2x, p2y)
            Spacer(Modifier.height(12.dp))
            SettingLabel("掌托防误触模式")
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                ChoiceChip(
                    "智能手写笔优先",
                    palmMode == 0,
                    { controller.setStylusSettings(0, sideAction, hover) },
                    Modifier.weight(1f)
                )
                ChoiceChip(
                    "纯手写笔绘画",
                    palmMode == 1,
                    { controller.setStylusSettings(1, sideAction, hover) },
                    Modifier.weight(1f)
                )
            }
            Spacer(Modifier.height(10.dp))
            SettingLabel("手写笔侧键映射（Button Primary / Secondary）")
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                ChoiceChip("临时橡皮", sideAction == 0, { controller.setStylusSettings(palmMode, 0, hover) }, Modifier.weight(1f))
                ChoiceChip("临时吸管", sideAction == 1, { controller.setStylusSettings(palmMode, 1, hover) }, Modifier.weight(1f))
            }
            Spacer(Modifier.height(6.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                ChoiceChip("撤销", sideAction == 2, { controller.setStylusSettings(palmMode, 2, hover) }, Modifier.weight(1f))
                ChoiceChip("无", sideAction == 3, { controller.setStylusSettings(palmMode, 3, hover) }, Modifier.weight(1f))
            }
            Spacer(Modifier.height(10.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("悬浮笔尖光标", color = CpColors.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                    Text(
                        "距离屏幕 1~15mm 显示 1:1 双色笔尖轮廓",
                        color = CpColors.TextMuted,
                        fontSize = 10.sp
                    )
                }
                ChoiceChip(
                    if (hover) "已开启" else "已关闭",
                    hover,
                    { controller.setStylusSettings(palmMode, sideAction, !hover) }
                )
            }
        }
    }
}

private fun approx(a: Float, b: Float): Boolean = kotlin.math.abs(a - b) < 0.012f

private fun cubicEval(t: Float, c1: Float, c2: Float): Float {
    val u = 1f - t
    return 3f * u * u * t * c1 + 3f * u * t * t * c2 + t * t * t
}

private fun cubicDeriv(t: Float, c1: Float, c2: Float): Float {
    val u = 1f - t
    return 3f * u * u * c1 + 6f * u * t * (c2 - c1) + 3f * t * t * (1f - c2)
}

/** Mirrors Rust PressureCurveLUT::from_bezier (Newton solve on X). */
private fun pressureResponse(raw: Float, x1: Float, y1: Float, x2: Float, y2: Float): Float {
    val target = if (raw.isFinite()) raw.coerceIn(0f, 1f) else 0f
    var t = target
    repeat(8) {
        val bx = cubicEval(t, x1, x2) - target
        val dbx = max(cubicDeriv(t, x1, x2), 1e-4f)
        t = (t - bx / dbx).coerceIn(0f, 1f)
    }
    return cubicEval(t, y1, y2).coerceIn(0f, 1f)
}

/**
 * 200dp x 200dp cubic Bezier pressure curve editor with two draggable control
 * points (P1, P2). Endpoints are fixed at (0,0) and (1,1).
 */
@Composable
private fun PressureCurveEditor(
    p1x: Float,
    p1y: Float,
    p2x: Float,
    p2y: Float,
    onLive: (Float, Float, Float, Float) -> Unit,
    onCommit: (Float, Float, Float, Float) -> Unit
) {
    val curP1x = rememberUpdatedState(p1x)
    val curP1y = rememberUpdatedState(p1y)
    val curP2x = rememberUpdatedState(p2x)
    val curP2y = rememberUpdatedState(p2y)
    val liveCb = rememberUpdatedState(onLive)
    val commitCb = rememberUpdatedState(onCommit)
    val shape = RoundedCornerShape(12.dp)

    Canvas(
        Modifier
            .size(200.dp)
            .clip(shape)
            .background(Color(0xFF0F1218))
            .border(1.dp, CpColors.Stroke, shape)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val w = size.width.toFloat()
                    val h = size.height.toFloat()
                    val pad = 12.dp.toPx()
                    val spanX = (w - 2f * pad).coerceAtLeast(1f)
                    val spanY = (h - 2f * pad).coerceAtLeast(1f)
                    val x1 = pad + curP1x.value * spanX
                    val y1 = h - pad - curP1y.value * spanY
                    val x2 = pad + curP2x.value * spanX
                    val y2 = h - pad - curP2y.value * spanY
                    val d1 = hypot(down.position.x - x1, down.position.y - y1)
                    val d2 = hypot(down.position.x - x2, down.position.y - y2)
                    val handle = if (d1 <= d2) 1 else 2
                    var l1x = curP1x.value
                    var l1y = curP1y.value
                    var l2x = curP2x.value
                    var l2y = curP2y.value
                    fun update(pos: Offset) {
                        val nx = ((pos.x - pad) / spanX).coerceIn(0f, 1f)
                        val ny = ((h - pad - pos.y) / spanY).coerceIn(0f, 1f)
                        if (handle == 1) {
                            l1x = nx
                            l1y = ny
                        } else {
                            l2x = nx
                            l2y = ny
                        }
                        liveCb.value(l1x, l1y, l2x, l2y)
                    }
                    down.consume()
                    update(down.position)
                    drag(down.id) { change ->
                        update(change.position)
                        change.consume()
                    }
                    commitCb.value(l1x, l1y, l2x, l2y)
                }
            }
    ) {
        val pad = 12.dp.toPx()
        val spanX = (size.width - 2f * pad).coerceAtLeast(1f)
        val spanY = (size.height - 2f * pad).coerceAtLeast(1f)
        fun mapX(v: Float): Float = pad + v * spanX
        fun mapY(v: Float): Float = size.height - pad - v * spanY

        // Grid + diagonal reference.
        val gridColor = Color(0x22FFFFFF)
        for (i in 0..4) {
            val gx = mapX(i / 4f)
            val gy = mapY(i / 4f)
            drawLine(gridColor, Offset(gx, pad), Offset(gx, size.height - pad), strokeWidth = 1f)
            drawLine(gridColor, Offset(pad, gy), Offset(size.width - pad, gy), strokeWidth = 1f)
        }
        drawLine(Color(0x33FFFFFF), Offset(mapX(0f), mapY(0f)), Offset(mapX(1f), mapY(1f)), strokeWidth = 1f)

        // Cubic Bezier response curve.
        val path = Path()
        val steps = 64
        for (i in 0..steps) {
            val t = i / steps.toFloat()
            val bx = cubicEval(t, curP1x.value, curP2x.value)
            val by = cubicEval(t, curP1y.value, curP2y.value)
            val px = mapX(bx)
            val py = mapY(by)
            if (i == 0) path.moveTo(px, py) else path.lineTo(px, py)
        }
        drawPath(path, CpColors.Accent, style = Stroke(width = 2.5.dp.toPx(), cap = StrokeCap.Round))

        val p0 = Offset(mapX(0f), mapY(0f))
        val p1 = Offset(mapX(curP1x.value), mapY(curP1y.value))
        val p2 = Offset(mapX(curP2x.value), mapY(curP2y.value))
        val p3 = Offset(mapX(1f), mapY(1f))
        drawLine(CpColors.Amber.copy(alpha = 0.55f), p0, p1, strokeWidth = 1.2.dp.toPx())
        drawLine(CpColors.Amber.copy(alpha = 0.55f), p3, p2, strokeWidth = 1.2.dp.toPx())
        drawCircle(CpColors.TextMuted, radius = 3.dp.toPx(), center = p0)
        drawCircle(CpColors.TextMuted, radius = 3.dp.toPx(), center = p3)
        drawCircle(CpColors.Amber.copy(alpha = 0.35f), radius = 11.dp.toPx(), center = p1)
        drawCircle(CpColors.Amber, radius = 6.dp.toPx(), center = p1)
        drawCircle(Color(0xFF0F1218), radius = 2.5.dp.toPx(), center = p1)
        drawCircle(CpColors.Accent.copy(alpha = 0.35f), radius = 11.dp.toPx(), center = p2)
        drawCircle(CpColors.Accent, radius = 6.dp.toPx(), center = p2)
        drawCircle(Color(0xFF0F1218), radius = 2.5.dp.toPx(), center = p2)
    }
}

private data class TestPoint(val x: Float, val y: Float, val pressure: Float)

/**
 * Inline pressure test pad. Stylus pressure (or finger x position as a
 * simulated 0..1 ramp) is passed through the live Bezier curve so line
 * thickness shows the configured response.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun PressureTestArea(p1x: Float, p1y: Float, p2x: Float, p2y: Float) {
    val points = remember { mutableStateListOf<TestPoint>() }
    val widthPx = remember { mutableFloatStateOf(1f) }
    val curP1x = rememberUpdatedState(p1x)
    val curP1y = rememberUpdatedState(p1y)
    val curP2x = rememberUpdatedState(p2x)
    val curP2y = rememberUpdatedState(p2y)
    val shape = RoundedCornerShape(10.dp)

    fun addPoint(ev: MotionEvent, index: Int, h: Int, w: Float) {
        val stylus = ev.getToolType(index) == MotionEvent.TOOL_TYPE_STYLUS ||
            ev.getToolType(index) == MotionEvent.TOOL_TYPE_ERASER
        val x = if (h >= 0) ev.getHistoricalX(index, h) else ev.getX(index)
        val y = if (h >= 0) ev.getHistoricalY(index, h) else ev.getY(index)
        val raw = if (stylus) {
            if (h >= 0) ev.getHistoricalPressure(index, h) else ev.getPressure(index)
        } else {
            x / w.coerceAtLeast(1f)
        }
        val mapped = pressureResponse(
            raw,
            curP1x.value,
            curP1y.value,
            curP2x.value,
            curP2y.value
        )
        points.add(TestPoint(x, y, mapped))
    }

    Canvas(
        Modifier
            .fillMaxWidth()
            .height(92.dp)
            .clip(shape)
            .border(1.dp, CpColors.Stroke, shape)
            .background(Color(0xFFF6F2E9))
            .onSizeChanged { widthPx.value = it.width.toFloat().coerceAtLeast(1f) }
            .pointerInteropFilter { ev ->
                when (ev.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        points.clear()
                        val idx = ev.actionIndex
                        addPoint(ev, idx, -1, widthPx.value)
                        true
                    }
                    MotionEvent.ACTION_MOVE -> {
                        val idx = ev.actionIndex
                        for (h in 0 until ev.historySize) {
                            addPoint(ev, idx, h, widthPx.value)
                        }
                        addPoint(ev, idx, -1, widthPx.value)
                        true
                    }
                    MotionEvent.ACTION_UP -> {
                        val idx = ev.actionIndex
                        addPoint(ev, idx, -1, widthPx.value)
                        true
                    }
                    MotionEvent.ACTION_CANCEL -> true
                    else -> true
                }
            }
    ) {
        if (points.isEmpty()) return@Canvas
        for (i in 1 until points.size) {
            val prev = points[i - 1]
            val cur = points[i]
            val p = (prev.pressure + cur.pressure) * 0.5f
            val width = (1.5f + p * 14f).dp.toPx()
            drawLine(
                color = Color(0xFF1E1E24),
                start = Offset(prev.x, prev.y),
                end = Offset(cur.x, cur.y),
                strokeWidth = width,
                cap = StrokeCap.Round
            )
        }
        if (points.size == 1) {
            val only = points[0]
            drawCircle(
                color = Color(0xFF1E1E24),
                radius = ((1.5f + only.pressure * 14f).dp.toPx()) * 0.5f,
                center = Offset(only.x, only.y)
            )
        }
    }
}
