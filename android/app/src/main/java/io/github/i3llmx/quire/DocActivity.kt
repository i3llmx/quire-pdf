package io.github.i3llmx.quire

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Color
import android.graphics.PointF
import android.graphics.RectF
import android.net.Uri
import android.os.*
import android.print.*
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.*
import androidx.activity.addCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.appcompat.widget.PopupMenu
import androidx.core.content.FileProvider
import com.google.android.material.button.MaterialButton
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import io.github.i3llmx.quire.PageView.Tool

@SuppressLint("SetTextI18n")
class DocActivity : AppCompatActivity(), PageView.Host {
    var doc: Doc? = null; private set
    var info: Info? = null; private set
    private var uri: Uri? = null
    private var name = "Document.pdf"
    private lateinit var view: PageView
    private lateinit var title: TextView
    private lateinit var badge: TextView
    private lateinit var bar: LinearLayout
    private lateinit var searchBar: LinearLayout
    private lateinit var searchBox: EditText
    private lateinit var searchCount: TextView
    private lateinit var busy: ProgressBar
    private lateinit var undo: ImageButton
    private lateinit var redo: ImageButton
    private lateinit var save: ImageButton
    private val tools = LinkedHashMap<Tool, LinearLayout>()
    private var sel: JSONObject? = null
    private var selPage = 0
    private var pick: JSONObject? = null
    private var pendingSave: (() -> ByteArray)? = null
    private var afterSave: (() -> Unit)? = null
    private var pendingAdd: Pair<Int, () -> Unit>? = null
    private var markColour = "#ffd147"
    private var searchRun = 0
    private val found = ArrayList<Pair<Int, List<RectF>>>()
    private var foundAt = -1
    private var stamp = 0L // identifies this session's recovery copy
    private var backedUp = ""

