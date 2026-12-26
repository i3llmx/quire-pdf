package io.github.i3llmx.quire

import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.concurrent.Executors

class EngineError(message: String) : Exception(message)

/** PDFium belongs to one thread; everything about documents happens there, answers arrive on the UI thread. */
object Engine {
    private val thread = Executors.newSingleThreadExecutor { r -> Thread(null, r, "pdf-engine", 16L shl 20) }
    val ui = Handler(Looper.getMainLooper())
    private var started = false
    /** Documents handed from a screen to its replacement when the system redraws it (dark mode, font size…). */
    val kept = HashMap<Long, Doc>()

    fun <T> run(work: () -> T, then: (Result<T>) -> Unit = {}) = thread.execute {
        val r = runCatching {
            if (!started) { answer(Native.start()); started = true }
            work()
        }
        ui.post { then(r) }
    }
    fun answer(json: String): Any? {
        val o = JSONObject(json)
        if (o.has("err")) throw EngineError(o.getString("err"))
        return if (o.isNull("ok")) null else o.get("ok")
    }
}

data class Info(val sizes: List<Pair<Float, Float>>, val json: JSONObject) {
    val pages get() = sizes.size
    val modified get() = json.getBoolean("modified")
    val undo: String? get() = if (json.isNull("undo")) null else json.getString("undo")
    val redo: String? get() = if (json.isNull("redo")) null else json.getString("redo")
    fun can(what: String) = json.getBoolean("can$what")
    companion object {
        fun of(o: Any?): Info {
            val j = o as JSONObject
            val s = j.getJSONArray("sizes")
            return Info(List(s.length()) { val p = s.getJSONArray(it); p.getDouble(0).toFloat() to p.getDouble(1).toFloat() }, j)
        }
    }
}

/** An open document. Methods here run on the engine thread; wrap them in [Engine.run]. */
class Doc(val id: Long) {
    fun call(op: String, args: JSONObject = JSONObject(), data: ByteArray? = null): Any? = Engine.answer(Native.call(id, op, args.toString(), data))
    fun info() = Info.of(call("info"))
    fun export(what: String): ByteArray = Native.export(id, what) ?: throw EngineError("The document couldn't be written.")
    fun render(page: Int, fullW: Int, fullH: Int, x: Int, y: Int, w: Int, h: Int, night: Boolean): Bitmap? {
        val buf = ByteBuffer.allocateDirect(w * h * 4)
        if (!Native.render(id, page, fullW, fullH, x, y, w, h, night, buf)) return null
        return Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(buf) }
    }
    companion object { fun open(data: ByteArray, password: String) = Doc((Engine.answer(Native.open(data, password)) as Number).toLong()) }
}

fun args(vararg v: Pair<String, Any?>) = JSONObject().apply { v.forEach { put(it.first, it.second) } }
