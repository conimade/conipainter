package com.conipainter.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.BlenderPresetUi
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.UiState
import kotlin.math.roundToInt

/**
 * v0.8 混色器 (FR-801/FR-802).
 *
 * Independent toolbar entry with the 6 blender presets plus the 混色物理
 * parameters. Every edit is pushed to the engine live so the next stroke on the
 * canvas immediately reflects the new settings.
 */
@Composable
fun BlenderDrawer(
    controller: EngineController,
    state: UiState,
    compact: Boolean,
    onClose: () -> Unit,
    modifier: Modifier = Modifier
) {
    val presets = if (state.blenderPresets.isNotEmpty()) state.blenderPresets else fallbackBlenders
    val selected = state.blenderPreset

    var resaturation by remember(selected) { mutableFloatStateOf(state.blenderResaturation) }
    var bleed by remember(selected) { mutableFloatStateOf(state.blenderBleed) }
    var pickupDrag by remember(selected) { mutableFloatStateOf(state.blenderPickupDrag) }

    Column(modifier) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "混色器",
                color = CpColors.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold
            )
            Spacer(Modifier.width(6.dp))
            Text(
                "颜料拾取 · 拖拽混色",
                color = CpColors.TextMuted,
                fontSize = 9.sp,
                modifier = Modifier.weight(1f)
            )
            Text(
                "关闭",
                color = CpColors.TextSecondary,
                fontSize = 11.sp,
                modifier = Modifier
                    .clip(RoundedCornerShape(7.dp))
                    .background(Color(0x14FFFFFF))
                    .clickable { onClose() }
                    .padding(horizontal = 8.dp, vertical = 4.dp)
            )
        }

        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(max = 400.dp)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 10.dp)
        ) {
            presets.chunked(3).forEach { row ->
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 2.dp),
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    row.forEach { p ->
                        val active = p.id == selected
                        Column(
                            Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(10.dp))
                                .background(if (active) CpColors.AccentDim else Color(0x12FFFFFF))
                                .border(
                                    1.dp,
                                    if (active) CpColors.Accent.copy(alpha = 0.6f) else Color.Transparent,
                                    RoundedCornerShape(10.dp)
                                )
                                .clickable {
                                    controller.selectBlenderPreset(p.id)
                                    resaturation = p.resaturation
                                    bleed = p.bleed
                                    pickupDrag = p.pickupDrag
                                }
                                .padding(horizontal = 6.dp, vertical = 4.dp)
                        ) {
                            Text(
                                p.name,
                                color = if (active) Color(0xFFCCFBF1) else CpColors.TextPrimary,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                p.description,
                                color = CpColors.TextMuted,
                                fontSize = 8.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                    repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }

            Spacer(Modifier.height(4.dp))
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
            Spacer(Modifier.height(2.dp))
            // Sampling scope stays above the sliders so it is visible without
            // scrolling (a blank layer blends nothing until this is on).
            BlendSwitchRow(
                label = "取样所有图层",
                hint = "空白图层需开启此项才能拾取下方颜料",
                checked = state.blenderSampleAllLayers,
                onChange = {
                    controller.setBrushBlendParamsLive(resaturation, bleed, pickupDrag, it)
                    controller.refresh()
                }
            )
            Spacer(Modifier.height(2.dp))

            BlendParamSlider(
                label = "补水率",
                value = resaturation,
                range = 0f..1f,
                valueText = "${(resaturation * 100f).roundToInt()}%",
                onChange = {
                    resaturation = it
                    controller.setBrushBlendParamsLive(resaturation, bleed, pickupDrag, state.blenderSampleAllLayers)
                },
                onChangeFinished = { controller.refresh() }
            )
            BlendParamSlider(
                label = "颜料流失",
                value = bleed,
                range = 0f..1f,
                valueText = "${(bleed * 100f).roundToInt()}%",
                onChange = {
                    bleed = it
                    controller.setBrushBlendParamsLive(resaturation, bleed, pickupDrag, state.blenderSampleAllLayers)
                },
                onChangeFinished = { controller.refresh() }
            )
            BlendParamSlider(
                label = "拖拽取样",
                value = pickupDrag,
                range = 0.50f..0.99f,
                valueText = "${(pickupDrag * 100f).roundToInt()}%",
                onChange = {
                    pickupDrag = it
                    controller.setBrushBlendParamsLive(resaturation, bleed, pickupDrag, state.blenderSampleAllLayers)
                },
                onChangeFinished = { controller.refresh() }
            )
            Text(
                "混色力度在左侧工具栏第二根滑杆上调节（1% ~ 100%）。",
                color = CpColors.TextMuted,
                fontSize = 9.sp,
                modifier = Modifier.padding(top = 3.dp)
            )
            Spacer(Modifier.height(6.dp))
        }
    }
}

@Composable
private fun BlendParamSlider(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    valueText: String,
    onChange: (Float) -> Unit,
    onChangeFinished: () -> Unit
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 1.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = CpColors.TextSecondary, fontSize = 10.sp, modifier = Modifier.width(56.dp))
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            onValueChangeFinished = onChangeFinished,
            valueRange = range,
            modifier = Modifier.weight(1f).height(26.dp),
            colors = SliderDefaults.colors(
                thumbColor = CpColors.Accent,
                activeTrackColor = CpColors.Accent,
                inactiveTrackColor = Color(0x33FFFFFF),
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent
            )
        )
        Text(
            valueText,
            color = CpColors.Accent,
            fontSize = 10.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.width(42.dp)
        )
    }
}

@Composable
private fun BlendSwitchRow(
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
            Text(label, color = CpColors.TextPrimary, fontSize = 11.sp, fontWeight = FontWeight.Medium)
            if (hint.isNotEmpty()) {
                Text(hint, color = CpColors.TextMuted, fontSize = 8.sp, maxLines = 1)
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

/** Mirrors core/src/blender.rs so the drawer still renders before the first snapshot. */
private val fallbackBlenders = listOf(
    BlenderPresetUi(0, "只加水", "柔和扩散融合，不破坏颗粒", 56f, 0.0f, 0.55f, 0.92f),
    BlenderPresetUi(1, "柔和涂抹", "丝滑空气感过渡，适合皮肤与天空", 64f, 0.0f, 0.75f, 0.90f),
    BlenderPresetUi(2, "粗毛刷推色", "带硬毛刷丝纹理的方向性推色", 48f, 0.02f, 0.62f, 0.80f),
    BlenderPresetUi(3, "颗粒融合", "保留并强化纸张纤维的干擦混色", 52f, 0.0f, 0.50f, 0.86f),
    BlenderPresetUi(4, "刮刀涂抹", "高拖尾长距离刮擦，锐利边缘", 40f, 0.0f, 0.68f, 0.95f),
    BlenderPresetUi(5, "手指晕染", "高粘滞度短距离指腹揉擦", 72f, 0.0f, 0.85f, 0.75f)
)