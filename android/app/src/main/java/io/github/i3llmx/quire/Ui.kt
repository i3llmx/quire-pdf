package io.github.i3llmx.quire

import android.app.Activity
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.*
import android.text.InputType
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.*
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import org.json.JSONArray
import kotlin.math.max
import kotlin.math.min

fun Context.dp(v: Int) = (v * resources.displayMetrics.density).toInt()
fun Context.col(id: Int) = ContextCompat.getColor(this, id)
fun Context.toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_LONG).show()
fun Context.fail(title: String, e: Throwable?) { MaterialAlertDialogBuilder(this).setTitle(title).setMessage(e?.message ?: "Something went wrong.").setPositiveButton("OK", null).show() }
/** Keep clear of the status bar, the navigation bar and the keyboard. */
fun View.padForBars() = ViewCompat.setOnApplyWindowInsetsListener(this) { v, i -> val b = i.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()); v.setPadding(b.left, b.top, b.right, b.bottom); WindowInsetsCompat.CONSUMED }

/** Icon over a short label, the size of a comfortable thumb target. */
fun Context.toolButton(icon: Int, label: String, act: () -> Unit) = LinearLayout(this).apply {
    orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER; minimumWidth = dp(62); setPadding(dp(6), dp(6), dp(6), dp(6))
    addView(ImageView(context).apply { setImageResource(icon) }, LinearLayout.LayoutParams(dp(24), dp(24)))
    addView(TextView(context).apply { text = label; textSize = 11.5f; gravity = Gravity.CENTER; maxLines = 1 })
    contentDescription = label; isClickable = true; isFocusable = true
    background = android.graphics.drawable.RippleDrawable(ColorStateList.valueOf(col(R.color.line)), null, android.graphics.drawable.GradientDrawable().apply { setColor(Color.WHITE); cornerRadius = dp(10).toFloat() })
    setOnClickListener { act() }
    mark(false)
}
fun LinearLayout.mark(on: Boolean) {
    val c = context.col(if (on) R.color.accent else R.color.ink)
    (getChildAt(0) as ImageView).imageTintList = ColorStateList.valueOf(c)
    (getChildAt(1) as TextView).setTextColor(c)
    isSelected = on
    foreground = if (on) android.graphics.drawable.GradientDrawable().apply { setColor(Color.argb(38, Color.red(c), Color.green(c), Color.blue(c))); cornerRadius = context.dp(10).toFloat() } else null
}

/** Ask for some text. `check` returns a reason it can't be accepted, or null. */
fun Activity.askText(title: String, hint: String, start: String = "", ok: String = "OK", lines: Int = 1, secret: Boolean = false, check: (String) -> String? = { null }, then: (String) -> Unit) {
    val e = EditText(this).apply {
        setText(start); this.hint = hint; setSelection(text.length)
        inputType = if (secret) InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD else if (lines > 1) InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES else InputType.TYPE_CLASS_TEXT
        if (lines > 1) { minLines = lines; maxLines = 10; gravity = Gravity.TOP }
    }
    val box = FrameLayout(this).apply { setPadding(dp(22), dp(8), dp(22), 0); addView(e) }
    val d = MaterialAlertDialogBuilder(this).setTitle(title).setView(box).setNegativeButton("Cancel", null).setPositiveButton(ok, null).create()
    d.window?.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE or android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
    d.show()
    d.getButton(android.app.AlertDialog.BUTTON_POSITIVE).setOnClickListener { val s = e.text.toString(); val why = check(s); if (why != null) e.error = why else { d.dismiss(); then(s) } }
    e.requestFocus()
}
fun Activity.confirm(title: String, body: String, go: String, then: () -> Unit) { MaterialAlertDialogBuilder(this).setTitle(title).setMessage(body).setNegativeButton("Cancel", null).setPositiveButton(go) { _, _ -> then() }.show() }

/** Somewhere to sign with a finger. */
class SignPad(context: Context) : View(context) {
    private val lines = ArrayList<MutableList<PointF>>()
    private val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = context.dp(3).toFloat(); strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND; color = Color.rgb(18, 32, 84) }
    val empty get() = lines.sumOf { it.size } < 6
    fun clear() { lines.clear(); invalidate() }
    override fun onTouchEvent(e: MotionEvent): Boolean {
        parent.requestDisallowInterceptTouchEvent(true)
        if (e.actionMasked == MotionEvent.ACTION_DOWN) lines.add(mutableListOf())
        for (i in 0 until e.historySize) lines.last().add(PointF(e.getHistoricalX(i), e.getHistoricalY(i)))
        lines.last().add(PointF(e.x, e.y)); invalidate()
        return true
    }
    override fun onDraw(c: Canvas) {
        c.drawColor(Color.WHITE)
        val g = Paint().apply { color = Color.LTGRAY; strokeWidth = 2f }
        c.drawLine(context.dp(20).toFloat(), height * 0.75f, width - context.dp(20f.toInt()).toFloat(), height * 0.75f, g)
        for (l in lines) { val path = Path(); l.forEachIndexed { i, q -> if (i == 0) path.moveTo(q.x, q.y) else path.lineTo(q.x, q.y) }; c.drawPath(path, p) }
    }
    /** Strokes scaled to 0..1 of their own bounds, with that shape's width / height. */
    fun result(): Pair<JSONArray, Float> {
        val all = lines.flatten()
        val b = RectF(all.minOf { it.x }, all.minOf { it.y }, all.maxOf { it.x }, all.maxOf { it.y })
        val (w, h) = max(b.width(), 1f) to max(b.height(), 1f)
        return JSONArray(lines.filter { it.size > 1 }.map { l -> JSONArray(l.map { JSONArray(listOf(((it.x - b.left) / w).toDouble(), ((it.y - b.top) / h).toDouble())) }) }) to w / h
    }
}
fun fitInside(ratio: Float, w: Float, h: Float): Pair<Float, Float> { val k = min(w / ratio, h); return k * ratio to k }
val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT
