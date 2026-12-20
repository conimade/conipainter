package com.conipainter.app.ui

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import com.conipainter.app.engine.ConiPainterJNI
import com.conipainter.app.engine.EngineController
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * SurfaceView that owns the raw render surface and translates MotionEvents
 * into engine commands:
 *  - 25 ms single/two-finger disambiguation window (see spec 2.3)
 *  - MotionEvent history sampling for smooth strokes
 *  - real stylus pressure (finger strokes use pressure 1.0)
 *  - two-finger pinch zoom / pan with no stray marks
 *  - palm rejection: extra pointers are ignored while a single stroke is locked
 */
class PainterSurfaceView(
    context: Context,
    private val controller: EngineController
) : SurfaceView(context), SurfaceHolder.Callback, Choreographer.FrameCallback {

    private enum class Mode { NONE, PENDING, DRAWING, PINCH, IGNORE }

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
    }

    private val handler = Handler(Looper.getMainLooper())
    private val choreographer = Choreographer.getInstance()

    private var surfaceActive = false
    private var framesRunning = false

    private var mode = Mode.NONE
    private var activePointerId = MotionEvent.INVALID_POINTER_ID
    private var activeIsStylus = false
    private val pendingBuffer = ArrayList<Sample>(16)

    // Pinch gesture state.
    private var pinchId1 = MotionEvent.INVALID_POINTER_ID
    private var pinchId2 = MotionEvent.INVALID_POINTER_ID
    private var pinchPrevX = 0f
    private var pinchPrevY = 0f
    private var pinchPrevDist = 0f
    private var vpZoom = 1f
    private var vpPanX = 0f
    private var vpPanY = 0f

    private val pendingFlush = Runnable {
        if (mode == Mode.PENDING) flushPendingFinger()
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
        pendingBuffer.clear()
        if (mode == Mode.DRAWING) {
            ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, System.currentTimeMillis())
        }
        mode = Mode.NONE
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
        pendingBuffer.clear()
        val index = event.actionIndex
        activePointerId = event.getPointerId(index)
        val x = event.getX(index)
        val y = event.getY(index)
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
        }
    }

    private fun onPointerDown(event: MotionEvent) {
        when (mode) {
            Mode.PENDING -> {
                // Second finger arrived inside the 25 ms window: discard all
                // buffered samples and switch to pinch/pan. Zero stray marks.
                handler.removeCallbacks(pendingFlush)
                pendingBuffer.clear()
                mode = Mode.PINCH
                pinchId1 = event.getPointerId(0)
                pinchId2 = event.getPointerId(1)
                anchorPinch(event, resetFromState = true)
            }
            Mode.PINCH -> reanchorPinch(event)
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
                appendHistory(event, index, pendingBuffer)
            }
            Mode.DRAWING -> {
                val index = event.findPointerIndex(activePointerId)
                if (index < 0) return
                sendHistory(event, index)
            }
            Mode.PINCH -> updatePinch(event)
            Mode.IGNORE, Mode.NONE -> Unit
        }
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
                anchorPinch(event, resetFromState = true)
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
            Mode.PINCH -> {
                mode = Mode.NONE
                controller.refresh()
            }
            Mode.IGNORE -> {
                mode = Mode.NONE
                controller.refresh()
            }
            Mode.NONE -> Unit
        }
    }

    private fun onCancel(event: MotionEvent) {
        handler.removeCallbacks(pendingFlush)
        pendingBuffer.clear()
        if (mode == Mode.DRAWING) {
            ConiPainterJNI.nativeOnTouchEvent(ACTION_CANCEL, 0f, 0f, 0f, event.eventTime)
        }
        val wasGesture = mode == Mode.PINCH || mode == Mode.IGNORE
        mode = Mode.NONE
        activePointerId = MotionEvent.INVALID_POINTER_ID
        if (wasGesture) controller.refresh()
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

    // ------------------------------------------------------------ two-finger pinch / pan

    private fun dist(event: MotionEvent, i1: Int, i2: Int): Float =
        hypot(event.getX(i2) - event.getX(i1), event.getY(i2) - event.getY(i1))

    private fun anchorPinch(event: MotionEvent, resetFromState: Boolean) {
        val i1 = event.findPointerIndex(pinchId1)
        val i2 = event.findPointerIndex(pinchId2)
        if (i1 < 0 || i2 < 0) return
        pinchPrevX = (event.getX(i1) + event.getX(i2)) * 0.5f
        pinchPrevY = (event.getY(i1) + event.getY(i2)) * 0.5f
        pinchPrevDist = dist(event, i1, i2)
        if (resetFromState) {
            val st = controller.state
            vpZoom = st.zoom
            vpPanX = st.panX
            vpPanY = st.panY
        }
    }

    private fun reanchorPinch(event: MotionEvent) {
        // Keep the two currently-down pointers we already track if present;
        // otherwise pick the first two remaining pointers.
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
    }

    private fun findFirstIndexExcept(event: MotionEvent, exceptIndex: Int): Int {
        for (i in 0 until event.pointerCount) {
            if (i != exceptIndex) return i
        }
        return -1
    }

    private fun updatePinch(event: MotionEvent) {
        val i1 = event.findPointerIndex(pinchId1)
        val i2 = event.findPointerIndex(pinchId2)
        if (i1 < 0 || i2 < 0) return
        val midX = (event.getX(i1) + event.getX(i2)) * 0.5f
        val midY = (event.getY(i1) + event.getY(i2)) * 0.5f
        val d = dist(event, i1, i2)
        if (d < 1f || pinchPrevDist < 1f) {
            pinchPrevX = midX
            pinchPrevY = midY
            pinchPrevDist = d
            return
        }
        val st = controller.state
        val vpW = if (st.viewW > 0f) st.viewW else width.toFloat().coerceAtLeast(1f)
        val vpH = if (st.viewH > 0f) st.viewH else height.toFloat().coerceAtLeast(1f)
        val cw = st.canvasWidth.coerceAtLeast(1).toFloat()
        val ch = st.canvasHeight.coerceAtLeast(1).toFloat()
        val fit = min(vpW, vpH) * FIT_FILL / max(cw, ch)
        val eff0 = fit * vpZoom
        val newZoom = (vpZoom * (d / pinchPrevDist)).coerceIn(MIN_ZOOM, MAX_ZOOM)
        val eff1 = fit * newZoom
        if (eff0 > 1e-6f && eff1 > 1e-6f) {
            val ratio = eff1 / eff0
            val cx = vpW * 0.5f
            val cy = vpH * 0.5f
            var nx = midX - cx - ratio * (pinchPrevX - cx - vpPanX)
            var ny = midY - cy - ratio * (pinchPrevY - cy - vpPanY)
            // Same visibility clamp as Viewport::clamp_pan in Rust.
            val limX = cx + VISIBLE_SLACK * cw * eff1
            val limY = cy + VISIBLE_SLACK * ch * eff1
            nx = nx.coerceIn(-limX, limX)
            ny = ny.coerceIn(-limY, limY)
            vpZoom = newZoom
            vpPanX = nx
            vpPanY = ny
            ConiPainterJNI.nativeUpdateViewportTransform(vpZoom, vpPanX, vpPanY)
        }
        pinchPrevX = midX
        pinchPrevY = midY
        pinchPrevDist = d
    }
}
