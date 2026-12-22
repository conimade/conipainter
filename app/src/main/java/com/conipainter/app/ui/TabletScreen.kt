package com.conipainter.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraintsScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Brush
import androidx.compose.material.icons.rounded.Colorize
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.FormatColorFill
import androidx.compose.material.icons.rounded.FormatColorReset
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Redo
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import kotlin.math.roundToInt

/**
 * Expanded tablet / landscape layout (viewport width >= 600dp):
 * 48dp top status bar, 64dp persistent left tool + slider rail, main canvas
 * viewport and a 280dp collapsible right-side layer workbench.
 */
@Composable
fun BoxWithConstraintsScope.TabletPainterScreen(
    controller: EngineController,
    ui: PainterUiState,
    recentColors: List<Int>,
    onColorBallClick: () -> Unit,
    onColorPopupClosed: () -> Unit,
    onBackToGallery: () -> Unit
) {
    val state = controller.state
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val topInset = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val contentTop = topInset + 48.dp
    var exportMenuOpen by remember { mutableStateOf(false) }

    // ------------------------------------------------ left tool rail (64dp)
    Column(
        Modifier
            .align(Alignment.CenterStart)
            .padding(top = contentTop)
            .fillMaxHeight()
            .width(64.dp)
            .background(CpColors.Panel)
            .blockCanvasTouches()
            .navigationBarsPadding()
            .padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        ToolRailButton(Icons.Rounded.Brush, "笔刷库", state.tool == 0 && !ui.eyedropperMode) {
            ui.eyedropperMode = false
            controller.setTool(0)
            ui.brushPanelOpen = !ui.brushPanelOpen
        }
        Spacer(Modifier.height(4.dp))
        ToolRailButton(Icons.Rounded.FormatColorReset, "橡皮", state.tool == 1 && !ui.eyedropperMode) {
            ui.eyedropperMode = false
            ui.brushPanelOpen = false
            controller.setTool(1)
        }
        Spacer(Modifier.height(4.dp))
        ToolRailButton(Icons.Rounded.FormatColorFill, "油漆桶", state.tool == 3 && !ui.eyedropperMode) {
            ui.eyedropperMode = false
            ui.brushPanelOpen = false
            controller.setTool(3)
        }
        Spacer(Modifier.height(4.dp))
        ToolRailButton(Icons.Rounded.Colorize, "吸管", ui.eyedropperMode) {
            ui.brushPanelOpen = false
            ui.toggleEyedropper()
        }
        Spacer(Modifier.height(6.dp))
        Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(6.dp))

        val sizeShown = ui.sizeDisplay
        val opacityShown = ui.opacityDisplay
        VerticalParamSlider(
            label = "大小",
            valueText = "${sizeShown.roundToInt()}px",
            value = sizeShown,
            range = 1f..200f,
            active = ui.activeSlider == ActiveSlider.Size,
            accent = CpColors.Accent,
            onDragStart = { ui.beginSlider(ActiveSlider.Size) },
            onValueChange = { ui.dragSize(it) },
            onDragEnd = { ui.endSlider() },
            modifier = Modifier.fillMaxWidth().weight(1f),
            nonlinearSize = true
        )
        Spacer(Modifier.height(4.dp))
        Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(4.dp))
        VerticalParamSlider(
            label = "透明",
            valueText = "${(opacityShown * 100f).roundToInt()}%",
            value = opacityShown,
            range = 0.01f..1f,
            active = ui.activeSlider == ActiveSlider.Opacity,
            accent = CpColors.Amber,
            onDragStart = { ui.beginSlider(ActiveSlider.Opacity) },
            onValueChange = { ui.dragOpacity(it) },
            onDragEnd = { ui.endSlider() },
            modifier = Modifier.fillMaxWidth().weight(1f)
        )
        Spacer(Modifier.height(6.dp))
        Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(6.dp))
        VerticalParamSlider(
            label = "防抖",
            valueText = "${(ui.stabilizerDisplay * 100f).roundToInt()}%",
            value = ui.stabilizerDisplay,
            range = 0f..1f,
            active = ui.stabilizerDragging,
            accent = CpColors.Rose,
            onDragStart = { ui.beginStabilizer() },
            onValueChange = { ui.dragStabilizer(it) },
            onDragEnd = { ui.endStabilizer() },
            modifier = Modifier.fillMaxWidth().weight(1f)
        )
        Spacer(Modifier.height(6.dp))
        Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(8.dp))
        ColorBall(
            colorArgb = state.colorArgb,
            onClick = onColorBallClick,
            ui = ui,
            controller = controller
        )
    }

    // ------------------------------------------------ brush library panel (8 presets)
    AnimatedVisibility(
        visible = ui.brushPanelOpen,
        modifier = Modifier
            .align(Alignment.CenterStart)
            .padding(start = 64.dp, top = contentTop)
            .fillMaxHeight(),
        enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
        exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.width(360.dp).fillMaxHeight(),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 14.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                BrushLibraryPanel(
                    controller = controller,
                    compact = false,
                    onClose = { ui.brushPanelOpen = false },
                    modifier = Modifier.weight(1f).fillMaxWidth()
                )
            }
        }
    }

    // ------------------------------------------------ flood fill property capsule
    if (state.tool == 3 && !ui.eyedropperMode && !ui.colorDropActive) {
        FillOptionsCapsule(
            controller = controller,
            modifier = Modifier
                .align(Alignment.TopCenter)
                .statusBarsPadding()
                .padding(top = 56.dp)
                .blockCanvasTouches()
        )
    }

    // ------------------------------------------------ right collapsible layer panel (280dp)
    AnimatedVisibility(
        visible = ui.layerPanelOpen,
        modifier = Modifier
            .align(Alignment.CenterEnd)
            .padding(top = contentTop)
            .fillMaxHeight(),
        enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
        exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.width(280.dp).fillMaxHeight(),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 12.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                LayerPanel(
                    controller = controller,
                    compact = false,
                    onClose = { ui.layerPanelOpen = false },
                    modifier = Modifier.weight(1f).fillMaxWidth()
                )
            }
        }
    }
    if (!ui.layerPanelOpen) {
        Box(Modifier.align(Alignment.TopEnd).padding(top = contentTop + 8.dp, end = 10.dp)) {
            PillButton(
                Icons.Rounded.Layers,
                "图层面板",
                { ui.layerPanelOpen = true },
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(CpColors.Panel)
                    .border(1.dp, CpColors.Stroke, RoundedCornerShape(10.dp))
            )
        }
    }

    // ------------------------------------------------ top status bar (48dp)
    Column(
        Modifier
            .align(Alignment.TopCenter)
            .fillMaxWidth()
            .background(CpColors.PanelSolid)
            .blockCanvasTouches()
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .height(48.dp)
                .padding(start = 14.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            BarIconButton(Icons.Rounded.ArrowBack, "返回画廊", onBackToGallery)
            Spacer(Modifier.width(2.dp))
            Text(
                state.projectName.ifBlank { "ConiPainter" },
                color = CpColors.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = 0.2.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 220.dp)
            )
            Spacer(Modifier.weight(1f))
            Box {
                PillButton(
                    Icons.Rounded.FileDownload,
                    if (ui.exporting) "导出中…" else "导出",
                    { exportMenuOpen = true },
                    enabled = !ui.exporting
                )
                DropdownMenu(
                    expanded = exportMenuOpen,
                    onDismissRequest = { exportMenuOpen = false },
                    containerColor = CpColors.PanelElevated
                ) {
                    DropdownMenuItem(
                        text = { Text("导出 PNG 到相册", color = CpColors.TextPrimary) },
                        onClick = {
                            exportMenuOpen = false
                            ui.startExport(context, scope)
                        }
                    )
                    DropdownMenuItem(
                        text = { Text("导出 PSD 到下载", color = CpColors.TextPrimary) },
                        onClick = {
                            exportMenuOpen = false
                            ui.startExportPsd(context, scope)
                        }
                    )
                }
            }
            Spacer(Modifier.width(10.dp))
            BarIconButton(Icons.Rounded.Undo, "撤销", { controller.undo() }, enabled = state.canUndo)
            BarIconButton(Icons.Rounded.Redo, "重做", { controller.redo() }, enabled = state.canRedo)
            Spacer(Modifier.width(14.dp))
            val zoomPct = (state.zoom * 100f).roundToInt()
            val rotDeg = (((state.rotationDeg % 360f) + 360f) % 360f).roundToInt() % 360
            Text(
                "缩放:$zoomPct% 旋转:$rotDeg°",
                color = CpColors.TextSecondary,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                maxLines = 1
            )
            Spacer(Modifier.width(8.dp))
            PillButton(Icons.Rounded.Refresh, "回正", { controller.resetViewportFit() })
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
    }

    // ------------------------------------------------ HSV popup near the colour ball
    if (ui.colorPopupOpen) {
        Box(
            Modifier
                .align(Alignment.BottomStart)
                .navigationBarsPadding()
                .padding(start = 12.dp, bottom = 72.dp)
                .blockCanvasTouches()
        ) {
            HsvColorWheelCard(
                colorArgb = state.colorArgb,
                recentColors = recentColors,
                onColorChange = { controller.setColor(it) }
            )
        }
    }
}

@Composable
private fun ToolRailButton(
    icon: ImageVector,
    label: String,
    selected: Boolean,
    onClick: () -> Unit
) {
    val shape = RoundedCornerShape(12.dp)
    Column(
        Modifier
            .width(52.dp)
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x0FFFFFFF))
            .border(1.dp, if (selected) CpColors.Accent.copy(alpha = 0.65f) else Color.Transparent, shape)
            .clickable(onClick = onClick)
            .padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Icon(
            icon,
            contentDescription = label,
            tint = if (selected) CpColors.Accent else CpColors.TextSecondary,
            modifier = Modifier.size(20.dp)
        )
        Spacer(Modifier.height(2.dp))
        Text(
            label,
            color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary,
            fontSize = 11.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1
        )
    }
}
