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
import androidx.input.motionprediction.MotionEventPredictor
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

    private enum class Mode { NONE, PENDING, DRAWING, PINCH, IGNORE, LOUPE, PALM_PENDING, PAN }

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
        // --- v0.5 ---
        private const val SAMPLE_STRIDE = 7
        private const val STYLUS_COOLDOWN_MS = 350L
        private const val FOUR_FINGER_TAP_MS = 250L
        private const val LAYOUT_TMP_FLOATS = 6 * 64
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

    // --- v0.5 stylus pipeline state (FR-501/503/504/505) ---
    private var predictor: MotionEventPredictor? = null
    private var stylusDown = false
    private var stylusHovering = false
    private var stylusCooldownUntil = 0L
    private var activeIsEraserTip = false
    private var gestureInStylusActive = false
    private var fourthPointerDownTime = 0L
    private var sideButtonPressed = false
    private var sideButtonPrevTool = 0
    private var panLastX = 0f
    private var panLastY = 0f
    private val refreshStylusRunnable = Runnable { refreshStylusUi() }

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
        handler.removeCallbacks(refreshStylusRunnable)
        resetAnim?.let { handler.removeCallbacks(it) }
        animatingReset = false
        pendingBuffer.clear()
        if (mode == Mode.DRAWING) {
            if (activeIsStylus) {
                controller.sendStylusBatch(ACTION_CANCEL, FloatArray(0), 0, activeIsEraserTip)
            } else {
                ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, System.currentTimeMillis())
            }
        }
        if (mode == Mode.LOUPE) ui.hideLoupe()
        mode = Mode.NONE
        pinchActive = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
        stylusDown = false
        stylusHovering = false
        stylusCooldownUntil = 0L
        activeIsEraserTip = false
        updateSideButton(false)
        controller.sendHover(false, 0f, 0f, 0f, 0f)
        if (ui.stylusActive) ui.stylusActive = false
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

    // ------------------------------------------------------------ v0.5 stylus helpers

    private fun nowMs(): Long = SystemClock.uptimeMillis()

    private fun isStylusActive(): Boolean =
        stylusDown || stylusHovering || nowMs() < stylusCooldownUntil

    private fun refreshStylusUi() {
        val active = isStylusActive()
        if (ui.stylusActive != active) ui.stylusActive = active
        handler.removeCallbacks(refreshStylusRunnable)
        if (active && !stylusDown && !stylusHovering) {
            val remain = (stylusCooldownUntil - nowMs()).coerceAtLeast(0L)
            handler.postDelayed(refreshStylusRunnable, remain + 16L)
        }
    }

    private fun stylusTilt(event: MotionEvent, index: Int, historical: Int): Float {
        val v = try {
            if (historical >= 0) {
                event.getHistoricalAxisValue(MotionEvent.AXIS_TILT, index, historical)
            } else {
                event.getAxisValue(MotionEvent.AXIS_TILT, index)
            }
        } catch (_: Throwable) {
            0f
        }
        return if (v.isFinite()) v.coerceIn(0f, (PI / 2.0).toFloat()) else 0f
    }

    private fun stylusOrientation(event: MotionEvent, index: Int, historical: Int): Float {
        val v = try {
            if (historical >= 0) {
                event.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, index, historical)
            } else {
                event.getAxisValue(MotionEvent.AXIS_ORIENTATION, index)
            }
        } catch (_: Throwable) {
            0f
        }
        return if (v.isFinite()) v.coerceIn(-PI.toFloat(), PI.toFloat()) else 0f
    }

    private fun stylusButtonDown(event: MotionEvent): Boolean {
        val mask = MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_STYLUS_SECONDARY
        return (event.buttonState and mask) != 0
    }

    /** FR-503: configurable side button mapping (temp eraser / eyedropper / undo / none). */
    private fun updateSideButton(pressed: Boolean) {
        if (pressed == sideButtonPressed) return
        sideButtonPressed = pressed
        val action = try {
            controller.state.sideButtonAction
        } catch (_: Throwable) {
            3
        }
        when (action) {
            1 -> {
                if (pressed) {
                    sideButtonPrevTool = controller.state.tool
                    if (sideButtonPrevTool != 2) controller.setTool(2)
                } else if (controller.state.tool == 2) {
                    controller.setTool(sideButtonPrevTool)
                }
            }
            2 -> if (pressed) controller.undo()
            else -> Unit
        }
    }

    private fun isEraserTipFor(event: MotionEvent, index: Int): Boolean {
        if (event.getToolType(index) == MotionEvent.TOOL_TYPE_ERASER) return true
        val action = try {
            controller.state.sideButtonAction
        } catch (_: Throwable) {
            3
        }
        return action == 0 && stylusButtonDown(event)
    }

    private fun resetPredictor() {
        predictor = try {
            MotionEventPredictor.newInstance(this)
        } catch (_: Throwable) {
            null
        }
    }

    private fun recordPredictor(event: MotionEvent) {
        val p = predictor ?: return
        try {
            p.record(event)
        } catch (_: Throwable) {
            predictor = null
        }
    }

    private fun putSample(
        out: FloatArray,
        slot: Int,
        x: Float,
        y: Float,
        pressure: Float,
        tilt: Float,
        orientation: Float,
        predicted: Boolean,
        timestampMs: Long
    ) {
        val b = slot * SAMPLE_STRIDE
        out[b] = x
        out[b + 1] = y
        out[b + 2] = pressure
        out[b + 3] = tilt
        out[b + 4] = orientation
        out[b + 5] = if (predicted) 1f else 0f
        out[b + 6] = timestampMs.toFloat()
    }

    /** Appends one forward-predicted sample (FR-501) at the end of the packed batch. */
    private fun appendPredictedSample(
        event: MotionEvent,
        index: Int,
        out: FloatArray,
        slot: Int
    ): Boolean {
        val p = predictor ?: return false
        val predicted = try {
            p.predict()
        } catch (_: Throwable) {
            null
        } ?: return false
        if (predicted.pointerCount <= 0) return false
        var pi = predicted.findPointerIndex(event.getPointerId(index))
        if (pi < 0) pi = 0
        if (pi >= predicted.pointerCount) pi = predicted.pointerCount - 1
        val x = predicted.getX(pi)
        val y = predicted.getY(pi)
        if (!x.isFinite() || !y.isFinite()) return false
        val curX = event.getX(index)
        val curY = event.getY(index)
        if (hypot(x - curX, y - curY) < 0.02f) return false
        val rawPressure = predicted.getPressure(pi)
        val pressure = if (rawPressure.isFinite()) {
            rawPressure.coerceIn(0f, 1f)
        } else {
            pressureOf(event, index)
        }
        val curTilt = stylusTilt(event, index, -1)
        val curOrient = stylusOrientation(event, index, -1)
        val pt = try {
            predicted.getAxisValue(MotionEvent.AXIS_TILT, pi)
        } catch (_: Throwable) {
            0f
        }
        val po = try {
            predicted.getAxisValue(MotionEvent.AXIS_ORIENTATION, pi)
        } catch (_: Throwable) {
            0f
        }
        val tilt = if (pt.isFinite() && pt > 0.0001f) {
            pt.coerceIn(0f, (PI / 2.0).toFloat())
        } else {
            curTilt
        }
        val orient = if (po.isFinite() && abs(po) > 0.0001f) {
            po.coerceIn(-PI.toFloat(), PI.toFloat())
        } else {
            curOrient
        }
        if (slot * SAMPLE_STRIDE + SAMPLE_STRIDE > out.size) return false
        putSample(out, slot, x, y, pressure, tilt, orient, true, event.eventTime)
        return true
    }

    private fun startStylusDown(event: MotionEvent, index: Int) {
        handler.removeCallbacks(pendingFlush)
        handler.removeCallbacks(longPressRunnable)
        pendingBuffer.clear()
        pinchActive = false
        mode = Mode.DRAWING
        activeIsStylus = true
        activePointerId = event.getPointerId(index)
        stylusDown = true
        stylusHovering = false
        stylusCooldownUntil = 0L
        updateSideButton(stylusButtonDown(event))
        val x = event.getX(index)
        val y = event.getY(index)
        val tilt = stylusTilt(event, index, -1)
        val orient = stylusOrientation(event, index, -1)
        controller.sendHover(false, x, y, tilt, orient)
        val eraser = isEraserTipFor(event, index)
        activeIsEraserTip = eraser
        resetPredictor()
        recordPredictor(event)
        val out = FloatArray(SAMPLE_STRIDE)
        putSample(out, 0, x, y, pressureOf(event, index), tilt, orient, false, event.eventTime)
        controller.sendStylusBatch(ACTION_DOWN, out, 1, eraser)
        refreshStylusUi()
    }

    /** FR-501: full historical batch + current real sample + predicted sample. */
    private fun sendStylusMove(event: MotionEvent, index: Int) {
        val hist = event.historySize
        val maxSamples = hist + 2
        val out = FloatArray(maxSamples * SAMPLE_STRIDE)
        var count = 0
        for (h in 0 until hist) {
            val p = event.getHistoricalPressure(index, h).coerceIn(0f, 1f)
            putSample(
                out,
                count,
                event.getHistoricalX(index, h),
                event.getHistoricalY(index, h),
                p,
                stylusTilt(event, index, h),
                stylusOrientation(event, index, h),
                false,
                event.getHistoricalEventTime(h)
            )
            count++
        }
        val x = event.getX(index)
        val y = event.getY(index)
        putSample(
            out,
            count,
            x,
            y,
            pressureOf(event, index),
            stylusTilt(event, index, -1),
            stylusOrientation(event, index, -1),
            false,
            event.eventTime
        )
        count++
        recordPredictor(event)
        if (count < maxSamples && appendPredictedSample(event, index, out, count)) count++
        if (count > 0) {
            controller.sendStylusBatch(ACTION_MOVE, out, count, activeIsEraserTip)
        }
    }

    private fun endStylusSession() {
        stylusDown = false
        stylusHovering = false
        stylusCooldownUntil = SystemClock.uptimeMillis() + STYLUS_COOLDOWN_MS
        activeIsEraserTip = false
        updateSideButton(false)
        refreshStylusUi()
    }

    private fun sendStylusUp(event: MotionEvent, index: Int) {
        val x = event.getX(index)
        val y = event.getY(index)
        val out = FloatArray(SAMPLE_STRIDE)
        putSample(
            out,
            0,
            x,
            y,
            pressureOf(event, index),
            stylusTilt(event, index, -1),
            stylusOrientation(event, index, -1),
            false,
            event.eventTime
        )
        recordPredictor(event)
        controller.sendStylusBatch(ACTION_UP, out, 1, activeIsEraserTip)
        endStylusSession()
    }

    private fun sendStylusCancel() {
        controller.sendStylusBatch(ACTION_CANCEL, FloatArray(0), 0, activeIsEraserTip)
        endStylusSession()
    }

    // ------------------------------------------------------------ v0.5 keyboard Space + drag pan

    private fun startPanFor(event: MotionEvent, index: Int) {
        mode = Mode.PAN
        activePointerId = event.getPointerId(index)
        activeIsStylus = false
        val st = controller.state
        vpZoom = st.zoom
        vpRotation = Math.toRadians(st.rotationDeg.toDouble()).toFloat()
        vpPanX = st.panX
        vpPanY = st.panY
        panLastX = event.getX(index)
        panLastY = event.getY(index)
    }

    private fun updatePan(event: MotionEvent) {
        val index = event.findPointerIndex(activePointerId)
        if (index < 0) return
        val x = event.getX(index)
        val y = event.getY(index)
        val dx = x - panLastX
        val dy = y - panLastY
        if (dx == 0f && dy == 0f) return
        panLastX = x
        panLastY = y
        vpPanX += dx
        vpPanY += dy
        controller.updateViewportFull(vpZoom, vpRotation, vpPanX, vpPanY)
    }

    // ------------------------------------------------------------ touch

    override fun onHoverEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_HOVER_ENTER ||
            action == MotionEvent.ACTION_HOVER_MOVE ||
            action == MotionEvent.ACTION_HOVER_EXIT
        ) {
            if (event.pointerCount > 0) {
                val index = event.actionIndex.coerceIn(0, event.pointerCount - 1)
                if (isStylusPointer(event, index)) {
                    val x = event.getX(index)
                    val y = event.getY(index)
                    val tilt = stylusTilt(event, index, -1)
                    val orient = stylusOrientation(event, index, -1)
                    when (action) {
                        MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                            stylusHovering = true
                            stylusCooldownUntil = 0L
                            updateSideButton(stylusButtonDown(event))
                            controller.sendHover(true, x, y, tilt, orient)
                        }
                        MotionEvent.ACTION_HOVER_EXIT -> {
                            stylusHovering = false
                            stylusCooldownUntil = SystemClock.uptimeMillis() + STYLUS_COOLDOWN_MS
                            updateSideButton(false)
                            controller.sendHover(false, x, y, tilt, orient)
                        }
                    }
                    refreshStylusUi()
                    return true
                }
            }
        }
        return super.onHoverEvent(event)
    }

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
        fourthPointerDownTime = if (event.pointerCount >= 4) event.eventTime else 0L
        moveAccum = 0f
        pinchMoved = 0f
        pinchStartDist = 0f
        val index = event.actionIndex
        activePointerId = event.getPointerId(index)
        val x = event.getX(index)
        val y = event.getY(index)
        lastTouchX = x
        lastTouchY = y
        gestureInStylusActive = isStylusActive()

        if (ui.spaceHeld) {
            // FR-505 keyboard Space + drag pan.
            gestureInStylusActive = false
            startPanFor(event, index)
            return
        }
        if (isStylusPointer(event, index)) {
            if (ui.eyedropperMode) {
                mode = Mode.LOUPE
                loupeFromToolbar = true
                ui.loupeColor = controller.state.colorArgb
                updateLoupe(x, y, force = true)
                return
            }
            // Stylus has priority and zero disambiguation delay.
            startStylusDown(event, index)
            return
        }
        // FR-503 palm rejection state machine: stylus active / 350 ms cooldown.
        if (gestureInStylusActive) {
            val palmMode = try {
                controller.state.palmMode
            } catch (_: Throwable) {
                0
            }
            if (palmMode == 1) {
                mode = Mode.IGNORE
            } else {
                mode = Mode.PALM_PENDING
                activeIsStylus = false
            }
            return
        }
        if (ui.eyedropperMode) {
            // Toolbar eyedropper mode: slide to sample, lift to confirm.
            mode = Mode.LOUPE
            loupeFromToolbar = true
            ui.loupeColor = controller.state.colorArgb
            updateLoupe(x, y, force = true)
            return
        }
        mode = Mode.PENDING
        activeIsStylus = false
        pendingBuffer.add(Sample(x, y, 1f, event.eventTime))
        handler.postDelayed(pendingFlush, DISAMBIGUATION_MS)
        handler.postDelayed(longPressRunnable, LONG_PRESS_MS)
    }

    private fun onPointerDown(event: MotionEvent) {
        maxPointers = max(maxPointers, event.pointerCount)
        if (event.pointerCount >= 4 && fourthPointerDownTime == 0L) {
            fourthPointerDownTime = event.eventTime
        }
        handler.removeCallbacks(longPressRunnable)
        val newIndex = event.actionIndex.coerceIn(0, event.pointerCount - 1)
        if (isStylusPointer(event, newIndex) && mode != Mode.DRAWING && mode != Mode.LOUPE) {
            // Stylus priority: cancel any in-flight finger gesture (without
            // emitting stray taps/undo) and start a stylus stroke immediately.
            handler.removeCallbacks(pendingFlush)
            pendingBuffer.clear()
            pinchActive = false
            startStylusDown(event, newIndex)
            return
        }
        when (mode) {
            Mode.PENDING -> {
                // Second finger arrived inside the 25 ms window: discard all
                // buffered samples and switch to pinch/pan/rotate. Zero stray marks.
                handler.removeCallbacks(pendingFlush)
                pendingBuffer.clear()
                mode = Mode.PINCH
                gestureInStylusActive = false
                pinchId1 = event.getPointerId(0)
                pinchId2 = event.getPointerId(1)
                anchorPinch(event, resetFromState = true, recordStart = true)
            }
            Mode.PALM_PENDING -> {
                // FR-503 smart mode: two fingers during active stylus are
                // allowed to pinch/rotate or two-finger-tap undo.
                if (event.pointerCount >= 2) {
                    pinchId1 = event.getPointerId(0)
                    pinchId2 = event.getPointerId(1)
                    mode = Mode.PINCH
                    anchorPinch(event, resetFromState = true, recordStart = true)
                }
            }
            Mode.PAN -> {
                if (event.pointerCount >= 2) {
                    pinchId1 = event.getPointerId(0)
                    pinchId2 = event.getPointerId(1)
                    mode = Mode.PINCH
                    anchorPinch(event, resetFromState = true, recordStart = true)
                }
            }
            Mode.PINCH -> {
                // Third finger for three-finger tap: keep tracking the first two.
                if (!gestureInStylusActive) reanchorPinch(event)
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
            Mode.PAN -> updatePan(event)
            Mode.LOUPE -> {
                val index = event.findPointerIndex(activePointerId)
                if (index < 0) return
                lastTouchX = event.getX(index)
                lastTouchY = event.getY(index)
                updateLoupe(lastTouchX, lastTouchY, force = false)
            }
            Mode.PALM_PENDING, Mode.IGNORE, Mode.NONE -> Unit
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
                    val index = event.actionIndex.coerceIn(0, event.pointerCount - 1)
                    if (activeIsStylus) {
                        sendStylusUp(event, index)
                    } else {
                        ConiPainterJNI.nativeOnTouchEvent(
                            ACTION_UP, event.getX(index), event.getY(index),
                            pressureOf(event, index), event.eventTime
                        )
                    }
                    mode = if (event.pointerCount - 1 > 0) Mode.IGNORE else Mode.NONE
                    activePointerId = MotionEvent.INVALID_POINTER_ID
                }
            }
            Mode.PAN -> {
                if (liftedId == activePointerId) {
                    mode = if (event.pointerCount - 1 > 0) Mode.IGNORE else Mode.NONE
                    activePointerId = MotionEvent.INVALID_POINTER_ID
                }
            }
            Mode.PALM_PENDING -> {
                mode = if (event.pointerCount - 1 > 0) Mode.IGNORE else Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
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
                if (activeIsStylus) {
                    sendStylusUp(event, if (idx >= 0) idx else index)
                } else if (idx >= 0) {
                    ConiPainterJNI.nativeOnTouchEvent(
                        ACTION_UP, event.getX(idx), event.getY(idx),
                        pressureOf(event, idx), event.eventTime
                    )
                }
                mode = Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
            Mode.PAN -> {
                controller.refresh()
                mode = Mode.NONE
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
            Mode.PALM_PENDING -> {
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
            if (activeIsStylus) {
                sendStylusCancel()
            } else {
                ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, event.eventTime)
            }
        }
        if (mode == Mode.LOUPE) {
            if (!loupeFromToolbar) ui.eyedropperMode = false
            ui.hideLoupe()
        }
        updateSideButton(false)
        mode = Mode.NONE
        pinchActive = false
        gestureInStylusActive = false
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
        if (activeIsStylus) {
            sendStylusMove(event, index)
            return
        }
        for (h in 0 until event.historySize) {
            ConiPainterJNI.nativeOnTouchEvent(
                ACTION_MOVE,
                event.getHistoricalX(index, h),
                event.getHistoricalY(index, h),
                1f,
                event.getHistoricalEventTime(h)
            )
        }
        ConiPainterJNI.nativeOnTouchEvent(
            ACTION_MOVE, event.getX(index), event.getY(index), 1f, event.eventTime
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
        if (gestureInStylusActive) {
            // FR-503: during active stylus only two-finger pinch/rotate and
            // two-finger tap undo are allowed; all other finger gestures are
            // swallowed as palm input.
            if (maxPointers == 2 && duration < MULTI_TAP_MS && multiTap && abs(ratio - 1f) < 0.08f) {
                if (controller.undo()) flashCapsule("已撤销")
            }
            return
        }
        val fourthDuration = if (fourthPointerDownTime > 0L) {
            event.eventTime - fourthPointerDownTime
        } else {
            duration
        }
        if (!ui.compact && maxPointers >= 4 && fourthDuration in 0..FOUR_FINGER_TAP_MS && multiTap) {
            // FR-505 four-finger tap toggles pure-canvas fullscreen (tablet only).
            ui.toggleFullscreen()
            flashCapsule(if (ui.fullscreen) "全屏模式" else "退出全屏")
        } else if (maxPointers == 2 && duration < MULTI_TAP_MS && multiTap && abs(ratio - 1f) < 0.08f) {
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