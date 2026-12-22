package com.conipainter.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraintsScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AutoFixHigh
import androidx.compose.material.icons.rounded.Brush
import androidx.compose.material.icons.rounded.Colorize
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.FormatColorReset
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Redo
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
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
    val drawerHeight = maxHeight * 0.45f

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
            Spacer(Modifier.width(2.dp))
            PillButton(
                Icons.Rounded.AutoFixHigh,
                "防抖",
                { ui.stabilizerPanelOpen = !ui.stabilizerPanelOpen },
                active = ui.stabilizerPanelOpen,
                accent = CpColors.Rose
            )
            Spacer(Modifier.width(6.dp))
            PillButton(
                Icons.Rounded.Layers,
                "图层",
                { ui.layerPanelOpen = !ui.layerPanelOpen },
                active = ui.layerPanelOpen
            )
            Spacer(Modifier.width(4.dp))
            BarIconButton(
                Icons.Rounded.FileDownload,
                "导出",
                { ui.startExport(context, scope) },
                enabled = !ui.exporting
            )
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))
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
            .clip(RoundedCornerShape(17.dp))
            .background(CpColors.PanelSoft)
            .blockCanvasTouches()
            .padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(
            if (state.tool == 0) "画笔" else "橡皮",
            color = CpColors.TextMuted,
            fontSize = 9.sp,
            maxLines = 1
        )
        Spacer(Modifier.height(2.dp))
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
            modifier = Modifier.width(32.dp).height(172.dp)
        )
        Spacer(Modifier.height(8.dp))
        Box(Modifier.width(20.dp).height(1.dp).background(CpColors.Stroke))
        Spacer(Modifier.height(8.dp))
        VerticalParamSlider(
            label = "透明",
            valueText = "${(opacityShown * 100f).roundToInt()}%",
            value = opacityShown,
            range = 0f..1f,
            active = ui.activeSlider == ActiveSlider.Opacity,
            accent = CpColors.Amber,
            onDragStart = { ui.beginSlider(ActiveSlider.Opacity) },
            onValueChange = { ui.dragOpacity(it) },
            onDragEnd = { ui.endSlider() },
            modifier = Modifier.width(32.dp).height(172.dp)
        )
    }

    // ------------------------------------------------ color ball (bottom-right, above tool bar)
    ColorBall(
        colorArgb = state.colorArgb,
        onClick = onColorBallClick,
        modifier = Modifier
            .align(Alignment.BottomEnd)
            .navigationBarsPadding()
            .padding(end = 16.dp, bottom = 64.dp)
    )

    // ------------------------------------------------ bottom tool bar (52dp)
    Column(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .background(CpColors.Panel)
            .blockCanvasTouches()
    ) {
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
                "画笔",
                selected = state.tool == 0 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    controller.setTool(0)
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(8.dp))
            ToolToggle(
                Icons.Rounded.FormatColorReset,
                "橡皮擦",
                selected = state.tool == 1 && !ui.eyedropperMode,
                onClick = {
                    ui.eyedropperMode = false
                    controller.setTool(1)
                },
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(8.dp))
            ToolToggle(
                Icons.Rounded.Colorize,
                "吸管",
                selected = ui.eyedropperMode,
                onClick = { ui.toggleEyedropper() },
                modifier = Modifier.weight(1f)
            )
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
                .padding(end = 10.dp, bottom = 114.dp)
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
