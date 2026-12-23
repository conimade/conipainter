package com.conipainter.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraintsScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AutoFixHigh
import androidx.compose.material.icons.rounded.Brush
import androidx.compose.material.icons.rounded.Colorize
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.FormatColorFill
import androidx.compose.material.icons.rounded.FormatColorReset
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Redo
import androidx.compose.material.icons.rounded.Texture
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material.icons.rounded.WbSunny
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import kotlin.math.roundToInt

/**
 * Compact phone layout (viewport width < 600dp):
 * top 48dp translucent toolbar, left-edge size/opacity sliders, bottom 52dp
 * tool bar, floating color ball with 240x280dp HSV popup and a bottom layer
 * drawer occupying 45% of the screen height.
 */
@Composable
fun BoxWithConstraintsScope.CompactPainterScreen(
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
    val drawerHeight = maxHeight * 0.50f
    val brushDrawerHeight = maxHeight * 0.40f
    val paperDrawerHeight = maxHeight * 0.72f
    val impastoDrawerHeight = maxHeight * 0.62f
    var exportMenuOpen by remember { mutableStateOf(false) }

    // ------------------------------------------------ top bar (48dp)
    Column(
        Modifier
            .align(Alignment.TopCenter)
            .fillMaxWidth()
            .background(CpColors.Panel)
            .blockCanvasTouches()
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .height(48.dp)
                .padding(start = 2.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            BarIconButton(Icons.Rounded.ArrowBack, "返回画廊", onBackToGallery)
            Text(
                state.projectName.ifBlank { "未命名作品" },
                color = CpColors.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(start = 2.dp, end = 4.dp)
            )
            BarIconButton(Icons.Rounded.Undo, "撤销", { controller.undo() }, enabled = state.canUndo)
            BarIconButton(Icons.Rounded.Redo, "重做", { controller.redo() }, enabled = state.canRedo)
            if (state.watercolorBrushSelected || state.activeLayerIsWatercolor || state.anyWetLayer) {
                Row(
                    Modifier
                        .padding(horizontal = 2.dp)
                        .clip(RoundedCornerShape(9.dp))
                        .background(Color(0x22FB923C))
                        .clickable { ui.dryWatercolor() }
                        .padding(horizontal = 5.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        "吹干💨",
                        color = Color(0xFFFED7AA),
                        fontSize = 10.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1
                    )
                }
            }
            CompactPaperTopButton(
                active = ui.paperPanelOpen,
                onClick = {
                    ui.paperPanelOpen = !ui.paperPanelOpen
                    if (ui.paperPanelOpen) {
                        ui.brushPanelOpen = false
                        ui.layerPanelOpen = false
                        ui.stabilizerPanelOpen = false
                        ui.impastoPanelOpen = false
                    }
                }
            )
            Spacer(Modifier.width(3.dp))
            CompactImpastoTopButton(
                active = ui.impastoPanelOpen,
                onClick = {
                    ui.impastoPanelOpen = !ui.impastoPanelOpen
                    if (ui.impastoPanelOpen) {
                        ui.brushPanelOpen = false
                        ui.layerPanelOpen = false
                        ui.stabilizerPanelOpen = false
                        ui.paperPanelOpen = false
                        ui.impastoFloating = false
                    }
                }
            )
            Spacer(Modifier.width(3.dp))
            PillButton(
                Icons.Rounded.AutoFixHigh,
                "防抖",
                { ui.stabilizerPanelOpen = !ui.stabilizerPanelOpen },
                active = ui.stabilizerPanelOpen,
                accent = CpColors.Rose
            )
            Spacer(Modifier.width(3.dp))
            PillButton(
                Icons.Rounded.Layers,
                "图层",
                {
                    ui.layerPanelOpen = !ui.layerPanelOpen
                    if (ui.layerPanelOpen) {
                        ui.paperPanelOpen = false
                        ui.impastoPanelOpen = false
                    }
                },
                active = ui.layerPanelOpen
            )
            Spacer(Modifier.width(2.dp))
            Box {
                BarIconButton(
                    Icons.Rounded.FileDownload,
                    "导出",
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
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
    }

    // ------------------------------------------------ v0.9 watercolor capsule / prompt / sliders
    if (state.watercolorBrushSelected || state.activeLayerIsWatercolor || state.anyWetLayer) {
        Column(
            modifier = Modifier
                .align(Alignment.TopCenter)
                .statusBarsPadding()
                .padding(top = 56.dp)
                .fillMaxWidth(0.94f)
                .blockCanvasTouches(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            WatercolorLayerPrompt(controller = controller, state = state, ui = ui)
            WatercolorToolbarCapsule(
                controller = controller,
                state = state,
                ui = ui,
                compact = true,
                onDry = { ui.dryWatercolor() }
            )
            if (ui.watercolorControlsOpen) {
                WatercolorSlidersCard(
                    controller = controller,
                    state = state,
                    compact = true,
                    onClose = { ui.watercolorControlsOpen = false }
                )
            }
        }
    }

    // ------------------------------------------------ stabilizer floating panel (FR-205)
    if (ui.stabilizerPanelOpen) {
        StabilizerPanel(
            ui = ui,
            modifier = Modifier
                .align(Alignment.TopStart)
                .statusBarsPadding()
                .padding(start = 10.dp, top = 56.dp)
        )
    }

    // ------------------------------------------------ left-edge quick sliders
    val sizeShown = ui.sizeDisplay
    val opacityShown = ui.opacityDisplay
    Column(
        Modifier
            .align(Alignment.CenterStart)
            .padding(start = 4.dp)
            .width(34.dp)
            .heightIn(max = (maxHeight - 120.dp).coerceAtLeast(120.dp))
            .clip(RoundedCornerShape(17.dp))
            .background(CpColors.PanelSoft)
            // Do not wrap this scrollable column with blockCanvasTouches():
            // its Final-pass consumption interferes with verticalScroll drags.
            // The scrollable itself plus its buttons already block canvas touches.
            .verticalScroll(rememberScrollState())
            .padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(
            when {
                ui.eyedropperMode || state.tool == 2 -> "吸管"
                state.tool == 1 -> "橡皮"
                state.tool == 3 -> "填色"
                state.tool == 4 -> "混色"
                else -> "画笔"
            },
            color = CpColors.TextMuted,
            fontSize = 9.sp,
            maxLines = 1
        )
        Spacer(Modifier.height(2.dp))
        LeftParamButton(
            label = "大小",
            valueText = "${sizeShown.roundToInt()}px",
            active = ui.sliderPopup == ActiveSlider.Size || ui.activeSlider == ActiveSlider.Size,
            accent = CpColors.Accent,
            onClick = { ui.toggleSliderPopup(ActiveSlider.Size) },
            modifier = Modifier.width(24.dp),
            compact = true
        )
        Spacer(Modifier.height(8.dp))
        Box(Modifier.width(20.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(8.dp))
        if (ui.blenderActive) {
            val strength = ui.blendStrengthDisplay
            LeftParamButton(
                label = "力度",
                valueText = "${(strength * 100f).roundToInt()}%",
                active = ui.sliderPopup == ActiveSlider.BlendStrength || ui.activeSlider == ActiveSlider.BlendStrength,
                accent = CpColors.Rose,
                onClick = { ui.toggleSliderPopup(ActiveSlider.BlendStrength) },
                modifier = Modifier.width(24.dp),
                compact = true
            )
        } else {
            LeftParamButton(
                label = "透明",
                valueText = "${(opacityShown * 100f).roundToInt()}%",
                active = ui.sliderPopup == ActiveSlider.Opacity || ui.activeSlider == ActiveSlider.Opacity,
                accent = CpColors.Amber,
                onClick = { ui.toggleSliderPopup(ActiveSlider.Opacity) },
                modifier = Modifier.width(24.dp),
                compact = true
            )
        }
    }

    // ------------------------------------------------ color ball (bottom-right, above tool bar)
    ColorBall(
        colorArgb = state.colorArgb,
        onClick = onColorBallClick,
        modifier = Modifier
            .align(Alignment.BottomEnd)
            .navigationBarsPadding()
            .padding(end = 16.dp, bottom = if (state.watercolorBrushSelected) 118.dp else 64.dp),
        ui = ui,
        controller = controller
    )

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

    // ------------------------------------------------ bottom tool bar (52dp)
    Column(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .background(CpColors.Panel)
            .blockCanvasTouches()
    ) {
        if (state.watercolorBrushSelected) {
            WatercolorBrushStrip(
                controller = controller,
                state = state,
                onDry = { ui.dryWatercolor() }
            )
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
        Row(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .height(52.dp)
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            ToolToggle(
                Icons.Rounded.Brush,
                "笔刷库",
                selected = state.tool == 0 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    ui.paperPanelOpen = false
                    ui.impastoPanelOpen = false
                    ui.blenderPanelOpen = false
                    controller.setTool(0)
                    ui.brushPanelOpen = !ui.brushPanelOpen
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            ToolToggle(
                Icons.Rounded.FormatColorReset,
                "橡皮",
                selected = state.tool == 1 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.blenderPanelOpen = false
                    controller.setTool(1)
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            ToolToggle(
                Icons.Rounded.FormatColorFill,
                "油漆桶",
                selected = state.tool == 3 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.paperPanelOpen = false
                    ui.impastoPanelOpen = false
                    ui.blenderPanelOpen = false
                    controller.setTool(3)
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            ToolToggle(
                Icons.Rounded.AutoFixHigh,
                "混色器",
                selected = state.tool == 4 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.paperPanelOpen = false
                    ui.impastoPanelOpen = false
                    controller.setTool(4)
                    ui.blenderPanelOpen = !ui.blenderPanelOpen
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            ToolToggle(
                Icons.Rounded.Colorize,
                "吸管",
                selected = ui.eyedropperMode,
                onClick = {
                    ui.brushPanelOpen = false
                    ui.blenderPanelOpen = false
                    ui.toggleEyedropper()
                },
                modifier = Modifier.weight(1f)
            )
        }
    }

    // ------------------------------------------------ v0.8 blender drawer
    AnimatedVisibility(
        visible = ui.blenderPanelOpen,
        modifier = Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(initialOffsetY = { it }) + fadeIn(),
        exit = slideOutVertically(targetOffsetY = { it }) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().height(brushDrawerHeight),
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 18.dp
        ) {
            BlenderDrawer(
                controller = controller,
                state = state,
                compact = true,
                onClose = { ui.blenderPanelOpen = false },
                modifier = Modifier.fillMaxSize().blockCanvasTouches().navigationBarsPadding()
            )
        }
    }

    // ------------------------------------------------ bottom brush library drawer (8 presets)
    AnimatedVisibility(
        visible = ui.brushPanelOpen,
        modifier = Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(initialOffsetY = { it }) + fadeIn(),
        exit = slideOutVertically(targetOffsetY = { it }) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().height(brushDrawerHeight),
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 18.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                Box(
                    Modifier
                        .padding(top = 8.dp)
                        .align(Alignment.CenterHorizontally)
                        .width(36.dp)
                        .height(4.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(Color(0x55FFFFFF))
                )
                BrushLibraryV07Panel(
                    controller = controller,
                    compact = true,
                    onClose = { ui.brushPanelOpen = false },
                    onOpenStudio = { uuid -> ui.openBrushStudio(uuid) },
                    modifier = Modifier.weight(1f).fillMaxWidth()
                )
            }
        }
    }

    // ------------------------------------------------ v0.6 paper console bottom drawer
    AnimatedVisibility(
        visible = ui.paperPanelOpen,
        modifier = Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(initialOffsetY = { it }) + fadeIn(),
        exit = slideOutVertically(targetOffsetY = { it }) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().height(paperDrawerHeight),
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 18.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                PaperConsolePanel(
                    controller = controller,
                    state = state,
                    compact = true,
                    onClose = { ui.paperPanelOpen = false },
                    modifier = Modifier.fillMaxSize()
                )
            }
        }
    }

    // ------------------------------------------------ v1.0 FR-1001 impasto lighting bottom drawer
    AnimatedVisibility(
        visible = ui.impastoPanelOpen,
        modifier = Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(initialOffsetY = { it }) + fadeIn(),
        exit = slideOutVertically(targetOffsetY = { it }) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().height(impastoDrawerHeight),
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 18.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                ImpastoLightingPanel(
                    controller = controller,
                    state = state,
                    compact = true,
                    onClose = { ui.impastoPanelOpen = false },
                    modifier = Modifier.fillMaxSize()
                )
            }
        }
    }

    // ------------------------------------------------ bottom layer drawer (45% height)
    AnimatedVisibility(
        visible = ui.layerPanelOpen,
        modifier = Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(initialOffsetY = { it }) + fadeIn(),
        exit = slideOutVertically(targetOffsetY = { it }) + fadeOut()
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth().height(drawerHeight),
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
            color = CpColors.Panel,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 18.dp
        ) {
            Column(
                Modifier
                    .fillMaxSize()
                    .blockCanvasTouches()
                    .navigationBarsPadding()
            ) {
                Box(
                    Modifier
                        .padding(top = 8.dp)
                        .align(Alignment.CenterHorizontally)
                        .width(36.dp)
                        .height(4.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(Color(0x55FFFFFF))
                )
                LayerPanel(
                    controller = controller,
                    compact = true,
                    onClose = { ui.layerPanelOpen = false },
                    modifier = Modifier.weight(1f).fillMaxWidth()
                )
            }
        }
    }

    // ------------------------------------------------ HSV popup (240 x 280dp, above color ball)
    if (ui.colorPopupOpen) {
        Box(
            Modifier
                .align(Alignment.BottomEnd)
                .navigationBarsPadding()
                .padding(end = 10.dp, bottom = if (state.watercolorBrushSelected) 168.dp else 114.dp)
                .blockCanvasTouches()
        ) {
            HsvColorWheelCard(
                colorArgb = state.colorArgb,
                recentColors = recentColors,
                onColorChange = { controller.setColor(it) }
            )
        }
    }

    // ------------------------------------------------ horizontal parameter popup
    ParamSliderPopupHost(
        ui = ui,
        cardWidth = maxOf(maxWidth * 0.5f, 280.dp),
        modifier = Modifier.fillMaxSize()
    )

    // ------------------------------------------------ v0.9 FR-903 300 ms dry glow sweep
    WatercolorDryGlowOverlay(
        seq = ui.watercolorDryGlowSeq,
        modifier = Modifier.align(Alignment.Center)
    )
}

@Composable
private fun CompactImpastoTopButton(active: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        Modifier
            .clip(shape)
            .background(if (active) CpColors.AccentDim else Color(0x16FFFFFF))
            .clickable(onClick = onClick)
            .padding(horizontal = 7.dp, vertical = 7.dp),
        contentAlignment = Alignment.Center
    ) {
        Icon(
            Icons.Rounded.WbSunny,
            contentDescription = "厚涂光照 💡",
            tint = if (active) CpColors.Amber else CpColors.TextPrimary,
            modifier = Modifier.size(16.dp)
        )
    }
}

@Composable
private fun CompactPaperTopButton(active: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    Row(
        Modifier
            .clip(shape)
            .background(if (active) CpColors.AccentDim else Color(0x16FFFFFF))
            .clickable(onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(
            Icons.Rounded.Texture,
            contentDescription = "纸纹",
            tint = if (active) CpColors.Amber else CpColors.TextPrimary,
            modifier = Modifier.size(15.dp)
        )
        Spacer(Modifier.width(3.dp))
        Text(
            "纸纹",
            color = if (active) Color(0xFFCCFBF1) else CpColors.TextPrimary,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1
        )
    }
}
