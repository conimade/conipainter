package com.conipainter.app.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.PaperInfoUi
import com.conipainter.app.engine.UiState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileOutputStream
import kotlin.math.roundToInt

private fun bitmapFromPixels(pixels: IntArray, width: Int, height: Int): Bitmap? {
    if (width <= 0 || height <= 0 || pixels.size < width * height) return null
    return try {
        val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bmp.setPixels(pixels, 0, width, 0, 0, width, height)
        bmp
    } catch (_: Throwable) {
        null
    }
}

private data class PaperPreviewParams(
    val revision: Int,
    val paperId: Int,
    val scale: Float,
    val contrast: Float,
    val brightness: Float,
    val angleDeg: Float,
    val invert: Boolean,
    val relief: Boolean,
    val grainEnabled: Boolean,
    val penetration: Float,
    val pressureWeight: Float
)

/**
 * FR-602 live ink macro preview: exactly 120dp tall, continuously redrawn at
 * up to 60 fps while sliders/toggles change. Rust renders the three pressure
 * strokes (25% / 55% / 90%) with the same physical grain threshold as the
 * canvas rasterizer.
 */
@Composable
fun PaperLivePreview(
    controller: EngineController,
    state: UiState,
    scale: Float,
    contrast: Float,
    brightness: Float,
    angleDeg: Float,
    invert: Boolean,
    showRelief: Boolean,
    grainEnabled: Boolean,
    penetration: Float,
    pressureWeight: Float,
    modifier: Modifier = Modifier
) {
    var preview by remember { mutableStateOf<ImageBitmap?>(null) }
    var boxW by remember { mutableStateOf(0) }
    var boxH by remember { mutableStateOf(0) }
    val reqW = 480
    val reqH = if (boxW > 0 && boxH > 0) {
        ((reqW.toFloat() * boxH / boxW).roundToInt()).coerceIn(96, 240)
    } else {
        160
    }
    val params = PaperPreviewParams(
        revision = controller.paperImportEpoch,
        paperId = state.activePaper,
        scale = scale,
        contrast = contrast,
        brightness = brightness,
        angleDeg = angleDeg,
        invert = invert,
        relief = showRelief,
        grainEnabled = grainEnabled,
        penetration = penetration,
        pressureWeight = pressureWeight
    )
    val currentParams = rememberUpdatedState(params)
    LaunchedEffect(controller, reqW, reqH) {
        var last: PaperPreviewParams? = null
        while (isActive) {
            withFrameNanos { }
            val p = currentParams.value
            if (p == last) continue
            last = p
            val pixels = withContext(Dispatchers.Default) {
                controller.renderPaperPreview(reqW, reqH)
            }
            if (pixels != null && pixels.size >= reqW * reqH) {
                val bmp = bitmapFromPixels(pixels, reqW, reqH)
                if (bmp != null) preview = bmp.asImageBitmap()
            }
        }
    }
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier
            .fillMaxWidth()
            .height(120.dp)
            .clip(shape)
            .background(Color(0xFFEDE7DA))
            .border(1.dp, CpColors.Stroke, shape)
            .onSizeChanged {
                boxW = it.width.coerceAtLeast(1)
                boxH = it.height.coerceAtLeast(1)
            }
    ) {
        val image = preview
        if (image != null) {
            Image(
                bitmap = image,
                contentDescription = "实时墨水微粒预览",
                contentScale = ContentScale.FillBounds,
                modifier = Modifier.fillMaxSize()
            )
        } else {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("纸纹预览加载中…", color = Color(0xFF6B7280), fontSize = 11.sp)
            }
        }
        Row(
            Modifier
                .align(Alignment.BottomStart)
                .padding(6.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(Color(0xAA14161B))
                .padding(horizontal = 6.dp, vertical = 3.dp)
        ) {
            Text(
                "轻压 25%  ·  中压 55%  ·  重压 90%",
                color = Color(0xFFE5E7EB),
                fontSize = 9.sp,
                fontWeight = FontWeight.Medium
            )
        }
    }
}

