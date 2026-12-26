//! JNI entry points for `io.github.i3llmx.quire.Native`.
use jni::JNIEnv;
use jni::objects::{JByteArray, JByteBuffer, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};
use quire::engine::Res;
use serde_json::{Value, json};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A bug in one call must never take the app down.
fn safe<T>(f: impl FnOnce() -> Res<T>) -> Res<T> { catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Something went wrong inside the PDF engine.".into())) }
fn reply(env: &mut JNIEnv, r: Res<Value>) -> jstring {
    let v = match r { Ok(v) => json!({"ok": v}), Err(e) => json!({"err": e}) };
    env.new_string(v.to_string()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}
fn string(env: &mut JNIEnv, s: &JString) -> String { env.get_string(s).map(Into::into).unwrap_or_default() }
fn bytes(env: &mut JNIEnv, b: &JByteArray) -> Vec<u8> { if b.is_null() { vec![] } else { env.convert_byte_array(b).unwrap_or_default() } }

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_start(mut env: JNIEnv, _: JClass) -> jstring { let r = safe(|| crate::start(&quire::engine::dll_path())).map(|_| Value::Null); reply(&mut env, r) }
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_open(mut env: JNIEnv, _: JClass, data: JByteArray, pw: JString) -> jstring {
    let (d, p) = (bytes(&mut env, &data), string(&mut env, &pw));
    let r = safe(|| crate::open(d, &p)).map(Value::from);
    reply(&mut env, r)
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_close(_: JNIEnv, _: JClass, id: jlong) { let _ = safe(|| { crate::close(id); Ok(()) }); }
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_call(mut env: JNIEnv, _: JClass, id: jlong, op: JString, args: JString, data: JByteArray) -> jstring {
    let (op, args, data) = (string(&mut env, &op), string(&mut env, &args), bytes(&mut env, &data));
    let r = safe(|| crate::call(id, &op, &serde_json::from_str(&args).map_err(|e| e.to_string())?, &data));
    reply(&mut env, r)
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_export(mut env: JNIEnv, _: JClass, id: jlong, what: JString) -> jbyteArray {
    let w = string(&mut env, &what);
    match safe(|| crate::export(id, &w)) {
        Ok(b) => env.byte_array_from_slice(&b).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut()),
        Err(e) => { let _ = env.throw_new("java/io/IOException", e); std::ptr::null_mut() }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_i3llmx_quire_Native_render(env: JNIEnv, _: JClass, id: jlong, page: jint, fw: jint, fh: jint, x: jint, y: jint, w: jint, h: jint, night: jboolean, buf: JByteBuffer) -> jboolean {
    let (Ok(p), Ok(n)) = (env.get_direct_buffer_address(&buf), env.get_direct_buffer_capacity(&buf)) else { return 0 };
    if p.is_null() { return 0; }
    // The buffer belongs to this call until it returns.
    let out = unsafe { std::slice::from_raw_parts_mut(p, n) };
    safe(|| crate::render(id, page as usize, [fw, fh], [x, y, w, h], night != 0, out)).is_ok() as jboolean
}
