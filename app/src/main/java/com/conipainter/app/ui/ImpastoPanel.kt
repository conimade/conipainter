package com.conipainter.app.ui

import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.UiState
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * FR-1001 Impasto lighting console: draggable virtual light sphere
 * (centre = 85 deg elevation, rim = 15 deg, circumference = azimuth) plus
 * depth-scale and glossiness sliders.
 */
@Composable
fun ImpastoLightingPanel(
    controller: EngineController,
    state: UiState,
    compact: Boolean,
    onClose: (() -> Unit)?,
    onDragStart: (() -> Unit)? = null,
    onDrag: ((Float, Float) -> Unit)? = null,
    onDragEnd: (() -> Unit)? = null,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    var enabled by remember { mutableStateOf(state.impastoEnabled) }
    var depth by remember { mutableFloatStateOf(state.impastoDepthScale) }
    var gloss by remember { mutableFloatStateOf(state.impastoGlossiness) }
    var azimuth by remember { mutableFloatStateOf(state.impastoLightAzimuthDeg) }
    var elevation by remember { mutableFloatStateOf(state.impastoLightElevationDeg) }

    // External updates (undo/load/live engine state) resync the console.
    LaunchedEffect(
        state.impastoEnabled,
        state.impastoDepthScale,
        state.impastoGlossiness,
        state.impastoLightAzimuthDeg,
        state.impastoLightElevationDeg
    ) {
        enabled = state.impastoEnabled
        depth = state.impastoDepthScale
        gloss = state.impastoGlossiness
        azimuth = state.impastoLightAzimuthDeg
        elevation = state.impastoLightElevationDeg
    }

    fun pushLive() {
        controller.setImpastoGlobalSettingsLive(enabled, depth, gloss, azimuth, elevation)
    }

    fun commit() {
        val ok = controller.setImpastoGlobalSettings(enabled, depth, gloss, azimuth, elevation)
        if (!ok) {
            Toast.makeText(context, "厚涂光照设置失败", Toast.LENGTH_SHORT).show()
        }
    }

    Column(modifier) {
        PanelDragHandle(
            title = "厚涂光照 💡",
            onClose = onClose,
            onDragStart = { onDragStart?.invoke() },
            onDrag = { dx, dy -> onDrag?.invoke(dx, dy) },
            onDragEnd = { onDragEnd?.invoke() }
        )
        Column(
            Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(start = 12.dp, end = 12.dp, bottom = 12.dp)
        ) {
            ImpastoSwitchRow(
                label = "启用厚涂光照",
                hint = "独立高度通道 · Sobel 法线 · Blinn-Phong 高光",
                checked = enabled,
                onChange = {
                    enabled = it
                    pushLive()
                    commit()
                }
            )
            Spacer(Modifier.height(6.dp))
            VirtualLightSphere(
                azimuthDeg = azimuth,
                elevationDeg = elevation,
                enabled = enabled,
                onDrag = { az, el ->
                    azimuth = az
                    elevation = el
                    pushLive()
                },
                onRelease = { commit() }
            )
            Spacer(Modifier.height(4.dp))
            ImpastoParamSlider(
                label = "高度深度",
                valueText = String.format("%.2fx", depth),
                value = depth,
                range = 0f..2f,
                onChange = {
                    depth = it.coerceIn(0f, 2f)
                    pushLive()
                },
                onChangeFinished = { commit() }
            )
            ImpastoParamSlider(
                label = "光泽度",
                valueText = "${(gloss * 100f).roundToInt()}%",
                value = gloss,
                range = 0.05f..1f,
                onChange = {
                    gloss = it.coerceIn(0.05f, 1f)
                    pushLive()
                },
                onChangeFinished = { commit() }
            )
            Text(
                "光照方位 ${azimuth.roundToInt()}° · 仰角 ${elevation.roundToInt()}°",
                color = CpColors.TextMuted,
                fontSize = 10.sp
            )
            if (compact) {
                Spacer(Modifier.height(4.dp))
            }
        }
    }
}