@Composable
private fun PaperThumbnail(
    controller: EngineController,
    paperId: Int,
    revision: Int,
    modifier: Modifier = Modifier
) {
    val thumb by produceState<ImageBitmap?>(
        initialValue = null,
        key1 = controller,
        key2 = paperId,
        key3 = revision
    ) {
        value = withContext(Dispatchers.Default) {
            val px = controller.renderPaperThumbnail(paperId, 96)
            if (px != null && px.size >= 96 * 96) {
                bitmapFromPixels(px, 96, 96)?.asImageBitmap()
            } else {
                null
            }
        }
    }
    Box(
        modifier
            .clip(RoundedCornerShape(7.dp))
            .background(Color(0xFF262A33)),
        contentAlignment = Alignment.Center
    ) {
        val image = thumb
        if (image != null) {
            Image(
                bitmap = image,
                contentDescription = "纸纹缩略图",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize()
            )
        } else {
            Text("…", color = CpColors.TextMuted, fontSize = 12.sp)
        }
    }
}

@Composable
private fun PaperCard(
    paper: PaperInfoUi,
    selected: Boolean,
    controller: EngineController,
    revision: Int,
    onSelect: () -> Unit,
    modifier: Modifier = Modifier
) {
    val shape = RoundedCornerShape(11.dp)
    Column(
        modifier
            .height(82.dp)
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x0DFFFFFF))
            .border(
                1.dp,
                if (selected) CpColors.Accent.copy(alpha = 0.8f) else Color(0x1AFFFFFF),
                shape
            )
            .clickable(onClick = onSelect)
            .padding(4.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        PaperThumbnail(
            controller = controller,
            paperId = paper.id,
            revision = if (paper.id == 100) revision else 0,
            modifier = Modifier.fillMaxWidth().height(52.dp)
        )
        Spacer(Modifier.height(3.dp))
        Text(
            paper.name,
            color = if (selected) Color(0xFFCCFBF1) else CpColors.TextPrimary,
            fontSize = 10.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun PaperParamSlider(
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
private fun PaperSwitchRow(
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

private fun decodeGalleryImageToPng(context: Context, uri: Uri): String? {
    val resolver = context.contentResolver
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    try {
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
    } catch (_: Throwable) {
        return null
    }
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    var sample = 1
    val minSide = minOf(bounds.outWidth, bounds.outHeight)
    while (minSide / sample > 1024) sample *= 2
    val opts = BitmapFactory.Options().apply {
        inSampleSize = sample
        inPreferredConfig = Bitmap.Config.ARGB_8888
    }
    val decoded = try {
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, opts) }
    } catch (_: Throwable) {
        null
    } ?: return null
    val side = minOf(decoded.width, decoded.height)
    if (side <= 0) {
        decoded.recycle()
        return null
    }
    val square = if (decoded.width == side && decoded.height == side) {
        decoded
    } else {
        Bitmap.createBitmap(decoded, (decoded.width - side) / 2, (decoded.height - side) / 2, side, side)
    }
    if (square !== decoded) decoded.recycle()
    val finalBitmap = if (side > 1024) Bitmap.createScaledBitmap(square, 1024, 1024, true) else square
    if (finalBitmap !== square) square.recycle()
    val out = File(context.cacheDir, "paper_import_${System.nanoTime()}.png")
    return try {
        FileOutputStream(out).use { finalBitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        finalBitmap.recycle()
        out.absolutePath
    } catch (_: Throwable) {
        finalBitmap.recycle()
        out.delete()
        null
    }
}

/**
 * FR-602 Paper Console: 120dp live ink preview, paper grid (15 built-ins + the
 * imported custom card), scale/contrast/brightness/angle sliders, invert and
 * relief toggles, per-brush grain linkage controls, and [+导入纸纹].
 */
@Composable
fun PaperConsolePanel(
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
    val scope = rememberCoroutineScope()
    var scale by remember { mutableFloatStateOf(state.paperScale) }
    var contrast by remember { mutableFloatStateOf(state.paperContrast) }
    var brightness by remember { mutableFloatStateOf(state.paperBrightness) }
    var angle by remember { mutableFloatStateOf(state.paperAngleDeg) }
    var invert by remember { mutableStateOf(state.paperInvert) }
    var relief by remember { mutableStateOf(state.showPaperRelief) }
    var grainEnabled by remember { mutableStateOf(state.grainEnabled) }
    var penetration by remember { mutableFloatStateOf(state.grainPenetration) }
    var pressureWeight by remember { mutableFloatStateOf(state.grainPressureWeight) }
    var importing by remember { mutableStateOf(false) }

    // Brush selection changes the per-brush grain linkage shown in the panel.
    LaunchedEffect(state.brushPreset) {
        grainEnabled = state.grainEnabled
        penetration = state.grainPenetration
        pressureWeight = state.grainPressureWeight
    }

    fun pushPaperLive() {
        controller.updatePaperParamsLive(
            scale, contrast, brightness, angle, invert, relief
        )
    }

    fun commitPaper() {
        controller.updatePaperParams(
            scale, contrast, brightness, angle, invert, relief
        )
    }

    fun commitGrain() {
        controller.setBrushGrainParams(grainEnabled, penetration, pressureWeight)
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null && !importing) {
            importing = true
            scope.launch {
                val ok = withContext(Dispatchers.IO) {
                    val path = decodeGalleryImageToPng(context, uri)
                    if (path == null) {
                        false
                    } else {
                        try {
                            controller.importCustomPaper(path)
                        } finally {
                            File(path).delete()
                        }
                    }
                }
                importing = false
                controller.onCustomPaperImported(ok)
                if (!ok) {
                    Toast.makeText(context, "导入纸纹失败，请重试", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    Column(modifier) {
        PanelDragHandle(
            title = "纸纹控制台",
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
            PaperLivePreview(
                controller = controller,
                state = state,
                scale = scale,
                contrast = contrast,
                brightness = brightness,
                angleDeg = angle,
                invert = invert,
                showRelief = relief,
                grainEnabled = grainEnabled,
                penetration = penetration,
                pressureWeight = pressureWeight
            )
            Row(
                Modifier.fillMaxWidth().padding(top = 3.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    "纸张生命感 · 实时纸纹效果",
                    color = CpColors.TextMuted,
                    fontSize = 9.sp
                )
                Spacer(Modifier.weight(1f))
                Text(
                    state.papers.firstOrNull { it.id == state.activePaper }?.name ?: "细纹素描纸",
                    color = CpColors.TextSecondary,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.Medium
                )
            }
            Spacer(Modifier.height(6.dp))
            PaperParamSlider(
                label = "缩放",
                valueText = "${(scale * 100f).roundToInt()}%",
                value = scale,
                range = 0.25f..4f,
                onChange = {
                    scale = it.coerceIn(0.25f, 4f)
                    pushPaperLive()
                },
                onChangeFinished = { commitPaper() }
            )
            PaperParamSlider(
                label = "粗糙度 / 对比度",
                valueText = "${(contrast * 100f).roundToInt()}%",
                value = contrast,
                range = 0.1f..2f,
                onChange = {
                    contrast = it.coerceIn(0.1f, 2f)
                    pushPaperLive()
                },
                onChangeFinished = { commitPaper() }
            )
            PaperParamSlider(
                label = "高度偏移",
                valueText = "${(brightness * 100f).roundToInt()}%",
                value = brightness,
                range = -0.5f..0.5f,
                onChange = {
                    brightness = it.coerceIn(-0.5f, 0.5f)
                    pushPaperLive()
                },
                onChangeFinished = { commitPaper() }
            )
            PaperParamSlider(
                label = "纸纹旋转",
                valueText = "${angle.roundToInt()}°",
                value = angle,
                range = 0f..360f,
                onChange = {
                    angle = it.coerceIn(0f, 360f)
                    pushPaperLive()
                },
                onChangeFinished = { commitPaper() }
            )
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Column(Modifier.weight(1f)) {
                    PaperSwitchRow(
                        label = "凹凸反转",
                        hint = "峰谷互换",
                        checked = invert,
                        onChange = {
                            invert = it
                            commitPaper()
                        }
                    )
                }
                Column(Modifier.weight(1f)) {
                    PaperSwitchRow(
                        label = "显现纸纹浮雕",
                        hint = "背景微浮雕 3%",
                        checked = relief,
                        onChange = {
                            relief = it
                            commitPaper()
                        }
                    )
                }
            }
            Spacer(Modifier.height(6.dp))
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
            Spacer(Modifier.height(8.dp))

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "纸张网格",
                    color = CpColors.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(Modifier.width(6.dp))
                val count = state.papers.count { it.builtin || state.customPaperAvailable }
                Text("${count}款", color = CpColors.TextMuted, fontSize = 10.sp)
                Spacer(Modifier.weight(1f))
                Box(
                    Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(if (importing) Color(0x0AFFFFFF) else CpColors.AccentDim)
                        .border(
                            1.dp,
                            if (importing) CpColors.Stroke else CpColors.Accent.copy(alpha = 0.7f),
                            RoundedCornerShape(9.dp)
                        )
                        .clickable(enabled = !importing) {
                            try {
                                picker.launch(
                                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
                                )
                            } catch (_: Throwable) {
                                Toast.makeText(context, "无法打开相册", Toast.LENGTH_SHORT).show()
                            }
                        }
                        .padding(horizontal = 9.dp, vertical = 6.dp)
                ) {
                    Text(
                        if (importing) "生成中…" else "+导入纸纹",
                        color = if (importing) CpColors.TextMuted else Color(0xFFCCFBF1),
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }
            Spacer(Modifier.height(6.dp))
            val visiblePapers = state.papers.filter { it.builtin || state.customPaperAvailable }
            Column(
                Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                visiblePapers.chunked(3).forEach { rowPapers ->
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        rowPapers.forEach { paper ->
                            PaperCard(
                                paper = paper,
                                selected = paper.id == state.activePaper,
                                controller = controller,
                                revision = controller.paperImportEpoch,
                                onSelect = { controller.setActivePaper(paper.id) },
                                modifier = Modifier.weight(1f)
                            )
                        }
                        repeat(3 - rowPapers.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
            Spacer(Modifier.height(8.dp))
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
            Spacer(Modifier.height(8.dp))

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "当前画笔纸纹穿透",
                    color = CpColors.TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(Modifier.weight(1f))
                val brushName = state.brushPresets.firstOrNull { it.id == state.brushPreset }?.name ?: ""
                if (brushName.isNotEmpty()) {
                    Text(brushName, color = CpColors.TextMuted, fontSize = 10.sp)
                }
            }
            PaperSwitchRow(
                label = "启用纸纹穿透",
                hint = "按当前画笔独立保存穿透与压感联动",
                checked = grainEnabled,
                onChange = {
                    grainEnabled = it
                    controller.setBrushGrainParamsLive(grainEnabled, penetration, pressureWeight)
                    commitGrain()
                }
            )
            PaperParamSlider(
                label = "穿透强度",
                valueText = "${(penetration * 100f).roundToInt()}%",
                value = penetration,
                range = 0f..1f,
                onChange = {
                    penetration = it.coerceIn(0f, 1f)
                    controller.setBrushGrainParamsLive(grainEnabled, penetration, pressureWeight)
                },
                onChangeFinished = { commitGrain() }
            )
            PaperParamSlider(
                label = "压感联动",
                valueText = "${(pressureWeight * 100f).roundToInt()}%",
                value = pressureWeight,
                range = 0f..1f,
                onChange = {
                    pressureWeight = it.coerceIn(0f, 1f)
                    controller.setBrushGrainParamsLive(grainEnabled, penetration, pressureWeight)
                },
                onChangeFinished = { commitGrain() }
            )
            if (compact) {
                Spacer(Modifier.height(4.dp))
            }
        }
    }
}
