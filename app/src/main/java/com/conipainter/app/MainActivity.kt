package com.conipainter.app

import android.content.Context
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.conipainter.app.engine.ConiPainterJNI
import com.conipainter.app.engine.EngineController
import com.conipainter.app.ui.ActiveSlider
import com.conipainter.app.ui.BrushPreviewRing
import com.conipainter.app.ui.CompactPainterScreen
import com.conipainter.app.ui.ConiPainterTheme
import com.conipainter.app.ui.PainterSurfaceView
import com.conipainter.app.ui.PainterUiState
import com.conipainter.app.ui.TabletPainterScreen
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

class MainActivity : ComponentActivity() {
    private lateinit var controller: EngineController
    private var engineReady = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        @Suppress("DEPRECATION")
        window.statusBarColor = android.graphics.Color.TRANSPARENT
        @Suppress("DEPRECATION")
        window.navigationBarColor = android.graphics.Color.TRANSPARENT
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }

        controller = EngineController()
        // Storage dir must be known before the engine starts so that a cold
        // start restores autosave.coniproj automatically.
        ConiPainterJNI.nativeSetStorageDir(filesDir.absolutePath)
        ConiPainterJNI.nativeInitEngine(2048, 2048, 0xFFFFFFFF.toInt())
        engineReady = true

        setContent {
            ConiPainterTheme {
                PainterApp(controller)
            }
        }
    }

    override fun onResume() {
        super.onResume()
        if (engineReady) controller.refresh()
    }

    override fun onStop() {
        super.onStop()
        // Flush the debounced autosave synchronously when going to background.
        if (engineReady) ConiPainterJNI.nativeFlushAutosave()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // Engine compresses the undo stack to 10 steps and frees GPU tile cache.
        if (engineReady) ConiPainterJNI.nativeOnTrimMemory(level)
    }

    override fun onDestroy() {
        if (engineReady) {
            engineReady = false
            ConiPainterJNI.nativeDestroyEngine()
        }
        super.onDestroy()
    }
}

@Composable
fun PainterApp(controller: EngineController) {
    val context = LocalContext.current
    val state = controller.state
    val compact = LocalConfiguration.current.screenWidthDp < 600
    val ui = remember(compact) { PainterUiState(controller, compact) }

    val prefs = remember { context.getSharedPreferences("coni_prefs", Context.MODE_PRIVATE) }
    val recentColors = remember {
        mutableStateListOf<Int>().apply {
            prefs.getString("recent_colors", "")
                ?.split(",")
                ?.forEach { tok ->
                    val v = tok.trim().toIntOrNull()
                    if (v != null && size < 5) add(v)
                }
        }
    }

    fun recordRecent(argb: Int) {
        val c = argb or 0xFF000000.toInt()
        if (recentColors.firstOrNull() == c) return
        recentColors.remove(c)
        recentColors.add(0, c)
        while (recentColors.size > 5) recentColors.removeAt(recentColors.size - 1)
        prefs.edit().putString("recent_colors", recentColors.joinToString(",")).apply()
    }

    fun closeColorPopup() {
        if (ui.colorPopupOpen) {
            ui.colorPopupOpen = false
            recordRecent(controller.state.colorArgb)
        }
    }

    // Poll the engine snapshot at ~15 Hz for undo/redo state, layers, zoom, messages.
    LaunchedEffect(controller) {
        while (isActive) {
            controller.refresh()
            delay(66L)
        }
    }

    // Engine messages (locked background, hidden layer, layer limit, autosave restore...)
    var lastToastSeq by remember { mutableLongStateOf(0L) }
    LaunchedEffect(state.messages) {
        val maxSeq = state.messages.maxOfOrNull { it.seq } ?: 0L
        if (maxSeq > lastToastSeq) {
            val newest = state.messages.lastOrNull { it.seq > lastToastSeq }
            lastToastSeq = maxSeq
            if (newest != null) {
                Toast.makeText(context, newest.text, Toast.LENGTH_SHORT).show()
            }
        }
    }

    Box(Modifier.fillMaxSize()) {
        AndroidView(
            factory = { ctx -> PainterSurfaceView(ctx, controller) },
            modifier = Modifier.matchParentSize()
        )

        // Transparent scrim: any tap on the canvas dismisses the HSV popup
        // without painting underneath (spec 2.1).
        if (ui.colorPopupOpen) {
            val interaction = remember { MutableInteractionSource() }
            Box(
                Modifier
                    .fillMaxSize()
                    .clickable(
                        interactionSource = interaction,
                        indication = null,
                        onClick = { closeColorPopup() }
                    )
            )
        }

        BoxWithConstraints(Modifier.fillMaxSize()) {
            if (compact) {
                CompactPainterScreen(
                    controller = controller,
                    ui = ui,
                    recentColors = recentColors.toList(),
                    onColorBallClick = {
                        if (ui.colorPopupOpen) closeColorPopup() else ui.colorPopupOpen = true
                    },
                    onColorPopupClosed = { closeColorPopup() }
                )
            } else {
                TabletPainterScreen(
                    controller = controller,
                    ui = ui,
                    recentColors = recentColors.toList(),
                    onColorBallClick = {
                        if (ui.colorPopupOpen) closeColorPopup() else ui.colorPopupOpen = true
                    },
                    onColorPopupClosed = { closeColorPopup() }
                )
            }
        }

        // 1:1 diameter double-stroke preview ring at the screen centre while
        // dragging the size or opacity slider.
        if (ui.activeSlider != ActiveSlider.None) {
            val eff = state.effScale.takeIf { it > 0f } ?: 0.25f
            BrushPreviewRing(
                sizePx = ui.sizeDisplay,
                effScale = eff,
                modifier = Modifier.fillMaxSize().align(Alignment.Center)
            )
        }
    }
}
