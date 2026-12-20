package com.conipainter.app.ui

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

object ColorMath {
    fun hsvToArgb(h: Float, s: Float, v: Float): Int {
        val hh = ((h % 360f) + 360f) % 360f
        val sat = s.coerceIn(0f, 1f)
        val vv = v.coerceIn(0f, 1f)
        val c = vv * sat
        val hp = hh / 60f
        val x = c * (1f - abs((hp % 2f) - 1f))
        val m = vv - c
        val r1: Float
        val g1: Float
        val b1: Float
        when (hp.toInt()) {
            0 -> { r1 = c; g1 = x; b1 = 0f }
            1 -> { r1 = x; g1 = c; b1 = 0f }
            2 -> { r1 = 0f; g1 = c; b1 = x }
            3 -> { r1 = 0f; g1 = x; b1 = c }
            4 -> { r1 = x; g1 = 0f; b1 = c }
            else -> { r1 = c; g1 = 0f; b1 = x }
        }
        val r = ((r1 + m) * 255f + 0.5f).toInt().coerceIn(0, 255)
        val g = ((g1 + m) * 255f + 0.5f).toInt().coerceIn(0, 255)
        val b = ((b1 + m) * 255f + 0.5f).toInt().coerceIn(0, 255)
        return (0xFF shl 24) or (r shl 16) or (g shl 8) or b
    }

    fun argbToHsv(argb: Int): FloatArray {
        val r = ((argb ushr 16) and 0xFF) / 255f
        val g = ((argb ushr 8) and 0xFF) / 255f
        val b = (argb and 0xFF) / 255f
        val maxC = max(r, max(g, b))
        val minC = min(r, min(g, b))
        val d = maxC - minC
        var h = 0f
        if (d > 1e-6f) {
            h = when (maxC) {
                r -> 60f * (((g - b) / d) % 6f)
                g -> 60f * (((b - r) / d) + 2f)
                else -> 60f * (((r - g) / d) + 4f)
            }
            if (h < 0f) h += 360f
        }
        val s = if (maxC < 1e-6f) 0f else d / maxC
        return floatArrayOf(h, s, maxC)
    }

    fun hex(argb: Int): String = String.format("#%06X", argb and 0xFFFFFF)
}

private data class WheelGeometry(
    val cx: Float, val cy: Float,
    val outerR: Float, val ringW: Float, val innerR: Float,
    val sqLeft: Float, val sqTop: Float, val sqSide: Float
) {
    val ringMid: Float get() = outerR - ringW * 0.5f
    val ringInner: Float get() = outerR - ringW

    fun inRing(pos: Offset): Boolean {
        val d = hypot(pos.x - cx, pos.y - cy)
        return d >= ringInner - ringW * 0.25f && d <= outerR + ringW * 0.35f
    }

    fun inSquare(pos: Offset, slack: Float): Boolean =
        pos.x >= sqLeft - slack && pos.x <= sqLeft + sqSide + slack &&
            pos.y >= sqTop - slack && pos.y <= sqTop + sqSide + slack

    fun hueAt(pos: Offset): Float =
        ((atan2(pos.y - cy, pos.x - cx) * 180f / Math.PI.toFloat()) + 360f) % 360f

    fun satAt(pos: Offset): Float = ((pos.x - sqLeft) / sqSide).coerceIn(0f, 1f)
    fun valAt(pos: Offset): Float = (1f - (pos.y - sqTop) / sqSide).coerceIn(0f, 1f)
}

private fun wheelGeometry(w: Float, h: Float, pad: Float): WheelGeometry {
    val cx = w * 0.5f
    val cy = h * 0.5f
    val outerR = (min(w, h) * 0.5f - pad).coerceAtLeast(8f)
    val ringW = outerR * 0.16f
    val innerR = (outerR - ringW - outerR * 0.055f).coerceAtLeast(4f)
    val sqSide = (innerR * 1.36f).coerceAtMost(innerR * 1.42f)
    return WheelGeometry(
        cx = cx, cy = cy, outerR = outerR, ringW = ringW, innerR = innerR,
        sqLeft = cx - sqSide * 0.5f, sqTop = cy - sqSide * 0.5f, sqSide = sqSide
    )
}

