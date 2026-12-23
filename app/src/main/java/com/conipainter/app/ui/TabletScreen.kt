package com.conipainter.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AutoFixHigh
import androidx.compose.material.icons.rounded.Brush
import androidx.compose.material.icons.rounded.Colorize
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.FormatColorFill
import androidx.compose.material.icons.rounded.FormatColorReset
import androidx.compose.material.icons.rounded.Fullscreen
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Redo
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Texture
import androidx.compose.material.icons.rounded.WbSunny
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.conipainter.app.engine.EngineController
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Expanded tablet / landscape layout (viewport width >= 600dp):
 * 48dp top status bar, 64dp persistent left tool + slider rail, main canvas
 * viewport and a 280dp collapsible right-side layer workbench.
 *
 * v0.5 additions (FR-502/503/504/505):
 *  - stylus settings sheet (pressure Bezier curve editor + test pad, palm
 *    modes, side button mapping, hover cursor toggle)
 *  - detached semi-transparent floating colour / layer windows with edge snap
 *  - 180 ms fade pure-canvas fullscreen
 *  - blue stylus-active badge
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
    val density = LocalDensity.current
    val topInset = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val contentTop = topInset + 48.dp
    val screenW = maxWidth.value
    val screenH = maxHeight.value
    val maxH = maxHeight
    val sliderPopupWidth = maxOf(maxWidth * 0.5f, 280.dp)
    var exportMenuOpen by remember { mutableStateOf(false) }

    // Root-space positions of the docked panels, used as the starting point
    // when the user drags a docked panel out into a floating window.
    var dockedColorX by remember { mutableFloatStateOf(12f) }
    var dockedColorY by remember { mutableFloatStateOf((screenH - 390f).coerceAtLeast(0f)) }
    var dockedLayerX by remember { mutableFloatStateOf((screenW - 280f).coerceAtLeast(0f)) }
    var dockedLayerY by remember { mutableFloatStateOf(48f) }
    var dockedPaperX by remember { mutableFloatStateOf(64f) }
    var dockedPaperY by remember { mutableFloatStateOf(48f) }
    var dockedImpastoX by remember { mutableFloatStateOf(430f) }
    var dockedImpastoY by remember { mutableFloatStateOf(48f) }

    // FR-505: clamp floating panel coordinates inside the visible screen after
    // rotation / resize.
    LaunchedEffect(screenW, screenH) {
        ui.clampFloatingPanels(screenW, screenH)
    }

    fun moveColorPanel(dx: Float, dy: Float) {
        val maxX = (screenW - PainterUiState.COLOR_FLOAT_W).coerceAtLeast(0f)
        val maxY = (screenH - PainterUiState.COLOR_FLOAT_H).coerceAtLeast(0f)
        ui.colorFloatX = (ui.colorFloatX + dx).coerceIn(0f, maxX)
        ui.colorFloatY = (ui.colorFloatY + dy).coerceIn(0f, maxY)
    }

    fun moveLayerPanel(dx: Float, dy: Float) {
        val maxX = (screenW - PainterUiState.LAYER_FLOAT_W).coerceAtLeast(0f)
        val maxY = (screenH - PainterUiState.LAYER_FLOAT_H).coerceAtLeast(0f)
        ui.layerFloatX = (ui.layerFloatX + dx).coerceIn(0f, maxX)
        ui.layerFloatY = (ui.layerFloatY + dy).coerceIn(0f, maxY)
    }

    fun movePaperPanel(dx: Float, dy: Float) {
        val maxX = (screenW - PainterUiState.PAPER_FLOAT_W).coerceAtLeast(0f)
        val maxY = (screenH - PainterUiState.PAPER_FLOAT_H).coerceAtLeast(0f)
        ui.paperFloatX = (ui.paperFloatX + dx).coerceIn(0f, maxX)
        ui.paperFloatY = (ui.paperFloatY + dy).coerceIn(0f, maxY)
    }

    fun moveImpastoPanel(dx: Float, dy: Float) {
        val maxX = (screenW - PainterUiState.IMPASTO_FLOAT_W).coerceAtLeast(0f)
        val maxY = (screenH - PainterUiState.IMPASTO_FLOAT_H).coerceAtLeast(0f)
        ui.impastoFloatX = (ui.impastoFloatX + dx).coerceIn(0f, maxX)
        ui.impastoFloatY = (ui.impastoFloatY + dy).coerceIn(0f, maxY)
    }

    // FR-505: all chrome fades in/out over 180 ms; pure-canvas fullscreen
    // leaves only the canvas + the corner exit button (MainActivity root).
    AnimatedVisibility(
        visible = !ui.fullscreen,
        enter = fadeIn(tween(180)),
        exit = fadeOut(tween(180)),
        modifier = Modifier.fillMaxSize()
    ) {
        Box(Modifier.fillMaxSize()) {
            // ------------------------------------------------ left tool rail (64dp)
            // The rail intentionally has no blockCanvasTouches(): consuming
            // pointer events at Final pass on this ancestor broke verticalScroll
            // drags. The scrollable column and its buttons cover the full rail
            // and keep touches from reaching the canvas.
            val railScroll = rememberScrollState()
            Column(
                Modifier
                    .align(Alignment.CenterStart)
                    .padding(top = contentTop)
                    .fillMaxHeight()
                    .width(64.dp)
                    .background(CpColors.Panel)
                    .navigationBarsPadding()
            ) {
                // Explicit up/down buttons make the rail easy to scroll even
                // though the strip itself is narrow and packed with buttons.
                RailScrollButton(
                    up = true,
                    enabled = railScroll.canScrollBackward,
                    onClick = { scope.launch { railScroll.scrollBy(-110.dp.value * density.density) } }
                )
                Column(
                    Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .verticalScroll(railScroll)
                        .padding(vertical = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally
                ) {
                // Colour picker entry is the first item in the tool rail.
                ColorBall(
                    colorArgb = state.colorArgb,
                    onClick = onColorBallClick,
                    ui = ui,
                    controller = controller
                )
                Spacer(Modifier.height(6.dp))
                Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
                Spacer(Modifier.height(4.dp))
                ToolRailButton(Icons.Rounded.Brush, "笔刷库", state.tool == 0 && !ui.eyedropperMode) {
                    ui.eyedropperMode = false
                    ui.blenderPanelOpen = false
                    controller.setTool(0)
                    ui.brushPanelOpen = !ui.brushPanelOpen
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(Icons.Rounded.FormatColorReset, "橡皮", state.tool == 1 && !ui.eyedropperMode) {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.blenderPanelOpen = false
                    controller.setTool(1)
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(Icons.Rounded.FormatColorFill, "油漆桶", state.tool == 3 && !ui.eyedropperMode) {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.blenderPanelOpen = false
                    controller.setTool(3)
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(Icons.Rounded.AutoFixHigh, "混色器", state.tool == 4 && !ui.eyedropperMode) {
                    ui.eyedropperMode = false
                    ui.brushPanelOpen = false
                    ui.paperPanelOpen = false
                    controller.setTool(4)
                    ui.blenderPanelOpen = !ui.blenderPanelOpen
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(Icons.Rounded.Colorize, "吸管", ui.eyedropperMode) {
                    ui.brushPanelOpen = false
                    ui.blenderPanelOpen = false
                    ui.toggleEyedropper()
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(
                    Icons.Rounded.Texture,
                    "纸纹",
                    ui.paperPanelOpen && !ui.paperFloating
                ) {
                    ui.eyedropperMode = false
                    ui.paperPanelOpen = !ui.paperPanelOpen
                    if (ui.paperPanelOpen) {
                        ui.brushPanelOpen = false
                        ui.layerPanelOpen = false
                    } else {
                        ui.paperFloating = false
                    }
                }
                Spacer(Modifier.height(4.dp))
                ToolRailButton(
                    Icons.Rounded.WbSunny,
                    "厚涂光照",
                    ui.impastoPanelOpen && !ui.impastoFloating
                ) {
                    ui.eyedropperMode = false
                    ui.impastoPanelOpen = !ui.impastoPanelOpen
                    if (ui.impastoPanelOpen) {
                        ui.brushPanelOpen = false
                        ui.layerPanelOpen = false
                        ui.paperPanelOpen = false
                    } else {
                        ui.impastoFloating = false
                    }
                }
                Spacer(Modifier.height(6.dp))
                Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
                Spacer(Modifier.height(6.dp))

                val sizeShown = ui.sizeDisplay
                val opacityShown = ui.opacityDisplay
                LeftParamButton(
                    label = "大小",
                    valueText = "${sizeShown.roundToInt()}px",
                    active = ui.sliderPopup == ActiveSlider.Size || ui.activeSlider == ActiveSlider.Size,
                    accent = CpColors.Accent,
                    onClick = { ui.toggleSliderPopup(ActiveSlider.Size) },
                    modifier = Modifier.width(39.dp)
                )
                Spacer(Modifier.height(4.dp))
                Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
                Spacer(Modifier.height(4.dp))
                if (ui.blenderActive) {
                    val strength = ui.blendStrengthDisplay
                    LeftParamButton(
                        label = "力度",
                        valueText = "${(strength * 100f).roundToInt()}%",
                        active = ui.sliderPopup == ActiveSlider.BlendStrength || ui.activeSlider == ActiveSlider.BlendStrength,
                        accent = CpColors.Rose,
                        onClick = { ui.toggleSliderPopup(ActiveSlider.BlendStrength) },
                        modifier = Modifier.width(39.dp)
                    )
                } else {
                    LeftParamButton(
                        label = "透明",
                        valueText = "${(opacityShown * 100f).roundToInt()}%",
                        active = ui.sliderPopup == ActiveSlider.Opacity || ui.activeSlider == ActiveSlider.Opacity,
                        accent = CpColors.Amber,
                        onClick = { ui.toggleSliderPopup(ActiveSlider.Opacity) },
                        modifier = Modifier.width(39.dp)
                    )
                }
                Spacer(Modifier.height(6.dp))
                Box(Modifier.width(30.dp).height(1.dp).background(CpColors.Stroke))
                Spacer(Modifier.height(6.dp))
                LeftParamButton(
                    label = "防抖",
                    valueText = "${(ui.stabilizerDisplay * 100f).roundToInt()}%",
                    active = ui.sliderPopup == ActiveSlider.Stabilizer || ui.stabilizerDragging,
                    accent = CpColors.Rose,
                    onClick = { ui.toggleSliderPopup(ActiveSlider.Stabilizer) },
                    modifier = Modifier.width(39.dp)
                )
                Spacer(Modifier.height(4.dp))
                }
                RailScrollButton(
                    up = false,
                    enabled = railScroll.canScrollForward,
                    onClick = { scope.launch { railScroll.scrollBy(110.dp.value * density.density) } }
                )
            }

            // ------------------------------------------------ v0.8 blender panel
            AnimatedVisibility(
                visible = ui.blenderPanelOpen,
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .padding(start = 72.dp, bottom = 16.dp),
                enter = fadeIn(),
                exit = fadeOut()
            ) {
                Surface(
                    modifier = Modifier.width(390.dp),
                    shape = RoundedCornerShape(16.dp),
                    color = CpColors.Panel,
                    border = BorderStroke(1.dp, CpColors.Stroke),
                    shadowElevation = 18.dp
                ) {
                    BlenderDrawer(
                        controller = controller,
                        state = state,
                        compact = false,
                        onClose = { ui.blenderPanelOpen = false },
                        modifier = Modifier.fillMaxWidth().blockCanvasTouches().padding(8.dp)
                    )
                }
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
                        BrushLibraryV07Panel(
                            controller = controller,
                            compact = false,
                            onClose = { ui.brushPanelOpen = false },
                            onOpenStudio = { uuid -> ui.openBrushStudio(uuid) },
                            modifier = Modifier.weight(1f).fillMaxWidth()
                        )
                    }
                }
            }

            // ------------------------------------------------ v0.6 paper console panel (dockable/floating)
            AnimatedVisibility(
                visible = ui.paperPanelOpen && !ui.paperFloating,
                modifier = Modifier
                    .align(Alignment.CenterStart)
                    .padding(start = 64.dp, top = contentTop)
                    .fillMaxHeight(),
                enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
                exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut()
            ) {
                Surface(
                    modifier = Modifier.width(PainterUiState.PAPER_FLOAT_W.dp).fillMaxHeight(),
                    color = CpColors.Panel,
                    border = BorderStroke(1.dp, CpColors.Stroke),
                    shadowElevation = 14.dp
                ) {
                    Column(
                        Modifier
                            .fillMaxSize()
                            .blockCanvasTouches()
                            .navigationBarsPadding()
                            .onGloballyPositioned { coords ->
                                val pos = coords.positionInRoot()
                                dockedPaperX = pos.x / density.density
                                dockedPaperY = pos.y / density.density
                            }
                    ) {
                        PaperConsolePanel(
                            controller = controller,
                            state = state,
                            compact = false,
                            onClose = {
                                ui.paperPanelOpen = false
                                ui.paperFloating = false
                            },
                            onDragStart = { ui.detachPaperPanel(dockedPaperX, dockedPaperY) },
                            onDrag = { dx, dy -> movePaperPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapPaperPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            },
                            modifier = Modifier.fillMaxSize()
                        )
                    }
                }
            }

            // ------------------------------------------------ v1.0 FR-1001 impasto lighting panel (dockable/floating)
            AnimatedVisibility(
                visible = ui.impastoPanelOpen && !ui.impastoFloating,
                modifier = Modifier
                    .align(Alignment.CenterStart)
                    .padding(start = 434.dp, top = contentTop)
                    .fillMaxHeight(),
                enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
                exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut()
            ) {
                Surface(
                    modifier = Modifier.width(PainterUiState.IMPASTO_FLOAT_W.dp).fillMaxHeight(),
                    color = CpColors.Panel,
                    border = BorderStroke(1.dp, CpColors.Stroke),
                    shadowElevation = 14.dp
                ) {
                    Column(
                        Modifier
                            .fillMaxSize()
                            .blockCanvasTouches()
                            .navigationBarsPadding()
                            .onGloballyPositioned { coords ->
                                val pos = coords.positionInRoot()
                                dockedImpastoX = pos.x / density.density
                                dockedImpastoY = pos.y / density.density
                            }
                    ) {
                        ImpastoLightingPanel(
                            controller = controller,
                            state = state,
                            compact = false,
                            onClose = {
                                ui.impastoPanelOpen = false
                                ui.impastoFloating = false
                            },
                            onDragStart = { ui.detachImpastoPanel(dockedImpastoX, dockedImpastoY) },
                            onDrag = { dx, dy -> moveImpastoPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapImpastoPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            },
                            modifier = Modifier.fillMaxSize()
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

            // ------------------------------------------------ v0.9 watercolor prompt + parameter card
            if (state.watercolorBrushSelected || state.activeLayerIsWatercolor || state.anyWetLayer) {
                Column(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .statusBarsPadding()
                        .padding(top = 56.dp)
                        .blockCanvasTouches(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    WatercolorLayerPrompt(controller = controller, state = state, ui = ui)
                    if (ui.watercolorControlsOpen) {
                        WatercolorSlidersCard(
                            controller = controller,
                            state = state,
                            modifier = Modifier.width(340.dp),
                            compact = false,
                            onClose = { ui.watercolorControlsOpen = false }
                        )
                    }
                }
            }

            // ------------------------------------------------ right collapsible layer panel (280dp)
            AnimatedVisibility(
                visible = ui.layerPanelOpen && !ui.layerFloating,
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
                            .onGloballyPositioned { coords ->
                                val pos = coords.positionInRoot()
                                dockedLayerX = pos.x / density.density
                                dockedLayerY = pos.y / density.density
                            }
                    ) {
                        PanelDragHandle(
                            title = "图层面板",
                            onClose = null,
                            onDragStart = { ui.detachLayerPanel(dockedLayerX, dockedLayerY) },
                            onDrag = { dx, dy -> moveLayerPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapLayerPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            }
                        )
                        LayerPanel(
                            controller = controller,
                            compact = false,
                            onClose = { ui.layerPanelOpen = false },
                            modifier = Modifier.weight(1f).fillMaxWidth()
                        )
                    }
                }
            }
            if (!ui.layerPanelOpen && !ui.layerFloating) {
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
                        modifier = Modifier.widthIn(max = if (screenW >= 880f) 190.dp else 130.dp)
                    )
                    Spacer(Modifier.width(8.dp))
                    val activePaperName = state.papers
                        .firstOrNull { it.id == state.activePaper }?.name ?: "细纹素描纸"
                    PillButton(
                        Icons.Rounded.Texture,
                        if (screenW >= 780f) "纸纹:$activePaperName" else "纸纹",
                        {
                            ui.paperPanelOpen = !ui.paperPanelOpen
                            if (ui.paperPanelOpen) {
                                ui.brushPanelOpen = false
                                ui.stylusSettingsOpen = false
                            } else {
                                ui.paperFloating = false
                            }
                        },
                        active = ui.paperPanelOpen,
                        accent = CpColors.Amber
                    )
                    Spacer(Modifier.width(4.dp))
                    PillButton(
                        Icons.Rounded.WbSunny,
                        "厚涂光照 💡",
                        {
                            ui.impastoPanelOpen = !ui.impastoPanelOpen
                            if (ui.impastoPanelOpen) {
                                ui.brushPanelOpen = false
                                ui.layerPanelOpen = false
                                ui.paperPanelOpen = false
                                ui.stylusSettingsOpen = false
                            } else {
                                ui.impastoFloating = false
                            }
                        },
                        active = ui.impastoPanelOpen,
                        accent = CpColors.Amber
                    )
                    Spacer(Modifier.weight(1f))
                    if (ui.stylusActive) {
                        StylusBadge()
                        Spacer(Modifier.width(8.dp))
                    }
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
                    Spacer(Modifier.width(8.dp))
                    BarIconButton(Icons.Rounded.Undo, "撤销", { controller.undo() }, enabled = state.canUndo)
                    BarIconButton(Icons.Rounded.Redo, "重做", { controller.redo() }, enabled = state.canRedo)
                    if (state.watercolorBrushSelected || state.activeLayerIsWatercolor || state.anyWetLayer) {
                        Spacer(Modifier.width(6.dp))
                        WatercolorToolbarCapsule(
                            controller = controller,
                            state = state,
                            ui = ui,
                            compact = false,
                            onDry = { ui.dryWatercolor() }
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    if (screenW >= 880f) {
                        val zoomPct = (state.zoom * 100f).roundToInt()
                        val rotDeg = (((state.rotationDeg % 360f) + 360f) % 360f).roundToInt() % 360
                        Text(
                            "缩放:$zoomPct% 旋转:$rotDeg°",
                            color = CpColors.TextSecondary,
                            fontSize = 12.sp,
                            fontFamily = FontFamily.Monospace,
                            maxLines = 1
                        )
                        Spacer(Modifier.width(6.dp))
                    }
                    PillButton(Icons.Rounded.Refresh, "回正", { controller.resetViewportFit() })
                    Spacer(Modifier.width(4.dp))
                    BarIconButton(
                        Icons.Rounded.Tune,
                        "手写笔设置",
                        { ui.stylusSettingsOpen = !ui.stylusSettingsOpen }
                    )
                    BarIconButton(
                        Icons.Rounded.Fullscreen,
                        "全屏",
                        { ui.toggleFullscreen() }
                    )
                }
                Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
            }

            // ------------------------------------------------ FR-502..504 stylus settings sheet
            if (ui.stylusSettingsOpen) {
                StylusSettingsCard(
                    controller = controller,
                    state = state,
                    onClose = { ui.stylusSettingsOpen = false },
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(top = contentTop + 8.dp, end = 10.dp)
                        .heightIn(max = (maxH - contentTop - 16.dp).coerceAtLeast(240.dp))
                        .blockCanvasTouches()
                )
            }

            // ------------------------------------------------ docked HSV popup near the colour ball
            if (ui.colorPopupOpen && !ui.colorFloating) {
                Box(
                    Modifier
                        .align(Alignment.BottomStart)
                        .navigationBarsPadding()
                        .padding(start = 12.dp, bottom = 72.dp)
                        .blockCanvasTouches()
                        .onGloballyPositioned { coords ->
                            val pos = coords.positionInRoot()
                            dockedColorX = pos.x / density.density
                            dockedColorY = pos.y / density.density
                        }
                ) {
                    Column(
                        Modifier
                            .width(240.dp)
                            .clip(RoundedCornerShape(16.dp))
                            .background(CpColors.Panel)
                            .border(1.dp, CpColors.Stroke, RoundedCornerShape(16.dp))
                    ) {
                        PanelDragHandle(
                            title = "取色器",
                            onClose = onColorPopupClosed,
                            onDragStart = { ui.detachColorPanel(dockedColorX, dockedColorY) },
                            onDrag = { dx, dy -> moveColorPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapColorPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            }
                        )
                        HsvColorWheelCard(
                            colorArgb = state.colorArgb,
                            recentColors = recentColors,
                            onColorChange = { controller.setColor(it) }
                        )
                    }
                }
            }

            // ------------------------------------------------ FR-505 detached floating colour window
            if (ui.colorFloating && ui.colorPopupOpen) {
                Box(
                    Modifier
                        .align(Alignment.TopStart)
                        .offset(x = ui.colorFloatX.dp, y = ui.colorFloatY.dp)
                        .width(PainterUiState.COLOR_FLOAT_W.dp)
                        .alpha(0.93f)
                        .blockCanvasTouches()
                ) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(16.dp))
                            .background(Color(0xE615181F))
                            .border(1.dp, Color(0x55FFFFFF), RoundedCornerShape(16.dp))
                    ) {
                        PanelDragHandle(
                            title = "取色器",
                            onClose = {
                                ui.dockColorPanel()
                                onColorPopupClosed()
                            },
                            onDragStart = {},
                            onDrag = { dx, dy -> moveColorPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapColorPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            }
                        )
                        HsvColorWheelCard(
                            colorArgb = state.colorArgb,
                            recentColors = recentColors,
                            onColorChange = { controller.setColor(it) }
                        )
                    }
                }
            }

            // ------------------------------------------------ v0.6 detached floating paper console
            if (ui.paperFloating && ui.paperPanelOpen) {
                Box(
                    Modifier
                        .align(Alignment.TopStart)
                        .offset(x = ui.paperFloatX.dp, y = ui.paperFloatY.dp)
                        .width(PainterUiState.PAPER_FLOAT_W.dp)
                        .height(PainterUiState.PAPER_FLOAT_H.dp)
                        .alpha(0.93f)
                        .blockCanvasTouches()
                ) {
                    Surface(
                        modifier = Modifier.fillMaxSize(),
                        shape = RoundedCornerShape(16.dp),
                        color = Color(0xE615181F),
                        border = BorderStroke(1.dp, Color(0x55FFFFFF)),
                        shadowElevation = 18.dp
                    ) {
                        PaperConsolePanel(
                            controller = controller,
                            state = state,
                            compact = false,
                            onClose = {
                                ui.paperFloating = false
                                ui.paperPanelOpen = false
                            },
                            onDragStart = {},
                            onDrag = { dx, dy -> movePaperPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapPaperPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            },
                            modifier = Modifier.fillMaxSize()
                        )
                    }
                }
            }

            // ------------------------------------------------ v1.0 detached floating impasto lighting panel
            if (ui.impastoFloating && ui.impastoPanelOpen) {
                Box(
                    Modifier
                        .align(Alignment.TopStart)
                        .offset(x = ui.impastoFloatX.dp, y = ui.impastoFloatY.dp)
                        .width(PainterUiState.IMPASTO_FLOAT_W.dp)
                        .height(PainterUiState.IMPASTO_FLOAT_H.dp)
                        .alpha(0.93f)
                        .blockCanvasTouches()
                ) {
                    Surface(
                        modifier = Modifier.fillMaxSize(),
                        shape = RoundedCornerShape(16.dp),
                        color = Color(0xE615181F),
                        border = BorderStroke(1.dp, Color(0x55FFFFFF)),
                        shadowElevation = 18.dp
                    ) {
                        ImpastoLightingPanel(
                            controller = controller,
                            state = state,
                            compact = false,
                            onClose = {
                                ui.impastoFloating = false
                                ui.impastoPanelOpen = false
                            },
                            onDragStart = {},
                            onDrag = { dx, dy -> moveImpastoPanel(dx, dy) },
                            onDragEnd = {
                                if (!ui.snapImpastoPanelIfNearEdge(screenW)) {
                                    ui.clampFloatingPanels(screenW, screenH)
                                }
                            },
                            modifier = Modifier.fillMaxSize()
                        )
                    }
                }
            }

            // ------------------------------------------------ FR-505 detached floating layer window
            if (ui.layerFloating) {
                Box(
                    Modifier
                        .align(Alignment.TopStart)
                        .offset(x = ui.layerFloatX.dp, y = ui.layerFloatY.dp)
                        .width(PainterUiState.LAYER_FLOAT_W.dp)
                        .height(PainterUiState.LAYER_FLOAT_H.dp)
                        .alpha(0.93f)
                        .blockCanvasTouches()
                ) {
                    Surface(
                        modifier = Modifier.fillMaxSize(),
                        shape = RoundedCornerShape(16.dp),
                        color = Color(0xE615181F),
                        border = BorderStroke(1.dp, Color(0x55FFFFFF)),
                        shadowElevation = 18.dp
                    ) {
                        Column(Modifier.fillMaxSize()) {
                            PanelDragHandle(
                                title = "图层面板",
                                onClose = {
                                    ui.layerFloating = false
                                    ui.layerPanelOpen = true
                                },
                                onDragStart = {},
                                onDrag = { dx, dy -> moveLayerPanel(dx, dy) },
                                onDragEnd = {
                                    if (!ui.snapLayerPanelIfNearEdge(screenW)) {
                                        ui.clampFloatingPanels(screenW, screenH)
                                    }
                                }
                            )
                            LayerPanel(
                                controller = controller,
                                compact = false,
                                onClose = null,
                                modifier = Modifier.weight(1f).fillMaxWidth()
                            )
                        }
                    }
                }
            }

            // ------------------------------------------------ horizontal parameter popup
            ParamSliderPopupHost(
                ui = ui,
                cardWidth = sliderPopupWidth,
                modifier = Modifier.fillMaxSize()
            )

            // ------------------------------------------------ v0.9 FR-903 300 ms dry glow sweep
            WatercolorDryGlowOverlay(
                seq = ui.watercolorDryGlowSeq,
                modifier = Modifier.align(Alignment.Center)
            )
        }
    }
}

@Composable
private fun RailScrollButton(
    up: Boolean,
    enabled: Boolean,
    onClick: () -> Unit
) {
    Box(
        Modifier
            .fillMaxWidth()
            .height(24.dp)
            .alpha(if (enabled) 1f else 0.25f)
            .clickable(enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Icon(
            if (up) Icons.Rounded.KeyboardArrowUp else Icons.Rounded.KeyboardArrowDown,
            contentDescription = if (up) "向上滚动工具栏" else "向下滚动工具栏",
            tint = CpColors.TextSecondary,
            modifier = Modifier.size(20.dp)
        )
    }
}

@Composable
private fun ToolRailButton(
    icon: ImageVector,
    label: String,
    selected: Boolean,
    onClick: () -> Unit
) {
    val shape = RoundedCornerShape(9.dp)
    Column(
        Modifier
            .width(39.dp)
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x0FFFFFFF))
            .border(0.75.dp, if (selected) CpColors.Accent.copy(alpha = 0.65f) else Color.Transparent, shape)
            .clickable(onClick = onClick)
            .padding(vertical = 4.5.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Icon(
            icon,
            contentDescription = label,
            tint = if (selected) CpColors.Accent else CpColors.TextSecondary,
            modifier = Modifier.size(15.dp)
        )
        Spacer(Modifier.height(1.5.dp))
        Text(
            label,
            color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary,
            fontSize = 8.25.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1
        )
    }
}
