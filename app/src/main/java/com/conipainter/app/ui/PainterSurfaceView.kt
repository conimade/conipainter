package com.conipainter.app.ui

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Choreographer
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import com.conipainter.app.engine.ConiPainterJNI
import com.conipainter.app.engine.EngineController
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/**
 * SurfaceView that owns the raw render surface and translates MotionEvents
 * into engine commands:
 *  - 25 ms single/two-finger disambiguation window (v0.1 spec 2.3)
 *  - MotionEvent history sampling for smooth strokes
 *  - real stylus pressure (finger strokes use pressure 1.0)
 *  - two-finger pinch zoom / pan / 360-degree rotation with 90-degree snap
 *  - Quick Pinch (< 220 ms, > 25% inward pinch) -> 200 ms animate reset to fit
 *  - two-finger tap = undo, three-finger tap = redo
 *  - 400 ms stationary single-finger long press = magnifier eyedropper
 *  - palm rejection: extra pointers are ignored while a single stroke is locked
 */
class PainterSurfaceView(
    context: Context,
    private val controller: EngineController,
    private val ui: PainterUiState
) : SurfaceView(context), SurfaceHolder.Callback, Choreographer.FrameCallback {

    private enum class Mode { NONE, PENDING, DRAWING, PINCH, IGNORE, LOUPE }

    private data class Sample(val x: Float, val y: Float, val pressure: Float, val timeMs: Long)

    companion object {
        const val ACTION_DOWN = 0
        const val ACTION_MOVE = 1
        const val ACTION_UP = 2
        const val ACTION_CANCEL = 3
        private const val DISAMBIGUATION_MS = 25L
        private const val MAX_ZOOM = 16f
        private const val MIN_ZOOM = 0.1f
        private const val FIT_FILL = 0.84f
        private const val VISIBLE_SLACK = 0.35f // 0.5 - 0.15 margin kept visible
        private const val LONG_PRESS_MS = 400L
        private const val MULTI_TAP_MS = 200L
        private const val QUICK_PINCH_MS = 220L
        private const val QUICK_PINCH_RATIO = 0.25f
        private const val SNAP_THRESHOLD_DEG = 2.5f
    }

    private val handler = Handler(Looper.getMainLooper())
    private val choreographer = Choreographer.getInstance()
    private val density = resources.displayMetrics.density
    private val longPressSlop = 8f * density
    private val multiTapSlop = 10f * density

    private var surfaceActive = false
    private var framesRunning = false

    private var mode = Mode.NONE
    private var activePointerId = MotionEvent.INVALID_POINTER_ID
    private var activeIsStylus = false
    private val pendingBuffer = ArrayList<Sample>(16)

    // Gesture bookkeeping.
    private var lastTouchX = 0f
    private var lastTouchY = 0f
    private var moveAccum = 0f
    private var gestureStartTime = 0L
    private var maxPointers = 0
    private var loupeFromToolbar = false
    private var lastLoupeSampleTime = 0L

    // Pinch / rotate gesture state.
    private var pinchActive = false
    private var pinchId1 = MotionEvent.INVALID_POINTER_ID
    private var pinchId2 = MotionEvent.INVALID_POINTER_ID
    private var pinchPrevX = 0f
    private var pinchPrevY = 0f
    private var pinchPrevDist = 0f
    private var pinchPrevAngle = 0f
    private var pinchStartDist = 0f
    private var pinchStartTime = 0L
    private var pinchMoved = 0f
    private var vpZoom = 1f
    private var vpRotation = 0f
    private var vpPanX = 0f
    private var vpPanY = 0f
    private var snapTarget = -1
    private var animatingReset = false
    private var resetAnim: Runnable? = null

    private val pendingFlush = Runnable {
        if (mode == Mode.PENDING) flushPendingFinger()
    }

    private val longPressRunnable = Runnable {
        if (mode == Mode.PENDING || mode == Mode.DRAWING) {
            if (mode == Mode.DRAWING) {
                ConiPainterJNI.nativeOnTouchEvent(
                    ACTION_CANCEL, 0f, 0f, 0f, System.currentTimeMillis()
                )
            }
            handler.removeCallbacks(pendingFlush)
            pendingBuffer.clear()
            mode = Mode.LOUPE
            loupeFromToolbar = false
            ui.eyedropperMode = true
            ui.loupeColor = controller.state.colorArgb
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            updateLoupe(lastTouchX, lastTouchY, force = true)
        }
    }

    private val clearRotationCapsule = Runnable {
        if (mode != Mode.PINCH && !animatingReset) ui.rotationOverlayDeg = null
    }

    init {
        holder.addCallback(this)
        keepScreenOn = true
    }

    // ------------------------------------------------------------ surface

    override fun surfaceCreated(holder: SurfaceHolder) {
        surfaceActive = true
        ConiPainterJNI.nativeOnSurfaceCreated(holder.surface)
        val w = if (width > 0) width else holder.surfaceFrame.width()
        val h = if (height > 0) height else holder.surfaceFrame.height()
        if (w > 0 && h > 0) ConiPainterJNI.nativeOnSurfaceChanged(w, h)
        startFrames()
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, w: Int, h: Int) {
        if (w > 0 && h > 0) ConiPainterJNI.nativeOnSurfaceChanged(w, h)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surfaceActive = false
        stopFrames()
        abortGesture()
        ConiPainterJNI.nativeOnSurfaceDestroyed()
    }

    override fun onDetachedFromWindow() {
        surfaceActive = false
        stopFrames()
        abortGesture()
        super.onDetachedFromWindow()
    }

    private fun abortGesture() {
        handler.removeCallbacks(pendingFlush)
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(clearRotationCapsule)
        resetAnim?.let { handler.removeCallbacks(it) }
        animatingReset = false
        pendingBuffer.clear()
        if (mode == Mode.DRAWING) {
            ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, System.currentTimeMillis())
        }
        if (mode == Mode.LOUPE) ui.hideLoupe()
        mode = Mode.NONE
        pinchActive = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
    }

    // ------------------------------------------------------------ vsync pump

    private fun startFrames() {
        if (framesRunning || !surfaceActive) return
        framesRunning = true
        choreographer.postFrameCallback(this)
    }

    private fun stopFrames() {
        if (!framesRunning) return
        framesRunning = false
        choreographer.removeFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (!framesRunning) return
        ConiPainterJNI.nativeOnVsync(frameTimeNanos)
        choreographer.postFrameCallback(this)
    }

    // ------------------------------------------------------------ touch

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> onDown(event)
            MotionEvent.ACTION_POINTER_DOWN -> onPointerDown(event)
            MotionEvent.ACTION_MOVE -> onMove(event)
            MotionEvent.ACTION_POINTER_UP -> onPointerUp(event)
            MotionEvent.ACTION_UP -> onUp(event)
            MotionEvent.ACTION_CANCEL -> onCancel(event)
            else -> return false
        }
        return true
    }

    private fun isStylusPointer(event: MotionEvent, index: Int): Boolean {
        val tool = event.getToolType(index)
        return tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER
    }

    private fun pressureOf(event: MotionEvent, index: Int): Float {
        if (!isStylusPointer(event, index)) return 1f
        return event.getPressure(index).coerceIn(0f, 1f)
    }

    private fun onDown(event: MotionEvent) {
        handler.removeCallbacks(pendingFlush)
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(clearRotationCapsule)
        resetAnim?.let { handler.removeCallbacks(it) }
        animatingReset = false
        pendingBuffer.clear()
        pinchActive = false
        gestureStartTime = event.eventTime
        maxPointers = event.pointerCount
        moveAccum = 0f
        pinchMoved = 0f
        pinchStartDist = 0f
        val index = event.actionIndex
        activePointerId = event.getPointerId(index)
        val x = event.getX(index)
        val y = event.getY(index)
        lastTouchX = x
        lastTouchY = y

        if (ui.eyedropperMode) {
            // Toolbar eyedropper mode: slide to sample, lift to confirm.
            mode = Mode.LOUPE
            loupeFromToolbar = true
            ui.loupeColor = controller.state.colorArgb
            updateLoupe(x, y, force = true)
            return
        }
        if (isStylusPointer(event, index)) {
            // Stylus has priority and zero disambiguation delay.
            mode = Mode.DRAWING
            activeIsStylus = true
            ConiPainterJNI.nativeOnTouchEvent(
                ACTION_DOWN, x, y, pressureOf(event, index), event.eventTime
            )
        } else {
            mode = Mode.PENDING
            activeIsStylus = false
            pendingBuffer.add(Sample(x, y, 1f, event.eventTime))
            handler.postDelayed(pendingFlush, DISAMBIGUATION_MS)
            handler.postDelayed(longPressRunnable, LONG_PRESS_MS)
        }
    }

    private fun onPointerDown(event: MotionEvent) {
        maxPointers = max(maxPointers, event.pointerCount)
        handler.removeCallbacks(longPressRunnable)
        when (mode) {
            Mode.PENDING -> {
                // Second finger arrived inside the 25 ms window: discard all
                // buffered samples and switch to pinch/pan/rotate. Zero stray marks.
                handler.removeCallbacks(pendingFlush)
                pendingBuffer.clear()
                mode = Mode.PINCH
                pinchId1 = event.getPointerId(0)
                pinchId2 = event.getPointerId(1)
                anchorPinch(event, resetFromState = true, recordStart = true)
            }
            Mode.PINCH -> {
                // Third finger for three-finger tap: keep tracking the first two.
                reanchorPinch(event)
            }
            Mode.LOUPE -> {
                // Additional finger during eyedropper: ignore.
            }
            Mode.DRAWING, Mode.IGNORE, Mode.NONE -> {
                // Palm / extra finger during a locked stroke or while waiting
                // for all pointers to lift: ignored.
            }
        }
    }

    private fun onMove(event: MotionEvent) {
        when (mode) {
            Mode.PENDING -> {
                val index = event.findPointerIndex(activePointerId)
                if (index < 0) return
                trackStationary(event.getX(index), event.getY(index))
                appendHistory(event, index, pendingBuffer)
            }
            Mode.DRAWING -> {
                val index = event.findPointerIndex(activePointerId)
                if (index < 0) return
                trackStationary(event.getX(index), event.getY(index))
                sendHistory(event, index)
            }
            Mode.PINCH -> updatePinch(event)
            Mode.LOUPE -> {
                val index = event.findPointerIndex(activePointerId)
                if (index < 0) return
                lastTouchX = event.getX(index)
                lastTouchY = event.getY(index)
                updateLoupe(lastTouchX, lastTouchY, force = false)
            }
            Mode.IGNORE, Mode.NONE -> Unit
        }
    }

    /** Cancels the 400 ms long-press eyedropper once the finger drifts 8dp. */
    private fun trackStationary(x: Float, y: Float) {
        moveAccum += hypot(x - lastTouchX, y - lastTouchY)
        lastTouchX = x
        lastTouchY = y
        if (moveAccum > longPressSlop) handler.removeCallbacks(longPressRunnable)
    }

    private fun onPointerUp(event: MotionEvent) {
        val liftedId = event.getPointerId(event.actionIndex)
        when (mode) {
            Mode.DRAWING -> {
                if (liftedId == activePointerId) {
                    val index = event.actionIndex
                    ConiPainterJNI.nativeOnTouchEvent(
                        ACTION_UP, event.getX(index), event.getY(index),
                        pressureOf(event, index), event.eventTime
                    )
                    mode = if (event.pointerCount - 1 > 0) Mode.IGNORE else Mode.NONE
                    activePointerId = MotionEvent.INVALID_POINTER_ID
                }
            }
            Mode.PINCH -> {
                if (event.pointerCount - 1 < 2) {
                    mode = Mode.IGNORE
                } else {
                    reanchorPinch(event)
                }
            }
            Mode.PENDING -> {
                // Should have entered PINCH on ACTION_POINTER_DOWN; stay safe.
                handler.removeCallbacks(pendingFlush)
                pendingBuffer.clear()
                mode = Mode.PINCH
                pinchId1 = event.getPointerId(if (event.actionIndex == 0) 1 else 0)
                val other = findFirstIndexExcept(event, event.actionIndex)
                pinchId2 = if (other >= 0) event.getPointerId(other) else MotionEvent.INVALID_POINTER_ID
                anchorPinch(event, resetFromState = true, recordStart = true)
            }
            Mode.LOUPE -> {
                val index = event.actionIndex
                updateLoupe(event.getX(index), event.getY(index), force = true)
            }
            else -> Unit
        }
    }

    private fun onUp(event: MotionEvent) {
        val index = event.actionIndex
        when (mode) {
            Mode.PENDING -> {
                // Quick tap shorter than the disambiguation window: emit it.
                handler.removeCallbacks(pendingFlush)
                handler.removeCallbacks(longPressRunnable)
                flushPendingFinger()
                if (mode == Mode.DRAWING) {
                    ConiPainterJNI.nativeOnTouchEvent(
                        ACTION_UP, event.getX(index), event.getY(index), 1f, event.eventTime
                    )
                }
                mode = Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
            Mode.DRAWING -> {
                val idx = event.findPointerIndex(activePointerId)
                if (idx >= 0) {
                    ConiPainterJNI.nativeOnTouchEvent(
                        ACTION_UP, event.getX(idx), event.getY(idx),
                        pressureOf(event, idx), event.eventTime
                    )
                }
                mode = Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
            Mode.LOUPE -> {
                val tx = event.getX(index)
                val ty = event.getY(index)
                updateLoupe(tx, ty, force = true)
                val color = if (ui.loupeOutside) 0 else ui.loupeColor
                ui.confirmPick(color)
                mode = if (event.pointerCount - 1 > 0) Mode.IGNORE else Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
                controller.refresh()
            }
            Mode.PINCH, Mode.IGNORE -> {
                if (pinchActive) {
                    finishPinch(event)
                    pinchActive = false
                    controller.refresh()
                }
                mode = Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
                scheduleCapsuleHide()
            }
            Mode.NONE -> Unit
        }
    }

    private fun onCancel(event: MotionEvent) {
        handler.removeCallbacks(pendingFlush)
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(clearRotationCapsule)
        resetAnim?.let { handler.removeCallbacks(it) }
        animatingReset = false
        pendingBuffer.clear()
        if (mode == Mode.DRAWING) {
            ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, event.eventTime)
        }
        if (mode == Mode.LOUPE) {
            if (!loupeFromToolbar) ui.eyedropperMode = false
            ui.hideLoupe()
        }
        mode = Mode.NONE
        pinchActive = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
        scheduleCapsuleHide()
    }

    // ------------------------------------------------------------ single-pointer stroke helpers

    private fun appendHistory(event: MotionEvent, index: Int, out: MutableList<Sample>) {
        for (h in 0 until event.historySize) {
            out.add(
                Sample(
                    event.getHistoricalX(index, h),
                    event.getHistoricalY(index, h),
                    if (isStylusPointer(event, index)) event.getHistoricalPressure(index, h).coerceIn(0f, 1f) else 1f,
                    event.getHistoricalEventTime(h)
                )
            )
        }
        out.add(Sample(event.getX(index), event.getY(index), pressureOf(event, index), event.eventTime))
    }

    private fun sendHistory(event: MotionEvent, index: Int) {
        val stylus = activeIsStylus && isStylusPointer(event, index)
        for (h in 0 until event.historySize) {
            val p = if (stylus) event.getHistoricalPressure(index, h).coerceIn(0f, 1f) else 1f
            ConiPainterJNI.nativeOnTouchEvent(
                ACTION_MOVE,
                event.getHistoricalX(index, h),
                event.getHistoricalY(index, h),
                p,
                event.getHistoricalEventTime(h)
            )
        }
        val p = if (stylus) event.getPressure(index).coerceIn(0f, 1f) else 1f
        ConiPainterJNI.nativeOnTouchEvent(
            ACTION_MOVE, event.getX(index), event.getY(index), p, event.eventTime
        )
    }

    private fun flushPendingFinger() {
        if (mode != Mode.PENDING) return
        mode = Mode.DRAWING
        activeIsStylus = false
        for (i in pendingBuffer.indices) {
            val s = pendingBuffer[i]
            ConiPainterJNI.nativeOnTouchEvent(
                if (i == 0) ACTION_DOWN else ACTION_MOVE, s.x, s.y, s.pressure, s.timeMs
            )
        }
        pendingBuffer.clear()
    }

    // ------------------------------------------------------------ magnifier eyedropper

    private fun updateLoupe(x: Float, y: Float, force: Boolean) {
        val now = SystemClock.uptimeMillis()
        if (!force && now - lastLoupeSampleTime < 16L) {
            ui.loupeX = x
            ui.loupeY = y
            return
        }
        lastLoupeSampleTime = now
        val color = try {
            controller.sampleColorAtScreen(x, y)
        } catch (_: Throwable) {
            0
        }
        ui.showLoupe(x, y, color)
    }

    // ------------------------------------------------------------ two-finger pinch / rotate / pan

    private fun dist(event: MotionEvent, i1: Int, i2: Int): Float =
        hypot(event.getX(i2) - event.getX(i1), event.getY(i2) - event.getY(i1))

    private fun angleOf(event: MotionEvent, i1: Int, i2: Int): Float =
        atan2(
            (event.getY(i2) - event.getY(i1)).toDouble(),
            (event.getX(i2) - event.getX(i1)).toDouble()
        ).toFloat()

    private fun anchorPinch(event: MotionEvent, resetFromState: Boolean, recordStart: Boolean) {
        val i1 = event.findPointerIndex(pinchId1)
        val i2 = event.findPointerIndex(pinchId2)
        if (i1 < 0 || i2 < 0) return
        pinchPrevX = (event.getX(i1) + event.getX(i2)) * 0.5f
        pinchPrevY = (event.getY(i1) + event.getY(i2)) * 0.5f
        pinchPrevDist = dist(event, i1, i2)
        pinchPrevAngle = angleOf(event, i1, i2)
        if (resetFromState) {
            val st = controller.state
            vpZoom = st.zoom
            vpPanX = st.panX
            vpPanY = st.panY
            vpRotation = Math.toRadians(st.rotationDeg.toDouble()).toFloat()
            snapTarget = -1
        }
        if (recordStart) {
            pinchActive = true
            pinchStartTime = event.eventTime
            pinchStartDist = pinchPrevDist
            pinchMoved = 0f
        }
    }

    private fun reanchorPinch(event: MotionEvent) {
        var i1 = event.findPointerIndex(pinchId1)
        var i2 = event.findPointerIndex(pinchId2)
        if (i1 < 0 || i2 < 0) {
            val a = 0
            val b = if (event.pointerCount > 1) 1 else -1
            if (b < 0) {
                mode = Mode.IGNORE
                return
            }
            pinchId1 = event.getPointerId(a)
            pinchId2 = event.getPointerId(b)
            i1 = a
            i2 = b
        }
        pinchPrevX = (event.getX(i1) + event.getX(i2)) * 0.5f
        pinchPrevY = (event.getY(i1) + event.getY(i2)) * 0.5f
        pinchPrevDist = dist(event, i1, i2)
        pinchPrevAngle = angleOf(event, i1, i2)
    }

    private fun findFirstIndexExcept(event: MotionEvent, exceptIndex: Int): Int {
        for (i in 0 until event.pointerCount) {
            if (i != exceptIndex) return i
        }
        return -1
    }

    private fun screenToCanvas(
        sx: Float, sy: Float,
        vpW: Float, vpH: Float, cw: Float, ch: Float,
        fit: Float, zoom: Float, rot: Float, panX: Float, panY: Float
    ): Pair<Float, Float> {
        val eff = fit * zoom
        if (eff <= 1e-6f) return Pair(cw * 0.5f, ch * 0.5f)
        val ox = sx - vpW * 0.5f - panX
        val oy = sy - vpH * 0.5f - panY
        val c = cos(-rot.toDouble()).toFloat()
        val s = sin(-rot.toDouble()).toFloat()
        val rx = ox * c - oy * s
        val ry = ox * s + oy * c
        return Pair(rx / eff + cw * 0.5f, ry / eff + ch * 0.5f)
    }

    private fun rotatedHalfExtent(cw: Float, ch: Float, eff: Float, rot: Float): Pair<Float, Float> {
        val w = cw * eff
        val h = ch * eff
        val cs = abs(cos(rot.toDouble()).toFloat())
        val sn = abs(sin(rot.toDouble()).toFloat())
        return Pair((w * cs + h * sn) * 0.5f, (w * sn + h * cs) * 0.5f)
    }

    private fun normalizeDeg(deg: Float): Float {
        val d = deg % 360f
        return if (d < 0f) d + 360f else d
    }

    private fun snapTargetOf(deg: Float): Int {
        val targets = floatArrayOf(0f, 90f, 180f, 270f, 360f)
        for (i in targets.indices) {
            if (abs(deg - targets[i]) <= SNAP_THRESHOLD_DEG) {
                return if (i == 4) 0 else i
            }
        }
        return -1
    }

    private fun updatePinch(event: MotionEvent) {
        val i1 = event.findPointerIndex(pinchId1)
        val i2 = event.findPointerIndex(pinchId2)
        if (i1 < 0 || i2 < 0) return
        val x1 = event.getX(i1)
        val y1 = event.getY(i1)
        val x2 = event.getX(i2)
        val y2 = event.getY(i2)
        val midX = (x1 + x2) * 0.5f
        val midY = (y1 + y2) * 0.5f
        val d = hypot(x2 - x1, y2 - y1)
        if (d < 1f || pinchPrevDist < 1f) {
            pinchPrevX = midX
            pinchPrevY = midY
            pinchPrevDist = d
            pinchPrevAngle = angleOf(event, i1, i2)
            return
        }
        val angle = angleOf(event, i1, i2)
        var dAngle = angle - pinchPrevAngle
        if (dAngle > PI.toFloat()) dAngle -= (2.0 * PI).toFloat()
        if (dAngle < -PI.toFloat()) dAngle += (2.0 * PI).toFloat()

        val st = controller.state
        val vpW = if (st.viewW > 0f) st.viewW else width.toFloat().coerceAtLeast(1f)
        val vpH = if (st.viewH > 0f) st.viewH else height.toFloat().coerceAtLeast(1f)
        val cw = st.canvasWidth.coerceAtLeast(1).toFloat()
        val ch = st.canvasHeight.coerceAtLeast(1).toFloat()
        val fit = min(vpW, vpH) * FIT_FILL / max(cw, ch)

        // Canvas point that was under the previous midpoint (old transform).
        val anchor = screenToCanvas(
            pinchPrevX, pinchPrevY, vpW, vpH, cw, ch, fit, vpZoom, vpRotation, vpPanX, vpPanY
        )
        val newZoom = (vpZoom * (d / pinchPrevDist)).coerceIn(MIN_ZOOM, MAX_ZOOM)
        val newRot = vpRotation + dAngle
        val newEff = fit * newZoom
        val dx = (anchor.first - cw * 0.5f) * newEff
        val dy = (anchor.second - ch * 0.5f) * newEff
        val c = cos(newRot.toDouble()).toFloat()
        val s = sin(newRot.toDouble()).toFloat()
        var nx = midX - vpW * 0.5f - (dx * c - dy * s)
        var ny = midY - vpH * 0.5f - (dx * s + dy * c)

        // Same visibility clamp as Viewport::clamp_pan in Rust (rotation aware).
        val (hw, hh) = rotatedHalfExtent(cw, ch, newEff, newRot)
        val limX = vpW * 0.5f + VISIBLE_SLACK * 2f * hw
        val limY = vpH * 0.5f + VISIBLE_SLACK * 2f * hh
        nx = nx.coerceIn(-limX, limX)
        ny = ny.coerceIn(-limY, limY)

        pinchMoved += hypot(midX - pinchPrevX, midY - pinchPrevY) + abs(d - pinchPrevDist)
        vpZoom = newZoom
        vpRotation = newRot
        vpPanX = nx
        vpPanY = ny
        ConiPainterJNI.nativeUpdateViewportFull(vpZoom, vpRotation, vpPanX, vpPanY)

        // Magnetic snap feedback: light haptic when entering a 90-degree zone.
        val deg = normalizeDeg(Math.toDegrees(newRot.toDouble()).toFloat())
        val target = snapTargetOf(deg)
        if (target != -1 && target != snapTarget) {
            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        }
        snapTarget = target
        ui.rotationOverlayDeg = deg
        handler.removeCallbacks(clearRotationCapsule)

        pinchPrevX = midX
        pinchPrevY = midY
        pinchPrevDist = d
        pinchPrevAngle = angle
    }

    private fun finishPinch(event: MotionEvent) {
        val duration = event.eventTime - pinchStartTime
        val ratio = if (pinchStartDist > 1f) pinchPrevDist / pinchStartDist else 1f
        val multiTap = pinchMoved < multiTapSlop
        val inwardFast = abs(ratio - 1f) > QUICK_PINCH_RATIO && ratio < 1f
        if (maxPointers == 2 && duration < MULTI_TAP_MS && multiTap && abs(ratio - 1f) < 0.08f) {
            if (controller.undo()) flashCapsule("已撤销")
        } else if (maxPointers >= 3 && duration < MULTI_TAP_MS && multiTap) {
            if (controller.redo()) flashCapsule("已重做")
        } else if (duration < QUICK_PINCH_MS && (inwardFast || abs(ratio - 1f) > QUICK_PINCH_RATIO)) {
            startResetAnimation()
        }
    }

    private fun flashCapsule(text: String) {
        ui.rotationOverlayDeg = null
        ui.gestureToast = text
        handler.postDelayed({
            if (ui.gestureToast == text) ui.gestureToast = null
        }, 700L)
    }

    private fun scheduleCapsuleHide() {
        handler.removeCallbacks(clearRotationCapsule)
        handler.postDelayed(clearRotationCapsule, 600L)
    }

    /** Quick Pinch: 200 ms ease-out animation back to rotation 0 / centered fit. */
    private fun startResetAnimation() {
        val startZoom = vpZoom
        val startPanX = vpPanX
        val startPanY = vpPanY
        var startRot = vpRotation
        if (startRot > PI.toFloat()) startRot -= (2.0 * PI).toFloat()
        if (startRot < -PI.toFloat()) startRot += (2.0 * PI).toFloat()
        val t0 = SystemClock.uptimeMillis()
        animatingReset = true
        resetAnim?.let { handler.removeCallbacks(it) }
        val runnable = object : Runnable {
            override fun run() {
                if (!animatingReset) return
                val t = ((SystemClock.uptimeMillis() - t0) / 200f).coerceIn(0f, 1f)
                val e = 1f - (1f - t) * (1f - t) * (1f - t)
                vpZoom = lerp(startZoom, 1f, e)
                vpRotation = lerp(startRot, 0f, e)
                vpPanX = lerp(startPanX, 0f, e)
                vpPanY = lerp(startPanY, 0f, e)
                ConiPainterJNI.nativeUpdateViewportFull(vpZoom, vpRotation, vpPanX, vpPanY)
                ui.rotationOverlayDeg = normalizeDeg(Math.toDegrees(vpRotation.toDouble()).toFloat())
                if (t < 1f) {
                    handler.postDelayed(this, 16L)
                } else {
                    animatingReset = false
                    vpZoom = 1f
                    vpRotation = 0f
                    vpPanX = 0f
                    vpPanY = 0f
                    ConiPainterJNI.nativeResetViewportFit()
                    controller.refresh()
                    scheduleCapsuleHide()
                }
            }
        }
        resetAnim = runnable
        handler.post(runnable)
    }

    private fun lerp(a: Float, b: Float, t: Float): Float = a + (b - a) * t
}