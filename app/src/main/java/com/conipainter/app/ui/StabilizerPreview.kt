package com.conipainter.app.ui

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * FR-205 stabilizer control card: 0% ~ 100% per-canvas stabilizer slider.
 * Shown as a floating panel under the compact top bar (防抖 button), and its
 * value is mirrored by the left rail slider on tablets.
 */
@Composable
fun StabilizerPanel(ui: PainterUiState, modifier: Modifier = Modifier) {
    val level = ui.stabilizerDisplay
    val pct = (level * 100f).roundToInt()
    Column(
        modifier
            .width(226.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(CpColors.PanelSolid)
            .border(1.dp, CpColors.Stroke, RoundedCornerShape(14.dp))
            .blockCanvasTouches()
            .padding(horizontal = 12.dp, vertical = 10.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "抖动修正",
                color = CpColors.TextPrimary,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold
            )
            Spacer(Modifier.weight(1f))
            Text(
                "$pct%",
                color = CpColors.Rose,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold
            )
        }
        Slider(
            value = level,
            onValueChange = {
                if (!ui.stabilizerDragging) ui.beginStabilizer()
                ui.dragStabilizer(it)
            },
            onValueChangeFinished = { ui.endStabilizer() },
            valueRange = 0f..1f,
            colors = SliderDefaults.colors(
                thumbColor = CpColors.Rose,
                activeTrackColor = CpColors.Rose.copy(alpha = 0.85f),
                inactiveTrackColor = Color(0x33FFFFFF)
            ),
            modifier = Modifier.fillMaxWidth().height(32.dp)
        )
        Row(Modifier.fillMaxWidth()) {
            Text("0% 跟手", color = CpColors.TextMuted, fontSize = 9.sp)
            Spacer(Modifier.weight(1f))
            Text("100% 稳定", color = CpColors.TextMuted, fontSize = 9.sp)
        }
    }
}

/**
 * FR-205 live preview: while dragging the stabilizer slider a jittery wave is
 * smoothed towards a straight line in the centre of the canvas. The faint
 * grey line is the raw shaky input, the accent line is the stabilized output
 * produced with the same EMA damping as StrokeStabilizer.
 */
@Composable
fun StabilizerWavePreview(level: Float, modifier: Modifier = Modifier) {
    val transition = rememberInfiniteTransition(label = "stabilizer-wave")
    val phase by transition.animateFloat(
        initialValue = 0f,
        targetValue = (2.0 * PI).toFloat(),
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 900, easing = LinearEasing),
            repeatMode = RepeatMode.Restart
        ),
        label = "phase"
    )
    val pct = (level * 100f).roundToInt()

    Box(
        modifier
            .width(272.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(Color(0xE614161B))
            .border(1.dp, CpColors.Stroke, RoundedCornerShape(16.dp))
            .padding(horizontal = 14.dp, vertical = 12.dp)
    ) {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            Canvas(Modifier.fillMaxWidth().height(74.dp)) {
                val w = size.width
                val cy = size.height * 0.5f
                val maxAmp = size.height * 0.30f
                val samples = 96
                val raw = FloatArray(samples)
                val smooth = FloatArray(samples)
                val x0 = 4.dp.toPx()
                val x1 = w - 4.dp.toPx()
                for (i in 0 until samples) {
                    val t = i / (samples - 1f)
                    val x = x0 + (x1 - x0) * t
                    val wobble =
                        sin(x * 0.085f + phase) * 0.55f +
                            sin(x * 0.19f - phase * 1.7f) * 0.30f +
                            cos(x * 0.31f + phase * 0.6f) * 0.15f
                    raw[i] = cy + wobble * maxAmp
                }
                val alpha = (1f - level * 0.85f).coerceIn(0.08f, 1f)
                var cur = raw[0]
                for (i in 0 until samples) {
                    cur += (raw[i] - cur) * alpha
                    smooth[i] = cur
                }
                // Raw jittery input (faint).
                val rawPath = Path().apply {
                    moveTo(x0, raw[0])
                    for (i in 1 until samples) {
                        val x = x0 + (x1 - x0) * (i / (samples - 1f))
                        lineTo(x, raw[i])
                    }
                }
                drawPath(rawPath, Color(0x55FFFFFF), style = Stroke(width = 1.4.dp.toPx()))
                // Stabilized output.
                val smoothPath = Path().apply {
                    moveTo(x0, smooth[0])
                    for (i in 1 until samples) {
                        val x = x0 + (x1 - x0) * (i / (samples - 1f))
                        lineTo(x, smooth[i])
                    }
                }
                drawPath(
                    smoothPath,
                    CpColors.Rose,
                    style = Stroke(width = 2.6.dp.toPx(), cap = StrokeCap.Round)
                )
                // Centre reference line.
                drawLine(
                    CpColors.Accent.copy(alpha = 0.35f),
                    Offset(x0, cy),
                    Offset(x1, cy),
                    strokeWidth = 1.dp.toPx()
                )
            }
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(CpColors.Rose))
                Spacer(Modifier.width(5.dp))
                Text(
                    "抖动修正 $pct% · 抬笔自动收尾",
                    color = CpColors.TextSecondary,
                    fontSize = 11.sp
                )
            }
        }
    }
}

/**
 * Top-centre translucent capsule: shows "旋转: XX°" during two-finger
 * rotation (FR-203) and flashes "已撤销" / "已重做" for multi-finger taps
 * (FR-204).
 */
@Composable
fun GestureCapsule(ui: PainterUiState, modifier: Modifier = Modifier) {
    val toast = ui.gestureToast
    val deg = ui.rotationOverlayDeg
    val text = when {
        toast != null -> toast
        deg != null -> "旋转: ${deg.roundToInt()}°"
        else -> return
    }
    Box(modifier, contentAlignment = Alignment.TopCenter) {
        Text(
            text,
            color = CpColors.TextPrimary,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Monospace,
            modifier = Modifier
                .clip(RoundedCornerShape(18.dp))
                .background(Color(0xDD14161B))
                .border(1.dp, CpColors.Stroke, RoundedCornerShape(18.dp))
                .padding(horizontal = 14.dp, vertical = 7.dp)
        )
    }
}