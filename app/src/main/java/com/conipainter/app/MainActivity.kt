package com.conipainter.app

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.view.KeyEvent as AndroidKeyEvent
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.FullscreenExit
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.conipainter.app.engine.ConiPainterJNI
import com.conipainter.app.engine.EngineController
import com.conipainter.app.engine.ProjectStore
import com.conipainter.app.ui.ActiveSlider
import com.conipainter.app.ui.BrushPreviewRing
import com.conipainter.app.ui.BrushStudioHost
import com.conipainter.app.ui.ColorDropOverlay
import com.conipainter.app.ui.CompactPainterScreen
import com.conipainter.app.ui.ConiPainterTheme
import com.conipainter.app.ui.GalleryScreen
import com.conipainter.app.ui.GestureCapsule
import com.conipainter.app.ui.MagnifierOverlay
import com.conipainter.app.ui.PillButton
import com.conipainter.app.ui.PainterSurfaceView
import com.conipainter.app.ui.PainterUiState
import com.conipainter.app.ui.StabilizerWavePreview
import com.conipainter.app.ui.TabletPainterScreen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private lateinit var controller: EngineController
    internal var engineReady = false
    /** v0.7 FR-704: copied cache path of a .conibrush package launched via Intent. */
    internal var pendingBrushPackPath by mutableStateOf<String?>(null)
        private set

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
        ConiPainterJNI.nativeSetStorageDir(filesDir.absolutePath)
        handleBrushPackIntent(intent)

        // FR-201 crash recovery: if the process died while a canvas was open,
        // reopen that project directly instead of landing on the gallery.
        val session = ProjectStore.sessionPath(this)
        val restoredPath = if (session != null) {
            if (ConiPainterJNI.nativeOpenProject(session)) {
                session
            } else {
                ProjectStore.clearSession(this)
                null
            }
        } else {
            null
        }
        engineReady = restoredPath != null

        setContent {
            ConiPainterTheme {
                ConiPainterApp(controller, restoredPath)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleBrushPackIntent(intent)
    }

    fun consumePendingBrushPack() {
        pendingBrushPackPath = null
    }

    @Suppress("DEPRECATION")
    private fun handleBrushPackIntent(intent: Intent?) {
        intent ?: return
        val action = intent.action ?: return
        val uri: Uri = when (action) {
            Intent.ACTION_VIEW, Intent.ACTION_OPEN_DOCUMENT -> intent.data
            Intent.ACTION_SEND -> intent.getParcelableExtra(Intent.EXTRA_STREAM)
            else -> null
        } ?: return
        val mime = intent.type ?: ""
        val name = (uri.lastPathSegment ?: "").lowercase()
        if (action == Intent.ACTION_SEND &&
            mime != "application/x-conibrush" &&
            mime != "application/octet-stream" &&
            !name.endsWith(".conibrush")
        ) return
        try {
            val dir = java.io.File(cacheDir, "brushes").apply { mkdirs() }
            val out = java.io.File(dir, "incoming_" + System.currentTimeMillis() + ".conibrush")
            contentResolver.openInputStream(uri)?.use { input ->
                out.outputStream().use { output -> input.copyTo(output) }
            } ?: return
            pendingBrushPackPath = out.absolutePath
        } catch (_: Throwable) {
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

    /** FR-505: pure-canvas fullscreen hides/restores system bars. */
    fun setCanvasFullscreen(fullscreen: Boolean) {
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        if (fullscreen) {
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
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
fun ConiPainterApp(controller: EngineController, restoredPath: String?) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val compact = LocalConfiguration.current.screenWidthDp < 600
    val activity = context as? MainActivity

    var canvasPath by remember { mutableStateOf(restoredPath) }
    var galleryVersion by remember { mutableIntStateOf(0) }
    var busyText by remember { mutableStateOf<String?>(null) }

    // v0.7 FR-704: install a brush pack opened/shared into the app. Works even
    // when no canvas is open yet (native falls back to the on-disk library).
    val pendingBrushPack = activity?.pendingBrushPackPath
    LaunchedEffect(pendingBrushPack) {
        if (pendingBrushPack != null) {
            activity?.consumePendingBrushPack()
            val count = withContext(Dispatchers.IO) { controller.importBrushPack(pendingBrushPack) }
            controller.refreshBrushLibrary()
            controller.refresh()
            if (count > 0) {
                Toast.makeText(context, "已导入 " + count + " 款笔刷", Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(context, "笔刷包损坏或版本不兼容，未修改笔刷库", Toast.LENGTH_SHORT).show()
            }
        }
    }

    fun openProject(path: String) {
        if (busyText != null) return
        busyText = "正在打开作品…"
        scope.launch {
            val ok = withContext(Dispatchers.IO) { ProjectStore.open(context, path) }
            busyText = null
            if (ok) {
                activity?.engineReady = true
                controller.refresh()
                canvasPath = path
            } else {
                Toast.makeText(context, "打开作品失败", Toast.LENGTH_SHORT).show()
            }
        }
    }

    fun createProject(
        width: Int,
        height: Int,
        dpi: Int,
        bgColor: Int,
        name: String,
        onResult: (String?) -> Unit
    ) {
        scope.launch {
            val path = withContext(Dispatchers.IO) {
                ProjectStore.create(context, width, height, dpi, bgColor, name)
            }
            if (path != null) {
                activity?.engineReady = true
                controller.refresh()
                canvasPath = path
            }
            onResult(path)
        }
    }

    fun backToGallery() {
        if (busyText != null) return
        busyText = "正在保存作品…"
        scope.launch {
            withContext(Dispatchers.IO) { ProjectStore.close(context) }
            activity?.engineReady = false
            busyText = null
            canvasPath = null
            galleryVersion++
        }
    }

    BackHandler(enabled = canvasPath != null) {
        if (busyText == null) backToGallery()
    }

    Box(Modifier.fillMaxSize().background(Color(0xFF0E1014))) {
        if (canvasPath != null) {
            key(canvasPath) {
                CanvasRoute(
                    controller = controller,
                    compact = compact,
                    onBackToGallery = { backToGallery() }
                )
            }
        } else {
            GalleryScreen(
                version = galleryVersion,
                compact = compact,
                onOpenProject = { openProject(it) },
                onCreateProject = { w, h, dpi, bg, name, onResult ->
                    createProject(w, h, dpi, bg, name, onResult)
                },
                onNotify = { msg -> Toast.makeText(context, msg, Toast.LENGTH_SHORT).show() }
            )
        }

        // Blocking progress overlay for open/save transitions.
        val busy = busyText
        if (busy != null) {
            val interaction = remember { MutableInteractionSource() }
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color(0xAA0E1014))
                    .clickable(interactionSource = interaction, indication = null) {},
                contentAlignment = Alignment.Center
            ) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    CircularProgressIndicator(color = com.conipainter.app.ui.CpColors.Accent)
                    Spacer(Modifier.height(12.dp))
                    Text(busy, color = com.conipainter.app.ui.CpColors.TextPrimary, fontSize = 13.sp)
                }
            }
        }
    }
}

@Composable
private fun CanvasRoute(
    controller: EngineController,
    compact: Boolean,
    onBackToGallery: () -> Unit
) {
    val context = LocalContext.current
    val state = controller.state
    val ui = remember(compact) { PainterUiState(controller, compact) }

    val prefs = remember { context.getSharedPreferences("coni_prefs", android.content.Context.MODE_PRIVATE) }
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
            ui.colorFloating = false
            recordRecent(controller.state.colorArgb)
        }
    }

    // FR-505: focusable canvas root receives hardware keyboard shortcuts.
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        try {
            focusRequester.requestFocus()
        } catch (_: Throwable) {
        }
    }
    val activity = context as? MainActivity
    LaunchedEffect(ui.fullscreen) {
        activity?.setCanvasFullscreen(ui.fullscreen)
    }
    DisposableEffect(Unit) {
        onDispose { activity?.setCanvasFullscreen(false) }
    }
    BackHandler(enabled = ui.fullscreen) {
        ui.toggleFullscreen()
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

    Box(
        Modifier
            .fillMaxSize()
            .focusRequester(focusRequester)
            .focusable()
            .onPreviewKeyEvent { ev ->
                val native = ev.nativeKeyEvent
                val down = ev.type == KeyEventType.KeyDown
                val up = ev.type == KeyEventType.KeyUp
                when {
                    down && ev.key == Key.Spacebar -> {
                        ui.spaceHeld = true
                        true
                    }
                    up && ev.key == Key.Spacebar -> {
                        ui.spaceHeld = false
                        true
                    }
                    down && (native.isCtrlPressed || native.isMetaPressed) && ev.key == Key.Z -> {
                        if (native.repeatCount == 0) {
                            if (native.isShiftPressed) controller.redo() else controller.undo()
                        }
                        true
                    }
                    down && !native.isCtrlPressed && !native.isMetaPressed -> {
                        when (ev.key) {
                            Key.B -> {
                                ui.eyedropperMode = false
                                controller.setTool(0)
                                true
                            }
                            Key.E -> {
                                ui.eyedropperMode = false
                                ui.brushPanelOpen = false
                                controller.setTool(1)
                                true
                            }
                            Key.G -> {
                                ui.eyedropperMode = false
                                ui.brushPanelOpen = false
                                controller.setTool(3)
                                true
                            }
                            Key.I -> {
                                ui.brushPanelOpen = false
                                ui.eyedropperMode = false
                                controller.setTool(2)
                                true
                            }
                            Key.LeftBracket -> {
                                controller.adjustBrushSizeByStep(-1f)
                                true
                            }
                            Key.RightBracket -> {
                                controller.adjustBrushSizeByStep(1f)
                                true
                            }
                            Key.Escape -> {
                                if (ui.fullscreen) {
                                    ui.toggleFullscreen()
                                    true
                                } else {
                                    false
                                }
                            }
                            else -> false
                        }
                    }
                    else -> false
                }
            }
    ) {
        AndroidView(
            factory = { ctx -> PainterSurfaceView(ctx, controller, ui) },
            modifier = Modifier.matchParentSize()
        )

        // Transparent scrim: any tap on the canvas dismisses the docked HSV popup
        // without painting underneath (spec 2.1). Detached floating panels do
        // not install the scrim so the canvas stays interactive.
        if (ui.colorPopupOpen && !ui.colorFloating && !ui.fullscreen) {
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
                    onColorPopupClosed = { closeColorPopup() },
                    onBackToGallery = onBackToGallery
                )
            } else {
                TabletPainterScreen(
                    controller = controller,
                    ui = ui,
                    recentColors = recentColors.toList(),
                    onColorBallClick = {
                        if (ui.colorPopupOpen) closeColorPopup() else ui.colorPopupOpen = true
                    },
                    onColorPopupClosed = { closeColorPopup() },
                    onBackToGallery = onBackToGallery
                )
            }

            // v0.7 FR-702 Brush Studio (full-screen on phone, dialog on tablet).
            BrushStudioHost(controller, ui, compact)

            // FR-203 rotation degree capsule / FR-204 undo-redo toast.
            GestureCapsule(
                ui = ui,
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxSize()
                    .statusBarsPadding()
                    .padding(top = 54.dp)
            )

            // FR-205 live stabilizer preview while dragging the slider.
            if (ui.stabilizerDragging) {
                StabilizerWavePreview(
                    level = ui.stabilizerDisplay,
                    modifier = Modifier.align(Alignment.Center)
                )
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

            // FR-206 magnifier eyedropper ring.
            if (ui.loupeVisible) {
                MagnifierOverlay(ui = ui, modifier = Modifier.fillMaxSize())
            }

            // FR-304 ColorDrop drag avatar + 0.4s stationary tolerance bar.
            ColorDropOverlay(ui = ui, modifier = Modifier.fillMaxSize())

            // FR-505: semi-transparent corner exit button while in fullscreen.
            AnimatedVisibility(
                visible = ui.fullscreen,
                enter = fadeIn(tween(180)),
                exit = fadeOut(tween(180)),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .statusBarsPadding()
                    .padding(12.dp)
            ) {
                PillButton(
                    Icons.Rounded.FullscreenExit,
                    "退出全屏",
                    { ui.toggleFullscreen() },
                    modifier = Modifier
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color(0xCC14161B))
                        .border(1.dp, Color(0x66FFFFFF), RoundedCornerShape(12.dp))
                )
            }
        }
    }
}