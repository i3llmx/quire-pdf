package io.github.i3llmx.quire

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException

/** Reading, writing and remembering documents that live in other apps' storage. */
object Files {
    fun name(c: Context, u: Uri): String {
        if (u.scheme == "content") runCatching { c.contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0)?.let { n -> return n } } }
        return u.lastPathSegment?.substringAfterLast('/') ?: "Document.pdf"
    }
    fun read(c: Context, u: Uri): ByteArray = try { c.contentResolver.openInputStream(u)?.use { it.readBytes() } ?: throw IOException() } catch (e: SecurityException) { throw EngineError("This file can't be opened any more. Choose it again from Open.") } catch (e: IOException) { throw EngineError("This file has been moved or deleted, or can't be read.") }
    fun write(c: Context, u: Uri, b: ByteArray) { (c.contentResolver.openOutputStream(u, "wt") ?: throw IOException("no stream")).use { it.write(b) } }
    /** Ask to keep access after a restart; some apps don't allow it, which is fine. */
    fun keep(c: Context, i: Intent, u: Uri) {
        for (f in listOf(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION, Intent.FLAG_GRANT_READ_URI_PERMISSION)) if (i.flags and f == f && runCatching { c.contentResolver.takePersistableUriPermission(u, f) }.isSuccess) return
    }
    private fun kept(c: Context, u: Uri) = c.contentResolver.persistedUriPermissions.any { it.uri == u && it.isReadPermission }
    private fun prefs(c: Context) = c.getSharedPreferences("quire", Context.MODE_PRIVATE)
    fun recent(c: Context): List<Triple<Uri, String, Int>> = (prefs(c).getString("recent", "") ?: "").lines().mapNotNull { l -> val p = l.split('\t'); if (p.size == 3) Triple(Uri.parse(p[0]), p[1], p[2].toIntOrNull() ?: 0) else null }.filter { kept(c, it.first) }
    fun visited(c: Context, u: Uri, name: String, page: Int) {
        if (!kept(c, u)) return
        val v = listOf(Triple(u, name, page)) + recent(c).filter { it.first != u }
        prefs(c).edit().putString("recent", v.take(20).joinToString("\n") { "${it.first}\t${it.second.replace(Regex("[\t\n]"), " ")}\t${it.third}" }).apply()
    }
    fun forget(c: Context, u: Uri) = prefs(c).edit().putString("recent", recent(c).filter { it.first != u }.joinToString("\n") { "${it.first}\t${it.second}\t${it.third}" }).apply()

    // Unsaved work, in case Android closes the app.
    fun recovery(c: Context) = File(c.filesDir, "recovery").apply { mkdirs() }
    fun recovered(c: Context): List<File> = recovery(c).listFiles()?.filter { it.name.endsWith(".pdf") } ?: emptyList()
}