@Composable
private fun VirtualLightSphere(
    azimuthDeg: Float,
    elevationDeg: Float,
    enabled: Boolean,
    onDrag: (Float, Float) -> Unit,
    onRelease: () -> Unit
) {
    var sphereSize by remember { mutableStateOf(IntSize.Zero) }
    val dragCb = rememberUpdatedState(onDrag)
    val releaseCb = rememberUpdatedState(onRelease)
    val azCb = rememberUpdatedState(azimuthDeg)
    val elCb = rememberUpdatedState(elevationDeg)
    val enabledCb = rememberUpdatedState(enabled)

    fun applyPoint(p: Offset) {
        val radius = sphereSize.width.coerceAtMost(sphereSize.height) / 2f
        if (radius <= 0f) return
        val c = Offset(sphereSize.width / 2f, sphereSize.height / 2f)
        val dx = p.x - c.x
        val dy = p.y - c.y
        val dist = hypot(dx, dy)
        val el = (85f - (dist / radius).coerceIn(0f, 1f) * 70f).coerceIn(15f, 85f)
        val az = ((Math.toDegrees(atan2(dy.toDouble(), dx.toDouble())).toFloat() + 360f) % 360f)
        dragCb.value(az, el)
    }

    val rFrac = ((85f - elevationDeg.coerceIn(15f, 85f)) / 70f).coerceIn(0f, 1f)
    val azRad = Math.toRadians(azimuthDeg.toDouble())
    val dotX = rFrac * cos(azRad).toFloat()
    val dotY = rFrac * sin(azRad).toFloat()

    Box(
        Modifier
            .fillMaxWidth()
            .height(176.dp),
        contentAlignment = Alignment.Center
    ) {
        Canvas(
            Modifier
                .size(168.dp)
                .onSizeChanged { sphereSize = it }
                .pointerInput(Unit) {
                    detectTapGestures { p ->
                        if (enabledCb.value) {
                            applyPoint(p)
                            releaseCb.value()
                        }
                    }
                }
                .pointerInput(Unit) {
                    detectDragGestures(
                        onDragStart = { p ->
                            if (enabledCb.value) {
                                applyPoint(p)
                            }
                        },
                        onDragEnd = { releaseCb.value() },
                        onDragCancel = { releaseCb.value() },
                        onDrag = { change, _ ->
                            if (enabledCb.value) {
                                change.consume()
                                applyPoint(change.position)
                            }
                        }
                    )
                }
        ) {
            val r = size.minDimension / 2f
            val c = Offset(size.width / 2f, size.height / 2f)
            val dim = if (enabled) 1f else 0.45f
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(
                        Color(0xFF3B4252).copy(alpha = dim),
                        Color(0xFF151820).copy(alpha = dim)
                    ),
                    center = c,
                    radius = r
                ),
                radius = r,
                center = c
            )
            drawCircle(
                color = Color(0x55FFFFFF).copy(alpha = 0.33f * dim),
                radius = r,
                center = c,
                style = Stroke(width = 1.5f)
            )
            // Elevation rings: 85 (centre) .. 15 (rim).
            listOf(25f, 45f, 65f).forEach { el ->
                val rr = ((85f - el) / 70f) * r
                drawCircle(
                    color = Color(0x22FFFFFF).copy(alpha = 0.14f * dim),
                    radius = rr,
                    center = c,
                    style = Stroke(width = 1f)
                )
            }
            // Azimuth spokes.
            for (i in 0 until 8) {
                val a = Math.toRadians(i * 45.0)
                drawLine(
                    color = Color(0x18FFFFFF).copy(alpha = 0.09f * dim),
                    start = c,
                    end = Offset(c.x + r * cos(a).toFloat(), c.y + r * sin(a).toFloat()),
                    strokeWidth = 1f
                )
            }
            val p = Offset(c.x + dotX * r, c.y + dotY * r)
            // Light beam towards the centre.
            drawLine(
                color = Color(0x66FBBF24).copy(alpha = 0.4f * dim),
                start = c,
                end = p,
                strokeWidth = 2f
            )
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(
                        Color(0xFFFFF7D6).copy(alpha = dim),
                        Color(0xFFFBBF24).copy(alpha = 0.7f * dim),
                        Color(0x00FBBF24)
                    ),
                    center = p,
                    radius = 30f
                ),
                radius = 30f,
                center = p
            )
            drawCircle(
                color = Color(0xFFFFFBEB).copy(alpha = dim),
                radius = 5f,
                center = p
            )
            drawCircle(
                color = Color(0x33FFFFFF).copy(alpha = 0.2f * dim),
                radius = 2.5f,
                center = c
            )
        }
        Text(
            if (enabled) "拖动光点 · 中心85° 边缘15°" else "厚涂光照已关闭",
            color = CpColors.TextMuted,
            fontSize = 9.sp,
            modifier = Modifier.align(Alignment.BottomCenter)
        )
    }
}

@Composable
private fun ImpastoParamSlider(
    label: String,
    valueText: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    onChange: (Float) -> Unit,
    onChangeFinished: () -> Unit
) {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(label, color = CpColors.TextSecondary, fontSize = 11.sp, fontWeight = FontWeight.Medium)
            Spacer(Modifier.weight(1f))
            Text(valueText, color = CpColors.Accent, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
        }
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            onValueChangeFinished = onChangeFinished,
            valueRange = range,
            modifier = Modifier.fillMaxWidth().height(28.dp),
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

@Composable
private fun ImpastoSwitchRow(
    label: String,
    hint: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 1.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, color = CpColors.TextPrimary, fontSize = 12.sp, fontWeight = FontWeight.Medium)
            if (hint.isNotEmpty()) {
                Text(hint, color = CpColors.TextMuted, fontSize = 9.sp, maxLines = 1)
            }
        }
        Switch(
            checked = checked,
            onCheckedChange = onChange,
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
