package io.github.i3llmx.quire

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.*
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import com.google.android.material.button.MaterialButton

class HomeActivity : AppCompatActivity() {
    private lateinit var list: LinearLayout
    private val open = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r -> r.data?.data?.let { u -> Files.keep(this, r.data!!, u); show(u, r.data!!.flags) } }
    private val images = registerForActivityResult(ActivityResultContracts.GetMultipleContents()) { v -> if (v.isNotEmpty()) startActivity(Intent(this, DocActivity::class.java).putExtra("images", v.map { it.toString() }.toTypedArray()).apply { clipData = android.content.ClipData.newRawUri("", v[0]).apply { v.drop(1).forEach { addItem(android.content.ClipData.Item(it)) } }; addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) }) }

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(20), dp(36), dp(20), dp(24)) }
        setContentView(FrameLayout(this).apply { padForBars(); addView(ScrollView(context).apply { addView(list) }) })
    }
    override fun onResume() { super.onResume(); fill() }
    private fun show(u: Uri, flags: Int = 0) = startActivity(Intent(Intent.ACTION_VIEW, u, this, DocActivity::class.java).addFlags(flags and (Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)))
    private fun text(s: String, size: Float, c: Int, bold: Boolean = false) = TextView(this).apply { text = s; textSize = size; setTextColor(col(c)); if (bold) typeface = android.graphics.Typeface.create("sans-serif-medium", 0) }
    private fun fill() {
        list.removeAllViews()
        list.addView(text("Open a PDF", 28f, R.color.ink, true))
        list.addView(text("Everything stays on this device.", 15f, R.color.dim))
        list.addView(MaterialButton(this).apply { text = "Open file"; setOnClickListener { open.launch(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/pdf").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)) } }, LinearLayout.LayoutParams(MATCH, dp(56)).apply { topMargin = dp(20) })
        list.addView(MaterialButton(this, null, com.google.android.material.R.attr.materialButtonOutlinedStyle).apply { text = "Make a PDF from photos"; setOnClickListener { images.launch("image/*") } }, LinearLayout.LayoutParams(MATCH, dp(56)))
        val lost = Files.recovered(this)
        if (lost.isNotEmpty()) {
            list.addView(text("Unsaved work was recovered", 17f, R.color.ink, true), LinearLayout.LayoutParams(WRAP, WRAP).apply { topMargin = dp(28) })
            for (f in lost) row(f.name.substringAfter('-'), "Tap to open. Hold to discard.", { startActivity(Intent(this, DocActivity::class.java).putExtra("recovery", f.path)) }) { confirm("Discard this copy?", "The unsaved changes in it will be lost.", "Discard") { f.delete(); fill() } }
        }
        val r = Files.recent(this)
        if (r.isNotEmpty()) {
            list.addView(text("Recent", 17f, R.color.ink, true), LinearLayout.LayoutParams(WRAP, WRAP).apply { topMargin = dp(28) })
            for ((u, n, p) in r) row(n, if (p > 0) "Page ${p + 1}" else "", { show(u) }) { confirm("Remove from this list?", "The file itself isn't deleted.", "Remove") { Files.forget(this, u); fill() } }
        }
    }
    private fun row(title: String, sub: String, tap: () -> Unit, hold: () -> Unit) {
        val v = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL; minimumHeight = dp(64); isClickable = true; isFocusable = true
            val o = TypedValue(); theme.resolveAttribute(android.R.attr.selectableItemBackground, o, true); setBackgroundResource(o.resourceId)
            addView(ImageView(context).apply { setImageResource(R.drawable.i_file_text); setColorFilter(col(R.color.accent)) }, LinearLayout.LayoutParams(dp(26), dp(26)).apply { marginEnd = dp(16) })
            addView(LinearLayout(context).apply { orientation = LinearLayout.VERTICAL; addView(text(title, 16f, R.color.ink).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.MIDDLE }); if (sub.isNotEmpty()) addView(text(sub, 13f, R.color.dim)) }, LinearLayout.LayoutParams(0, WRAP, 1f))
            setOnClickListener { tap() }; setOnLongClickListener { hold(); true }
        }
        list.addView(v as View, LinearLayout.LayoutParams(MATCH, WRAP))
    }
}
