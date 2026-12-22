package com.conipainter.app.ui

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * FR-206 magnifier eyedropper overlay: a 72dp double-colour ring floats 60dp
 * above the touch point. The upper rim shows the freshly sampled colour, the
 * lower rim the current foreground colour, and a crosshair locks the sampled
 * pixel in the centre. Outside the canvas it keeps showing with a checkerboard
 * fill and a "画布外区域" hint, and never updates the foreground colour.
 */
@Composable
fun MagnifierOverlay(ui: PainterUiState, modifier: Modifier = Modifier) {
    if (!ui.loupeVisible) return
    val density = LocalDensity.current
    val radiusPx = with(density) { 36.dp.toPx() }
    val liftPx = with(density) { 60.dp.toPx() }
    val rimPx = with(density) { 5.dp.toPx() }
    val newColor = Color(ui.loupeColor)
    val oldColor = Color(ui.controller.state.colorArgb)
    val outside = ui.loupeOutside
    val touchX = ui.loupeX
    val touchY = ui.loupeY
    val textMeasurer = rememberTextMeasurer()

    Canvas(modifier) {
        val margin = radiusPx + 8.dp.toPx()
        val cx = touchX.coerceIn(margin, (size.width - margin).coerceAtLeast(margin))
        val cy = (touchY - liftPx).coerceIn(margin, (size.height - margin).coerceAtLeast(margin))
        val center = Offset(cx, cy)
        val circleRect = Rect(cx - radiusPx, cy - radiusPx, cx + radiusPx, cy + radiusPx)
        val circlePath = Path().apply { addOval(circleRect) }

        // Soft drop shadow.
        drawCircle(Color(0x66000000), radius = radiusPx + 5.dp.toPx(), center = center)

        clipPath(circlePath) {
            if (outside) {
                // Checkerboard pattern: sampled point lies outside the canvas.
                val cell = radiusPx * 0.45f
                var y = cy - radiusPx
                var row = 0
                while (y < cy + radiusPx) {
                    var x = cx - radiusPx
                    var col = 0
                    while (x < cx + radiusPx) {
                        drawRect(
                            if ((row + col) % 2 == 0) Color(0xFF3A3F4B) else Color(0xFF23272F),
                            topLeft = Offset(x, y),
                            size = Size(cell, cell)
                        )
                        x += cell
                        col++
                    }
                    y += cell
                    row++
                }
            } else {
                // Magnified fill: sampled colour; top half slightly lighter for
                // a subtle lens feel.
                drawRect(newColor, topLeft = Offset(cx - radiusPx, cy - radiusPx), size = Size(radiusPx * 2f, radiusPx * 2f))
                drawRect(
                    Color.White.copy(alpha = 0.10f),
                    topLeft = Offset(cx - radiusPx, cy - radiusPx),
                    size = Size(radiusPx * 2f, radiusPx)
                )
            }
            // Centre crosshair locked on the sampled pixel.
            val arm = radiusPx * 0.34f
            val gap = radiusPx * 0.10f
            val lineW = 1.5.dp.toPx()
            for (dir in listOf(Offset(1f, 0f), Offset(-1f, 0f), Offset(0f, 1f), Offset(0f, -1f))) {
                val a = Offset(cx + dir.x * gap, cy + dir.y * gap)
                val b = Offset(cx + dir.x * arm, cy + dir.y * arm)
                drawLine(Color.Black.copy(alpha = 0.55f), a, b, strokeWidth = lineW + 1.5f)
                drawLine(Color.White, a, b, strokeWidth = lineW)
            }
            drawCircle(Color.Black.copy(alpha = 0.55f), radius = 2.6.dp.toPx(), center = center)
            drawCircle(newColor, radius = 1.8.dp.toPx(), center = center)
        }

        if (!outside) {
            // Rim: upper half = freshly sampled colour, lower half = current foreground.
            drawArc(
                color = newColor,
                startAngle = 180f,
                sweepAngle = 180f,
                useCenter = false,
                topLeft = Offset(cx - radiusPx + rimPx * 0.5f, cy - radiusPx + rimPx * 0.5f),
                size = Size((radiusPx - rimPx * 0.5f) * 2f, (radiusPx - rimPx * 0.5f) * 2f),
                style = Stroke(width = rimPx)
            )
            drawArc(
                color = oldColor,
                startAngle = 0f,
                sweepAngle = 180f,
                useCenter = false,
                topLeft = Offset(cx - radiusPx + rimPx * 0.5f, cy - radiusPx + rimPx * 0.5f),
                size = Size((radiusPx - rimPx * 0.5f) * 2f, (radiusPx - rimPx * 0.5f) * 2f),
                style = Stroke(width = rimPx)
            )
            drawCircle(Color.White.copy(alpha = 0.9f), radius = radiusPx, center = center, style = Stroke(width = 1.4.dp.toPx()))
        } else {
            drawCircle(CpColors.Rose, radius = radiusPx, center = center, style = Stroke(width = rimPx))
            drawCircle(Color.White.copy(alpha = 0.85f), radius = radiusPx, center = center, style = Stroke(width = 1.2.dp.toPx()))
        }

        // Hint label under the ring when outside the canvas.
        if (outside) {
            val layout = textMeasurer.measure(
                "画布外区域",
                style = TextStyle(color = Color(0xFFFDE68A), fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
            )
            val padH = 8.dp.toPx()
            val padV = 4.dp.toPx()
            val bx = cx - layout.size.width / 2f - padH
            val by = (cy + radiusPx + 8.dp.toPx()).coerceAtMost(size.height - layout.size.height - padV * 2f)
            drawRoundRect(
                color = Color(0xDD14161B),
                topLeft = Offset(bx, by),
                size = Size(layout.size.width + padH * 2f, layout.size.height + padV * 2f),
                cornerRadius = androidx.compose.ui.geometry.CornerRadius(8.dp.toPx(), 8.dp.toPx())
            )
            drawText(layout, topLeft = Offset(cx - layout.size.width / 2f, by + padV))
        }
    }
}