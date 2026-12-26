package io.github.i3llmx.quire

import java.nio.ByteBuffer

/** The Rust engine (mobile/src/android.rs). Only [Engine] may call this, from its single thread. */
object Native {
    init { System.loadLibrary("quire_mobile") }
    @JvmStatic external fun start(): String
    @JvmStatic external fun open(data: ByteArray, password: String): String
    @JvmStatic external fun close(doc: Long)
    @JvmStatic external fun call(doc: Long, op: String, args: String, data: ByteArray?): String
    @JvmStatic external fun export(doc: Long, what: String): ByteArray?
    @JvmStatic external fun render(doc: Long, page: Int, fullW: Int, fullH: Int, x: Int, y: Int, w: Int, h: Int, night: Boolean, out: ByteBuffer): Boolean
}
