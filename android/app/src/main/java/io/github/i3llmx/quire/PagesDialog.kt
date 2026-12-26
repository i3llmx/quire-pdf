package io.github.i3llmx.quire

import android.app.Dialog
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.ViewGroup
import android.widget.*
import androidx.recyclerview.widget.GridLayoutManager
import androidx.recyclerview.widget.ItemTouchHelper
import androidx.recyclerview.widget.RecyclerView
import org.json.JSONArray

/** Every page as a thumbnail: tap to select, hold and drag to reorder. */
class PagesDialog(private val a: DocActivity) : Dialog(a, com.google.android.material.R.style.Theme_Material3_DayNight_NoActionBar) {
    private val chosen = sortedSetOf<Int>()
    private val title = TextView(a).apply { textSize = 18f; setTextColor(a.col(R.color.ink)) }
    private var from = -1
    private var to = -1
    private inner class Cell(val box: LinearLayout, val img: ImageView, val num: TextView) : RecyclerView.ViewHolder(box) { var showing = -1 to -1 }
    private var rev = 0
    private val adapter = object : RecyclerView.Adapter<Cell>() {
        override fun getItemCount() = a.info?.pages ?: 0
        override fun onCreateViewHolder(p: ViewGroup, t: Int): Cell {
            val img = ImageView(a).apply { setBackgroundColor(Color.WHITE); scaleType = ImageView.ScaleType.FIT_CENTER }
            val num = TextView(a).apply { gravity = Gravity.CENTER; textSize = 13f; setPadding(0, a.dp(4), 0, 0) }
            val box = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER; setPadding(a.dp(8), a.dp(8), a.dp(8), a.dp(6)); addView(img, LinearLayout.LayoutParams(MATCH, a.dp(148))); addView(num); layoutParams = RecyclerView.LayoutParams(MATCH, WRAP) }
            return Cell(box, img, num)
        }
        override fun onBindViewHolder(c: Cell, i: Int) {
            val on = i in chosen
            c.num.text = "${i + 1}"; c.num.setTextColor(a.col(if (on) R.color.accent else R.color.dim))
            c.box.background = GradientDrawable().apply { cornerRadius = a.dp(10).toFloat(); setColor(if (on) a.col(R.color.soft) else Color.TRANSPARENT) }
            c.box.contentDescription = "Page ${i + 1}" + if (on) ", selected" else ""
            c.box.setOnClickListener { if (!chosen.add(i)) chosen.remove(i); notifyItemChanged(i); head() }
            if (c.showing == i to rev) return
            c.showing = i to rev
            c.img.setImageBitmap(null)
            val (w, h) = a.info!!.sizes[i]
            val k = a.dp(148) / h
            val (d, r) = a.doc!! to rev
            Engine.run({ if (c.showing != i to r) null else d.render(i, (w * k).toInt().coerceAtLeast(1), a.dp(148), 0, 0, (w * k).toInt().coerceAtLeast(1), a.dp(148), false) }) { b -> if (c.showing == i to r) b.getOrNull()?.let { c.img.setImageBitmap(it) } }
        }
    }
    private fun head() { title.text = if (chosen.isEmpty()) "Pages" else "${chosen.size} selected" }
    private fun fresh(keep: Collection<Int> = emptyList()) { rev++; chosen.clear(); chosen.addAll(keep); head(); adapter.notifyDataSetChanged() }
    private fun need(): List<Int>? { if (chosen.isEmpty()) { a.toast("Tap one or more pages first."); return null }; return chosen.toList() }

    init {
        val grid = RecyclerView(a).apply { layoutManager = GridLayoutManager(a, (a.resources.configuration.screenWidthDp / 125).coerceAtLeast(3)); adapter = this@PagesDialog.adapter; clipToPadding = false; setPadding(a.dp(8), 0, a.dp(8), a.dp(8)) }
        ItemTouchHelper(object : ItemTouchHelper.SimpleCallback(ItemTouchHelper.UP or ItemTouchHelper.DOWN or ItemTouchHelper.LEFT or ItemTouchHelper.RIGHT, 0) {
            override fun onMove(r: RecyclerView, x: RecyclerView.ViewHolder, y: RecyclerView.ViewHolder): Boolean { if (from < 0) from = x.bindingAdapterPosition; to = y.bindingAdapterPosition; adapter.notifyItemMoved(x.bindingAdapterPosition, to); return true }
            override fun onSwiped(x: RecyclerView.ViewHolder, d: Int) {}
            override fun clearView(r: RecyclerView, x: RecyclerView.ViewHolder) {
                super.clearView(r, x)
                val (f, t) = from to to
                from = -1; to = -1
                if (f >= 0 && t >= 0 && f != t) a.change("move", args("pages" to JSONArray(listOf(f)), "dest" to t)) { fresh() }
            }
        }).attachToRecyclerView(grid)
        fun act(icon: Int, label: String, f: () -> Unit) = a.toolButton(icon, label, f)
        val tools = LinearLayout(a).apply {
            gravity = Gravity.CENTER
            addView(act(R.drawable.i_rotate_cw, "Rotate") { need()?.let { p -> a.change("rotate", args("pages" to JSONArray(p), "turns" to 1)) { fresh(p) } } })
            addView(act(R.drawable.i_copy, "Duplicate") { need()?.let { p -> a.change("duplicate", args("pages" to JSONArray(p))) { fresh() } } })
            addView(act(R.drawable.i_file_plus, "Add") { val at = (chosen.maxOrNull() ?: (a.info!!.pages - 1)) + 1; a.addPages(at) { fresh() } })
            addView(act(R.drawable.i_file_text, "Extract") { need()?.let { p -> a.saveCopy(p.joinToString(",") { "${it + 1}" }, " pages.pdf", "application/pdf") } })
            addView(act(R.drawable.i_trash_2, "Delete") { need()?.let { p -> a.change("delete", args("pages" to JSONArray(p))) { fresh() } } })
        }
        setContentView(LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL; setBackgroundColor(a.col(R.color.bg)); padForBars()
            addView(LinearLayout(a).apply { gravity = Gravity.CENTER_VERTICAL; setPadding(a.dp(4), 0, a.dp(16), 0); addView(ImageButton(a).apply { setImageResource(R.drawable.i_x); setColorFilter(a.col(R.color.ink)); background = null; contentDescription = "Close"; setOnClickListener { dismiss() } }, LinearLayout.LayoutParams(a.dp(52), a.dp(56))); addView(title) })
            addView(grid, LinearLayout.LayoutParams(MATCH, 0, 1f))
            addView(tools, LinearLayout.LayoutParams(MATCH, WRAP))
        })
        window?.setLayout(MATCH, MATCH)
        window?.let { w -> w.statusBarColor = a.col(R.color.bg); w.navigationBarColor = a.col(R.color.bg); androidx.core.view.WindowCompat.getInsetsController(w, w.decorView).apply { isAppearanceLightStatusBars = a.resources.getBoolean(R.bool.light); isAppearanceLightNavigationBars = a.resources.getBoolean(R.bool.light) } }
        head()
    }
}
