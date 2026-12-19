//! JNI bridge for the Android app (com.fuck.compressor.Native). All compression, archive
//! listing / preview / extraction logic lives in fuck-core; this is a thin, panic-safe glue layer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use jni::objects::{GlobalRef, JClass, JObjectArray, JString, JValue};
use jni::sys::{jbyteArray, jint, jstring};
use jni::JNIEnv;

use fuck_core::{ArchiveReader, Format, Strategy};

struct Session {
    reader: ArchiveReader,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
/// Cancellation flag for the running nativeExtractProgress call (set by nativeCancelExtract).
static EXTRACT_CANCEL: AtomicBool = AtomicBool::new(false);

fn jstr(env: &mut JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Signal a Java exception and return null (so Kotlin sees a normal Throwable instead of a crash).
fn throw<T>(env: &mut JNIEnv, msg: &str) -> T
where
    T: Default,
{
    let _ = env.throw_new("java/lang/Exception", msg);
    T::default()
}

fn read_jstring(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s).map(|js| js.into()).map_err(|e| format!("JNI string error: {}", e))
}

fn opt_pw(pw: &str) -> Option<&str> {
    if pw.is_empty() {
        None
    } else {
        Some(pw)
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeVersion<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jstr(&mut env, env!("CARGO_PKG_VERSION"))
}

/// Open an archive (any supported format) into the session, return JSON:
/// {"format":"fuck","items":[{"path":"..","dir":false,"size":123,"mtime":0,"comp":45,"method":"lzc"}]}
/// Throws java.lang.Exception(message) on failure (wrong password, unsupported format, ...).
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeOpen<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    path: JString<'local>,
    password: JString<'local>,
) -> jstring {
    let path = match read_jstring(&mut env, &path) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let pw = match read_jstring(&mut env, &password) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let p = PathBuf::from(&path);
    let (fmt, items) = match fuck_core::list(&p, opt_pw(&pw)) {
        Ok(v) => v,
        Err(e) => return throw(&mut env, &e),
    };
    let reader = match ArchiveReader::open(&p, opt_pw(&pw)) {
        Ok(r) => r,
        Err(e) => return throw(&mut env, &e),
    };
    {
        let mut g = SESSION.lock().unwrap();
        *g = Some(Session { reader });
    }
    let mut out = String::with_capacity(256 + items.len() * 96);
    out.push_str(&format!("{{\"format\":\"{}\",\"items\":[", json_escape(fmt.label())));
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"path\":\"{}\",\"dir\":{},\"size\":{},\"mtime\":{},\"comp\":{},\"method\":\"{}\"}}",
            json_escape(&it.path),
            it.is_dir,
            it.size,
            it.mtime,
            match it.comp_size {
                Some(c) => c.to_string(),
                None => "null".to_string(),
            },
            json_escape(&it.method)
        ));
    }
    out.push_str("]}");
    jstr(&mut env, &out)
}

/// Close the session (frees cached decoded segments).
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeClose<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    *SESSION.lock().unwrap() = None;
}

/// Preview an entry from the open session: returns up to `max_bytes` of the entry's original
/// bytes (decoded from the archive). Returns null when the entry does not exist.
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativePreview<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    entry: JString<'local>,
    max_bytes: jint,
) -> jbyteArray {
    let name = match read_jstring(&mut env, &entry) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let cap = if max_bytes <= 0 { 0usize } else { max_bytes as usize };
    let mut g = SESSION.lock().unwrap();
    let Some(sess) = g.as_mut() else {
        return throw(&mut env, "没有打开的压缩包");
    };
    let res = sess.reader.preview_entry_cb(&name, cap, &mut |_, _| true);
    match res {
        Ok(Some(pr)) => match env.byte_array_from_slice(&pr.bytes) {
            Ok(a) => a.into_raw(),
            Err(e) => throw(&mut env, &format!("JNI byte array error: {}", e)),
        },
        Ok(None) => std::ptr::null_mut(),
        Err(e) => throw(&mut env, &e),
    }
}

