package io.github.i3llmx.quire

import android.content.Context
import android.graphics.*
import android.util.LruCache
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.widget.OverScroller
import androidx.core.content.ContextCompat
import kotlin.math.*

/** Scrolling, zooming pages with whatever is being selected, drawn or placed on top. Positions handed out are page points. */
class PageView(context: Context) : View(context) {
    enum class Tool { READ, HIGHLIGHT, DRAW, NOTE, TEXT, SIGN, EDIT, REDACT }
    interface Host {
        fun tapped(page: Int, x: Float, y: Float)
        fun longPressed(page: Int, x: Float, y: Float)
        fun selecting(page: Int, x: Float, y: Float, x2: Float, y2: Float, done: Boolean)
        fun drew(page: Int, points: List<PointF>)
        fun marked(page: Int, area: RectF)
        fun movedPick(page: Int, area: RectF)
        fun pageChanged(page: Int)
    }
    class Overlay(val page: Int, val rects: List<RectF>, val color: Int)
    private class Sharp(val bmp: Bitmap, val scale: Float, val rev: Int, val at: Rect)
    private class Base(val bmp: Bitmap, val rev: Int, val night: Boolean)

    lateinit var host: Host
    var doc: Doc? = null
    var tool = Tool.READ
    var night = false; set(v) { field = v; rev++; invalidate() }
    var inkColor = Color.rgb(214, 48, 49)
    var inkWidth = 2.5f
    var selection: Overlay? = null; set(v) { field = v; invalidate() }
    var hits: List<Overlay> = emptyList(); set(v) { field = v; invalidate() }
    var current: Overlay? = null; set(v) { field = v; invalidate() }
    val redactions = mutableListOf<Pair<Int, RectF>>()
    var picked: Pair<Int, RectF>? = null; set(v) { field = v; invalidate() }
    var pickSizable = false
    var page = 0; private set

    private var sizes: List<Pair<Float, Float>> = emptyList()
    private var tops = FloatArray(0)
    private var widest = 1f
    private var total = 1f
    private var rev = 0
    private var zoom = 1f
    private var sx = 0f
    private var sy = 0f
    private val gap = 8f // points between pages
    private val dp = resources.displayMetrics.density
    private val fit get() = width / (widest + 2 * gap)
    /** Screen pixels per point. */
    val scale get() = fit * zoom
    private val base = object : LruCache<Int, Base>((Runtime.getRuntime().maxMemory() / 4 / 1024).toInt().coerceAtMost(400_000)) { override fun sizeOf(k: Int, v: Base) = v.bmp.byteCount / 1024 }
    private val sharp = HashMap<Int, Sharp>()
    private val asked = HashSet<Any>()
    private val wet = ArrayList<Triple<Int, List<PointF>, Int>>() // strokes waiting for the page to be redrawn; third is the revision they belong to
    private var line: MutableList<PointF>? = null
    private var start = PointF()
    private var startPage = 0
    private var rubber: RectF? = null
    private var dragPick = 0 // 1 moving, 2 resizing
    private var pickFrom = RectF()
    private var multi = false
    private val scroller = OverScroller(context)
    private val paint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    private val accent = ContextCompat.getColor(context, R.color.accent)
    private val canvasColor = ContextCompat.getColor(context, R.color.canvas)

    fun show(i: Info) {
        rev++
        if (i.sizes != sizes) { base.evictAll(); sharp.clear() }
        sizes = i.sizes
        widest = sizes.maxOf { it.first }
        tops = FloatArray(sizes.size)
        var y = gap
        sizes.forEachIndexed { n, s -> tops[n] = y; y += s.second + gap }
        total = y
        asked.clear()
        page = page.coerceIn(0, sizes.size - 1)
        clamp(); invalidate()
    }
    fun goTo(p: Int, y: Float? = null) {
        if (sizes.isEmpty()) return
        scroller.forceFinished(true)
        val n = p.coerceIn(0, sizes.size - 1)
        sy = if (y == null) tops[n] * scale - 6 * dp else (tops[n] + y) * scale - height * 0.35f
        clamp(); settled(); invalidate()
    }
    private fun clamp() {
        if (sizes.isEmpty() || width == 0) return
        sx = sx.coerceIn(0f, max(0f, (widest + 2 * gap) * scale - width))
        sy = sy.coerceIn(0f, max(0f, total * scale - height))
        val mid = (sy + height / 3f) / scale
        val p = tops.indexOfLast { it <= mid }.coerceAtLeast(0)
        if (p != page) { page = p; host.pageChanged(p) }
    }
    private fun left(p: Int) = (widest + 2 * gap - sizes[p].first) / 2 * scale - sx + max(0f, (width - (widest + 2 * gap) * scale) / 2)
    private fun rectOf(p: Int) = RectF(left(p), tops[p] * scale - sy, left(p) + sizes[p].first * scale, (tops[p] + sizes[p].second) * scale - sy)
    private fun visible(): IntRange {
        if (sizes.isEmpty()) return IntRange.EMPTY
        val a = tops.indexOfLast { it * scale - sy <= 0 }.coerceAtLeast(0)
        var b = a
        while (b + 1 < sizes.size && tops[b + 1] * scale - sy < height) b++
        return a..b
    }
    private fun locate(x: Float, y: Float, only: Int? = null): Triple<Int, Float, Float>? {
        if (sizes.isEmpty()) return null
        val p = only ?: tops.indexOfLast { it * scale - sy <= y }.coerceAtLeast(0)
        val r = rectOf(p)
        return Triple(p, ((x - r.left) / scale).coerceIn(0f, sizes[p].first), ((y - r.top) / scale).coerceIn(0f, sizes[p].second))
    }
    /** Where a page rectangle is on screen, for placing bars and menus. */
    fun onScreen(p: Int, r: RectF): RectF { val o = rectOf(p); return RectF(o.left + r.left * scale, o.top + r.top * scale, o.left + r.right * scale, o.top + r.bottom * scale) }