    private val create = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val u = r.data?.data; val make = pendingSave; val next = afterSave
        pendingSave = null; afterSave = null
        if (r.resultCode == Activity.RESULT_OK && u != null && make != null) { Files.keep(this, r.data!!, u); working(true); Engine.run({ Files.write(this, u, make()); u }) { x -> working(false); x.onSuccess { toast("Saved ${Files.name(this, u)}"); if (next != null) { uri = u; name = Files.name(this, u); saved(); next() } }.onFailure { fail("Couldn't save", it) } } }
    }
    private val adding = registerForActivityResult(ActivityResultContracts.OpenDocument()) { u ->
        val (at, then) = pendingAdd ?: return@registerForActivityResult
        pendingAdd = null
        if (u != null) { working(true); Engine.run({ Files.read(this, u) }) { r -> working(false); r.onSuccess { change("insert", args("at" to at), it, then) }.onFailure { fail("Couldn't add pages", it) } } }
    }
    private val photo = registerForActivityResult(ActivityResultContracts.GetContent()) { u -> if (u != null) Engine.run({ File(filesDir, "signature.img").writeBytes(Files.read(this, u)) }) { it.onSuccess { remember(args("image" to true, "ratio" to 3)) }.onFailure { e -> fail("Couldn't use that picture", e) } } }

    // ---- opening ----
    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        build()
        onBackPressedDispatcher.addCallback(this) { when { sel != null || pick != null -> clear(); searchBar.visibility == View.VISIBLE -> closeSearch(); view.tool != Tool.READ -> use(Tool.READ); else -> leave() } }
        stamp = b?.getLong("stamp") ?: System.currentTimeMillis()
        name = b?.getString("name") ?: name
        uri = b?.getString("uri")?.let(Uri::parse)
        Engine.kept.remove(stamp)?.let { d -> opened(d, b?.getBoolean("unsaved") == true); view.post { b?.getInt("page")?.let { view.goTo(it) } }; return }
        val left = File(Files.recovery(this), "$stamp-$name")
        // Android closed us in the background with unsaved work: carry on from the copy.
        if (b != null && left.exists()) return begin({ left.readBytes() }, "", unsaved = true)
        start(intent)
    }
    override fun onSaveInstanceState(o: Bundle) { super.onSaveInstanceState(o); o.putLong("stamp", stamp); o.putString("name", name); o.putString("uri", uri?.toString()); o.putBoolean("unsaved", recoveredUnsaved); o.putInt("page", view.page) }
    @Suppress("DEPRECATION")
    private fun start(i: Intent) {
        val rec = i.getStringExtra("recovery"); val imgs = i.getStringArrayExtra("images")
        val u = i.data ?: i.getParcelableExtra(Intent.EXTRA_STREAM)
        when {
            rec != null -> { val f = File(rec); name = f.name.substringAfter('-'); stamp = f.name.substringBefore('-').toLongOrNull() ?: stamp; begin({ f.readBytes() }, "", unsaved = true) }
            imgs != null -> { name = "Photos.pdf"; working(true); Engine.run({
                val v = imgs.map { Files.read(this, Uri.parse(it)) }
                val d = Doc.open(assets.open("blank.pdf").use { it.readBytes() }, "")
                v.forEachIndexed { n, x -> d.call("insert", args("at" to n), x) }
                d.call("delete", args("pages" to JSONArray(listOf(v.size)))); d
            }) { r -> working(false); r.onSuccess { opened(it) }.onFailure { gone(it) } } }
            u != null -> { uri = u; name = Files.name(this, u); begin({ Files.read(this, u) }, "") }
            else -> finish()
        }
        head()
    }
    private fun begin(read: () -> ByteArray, pw: String, unsaved: Boolean = false) {
        working(true)
        Engine.run({ val d = Doc.open(read(), pw); d }) { r ->
            working(false)
            r.onSuccess { opened(it, unsaved) }.onFailure { e ->
                if (e.message == "password") askText("This PDF is locked", "Password", ok = "Unlock", secret = true) { begin(read, it, unsaved) }.also { if (pw.isNotEmpty()) toast("That password didn't work.") } else gone(e)
            }
        }
    }
    private fun gone(e: Throwable) { MaterialAlertDialogBuilder(this).setTitle("Couldn't open $name").setMessage(e.message).setCancelable(false).setPositiveButton("OK") { _, _ -> finish() }.show() }
    private var recoveredUnsaved = false
    private fun opened(d: Doc, unsaved: Boolean = false) {
        if (isDestroyed) { Engine.run({ Native.close(d.id) }); return }
        doc = d; view.doc = d; recoveredUnsaved = unsaved
        Engine.run({ d.info() }) { r -> r.onSuccess { i -> got(i); val p = uri?.let { u -> Files.recent(this).find { it.first == u }?.third } ?: 0; if (p > 0) view.post { view.goTo(p) } }.onFailure { gone(it) } }
    }
    override fun onStop() {
        super.onStop()
        val d = doc ?: return; val i = info ?: return
        uri?.let { Files.visited(this, it, name, view.page) }
        val f = File(Files.recovery(this), "$stamp-$name")
        val state = "${i.undo}/${i.redo}/${i.pages}"
        if (dirty() && !isFinishing && backedUp != state) { backedUp = state; Engine.run({ f.writeBytes(d.export("pdf")) }) }
    }
    override fun onDestroy() {
        super.onDestroy()
        if (isChangingConfigurations) { doc?.let { Engine.kept[stamp] = it }; return }
        if (isFinishing) File(Files.recovery(this), "$stamp-$name").delete(); doc?.let { d -> Engine.run({ Native.close(d.id) }) }; doc = null
    }
    private fun dirty() = info?.modified == true || recoveredUnsaved || (uri == null && info != null)

    // ---- layout ----
    private fun icon(id: Int, label: String, act: (View) -> Unit) = ImageButton(this).apply { setImageResource(id); setColorFilter(col(R.color.ink)); contentDescription = label; tooltipText = label; background = android.graphics.drawable.RippleDrawable(android.content.res.ColorStateList.valueOf(col(R.color.line)), null, null); setOnClickListener { act(it) } }
    private fun build() {
        title = TextView(this).apply { textSize = 17f; setTextColor(col(R.color.ink)); maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.MIDDLE }
        undo = icon(R.drawable.i_undo_2, "Undo") { step("undo") }; redo = icon(R.drawable.i_redo_2, "Redo") { step("redo") }; save = icon(R.drawable.i_save, "Save") { saveNow() }
        val b48 = { LinearLayout.LayoutParams(dp(46), dp(56)) }
        val top = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(icon(R.drawable.i_arrow_left, "Back") { leave() }, b48()); addView(title, LinearLayout.LayoutParams(0, WRAP, 1f).apply { marginStart = dp(6) })
            for (v in listOf(undo, redo, save, icon(R.drawable.i_search, "Search") { openSearch() }, icon(R.drawable.i_ellipsis_vertical, "More") { menu(it) })) addView(v, b48())
        }
        searchBox = EditText(this).apply { hint = "Find in document"; maxLines = 1; inputType = android.text.InputType.TYPE_CLASS_TEXT; imeOptions = EditorInfo.IME_ACTION_SEARCH; setOnEditorActionListener { _, _, _ -> search(text.toString()); true } }
        searchCount = TextView(this).apply { textSize = 13f; setTextColor(col(R.color.dim)) }
        searchBar = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL; visibility = View.GONE; setPadding(dp(14), 0, 0, 0)
            addView(searchBox, LinearLayout.LayoutParams(0, WRAP, 1f)); addView(searchCount)
            addView(icon(R.drawable.i_chevron_up, "Previous match") { hop(-1) }, b48()); addView(icon(R.drawable.i_chevron_down, "Next match") { hop(1) }, b48()); addView(icon(R.drawable.i_x, "Close search") { closeSearch() }, b48())
        }
        view = PageView(this).apply { host = this@DocActivity; contentDescription = "Document pages" }
        badge = TextView(this).apply { textSize = 13f; setTextColor(Color.WHITE); setPadding(dp(12), dp(5), dp(12), dp(5)); background = android.graphics.drawable.GradientDrawable().apply { setColor(Color.argb(190, 27, 38, 40)); cornerRadius = dp(14).toFloat() }; setOnClickListener { askPage() } }
        busy = ProgressBar(this).apply { visibility = View.GONE }
        bar = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL; setPadding(dp(6), dp(2), dp(6), dp(2)); elevation = dp(6).toFloat(); background = android.graphics.drawable.GradientDrawable().apply { setColor(col(R.color.bg)); cornerRadius = dp(14).toFloat(); setStroke(1, col(R.color.line)) }; visibility = View.GONE }
        val mid = FrameLayout(this).apply {
            addView(view, FrameLayout.LayoutParams(MATCH, MATCH)); addView(badge, FrameLayout.LayoutParams(WRAP, WRAP, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply { topMargin = dp(10) })
            addView(busy, FrameLayout.LayoutParams(dp(48), dp(48), Gravity.CENTER))
            addView(HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; addView(bar) }, FrameLayout.LayoutParams(WRAP, WRAP, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply { bottomMargin = dp(12); marginStart = dp(8); marginEnd = dp(8) })
        }
        val row = LinearLayout(this).apply { setPadding(dp(6), 0, dp(6), 0) }
        for ((t, i, l) in listOf(Triple(Tool.READ, R.drawable.i_hand, "Read"), Triple(Tool.HIGHLIGHT, R.drawable.i_highlighter, "Highlight"), Triple(Tool.DRAW, R.drawable.i_pen_line, "Draw"), Triple(Tool.NOTE, R.drawable.i_sticky_note, "Note"), Triple(Tool.TEXT, R.drawable.i_type, "Add text"), Triple(Tool.SIGN, R.drawable.i_signature, "Sign"), Triple(Tool.EDIT, R.drawable.i_square_pen, "Edit"), Triple(Tool.REDACT, R.drawable.i_eye_off, "Redact"))) { val b = toolButton(i, l) { if (t == Tool.SIGN) signFirst() else use(t) }; tools[t] = b; row.addView(b) }
        row.addView(toolButton(R.drawable.i_layout_grid, "Pages") { if (doc != null) { clear(); PagesDialog(this).show() } })
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setBackgroundColor(col(R.color.bg)); padForBars()
            addView(top, LinearLayout.LayoutParams(MATCH, dp(56))); addView(searchBar, LinearLayout.LayoutParams(MATCH, dp(56)))
            addView(mid, LinearLayout.LayoutParams(MATCH, 0, 1f)); addView(HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; isFillViewport = true; addView(row) }, LinearLayout.LayoutParams(MATCH, WRAP))
        })
        use(Tool.READ); head()
    }
    private fun working(on: Boolean) { busy.visibility = if (on) View.VISIBLE else View.GONE }
    private fun head() {
        title.text = (if (dirty()) "• " else "") + name
        fun ImageButton.on(b: Boolean) { isEnabled = b; alpha = if (b) 1f else 0.35f }
        undo.on(info?.undo != null); redo.on(info?.redo != null); save.on(dirty())
        info?.undo?.let { undo.contentDescription = "Undo $it" }
        badge.text = info?.let { "${view.page + 1} / ${it.pages}" } ?: ""; badge.visibility = if (info == null) View.GONE else View.VISIBLE
    }
    private fun got(i: Info) { info = i; view.show(i); head(); if (searchBar.visibility == View.VISIBLE && searchBox.text.isNotEmpty()) search(searchBox.text.toString(), false) }
    override fun pageChanged(page: Int) = head()

    // ---- changes ----
    fun change(op: String, a: JSONObject, data: ByteArray? = null, then: () -> Unit = {}) {
        val d = doc ?: return
        a.put("author", android.provider.Settings.Global.getString(contentResolver, "device_name") ?: "")
        if (op !in setOf("ink", "mark")) working(true)
        Engine.run({ Info.of(d.call(op, a, data)) }) { r -> working(false); r.onSuccess { got(it); then() }.onFailure { view.forgetWet(); view.picked = null; toast(it.message ?: "That didn't work.") } }
    }
    private fun step(op: String) { clear(); val d = doc ?: return; Engine.run({ Info.of(d.call(op)) }) { r -> r.onSuccess { view.forgetWet(); got(it) }.onFailure { toast(it.message ?: "") } } }
    private fun use(t: Tool) {
        if (t != Tool.READ && t != Tool.EDIT && info?.can("Comment") == false || (t == Tool.EDIT || t == Tool.REDACT || t == Tool.TEXT) && info?.can("Edit") == false) { toast("The author has restricted changes to this document."); return }
        clear(); view.tool = t
        tools.forEach { (k, v) -> v.mark(k == t) }
        when (t) {
            Tool.HIGHLIGHT -> colours(listOf("#ffd147", "#8cd678", "#78beff", "#ff9ec7"), markColour) { markColour = it }
            Tool.DRAW -> colours(listOf("#d63031", "#1c5ac8", "#141414", "#1a8f4c", "#ffd147"), String.format("#%06x", view.inkColor and 0xffffff)) { view.inkColor = Color.parseColor(it) }.also { for ((w, l) in listOf(1.5f to "Thin", 2.5f to "Medium", 6f to "Thick")) action(l) { view.inkWidth = w } }
            Tool.NOTE -> hint("Tap where the note should go"); Tool.TEXT -> hint("Tap where the text should start"); Tool.SIGN -> hint("Tap where your signature should go")
            Tool.EDIT -> hint("Tap text or a picture to change it"); Tool.REDACT -> { hint("Drag over what must be removed"); redactBar() }
            else -> {}
        }
    }
    private fun clear() { sel = null; pick = null; view.selection = null; view.picked = null; view.redactions.clear(); hideBar(); view.invalidate() }
    private fun hideBar() { bar.removeAllViews(); bar.visibility = View.GONE }
    private fun action(label: String, icon: Int = 0, act: () -> Unit) { bar.visibility = View.VISIBLE; bar.addView(TextView(this).apply { text = label; textSize = 14.5f; setTextColor(col(R.color.ink)); gravity = Gravity.CENTER; minHeight = dp(44); setPadding(dp(12), 0, dp(12), 0); if (icon != 0) { setCompoundDrawablesRelativeWithIntrinsicBounds(icon, 0, 0, 0); compoundDrawablePadding = dp(6); compoundDrawableTintList = android.content.res.ColorStateList.valueOf(col(R.color.ink)) }; isClickable = true; isFocusable = true; background = android.graphics.drawable.RippleDrawable(android.content.res.ColorStateList.valueOf(col(R.color.line)), null, null); setOnClickListener { act() } }) }
    private fun hint(s: String) { bar.visibility = View.VISIBLE; bar.addView(TextView(this).apply { text = s; textSize = 14f; setTextColor(col(R.color.dim)); setPadding(dp(12), dp(10), dp(12), dp(10)) }) }
    private fun colours(all: List<String>, now: String, set: (String) -> Unit) {
        bar.visibility = View.VISIBLE
        val dots = ArrayList<View>()
        fun paint(on: String) = dots.forEachIndexed { i, v -> v.background = android.graphics.drawable.LayerDrawable(arrayOf(android.graphics.drawable.GradientDrawable().apply { shape = 1; setColor(if (all[i] == on) col(R.color.accent) else Color.TRANSPARENT) }, android.graphics.drawable.GradientDrawable().apply { shape = 1; setColor(Color.parseColor(all[i])); setStroke(dp(2), col(R.color.bg)) })).apply { setLayerInset(0, dp(5), dp(5), dp(5), dp(5)); setLayerInset(1, dp(8), dp(8), dp(8), dp(8)) } }
        for (c in all) View(this).apply { contentDescription = "Colour $c"; setOnClickListener { set(c); paint(c) } }.also { dots.add(it); bar.addView(it, LinearLayout.LayoutParams(dp(44), dp(44))) }
        paint(now)
    }

    // ---- touch on the page ----
    private fun rects(a: JSONArray) = List(a.length()) { rect(a.getJSONArray(it)) }
    private fun rect(q: JSONArray): RectF { val (x, y) = q.getDouble(0).toFloat() to q.getDouble(1).toFloat(); return RectF(x, y, x + q.getDouble(2).toFloat(), y + q.getDouble(3).toFloat()) }
    private fun box(r: RectF) = arrayOf<Pair<String, Any?>>("x" to r.left.toDouble(), "y" to r.top.toDouble(), "w" to r.width().toDouble(), "h" to r.height().toDouble())
    private fun at(p: Int, x: Float, y: Float) = args("page" to p, "x" to x.toDouble(), "y" to y.toDouble())

    override fun tapped(page: Int, x: Float, y: Float) {
        val d = doc ?: return
        when (view.tool) {
            Tool.NOTE -> askText("New note", "Write a note", ok = "Add", lines = 3, check = { if (it.isBlank()) "Write something first" else null }) { change("note", at(page, x, y).put("text", it).put("color", markColour)) }
            Tool.TEXT -> askText("Add text", "Text", ok = "Add", lines = 2, check = { if (it.isBlank()) "Write something first" else null }) { change("text", at(page, x, y).put("text", it).put("size", 14)) }
            Tool.SIGN -> sign(page, x, y)
            else -> {
                if (sel != null || pick != null) { clear(); if (view.tool == Tool.READ) return }
                Engine.run({ d.call("tap", at(page, x, y)) as JSONObject }) { r -> r.getOrNull()?.let { hit(page, it) } }
            }
        }
    }
    private fun hit(page: Int, o: JSONObject) {
        when (o.getString("type")) {
            "field" -> field(page, o)
            "page" -> view.goTo(o.getInt("page"))
            "link" -> { val u = o.getString("uri"); if (Regex("^(https?://|mailto:).+", RegexOption.IGNORE_CASE).matches(u)) confirm("Open this link?", u, "Open") { runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(u))) }.onFailure { toast("No app can open this link.") } } else toast("Blocked a link that isn't a web or mail address.") }
            "annot" -> {
                val kind = o.getString("kind")
                pick = o; selPage = page; view.pickSizable = kind in setOf("Stamp", "Text", "Ink", "Rect", "Oval"); view.picked = page to rect(o.getJSONArray("rect"))
                hideBar()
                if (kind == "Note" && o.getString("text").isNotEmpty()) hint(o.getString("text").take(140))
                if (kind != "Stamp") action(if (kind == "Text") "Edit" else "Note", R.drawable.i_type) { askText(if (kind == "Text") "Edit text" else "Note", "Text", o.getString("text"), "Save", 3) { t -> clear(); change("annot_text", args("page" to page, "idx" to o.getInt("idx"), "text" to t)) } }
                action("Delete", R.drawable.i_trash_2) { clear(); change("annot_delete", args("page" to page, "idx" to o.getInt("idx"))) }
            }
            "item" -> if (view.tool == Tool.EDIT) {
                hideBar(); pick = o; view.pickSizable = false; view.picked = page to rect(o.getJSONArray("rect"))
                if (o.getString("kind") == "text") action("Edit text", R.drawable.i_type) { val old = o.getString("text"); askText("Edit text", "Text", old, "Save", 4) { t -> clear(); if (t != old) change(if (t.isBlank()) "item_delete" else "block", args("page" to page, "idx" to o.optInt("idx"), "old" to old, "text" to t, "objs" to o.getJSONArray("objs"))) } }
                action("Delete", R.drawable.i_trash_2) { clear(); change("item_delete", args("page" to page, "objs" to o.getJSONArray("objs"))) }
            }
        }
    }
    override fun movedPick(page: Int, area: RectF) {
        val o = pick ?: return
        if (o.getString("type") != "annot") { view.picked = page to rect(o.getJSONArray("rect")); return }
        change("annot_move", args("page" to page, "idx" to o.getInt("idx"), *box(area))) { clear() }
    }
    private fun field(page: Int, o: JSONObject) {
        if (o.getBoolean("readonly")) { toast("This field is read-only."); return }
        fun put(v: String) = change("field", args("page" to page, "idx" to o.getInt("idx"), "value" to v))
        when (o.getString("kind")) {
            "Check", "Radio" -> put("")
            "Combo", "List" -> { val c = o.getJSONArray("options"); val v = Array(c.length()) { c.getString(it) }; MaterialAlertDialogBuilder(this).setTitle(o.getString("name")).setSingleChoiceItems(v, v.indexOf(o.getString("value"))) { d, i -> d.dismiss(); put(v[i]) }.show() }
            else -> askText(o.getString("name").ifBlank { "Fill in" }, "", o.getString("value"), "Done", if (o.getBoolean("multiline")) 3 else 1, o.getBoolean("password")) { put(it) }
        }
    }
    override fun longPressed(page: Int, x: Float, y: Float) = pickText(page, x, y, x, y, true, true)
    override fun selecting(page: Int, x: Float, y: Float, x2: Float, y2: Float, done: Boolean) = pickText(page, x, y, x2, y2, false, done)
    private var asking = false
    private fun pickText(page: Int, x: Float, y: Float, x2: Float, y2: Float, word: Boolean, done: Boolean) {
        val d = doc ?: return
        if (asking && !done) return // keep up with the finger rather than queueing every step
        asking = true
        val marking = view.tool == Tool.HIGHLIGHT
        Engine.run({ d.call("select", at(page, x, y).put("x2", x2.toDouble()).put("y2", y2.toDouble()).put("word", word)) as JSONObject }) { r ->
            asking = false
            val o = r.getOrNull() ?: return@run
            val q = rects(o.getJSONArray("rects"))
            val c = if (marking) Color.parseColor(markColour).let { Color.argb(120, Color.red(it), Color.green(it), Color.blue(it)) } else Color.argb(80, 11, 110, 120)
            view.selection = if (q.isEmpty()) null else PageView.Overlay(page, q, c)
            if (!done) return@run
            if (q.isEmpty()) { if (!marking) clear(); return@run }
            if (marking) { change("mark", args("page" to page, "kind" to "highlight", "from" to o.getInt("from"), "to" to o.getInt("to"), "color" to markColour, "text" to o.getString("text"))) { view.selection = null }; return@run }
            sel = o; selPage = page; hideBar()
            action("Copy", R.drawable.i_copy) { if (info?.can("Copy") == false) toast("The author doesn't allow copying from this document.") else { (getSystemService(CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("PDF", o.getString("text"))); if (Build.VERSION.SDK_INT < 33) toast("Copied"); clear() } }
            for ((k, l, i) in listOf(Triple("highlight", "Highlight", R.drawable.i_highlighter), Triple("underline", "Underline", R.drawable.i_underline), Triple("strike", "Strike", R.drawable.i_strikethrough))) action(l, i) { clear(); change("mark", args("page" to page, "kind" to k, "from" to o.getInt("from"), "to" to o.getInt("to"), "color" to if (k == "highlight") markColour else "#d63031", "text" to o.getString("text"))) }
        }
    }
    override fun drew(page: Int, points: List<PointF>) = change("ink", args("page" to page, "color" to String.format("#%06x", view.inkColor and 0xffffff), "width" to view.inkWidth.toDouble(), "strokes" to JSONArray(listOf(JSONArray(points.map { JSONArray(listOf(it.x.toDouble(), it.y.toDouble())) })))))
    override fun marked(page: Int, area: RectF) { view.redactions.add(page to area); view.invalidate(); redactBar() }
    private fun redactBar() {
        if (view.redactions.isEmpty()) return
        hideBar()
        action("Undo mark", R.drawable.i_undo_2) { view.redactions.removeAt(view.redactions.lastIndex); view.invalidate(); if (view.redactions.isEmpty()) { hideBar(); hint("Drag over what must be removed") } else redactBar() }
        action("Remove ${view.redactions.size} area${if (view.redactions.size == 1) "" else "s"}", R.drawable.i_eye_off) {
            confirm("Permanently remove marked content?", "The text and pictures under the marks are deleted from the file, not just covered. You can undo this until you close the document.", "Remove") {
                val a = JSONArray(view.redactions.map { (p, r) -> args("page" to p, *box(r)) })
                change("redact", args("areas" to a)) { use(Tool.READ); val n = info?.json?.optInt("flattened") ?: 0; toast(if (n > 0) "Content removed. $n page${if (n == 1) "" else "s"} became an image because some content couldn't be cut precisely." else "Content removed. Save to make it permanent.") }
            }
        }
    }

    // ---- signatures ----
    private fun prefs() = getSharedPreferences("quire", MODE_PRIVATE)
    private fun remember(o: JSONObject) { prefs().edit().putString("signature", o.toString()).apply(); use(Tool.SIGN); action("Change") { newSignature() } }
    private fun signFirst() { if (prefs().getString("signature", null) == null) newSignature() else { use(Tool.SIGN); if (view.tool == Tool.SIGN) action("Change") { newSignature() } } }
    private fun newSignature() {
        val pad = SignPad(this)
        val d = MaterialAlertDialogBuilder(this).setTitle("Your signature").setView(FrameLayout(this).apply { setPadding(dp(18), dp(12), dp(18), 0); addView(pad, FrameLayout.LayoutParams(MATCH, dp(190))) }).setPositiveButton("Use", null).setNegativeButton("Clear", null).setNeutralButton("Type or photo", null).show()
        d.getButton(-1).setOnClickListener { if (pad.empty) toast("Sign in the box first.") else { val (s, r) = pad.result(); d.dismiss(); remember(args("strokes" to s, "ratio" to r.toDouble())) } }
        d.getButton(-2).setOnClickListener { pad.clear() }
        d.getButton(-3).setOnClickListener { d.dismiss(); MaterialAlertDialogBuilder(this).setItems(arrayOf("Type my name", "Use a photo of my signature")) { _, i -> if (i == 0) askText("Type your name", "Name", ok = "Use", check = { if (it.isBlank()) "Enter your name" else null }) { remember(args("text" to it.trim(), "ratio" to 3.5)) } else photo.launch("image/*") }.show() }
    }
    private fun sign(page: Int, x: Float, y: Float) {
        val s = JSONObject(prefs().getString("signature", null) ?: return newSignature())
        val (w, h) = fitInside(s.getDouble("ratio").toFloat(), 170f, 70f)
        val a = args("page" to page, "x" to (x - w / 2).toDouble(), "y" to (y - h / 2).toDouble(), "w" to w.toDouble(), "h" to h.toDouble(), "color" to "#122054")
        s.opt("strokes")?.let { a.put("strokes", it) }; s.opt("text")?.let { a.put("text", it) }
        val img = if (s.optBoolean("image")) File(filesDir, "signature.img").takeIf { it.exists() }?.readBytes() else null
        change("sign", a, img) { use(Tool.READ); tapped(page, x, y) } // leave it picked, ready to move or resize
    }

    // ---- search ----
    private fun openSearch() { searchBar.visibility = View.VISIBLE; searchBox.requestFocus(); (getSystemService(INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager).showSoftInput(searchBox, 0) }
    private fun closeSearch() { searchRun++; searchBar.visibility = View.GONE; found.clear(); foundAt = -1; view.hits = emptyList(); view.current = null; searchCount.text = ""; hideKeys() }
    private fun hideKeys() = (getSystemService(INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager).hideSoftInputFromWindow(searchBox.windowToken, 0)
    private fun search(q: String, jump: Boolean = true) {
        val run = ++searchRun; val d = doc ?: return; val n = info?.pages ?: return
        found.clear(); foundAt = -1; view.hits = emptyList(); view.current = null
        if (q.isBlank()) { searchCount.text = ""; return }
        if (jump) hideKeys()
        val first = view.page
        fun page(p: Int) {
            if (run != searchRun || doc !== d) return
            if (p >= n) { searchCount.text = if (found.isEmpty()) "None" else "${foundAt + 1}/${found.size}"; if (jump && foundAt < 0 && found.isNotEmpty()) hop(1); return }
            Engine.run({ d.call("search", args("page" to p, "q" to q)) as JSONArray }) { r ->
                if (run != searchRun) return@run
                r.getOrNull()?.let { a -> for (i in 0 until a.length()) found.add(p to rects(a.getJSONObject(i).getJSONArray("rects"))); if (a.length() > 0) view.hits = found.map { PageView.Overlay(it.first, it.second, Color.argb(95, 255, 200, 30)) } }
                if (jump && foundAt < 0) found.indexOfFirst { it.first >= first }.takeIf { it >= 0 }?.let { foundAt = it - 1; hop(1) }
                searchCount.text = "${if (foundAt >= 0) "${foundAt + 1}/" else ""}${found.size}…"
                page(p + 1)
            }
        }
        page(0)
    }
    private fun hop(by: Int) {
        if (found.isEmpty()) return
        foundAt = (foundAt + by + found.size) % found.size
        val (p, r) = found[foundAt]
        view.current = PageView.Overlay(p, r, Color.argb(130, 255, 110, 20)); r.firstOrNull()?.let { view.goTo(p, it.top) }
        searchCount.text = "${foundAt + 1}/${found.size}"
    }

    // ---- saving and sharing ----
    private fun saved() { recoveredUnsaved = false; File(Files.recovery(this), "$stamp-$name").delete(); val d = doc ?: return; Engine.run({ Info.of(d.call("saved")) }) { r -> r.getOrNull()?.let { info = it }; head() } }
    private fun saveNow(then: () -> Unit = {}) {
        val d = doc ?: return; val u = uri
        val go = {
            if (u == null) saveAs(then) else {
                working(true)
                Engine.run({ val b = d.export("pdf"); Files.write(this, u, b) }) { r -> working(false); r.onSuccess { toast("Saved"); saved(); then() }.onFailure { toast("This file can't be changed where it is. Save a copy instead."); saveAs(then) } }
            }
        }
        if (info?.json?.optBoolean("signed") == true && info?.modified == true) confirm("This document is signed", "Saving your changes will invalidate its digital signature. To keep the signed original, use Save as instead.", "Save anyway") { go() } else go()
    }
    private fun saveAs(then: () -> Unit) { val d = doc ?: return; pendingSave = { d.export("pdf") }; afterSave = then; create.launch(new(name, "application/pdf")) }
    private fun new(n: String, type: String) = Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(type).putExtra(Intent.EXTRA_TITLE, n).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
    fun saveCopy(what: String, suffix: String, type: String) { val d = doc ?: return; pendingSave = { d.export(what) }; afterSave = null; create.launch(new(name.removeSuffix(".pdf") + suffix, type)) }
    fun addPages(at: Int, then: () -> Unit) { MaterialAlertDialogBuilder(this).setItems(arrayOf("Blank page", "Pages from a PDF or photo")) { _, i -> if (i == 0) change("blank", args("at" to at, "page" to (at - 1).coerceAtLeast(0)), null, then) else { pendingAdd = at to then; adding.launch(arrayOf("application/pdf", "image/*")) } }.show() }
    private fun leave() {
        if (!dirty()) return finish()
        MaterialAlertDialogBuilder(this).setTitle("Save your changes?").setMessage("$name has changes that haven't been saved.").setPositiveButton("Save") { _, _ -> saveNow { finish() } }.setNegativeButton("Don't save") { _, _ -> finish() }.setNeutralButton("Cancel", null).show()
    }
    private fun share() {
        val d = doc ?: return
        working(true)
        Engine.run({ val f = File(File(cacheDir, "shared").apply { deleteRecursively(); mkdirs() }, name.replace(Regex("[/\\\\:]"), "-")); f.writeBytes(d.export("pdf")); FileProvider.getUriForFile(this, "io.github.i3llmx.quire.files", f) }) { r ->
            working(false)
            r.onSuccess { startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("application/pdf").putExtra(Intent.EXTRA_STREAM, it).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION).apply { clipData = ClipData.newRawUri("", it) }, null)) }.onFailure { fail("Couldn't share", it) }
        }
    }
    private fun print() {
        val d = doc ?: return
        if (info?.can("Print") == false) { toast("The author doesn't allow this document to be printed."); return }
        val n = info!!.pages; val title = name
        (getSystemService(PRINT_SERVICE) as PrintManager).print(title, object : PrintDocumentAdapter() {
            override fun onLayout(o: PrintAttributes?, a: PrintAttributes?, c: CancellationSignal?, cb: LayoutResultCallback, x: Bundle?) = cb.onLayoutFinished(PrintDocumentInfo.Builder(title).setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT).setPageCount(n).build(), true)
            override fun onWrite(p: Array<out PageRange>?, out: ParcelFileDescriptor, c: CancellationSignal?, cb: WriteResultCallback) { Engine.run({ ParcelFileDescriptor.AutoCloseOutputStream(out).use { it.write(d.export("plain")) } }) { r -> if (r.isSuccess) cb.onWriteFinished(arrayOf(PageRange.ALL_PAGES)) else cb.onWriteFailed(r.exceptionOrNull()?.message) } }
        }, null)
    }
    private fun licences() = Engine.run({ val f = File(File(cacheDir, "shared").apply { mkdirs() }, "licences.txt"); assets.open("notices.txt").use { i -> f.outputStream().use { i.copyTo(it) } }; FileProvider.getUriForFile(this, "io.github.i3llmx.quire.files", f) }) { r -> r.onSuccess { u -> runCatching { startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(u, "text/plain").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)) }.onFailure { toast("No app here can show text files.") } } }
    private fun askPage() { val n = info?.pages ?: return; askText("Go to page", "1 to $n", ok = "Go", check = { if (it.trim().toIntOrNull() in 1..n) null else "Enter a number from 1 to $n" }) { view.goTo(it.trim().toInt() - 1) } }
    private fun bookmarks() {
        val m = info?.json?.getJSONArray("marks") ?: return
        val v = List(m.length()) { m.getJSONObject(it) }
        val b = MaterialAlertDialogBuilder(this).setTitle("Bookmarks").setPositiveButton("Add this page") { _, _ -> askText("Bookmark page ${view.page + 1}", "Name", "Page ${view.page + 1}", "Add") { change("bookmark", args("page" to view.page, "title" to it)) } }.setNegativeButton("Close", null)
        if (v.isEmpty()) b.setMessage("This document has no bookmarks yet.") else b.setItems(v.map { "    ".repeat(it.getInt("depth").coerceAtMost(4)) + it.getString("title") }.toTypedArray()) { _, i -> view.goTo(v[i].getInt("page")) }
        b.show()
    }
    private fun menu(anchor: View) {
        val i = info ?: return
        val stem = ""
        val all = listOf<Pair<String, () -> Unit>>(
            "Share" to { share() }, "Print" to { print() }, "Save as" to { saveAs {} }, "Bookmarks" to { bookmarks() },
            (if (view.night) "Day pages" else "Night pages") to { view.night = !view.night },
            (if (i.json.getBoolean("locked")) "Remove password" else "Set password") to { if (i.json.getBoolean("locked")) change("unprotect", args()) { toast("Password removed. Save to apply it.") } else askText("Set a password", "Password", ok = "Next", secret = true, check = { if (it.isEmpty()) "Enter a password" else null }) { p -> askText("Type it again", "Password", ok = "Protect", secret = true, check = { if (it != p) "The two passwords don't match" else null }) { change("protect", args("password" to p)) { toast("Protected. There's no way to recover a forgotten password. Save to apply it.") } } } },
            "Add page numbers" to { change("numbers", args()) }, "Add watermark" to { askText("Watermark", "Text", "CONFIDENTIAL", "Add") { change("watermark", args("text" to it)) } },
            "Flatten" to { confirm("Flatten this document?", "Comments and form fields become part of the page and can no longer be edited.", "Flatten") { change("flatten", args()) } },
            "Save a smaller copy" to { saveCopy("small", "$stem small.pdf", "application/pdf") }, "Export to Word" to { saveCopy("docx", ".docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document") }, "Export as text" to { saveCopy("txt", ".txt", "text/plain") },
            "About Quire" to { MaterialAlertDialogBuilder(this).setTitle("Quire PDF ${packageManager.getPackageInfo(packageName, 0).versionName}").setMessage("Free and open source under the MIT licence. No account, no ads, no tracking. Quire has no internet permission, so your documents can't leave this device unless you share them.\n\ngithub.com/i3llmx/quire-pdf").setPositiveButton("OK", null).setNeutralButton("Licences") { _, _ -> licences() }.show(); Unit })
        PopupMenu(this, anchor).apply { all.forEachIndexed { n, a -> menu.add(0, n, n, a.first) }; setOnMenuItemClickListener { all[it.itemId].second(); true }; show() }
    }
}