private val HueSweep: List<Color> = listOf(
    Color(0xFFFF0000), Color(0xFFFFFF00), Color(0xFF00FF00), Color(0xFF00FFFF),
    Color(0xFF0000FF), Color(0xFFFF00FF), Color(0xFFFF0000)
)

/**
 * Floating HSV picker card (240dp x 280dp): 360-degree hue ring, inner
 * saturation/value square, live HEX readout, pure black/white/50% gray quick
 * swatches and up to five recently used color slots.
 */
@Composable
fun HsvColorWheelCard(
    colorArgb: Int,
    recentColors: List<Int>,
    onColorChange: (Int) -> Unit,
    modifier: Modifier = Modifier
) {
    val initial = remember { ColorMath.argbToHsv(colorArgb) }
    var hue by remember { mutableFloatStateOf(initial[0]) }
    var sat by remember { mutableFloatStateOf(initial[1]) }
    var value by remember { mutableFloatStateOf(initial[2]) }
    val currentArgb by rememberUpdatedState(colorArgb)
    val onChange by rememberUpdatedState(onColorChange)

    fun emit() {
        onChange(ColorMath.hsvToArgb(hue, sat, value))
    }

    fun applySwatch(argb: Int) {
        val hsv = ColorMath.argbToHsv(argb)
        if (hsv[1] > 0.001f && hsv[2] > 0.001f) hue = hsv[0]
        sat = hsv[1]
        value = hsv[2]
        onChange(argb)
    }

    fun applyHue(newHue: Float) {
        hue = newHue
        // If the current color is achromatic, snap saturation up so the hue
        // ring immediately produces a visible color.
        if (sat < 0.02f && value > 0.02f) sat = 1f
        emit()
    }

    fun applySv(pos: Offset, geom: WheelGeometry) {
        sat = geom.satAt(pos)
        value = geom.valAt(pos)
        emit()
    }

    val hex = ColorMath.hex(colorArgb)

    Surface(
        modifier = modifier.width(240.dp).height(280.dp),
        shape = RoundedCornerShape(18.dp),
        color = CpColors.PanelSolid,
        border = BorderStroke(1.dp, CpColors.Stroke),
        shadowElevation = 14.dp
    ) {
        Column(Modifier.fillMaxSize().padding(horizontal = 12.dp, vertical = 10.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("颜色", color = CpColors.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.weight(1f))
                Box(
                    Modifier
                        .size(12.dp)
                        .clip(CircleShape)
                        .background(Color(colorArgb))
                        .border(1.dp, CpColors.Stroke, CircleShape)
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    hex,
                    color = CpColors.Accent,
                    fontSize = 13.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Medium
                )
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                val padPx = with(LocalDensity.current) { 2.dp.toPx() }
                val slackPx = with(LocalDensity.current) { 10.dp.toPx() }
                Canvas(
                    Modifier
                        .fillMaxSize()
                        .pointerInput(Unit) {
                            awaitEachGesture {
                                val down = awaitFirstDown(requireUnconsumed = false)
                                val geom = wheelGeometry(size.width.toFloat(), size.height.toFloat(), padPx)
                                var dragMode = 0
                                if (geom.inRing(down.position)) {
                                    dragMode = 1
                                    applyHue(geom.hueAt(down.position))
                                } else if (geom.inSquare(down.position, slackPx)) {
                                    dragMode = 2
                                    applySv(down.position, geom)
                                }
                                if (dragMode != 0) {
                                    down.consume()
                                    drag(down.id) { change ->
                                        if (dragMode == 1) {
                                            applyHue(geom.hueAt(change.position))
                                        } else {
                                            applySv(change.position, geom)
                                        }
                                        change.consume()
                                    }
                                }
                            }
                        }
                ) {
                    val geom = wheelGeometry(size.width, size.height, padPx)
                    val center = Offset(geom.cx, geom.cy)
                    // 360-degree hue ring.
                    drawCircle(
                        brush = Brush.sweepGradient(colors = HueSweep, center = center),
                        radius = geom.ringMid,
                        center = center,
                        style = Stroke(width = geom.ringW)
                    )
                    // Saturation (x) / value (y) square.
                    val squareTopLeft = Offset(geom.sqLeft, geom.sqTop)
                    val squareSize = Size(geom.sqSide, geom.sqSide)
                    val hueColor = Color(ColorMath.hsvToArgb(hue, 1f, 1f))
                    drawRect(
                        brush = Brush.horizontalGradient(listOf(Color.White, hueColor), startX = geom.sqLeft, endX = geom.sqLeft + geom.sqSide),
                        topLeft = squareTopLeft,
                        size = squareSize
                    )
                    drawRect(
                        brush = Brush.verticalGradient(listOf(Color.Transparent, Color.Black), startY = geom.sqTop, endY = geom.sqTop + geom.sqSide),
                        topLeft = squareTopLeft,
                        size = squareSize
                    )
                    val thick = 1.5.dp.toPx()
                    drawRect(color = Color(0x40FFFFFF), topLeft = squareTopLeft, size = squareSize, style = Stroke(thick))

                    // Hue thumb on the ring.
                    val rad = hue * Math.PI.toFloat() / 180f
                    val huePos = Offset(geom.cx + cos(rad) * geom.ringMid, geom.cy + sin(rad) * geom.ringMid)
                    val hueThumbR = geom.ringW * 0.42f
                    drawCircle(Color.Black.copy(alpha = 0.55f), radius = hueThumbR + 2.5.dp.toPx(), center = huePos, style = Stroke(2.5.dp.toPx()))
                    drawCircle(Color.White, radius = hueThumbR, center = huePos, style = Stroke(2.dp.toPx()))
                    drawCircle(hueColor, radius = (hueThumbR - 1.5.dp.toPx()).coerceAtLeast(1f), center = huePos)

                    // SV thumb.
                    val svPos = Offset(geom.sqLeft + sat * geom.sqSide, geom.sqTop + (1f - value) * geom.sqSide)
                    val svR = 8.dp.toPx()
                    drawCircle(Color.Black.copy(alpha = 0.6f), radius = svR + 1.5.dp.toPx(), center = svPos, style = Stroke(3.dp.toPx()))
                    drawCircle(Color.White, radius = svR, center = svPos, style = Stroke(2.dp.toPx()))
                    drawCircle(Color(ColorMath.hsvToArgb(hue, sat, value)), radius = (svR - 2.dp.toPx()).coerceAtLeast(1f), center = svPos)
                }
            }
            Spacer(Modifier.height(6.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                QuickSwatch(0xFF000000.toInt(), "纯黑", currentArgb, { applySwatch(it) })
                QuickSwatch(0xFFFFFFFF.toInt(), "纯白", currentArgb, { applySwatch(it) })
                QuickSwatch(0xFF808080.toInt(), "50% 灰", currentArgb, { applySwatch(it) })
                for (i in 0 until 5) {
                    val recent = recentColors.getOrNull(i)
                    if (recent != null) {
                        QuickSwatch(recent, "最近颜色", currentArgb, { applySwatch(it) })
                    } else {
                        Box(
                            Modifier
                                .size(22.dp)
                                .border(1.dp, Color(0x40FFFFFF), CircleShape)
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun QuickSwatch(argb: Int, label: String, current: Int, onClick: (Int) -> Unit) {
    val selected = (argb and 0xFFFFFF) == (current and 0xFFFFFF)
    Box(
        Modifier
            .size(22.dp)
            .clip(CircleShape)
            .background(Color(argb))
            .border(
                width = if (selected) 2.dp else 1.dp,
                color = if (selected) CpColors.Accent else Color(0x55FFFFFF),
                shape = CircleShape
            )
            .semantics { contentDescription = label }
            .clickable { onClick(argb) }
    )
}