/// Compress `inputs` into `out` (path in the app's private storage). Returns JSON summary:
/// {"raw":N,"out":N,"files":N,"elapsed_ms":N,"codec":"fcm-lite","encrypted":true}
/// `progress` may be null or an object with `void onProgress(long done, long total)`.
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeCompress<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    inputs: JObjectArray<'local>,
    out: JString<'local>,
    format: JString<'local>,
    strategy: JString<'local>,
    level: jint,
    password: JString<'local>,
    progress: jni::objects::JObject<'local>,
) -> jstring {
    let out_path = match read_jstring(&mut env, &out) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let fmt_s = match read_jstring(&mut env, &format) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let strat_s = match read_jstring(&mut env, &strategy) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let pw_s = match read_jstring(&mut env, &password) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let fmt = match Format::parse(&fmt_s) {
        Ok(f) => f,
        Err(e) => return throw(&mut env, &e),
    };
    let strat = match Strategy::parse(&strat_s) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let n = env.get_array_length(&inputs).unwrap_or(0);
    let mut paths: Vec<PathBuf> = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let Ok(obj) = env.get_object_array_element(&inputs, i) else { continue };
        let js = JString::from(obj);
        match read_jstring(&mut env, &js) {
            Ok(s) => paths.push(PathBuf::from(s)),
            Err(e) => return throw(&mut env, &e),
        }
    }
    if paths.is_empty() {
        return throw(&mut env, "没有要压缩的文件或文件夹");
    }
    // progress callback object is optional (null -> no callback). Allocate a global ref so the
    // (possibly worker) threads calling the callback can attach to the JVM.
    let mut cb_ref: Option<GlobalRef> = None;
    let mut vm: Option<jni::JavaVM> = None;
    if !progress.is_null() {
        if let Ok(g) = env.new_global_ref(&progress) {
            cb_ref = Some(g);
            vm = env.get_java_vm().ok();
        }
    }
    let level_opt = if level > 0 { Some(level as u32) } else { None };
    let pw_opt = opt_pw(&pw_s);
    let mut last = Instant::now();
    let mut cb = |done: u64, total: u64| {
        if last.elapsed().as_millis() < 80 && done < total {
            return;
        }
        last = Instant::now();
        if let (Some(vm), Some(cb)) = (vm.as_ref(), cb_ref.as_ref()) {
            if let Ok(mut e2) = vm.attach_current_thread() {
                let r = e2.call_method(
                    cb,
                    "onProgress",
                    "(JJ)V",
                    &[JValue::Long(done as i64), JValue::Long(total as i64)],
                );
                // Never leave a pending Java exception on this thread: later JNI calls and
                // DetachCurrentThread are undefined while one is pending.
                if r.is_err() {
                    let _ = e2.exception_clear();
                }
            }
        }
    };
    let res = fuck_core::compress_cb(&paths, Path::new(&out_path), Some(fmt), pw_opt, strat, level_opt, &mut cb);
    match res {
        Ok(s) => {
            let json = format!(
                "{{\"raw\":{},\"out\":{},\"files\":{},\"elapsed_ms\":{},\"codec\":\"{}\",\"encrypted\":{}}}",
                s.raw_bytes,
                s.out_bytes,
                s.files,
                s.elapsed_ms,
                json_escape(s.codec.unwrap_or("")),
                s.encrypted
            );
            jstr(&mut env, &json)
        }
        Err(e) => throw(&mut env, &e),
    }
}

/// Cancel the running nativeExtractProgress call (thread-safe, may be called from any thread).
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeCancelExtract<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    EXTRACT_CANCEL.store(true, Ordering::Relaxed);
}

/// Extract the whole archive into `outdir` with progress + cancellation.
/// Returns the number of extracted files, or -1 when cancelled by nativeCancelExtract().
/// `progress` may be null or an object with `void onProgress(long done, long total)`.
#[no_mangle]
pub extern "system" fn Java_com_fuck_compressor_Native_nativeExtractProgress<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    archive: JString<'local>,
    outdir: JString<'local>,
    password: JString<'local>,
    progress: jni::objects::JObject<'local>,
) -> jint {
    let arc = match read_jstring(&mut env, &archive) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let out = match read_jstring(&mut env, &outdir) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    let pw = match read_jstring(&mut env, &password) {
        Ok(s) => s,
        Err(e) => return throw(&mut env, &e),
    };
    EXTRACT_CANCEL.store(false, Ordering::Relaxed);
    let mut cb_ref: Option<GlobalRef> = None;
    let mut vm: Option<jni::JavaVM> = None;
    if !progress.is_null() {
        if let Ok(g) = env.new_global_ref(&progress) {
            cb_ref = Some(g);
            vm = env.get_java_vm().ok();
        }
    }
    let mut last = Instant::now();
    let mut cb = |done: u64, total: u64| {
        if last.elapsed().as_millis() < 80 && done < total {
            return;
        }
        last = Instant::now();
        if let (Some(vm), Some(cb)) = (vm.as_ref(), cb_ref.as_ref()) {
            if let Ok(mut e2) = vm.attach_current_thread() {
                let r = e2.call_method(
                    cb,
                    "onProgress",
                    "(JJ)V",
                    &[JValue::Long(done as i64), JValue::Long(total as i64)],
                );
                if r.is_err() {
                    let _ = e2.exception_clear();
                }
            }
        }
    };
    match fuck_core::extract_cb(Path::new(&arc), Path::new(&out), opt_pw(&pw), &mut cb, &EXTRACT_CANCEL) {
        Ok(Some(s)) => s.files as jint,
        Ok(None) => -1,
        Err(e) => throw(&mut env, &e),
    }
}