    // ---- rendering ----
    private fun askBase(p: Int) {
        val d = doc ?: return
        if (width == 0 || base.get(p)?.let { it.rev == rev && it.night == night } == true || !asked.add(p to rev)) return
        val (w, h) = sizes[p]
        val k = min(fit, 2400f / max(w, h))
        val (pw, ph, r, n) = listOf((w * k).roundToInt().coerceAtLeast(1), (h * k).roundToInt().coerceAtLeast(1), rev, if (night) 1 else 0)
        Engine.run({ if (stale(p, r)) null else d.render(p, pw, ph, 0, 0, pw, ph, n == 1) }) { res ->
            asked.remove(p to r)
            res.getOrNull()?.let { base.put(p, Base(it, r, n == 1)); wet.removeAll { s -> s.first == p && s.third <= r } }
            invalidate()
        }
    }
    @Volatile private var near = 0..0
    private fun stale(p: Int, r: Int) = r != rev || p !in near
    private val sharpen = Runnable {
        val d = doc ?: return@Runnable
        for (p in visible()) {
            val r = rectOf(p)
            if (zoom < 1.05f && sizes[p].first * fit <= 2400) { sharp.remove(p); continue }
            val s = scale
            val v = Rect(max(0f, -r.left).toInt(), max(0f, -r.top).toInt(), min(r.width(), width - r.left).toInt(), min(r.height(), height - r.top).toInt())
            if (v.width() < 1 || v.height() < 1) continue
            val cur = sharp[p]
            if (cur != null && cur.scale == s && cur.rev == rev && cur.at.contains(v)) continue
            val (fw, fh, rv, n) = listOf(r.width().roundToInt(), r.height().roundToInt(), rev, if (night) 1 else 0)
            Engine.run({ if (rv != rev || s != scale) null else d.render(p, fw, fh, v.left, v.top, v.width(), v.height(), n == 1) }) { res -> res.getOrNull()?.let { sharp[p] = Sharp(it, s, rv, v); invalidate() } }
        }
        sharp.keys.retainAll(visible().toSet())
    }
    private fun settled() { removeCallbacks(sharpen); postDelayed(sharpen, 110) }

    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) { if (ow != w) { rev++; asked.clear(); sharp.clear() }; if (ow > 0 && sizes.isNotEmpty()) sy *= w.toFloat() / ow; clamp(); settled() }
    override fun onDraw(c: Canvas) {
        c.drawColor(canvasColor)
        if (sizes.isEmpty() || width == 0) return
        val v = visible()
        near = (v.first - 2)..(v.last + 2)
        for (p in v) {
            val r = rectOf(p)
            paint.color = if (night) Color.rgb(22, 22, 22) else Color.WHITE
            c.drawRect(r, paint)
            base.get(p)?.let { c.drawBitmap(it.bmp, null, r, paint) }
            sharp[p]?.let { val f = scale / it.scale; c.drawBitmap(it.bmp, null, RectF(r.left + it.at.left * f, r.top + it.at.top * f, r.left + it.at.right * f, r.top + it.at.bottom * f), paint) }
            askBase(p)
        }
        for (p in listOf(v.last + 1, v.first - 1)) if (p in sizes.indices) askBase(p)
        fun fill(o: Overlay) { if (o.page in v) for (q in o.rects) { paint.color = o.color; c.drawRect(onScreen(o.page, q), paint) } }
        hits.forEach(::fill); current?.let(::fill); selection?.let(::fill)
        val st = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 2 * dp; color = accent }
        selection?.takeIf { it.page in v && it.rects.isNotEmpty() && tool == Tool.READ }?.let {
            paint.color = accent
            val (a, b) = handles(it)
            c.drawCircle(a.x, a.y, 9 * dp, paint); c.drawCircle(b.x, b.y, 9 * dp, paint)
        }
        for ((p, r) in redactions) if (p in v) { paint.color = Color.argb(120, 20, 20, 20); val q = onScreen(p, r); c.drawRect(q, paint); st.color = Color.rgb(200, 40, 30); c.drawRect(q, st); st.color = accent }
        rubber?.let { paint.color = Color.argb(70, 20, 20, 20); val q = onScreen(startPage, it); c.drawRect(q, paint); c.drawRect(q, st) }
        picked?.takeIf { it.first in v }?.let { (p, r) -> val q = onScreen(p, r); c.drawRect(q, st); if (pickSizable) { paint.color = accent; c.drawCircle(q.right, q.bottom, 9 * dp, paint) } }
        val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND; color = inkColor; strokeWidth = inkWidth * scale }
        fun stroke(p: Int, l: List<PointF>) { val o = rectOf(p); val path = Path(); l.forEachIndexed { i, q -> if (i == 0) path.moveTo(o.left + q.x * scale, o.top + q.y * scale) else path.lineTo(o.left + q.x * scale, o.top + q.y * scale) }; c.drawPath(path, ink) }
        wet.forEach { if (it.first in v) stroke(it.first, it.second) }
        line?.let { stroke(startPage, it) }
        // Slim position bar
        val len = total * scale
        if (len > height) { paint.color = Color.argb(110, 90, 102, 105); val h = max(36 * dp, height * height / len); val y = sy / (len - height) * (height - h); c.drawRoundRect(width - 5 * dp, y, width - 2 * dp, y + h, 2 * dp, 2 * dp, paint) }
    }
    private fun handles(o: Overlay): Pair<PointF, PointF> { val a = onScreen(o.page, o.rects.first()); val b = onScreen(o.page, o.rects.last()); return PointF(a.left, a.bottom + 7 * dp) to PointF(b.right, b.bottom + 7 * dp) }
    private var grab = 0 // selection handle being dragged: 1 start, 2 end

    // ---- touch ----
    private val pinch = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScale(d: ScaleGestureDetector): Boolean {
            val old = scale
            zoom = (zoom * d.scaleFactor).coerceIn(0.5f, 12f)
            val f = scale / old
            sx = (sx + d.focusX) * f - d.focusX; sy = (sy + d.focusY) * f - d.focusY
            clamp(); settled(); invalidate()
            return true
        }
        override fun onScaleEnd(d: ScaleGestureDetector) { if (zoom < 1f) { zoom = 1f; clamp(); settled(); invalidate() } }
    }).apply { isQuickScaleEnabled = false }
    private var downTool = Tool.READ // a tool can finish and switch back before a tap is confirmed
    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean { downTool = tool; scroller.forceFinished(true); return true }
        override fun onSingleTapConfirmed(e: MotionEvent): Boolean { if (downTool == Tool.READ || downTool == Tool.EDIT) tap(e); return true }
        override fun onSingleTapUp(e: MotionEvent): Boolean { if (downTool != Tool.READ && downTool != Tool.EDIT) tap(e); return true }
        override fun onLongPress(e: MotionEvent) { if (tool == Tool.READ && !multi) locate(e.x, e.y)?.let { (p, x, y) -> performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS); host.longPressed(p, x, y) } }
        override fun onScroll(a: MotionEvent?, b: MotionEvent, dx: Float, dy: Float): Boolean { if (grab != 0 || dragPick != 0 || (busy() && !multi)) return false; sx += dx; sy += dy; clamp(); settled(); invalidate(); return true }
        override fun onFling(a: MotionEvent?, b: MotionEvent, vx: Float, vy: Float): Boolean {
            if (busy() || multi || grab != 0 || dragPick != 0) return false
            scroller.fling(sx.toInt(), sy.toInt(), if (zoom > 1.02f) -vx.toInt() else 0, -vy.toInt(), 0, max(0f, (widest + 2 * gap) * scale - width).toInt(), 0, max(0f, total * scale - height).toInt())
            postInvalidateOnAnimation(); return true
        }
        override fun onDoubleTap(e: MotionEvent): Boolean {
            if (tool != Tool.READ) return false
            val old = scale
            zoom = if (zoom > 1.4f) 1f else 2.2f
            val f = scale / old
            sx = (sx + e.x) * f - e.x; sy = (sy + e.y) * f - e.y
            clamp(); settled(); invalidate(); return true
        }
    })
    private fun tap(e: MotionEvent) { performClick(); locate(e.x, e.y)?.let { (p, x, y) -> host.tapped(p, x, y) } }
    override fun performClick(): Boolean { super.performClick(); return true }
    /** Tools where one finger works on the page and two fingers scroll. */
    private fun busy() = tool == Tool.HIGHLIGHT || tool == Tool.DRAW || tool == Tool.REDACT
    override fun computeScroll() { if (scroller.computeScrollOffset()) { sx = scroller.currX.toFloat(); sy = scroller.currY.toFloat(); clamp(); settled(); postInvalidateOnAnimation() } }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (sizes.isEmpty()) return false
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            multi = false; grab = 0; dragPick = 0
            val s = selection
            if (tool == Tool.READ && s != null && s.rects.isNotEmpty()) { val (a, b) = handles(s); val r = 26 * dp; if (hypot(e.x - b.x, e.y - b.y) < r) grab = 2 else if (hypot(e.x - a.x, e.y - a.y) < r) grab = 1 }
            picked?.let { (p, r) -> val q = onScreen(p, r); if (pickSizable && hypot(e.x - q.right, e.y - q.bottom) < 28 * dp) dragPick = 2 else if (q.contains(e.x, e.y)) dragPick = 1; pickFrom = RectF(r); startPage = p; start = PointF(e.x, e.y) }
            if (dragPick == 0) locate(e.x, e.y)?.let { (p, x, y) -> startPage = p; start = PointF(x, y); if (tool == Tool.DRAW) line = mutableListOf(PointF(x, y)) }
            parent?.requestDisallowInterceptTouchEvent(true)
        }
        if (e.pointerCount > 1 && !multi) { multi = true; line = null; rubber = null; if (tool == Tool.HIGHLIGHT) selection = null; invalidate() }
        pinch.onTouchEvent(e)
        gestures.onTouchEvent(e)
        if (multi) return true
        val up = e.actionMasked == MotionEvent.ACTION_UP
        if (e.actionMasked == MotionEvent.ACTION_CANCEL) { line = null; rubber = null; grab = 0; dragPick = 0; invalidate(); return true }
        if (e.actionMasked != MotionEvent.ACTION_MOVE && !up) return true
        when {
            grab != 0 -> { val s = selection ?: return true; val (a, b) = s.rects.first() to s.rects.last(); locate(e.x, e.y - 16 * dp, s.page)?.let { (p, x, y) -> if (grab == 2) host.selecting(p, a.left + 0.5f, a.centerY(), x, y, up) else host.selecting(p, x, y, b.right - 0.5f, b.centerY(), up) } }
            dragPick != 0 -> {
                val (dx, dy) = (e.x - start.x) / scale to (e.y - start.y) / scale
                val r = RectF(pickFrom)
                if (dragPick == 1) r.offset(dx, dy) else { val k = max((r.width() + dx) / r.width(), 24 / r.width()); r.right = r.left + r.width() * k; r.bottom = r.top + pickFrom.height() * k }
                picked = startPage to r
                if (up && hypot(e.x - start.x, e.y - start.y) > 6 * dp) host.movedPick(startPage, r)
            }
            tool == Tool.DRAW -> {
                line?.let { l ->
                    for (i in 0 until e.historySize) locate(e.getHistoricalX(i), e.getHistoricalY(i), startPage)?.let { l.add(PointF(it.second, it.third)) }
                    locate(e.x, e.y, startPage)?.let { l.add(PointF(it.second, it.third)) }
                    if (up) { line = null; if (l.size > 2) { wet.add(Triple(startPage, l, rev + 1)); host.drew(startPage, l) } }
                    invalidate()
                }
            }
            tool == Tool.HIGHLIGHT -> locate(e.x, e.y, startPage)?.let { (p, x, y) -> if (up || hypot(x - start.x, y - start.y) > 3) host.selecting(p, start.x, start.y, x, y, up) }
            tool == Tool.REDACT -> locate(e.x, e.y, startPage)?.let { (_, x, y) ->
                val r = RectF(min(start.x, x), min(start.y, y), max(start.x, x), max(start.y, y))
                rubber = r
                if (up) { rubber = null; if (r.width() > 4 && r.height() > 4) host.marked(startPage, r) }
                invalidate()
            }
        }
        if (up) { grab = 0; dragPick = 0 }
        return true
    }
    fun forgetWet() { wet.clear(); invalidate() }
}
