//! C ABI bridge for the iOS app (Objective-C). All compression / archive / extract logic
//! lives in fuck-core; this is a thin, panic-safe glue layer that the ObjC app links as a
//! static library (`libfuck_core_ios.a`).
//!
//! Strings returned to the caller (JSON / bytes) must be released with `fuck_free_string` /
//! `fuck_free_bytes`. Errors are copied into the caller's `err` buffer (UTF-8, NUL terminated),
//! cleared to an empty string on success.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use fuck_core::{ArchiveReader, Format, Strategy};

struct Session {
    reader: ArchiveReader,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
/// Cancellation flag for the running fuck_extract call (set by fuck_cancel_extract).
static EXTRACT_CANCEL: AtomicBool = AtomicBool::new(false);

type ProgressFn = Option<unsafe extern "C" fn(u64, u64, *mut c_void)>;

/// Wrapper so the raw caller context can cross into the `Send` progress closure.
struct Ctx(*mut c_void);
unsafe impl Send for Ctx {}
unsafe impl Sync for Ctx {}

fn ctx_ptr(c: &Ctx) -> *mut c_void {
    c.0
}

unsafe fn clear_err(err: *mut c_char, cap: usize) {
    if !err.is_null() && cap > 0 {
        *err = 0;
    }
}

unsafe fn write_err(err: *mut c_char, cap: usize, msg: &str) {
    if err.is_null() || cap == 0 {
        return;
    }
    let mut n = msg.len().min(cap - 1);
    while n > 0 && !msg.is_char_boundary(n) {
        n -= 1;
    }
    std::ptr::copy_nonoverlapping(msg.as_ptr(), err as *mut u8, n);
    *err.add(n) = 0;
}

fn read_cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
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

fn to_c_string(s: String) -> *mut c_char {
    // Interior NULs cannot appear in valid JSON (escaped) or error text; sanitize anyway.
    match CString::new(s) {
        Ok(c) => c.into_raw(),
        Err(e) => {
            let bytes = e.into_vec();
            let cleaned: Vec<u8> = bytes.into_iter().filter(|b| *b != 0).collect();
            CString::new(cleaned).unwrap_or_default().into_raw()
        }
    }
}

/// Build a throttled progress closure that calls the C callback (80 ms, always delivers the end).
fn make_progress(cb: ProgressFn, ctx: *mut c_void) -> impl FnMut(u64, u64) + Send {
    let t0 = Instant::now();
    // 0 = "no callback delivered yet"; wall-clock ms since start afterwards.
    let last = AtomicU64::new(0);
    let ctx = Ctx(ctx);
    let f = move |done: u64, total: u64| {
        let Some(func) = cb else { return };
        let now = t0.elapsed().as_millis() as u64;
        let prev = last.load(Ordering::Relaxed);
        // always deliver the very first callback (done == 0), then throttle to 80 ms
        if prev != 0 && now.saturating_sub(prev) < 80 && done < total {
            return;
        }
        last.store(now.max(1), Ordering::Relaxed);
        unsafe { func(done, total, ctx_ptr(&ctx)) };
    };
    f
}

/// Core version string ("0.4.0"), static storage.
#[no_mangle]
pub extern "C" fn fuck_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

/// Free a string returned by fuck_open / fuck_compress.
#[no_mangle]
pub unsafe extern "C" fn fuck_free_string(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}

/// Free a byte buffer returned by fuck_preview.
#[no_mangle]
pub unsafe extern "C" fn fuck_free_bytes(p: *mut u8, len: usize) {
    if !p.is_null() && len > 0 {
        let s = std::slice::from_raw_parts_mut(p, len);
        drop(Box::from_raw(s as *mut [u8]));
    }
}

/// Open an archive (any supported format) into the session, return JSON:
/// {"format":"fuck","items":[{"path":"..","dir":false,"size":123,"mtime":0,"comp":45,"method":"lzc"}]}
/// Returns NULL and fills `err` on failure (wrong password, unsupported format, ...).
#[no_mangle]
pub unsafe extern "C" fn fuck_open(
    path: *const c_char,
    password: *const c_char,
    err: *mut c_char,
    err_cap: usize,
) -> *mut c_char {
    clear_err(err, err_cap);
    let path = read_cstr(path);
    let pw = read_cstr(password);
    let p = PathBuf::from(&path);
    let (fmt, items) = match fuck_core::list(&p, opt_pw(&pw)) {
        Ok(v) => v,
        Err(e) => {
            write_err(err, err_cap, &e);
            return std::ptr::null_mut();
        }
    };
    let reader = match ArchiveReader::open(&p, opt_pw(&pw)) {
        Ok(r) => r,
        Err(e) => {
            write_err(err, err_cap, &e);
            return std::ptr::null_mut();
        }
    };
    {
        let mut g = SESSION.lock().unwrap_or_else(|e| e.into_inner());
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
    to_c_string(out)
}

/// Close the session (frees cached decoded segments).
#[no_mangle]
pub unsafe extern "C" fn fuck_close() {
    let mut g = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

/// Preview an entry from the open session: returns up to `max_bytes` of the entry's original
/// bytes (decoded from the archive). Sets `*out_len` to the byte count.
/// Returns NULL when the entry does not exist (no error) or on failure (err filled).
#[no_mangle]
pub unsafe extern "C" fn fuck_preview(
    entry: *const c_char,
    max_bytes: i64,
    out_len: *mut usize,
    err: *mut c_char,
    err_cap: usize,
) -> *mut u8 {
    clear_err(err, err_cap);
    if !out_len.is_null() {
        *out_len = 0;
    }
    let name = read_cstr(entry);
    let cap = if max_bytes <= 0 { 0usize } else { max_bytes as usize };
    let mut g = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sess) = g.as_mut() else {
        write_err(err, err_cap, "没有打开的压缩包");
        return std::ptr::null_mut();
    };
    let res = sess.reader.preview_entry_cb(&name, cap, &mut |_, _| true);
    match res {
        Ok(Some(pr)) => {
            let boxed = pr.bytes.into_boxed_slice();
            let len = boxed.len();
            if !out_len.is_null() {
                *out_len = len;
            }
            if len == 0 {
                return std::ptr::null_mut();
            }
            Box::into_raw(boxed) as *mut u8
        }
        Ok(None) => std::ptr::null_mut(),
        Err(e) => {
            write_err(err, err_cap, &e);
            std::ptr::null_mut()
        }
    }
}

/// Compress `inputs` into `out` (path in the app's sandbox). Returns JSON summary:
/// {"raw":N,"out":N,"files":N,"elapsed_ms":N,"codec":"fcm-lite","encrypted":true}
/// Returns NULL and fills `err` on failure. `cb` may be NULL.
#[no_mangle]
pub unsafe extern "C" fn fuck_compress(
    inputs: *const *const c_char,
    n_inputs: usize,
    out: *const c_char,
    format: *const c_char,
    strategy: *const c_char,
    level: i32,
    password: *const c_char,
    cb: ProgressFn,
    ctx: *mut c_void,
    err: *mut c_char,
    err_cap: usize,
) -> *mut c_char {
    clear_err(err, err_cap);
    let out_path = read_cstr(out);
    let fmt_s = read_cstr(format);
    let strat_s = read_cstr(strategy);
    let pw_s = read_cstr(password);
    let fmt = match Format::parse(&fmt_s) {
        Ok(f) => f,
        Err(e) => {
            write_err(err, err_cap, &e);
            return std::ptr::null_mut();
        }
    };
    let strat = match Strategy::parse(&strat_s) {
        Ok(s) => s,
        Err(e) => {
            write_err(err, err_cap, &e);
            return std::ptr::null_mut();
        }
    };
    if inputs.is_null() || n_inputs == 0 {
        write_err(err, err_cap, "没有要压缩的文件或文件夹");
        return std::ptr::null_mut();
    }
    let mut paths: Vec<PathBuf> = Vec::with_capacity(n_inputs);
    for i in 0..n_inputs {
        let p = *inputs.add(i);
        if p.is_null() {
            continue;
        }
        paths.push(PathBuf::from(read_cstr(p)));
    }
    if paths.is_empty() {
        write_err(err, err_cap, "没有要压缩的文件或文件夹");
        return std::ptr::null_mut();
    }
    let level_opt = if level > 0 { Some(level as u32) } else { None };
    let pw_opt = opt_pw(&pw_s);
    let mut progress = make_progress(cb, ctx);
    match fuck_core::compress_cb(&paths, Path::new(&out_path), Some(fmt), pw_opt, strat, level_opt, &mut progress) {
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
            to_c_string(json)
        }
        Err(e) => {
            write_err(err, err_cap, &e);
            std::ptr::null_mut()
        }
    }
}

/// Cancel the running fuck_extract call (thread-safe, may be called from any thread).
#[no_mangle]
pub extern "C" fn fuck_cancel_extract() {
    EXTRACT_CANCEL.store(true, Ordering::Relaxed);
}

/// Extract the whole archive into `outdir` with progress + cancellation.
/// Returns the number of extracted files, -1 when cancelled by fuck_cancel_extract(),
/// or -2 on error (err filled).
#[no_mangle]
pub unsafe extern "C" fn fuck_extract(
    archive: *const c_char,
    outdir: *const c_char,
    password: *const c_char,
    cb: ProgressFn,
    ctx: *mut c_void,
    err: *mut c_char,
    err_cap: usize,
) -> i64 {
    clear_err(err, err_cap);
    let arc = read_cstr(archive);
    let out = read_cstr(outdir);
    let pw = read_cstr(password);
    EXTRACT_CANCEL.store(false, Ordering::Relaxed);
    let mut progress = make_progress(cb, ctx);
    match fuck_core::extract_cb(Path::new(&arc), Path::new(&out), opt_pw(&pw), &mut progress, &EXTRACT_CANCEL) {
        Ok(Some(s)) => s.files as i64,
        Ok(None) => -1,
        Err(e) => {
            write_err(err, err_cap, &e);
            -2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    unsafe extern "C" fn count_cb(done: u64, total: u64, ctx: *mut c_void) {
        let c = &*(ctx as *const (AtomicUsize, AtomicUsize));
        c.0.store(done as usize, Ordering::Relaxed);
        c.1.store(total as usize, Ordering::Relaxed);
    }

    fn cs(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    #[test]
    fn c_abi_roundtrip_compress_open_preview_extract_encrypted() {
        unsafe { c_abi_roundtrip_inner() }
    }

    unsafe fn c_abi_roundtrip_inner() {
        let tmp = std::env::temp_dir().join(format!("fuck_ios_abi_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let src = tmp.join("hello.txt");
        let body = "你好 iOS 压缩测试 hello world\n".repeat(3000);
        std::fs::write(&src, &body).unwrap();
        let arc = tmp.join("out.fuck");
        let mut err = [0 as c_char; 512];

        let src_c = cs(src.to_str().unwrap());
        let arc_c = cs(arc.to_str().unwrap());
        let inputs = [src_c.as_ptr()];
        let counter = (AtomicUsize::new(0), AtomicUsize::new(0));
        let json_p = fuck_compress(
            inputs.as_ptr(),
            1,
            arc_c.as_ptr(),
            cs("fuck").as_ptr(),
            cs("balanced").as_ptr(),
            0,
            cs("pw123").as_ptr(),
            Some(count_cb),
            &counter as *const _ as *mut c_void,
            err.as_mut_ptr(),
            err.len(),
        );
        assert!(!json_p.is_null(), "compress failed: {:?}", CStr::from_ptr(err.as_ptr()));
        let json = CStr::from_ptr(json_p).to_string_lossy().into_owned();
        fuck_free_string(json_p);
        assert!(json.contains("\"encrypted\":true"), "{}", json);
        assert!(json.contains("\"files\":1"), "{}", json);
        assert_eq!(counter.1.load(Ordering::Relaxed), body.len());

        // wrong password -> error
        let bad = fuck_open(arc_c.as_ptr(), cs("wrong").as_ptr(), err.as_mut_ptr(), err.len());
        assert!(bad.is_null());
        assert!(CStr::from_ptr(err.as_ptr()).to_string_lossy().contains("wrong password"));

        // right password
        let ok = fuck_open(arc_c.as_ptr(), cs("pw123").as_ptr(), err.as_mut_ptr(), err.len());
        assert!(!ok.is_null(), "{:?}", CStr::from_ptr(err.as_ptr()));
        let j = CStr::from_ptr(ok).to_string_lossy().into_owned();
        fuck_free_string(ok);
        assert!(j.contains("\"format\":\"fuck\""), "{}", j);
        assert!(j.contains("hello.txt"), "{}", j);

        // preview (truncated) + unknown entry
        let mut out_len: usize = 0;
        let p = fuck_preview(cs("hello.txt").as_ptr(), 100, &mut out_len, err.as_mut_ptr(), err.len());
        assert!(!p.is_null());
        assert_eq!(out_len, 100);
        let got = std::slice::from_raw_parts(p, out_len).to_vec();
        fuck_free_bytes(p, out_len);
        assert_eq!(&got[..], &body.as_bytes()[..100]);
        let mut out_len2: usize = 7;
        let none = fuck_preview(cs("nope.txt").as_ptr(), 100, &mut out_len2, err.as_mut_ptr(), err.len());
        assert!(none.is_null());
        assert_eq!(out_len2, 0);
        // core reports missing entries as an error ("entry not found: ...")
        assert!(CStr::from_ptr(err.as_ptr()).to_string_lossy().contains("not found"));

        // extract with progress, then cancel -> -1
        let outdir = tmp.join("ex");
        let outdir_c = cs(outdir.to_str().unwrap());
        let counter2 = (AtomicUsize::new(0), AtomicUsize::new(0));
        let n = fuck_extract(
            arc_c.as_ptr(),
            outdir_c.as_ptr(),
            cs("pw123").as_ptr(),
            Some(count_cb),
            &counter2 as *const _ as *mut c_void,
            err.as_mut_ptr(),
            err.len(),
        );
        assert_eq!(n, 1, "{:?}", CStr::from_ptr(err.as_ptr()));
        assert_eq!(std::fs::read_to_string(outdir.join("hello.txt")).unwrap(), body);
        // extract progress total = solid payload decode + entry write phases
        assert_eq!(counter2.1.load(Ordering::Relaxed), 2 * body.len());

        // cancel at the initial progress callback (fires before decoding starts) -> -1
        unsafe extern "C" fn cancel_cb(done: u64, _total: u64, _ctx: *mut c_void) {
            let _ = done;
            fuck_cancel_extract();
        }
        let big_src = tmp.join("big.txt");
        let big_body = "abcdefghijklmnopqrstuvwxyz0123456789\n".repeat(60_000); // ~2.3 MB
        std::fs::write(&big_src, &big_body).unwrap();
        let big_arc = tmp.join("big.fuck");
        let big_src_c = cs(big_src.to_str().unwrap());
        let big_arc_c = cs(big_arc.to_str().unwrap());
        let big_inputs = [big_src_c.as_ptr()];
        let jp = fuck_compress(
            big_inputs.as_ptr(), 1, big_arc_c.as_ptr(), cs("fuck").as_ptr(), cs("balanced").as_ptr(), 0,
            cs("").as_ptr(), None, std::ptr::null_mut(), err.as_mut_ptr(), err.len(),
        );
        assert!(!jp.is_null(), "big compress failed: {:?}", CStr::from_ptr(err.as_ptr()));
        fuck_free_string(jp);
        let outdir2 = tmp.join("ex2");
        let outdir2_c = cs(outdir2.to_str().unwrap());
        let n2 = fuck_extract(
            big_arc_c.as_ptr(), outdir2_c.as_ptr(), cs("").as_ptr(),
            Some(cancel_cb), std::ptr::null_mut(), err.as_mut_ptr(), err.len(),
        );
        assert_eq!(n2, -1, "cancel returned {} err={:?}", n2, CStr::from_ptr(err.as_ptr()));
        let _ = std::fs::remove_file(&big_src);
        let _ = std::fs::remove_file(&big_arc);

        // corrupt archive -> -2 + error text
        let bad_arc = tmp.join("bad.fuck");
        std::fs::write(&bad_arc, b"not an archive at all....").unwrap();
        let n3 = fuck_extract(cs(bad_arc.to_str().unwrap()).as_ptr(), outdir2_c.as_ptr(), cs("").as_ptr(), None, std::ptr::null_mut(), err.as_mut_ptr(), err.len());
        assert_eq!(n3, -2);
        assert!(!CStr::from_ptr(err.as_ptr()).to_string_lossy().is_empty());

        fuck_close();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
