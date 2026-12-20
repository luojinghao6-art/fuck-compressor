//! fuck-core: self-developed compression engine + .fuck container + zip/tar/tar.gz compatibility.

pub mod archive;
pub mod bcj;
pub mod crc;
pub mod crypto;
pub mod deflate;
pub mod fcm;
pub mod fcm_lite;
pub mod format;
pub mod gzip;
pub mod lzc;
pub mod rangecoder;
pub mod tar;
pub mod zip;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub use format::Strategy;

static MAX_THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Cap the worker threads used by parallel compression / decompression / extraction
/// (0 = no cap). The iOS bridge sets a small value so peak memory (per-thread FCM tables and
/// buffers) stays within what a phone allows before jetsam kills the app.
pub fn set_max_threads(n: usize) {
    MAX_THREADS.store(n, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn thread_cap() -> usize {
    let c = MAX_THREADS.load(std::sync::atomic::Ordering::Relaxed);
    if c == 0 { usize::MAX } else { c }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Fuck,
    Zip,
    TarGz,
    Tar,
}

impl Format {
    pub fn parse(s: &str) -> Result<Format, String> {
        match s.to_ascii_lowercase().as_str() {
            "fuck" => Ok(Format::Fuck),
            "zip" => Ok(Format::Zip),
            "tgz" | "tar.gz" => Ok(Format::TarGz),
            "tar" => Ok(Format::Tar),
            _ => Err(format!("unknown format: {} (use fuck|zip|tar|tgz)", s)),
        }
    }
    pub fn ext(&self) -> &'static str {
        match self {
            Format::Fuck => "fuck",
            Format::Zip => "zip",
            Format::TarGz => "tgz",
            Format::Tar => "tar",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Format::Fuck => "fuck",
            Format::Zip => "zip",
            Format::TarGz => "tar.gz",
            Format::Tar => "tar",
        }
    }
    pub fn from_path(p: &Path) -> Option<Format> {
        let name = p.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Format::TarGz)
        } else if name.ends_with(".zip") {
            Some(Format::Zip)
        } else if name.ends_with(".tar") {
            Some(Format::Tar)
        } else if name.ends_with(".fuck") {
            Some(Format::Fuck)
        } else {
            None
        }
    }
}

pub fn detect_format(head: &[u8]) -> Result<Format, String> {
    if head.len() >= 4 && &head[..4] == b"FUCK" {
        return Ok(Format::Fuck);
    }
    if head.len() >= 4 && (&head[..4] == b"PK\x03\x04" || &head[..4] == b"PK\x05\x06") {
        return Ok(Format::Zip);
    }
    if head.len() >= 2 && head[0] == 0x1f && head[1] == 0x8b {
        return Ok(Format::TarGz);
    }
    if head.len() > 262 && &head[257..262] == b"ustar" {
        return Ok(Format::Tar);
    }
    Err("unrecognized archive format".into())
}

fn read_head(path: &Path, n: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("cannot open {}: {}", path.display(), e))?;
    let mut buf = vec![0u8; n];
    let mut got = 0usize;
    while got < n {
        match f.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(k) => got += k,
            Err(e) => return Err(format!("read error: {}", e)),
        }
    }
    buf.truncate(got);
    Ok(buf)
}

pub struct CompressSummary {
    pub format: Format,
    pub entries: usize,
    pub files: usize,
    pub raw_bytes: u64,
    pub out_bytes: u64,
    pub out_path: PathBuf,
    pub codec: Option<&'static str>,
    pub encrypted: bool,
    pub elapsed_ms: u128,
}

pub fn compress(
    inputs: &[PathBuf],
    out: &Path,
    format: Option<Format>,
    password: Option<&str>,
    strategy: Strategy,
    level: Option<u32>,
) -> Result<CompressSummary, String> {
    compress_cb(inputs, out, format, password, strategy, level, &mut |_, _| {})
}

/// Like [`compress`], reporting progress via `cb(done_raw_bytes, total_raw_bytes)`.
pub fn compress_cb(
    inputs: &[PathBuf],
    out: &Path,
    format: Option<Format>,
    password: Option<&str>,
    strategy: Strategy,
    level: Option<u32>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<CompressSummary, String> {
    let t0 = Instant::now();
    let fmt = format
        .or_else(|| Format::from_path(out))
        .unwrap_or(Format::Fuck);
    if password.is_some() && fmt != Format::Fuck {
        return Err("加密只支持 .fuck 格式；zip/tar 格式请去掉 -p 或改用 .fuck".into());
    }
    let mut entries = archive::collect_inputs(inputs)?;
    let raw_bytes: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    let files = entries.iter().filter(|e| !e.is_dir).count();
    let mut codec_name: Option<&'static str> = None;
    let mut encrypted = false;
    match fmt {
        Format::Fuck => {
            // per-file reversible filter for x86/x64 executables (BCJ-like)
            for e in entries.iter_mut().filter(|e| !e.is_dir) {
                if bcj::detect_x86(&e.data) {
                    bcj::x86_forward(&mut e.data);
                    e.filter = bcj::FILTER_X86;
                }
            }
            let stream = archive::build_solid_stream(&mut entries);
            let opts = format::FuckOptions {
                password: password.map(|s| s.to_string()),
                strategy,
                level,
                chunk_size: 1 << 20,
            };
            let res = format::write_fuck_cb(out, &mut entries, &opts, &stream, cb)?;
            codec_name = Some(format::codec_name(res.info.payload_codec));
            encrypted = res.info.encrypted;
        }
        Format::Zip => {
            zip::create_zip_cb(out, &entries, level.unwrap_or(9), cb)?;
        }
        Format::Tar => {
            let bytes = tar::tar_create_bytes(&entries)?;
            fs::write(out, &bytes).map_err(|e| format!("cannot write {}: {}", out.display(), e))?;
        }
        Format::TarGz => {
            let bytes = tar::tar_create_bytes(&entries)?;
            let gz = gzip::gzip_compress(&bytes, level.unwrap_or(9), 0);
            fs::write(out, &gz).map_err(|e| format!("cannot write {}: {}", out.display(), e))?;
        }
    }
    cb(raw_bytes, raw_bytes);
    let out_bytes = fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    Ok(CompressSummary {
        format: fmt,
        entries: entries.len(),
        files,
        raw_bytes,
        out_bytes,
        out_path: out.to_path_buf(),
        codec: codec_name,
        encrypted,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}

pub struct ExtractSummary {
    pub format: Format,
    pub files: usize,
    pub outdir: PathBuf,
}

pub fn extract(archive_path: &Path, outdir: &Path, password: Option<&str>) -> Result<ExtractSummary, String> {
    let head = read_head(archive_path, 512)?;
    let fmt = detect_format(&head)?;
    if password.is_some() && fmt != Format::Fuck {
        return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
    }
    let files = match fmt {
        Format::Fuck => format::extract_fuck(archive_path, outdir, password)?,
        Format::Zip => zip::zip_extract(archive_path, outdir)?,
        Format::Tar => tar::tar_extract(archive_path, outdir)?,
        Format::TarGz => {
            let data = fs::read(archive_path).map_err(|e| format!("cannot read {}: {}", archive_path.display(), e))?;
            let tar_bytes = gzip::gzip_decompress(&data)?;
            tar::tar_extract_bytes(&tar_bytes, outdir)?
        }
    };
    Ok(ExtractSummary {
        format: fmt,
        files,
        outdir: outdir.to_path_buf(),
    })
}

#[derive(Debug, Clone)]
pub struct ListItem {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: u64,
    pub comp_size: Option<u64>,
    pub method: String,
}

pub fn list(archive_path: &Path, password: Option<&str>) -> Result<(Format, Vec<ListItem>), String> {
    let head = read_head(archive_path, 512)?;
    let fmt = detect_format(&head)?;
    if password.is_some() && fmt != Format::Fuck {
        return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
    }
    let items = match fmt {
        Format::Fuck => format::list_fuck(archive_path, password)?
            .into_iter()
            .map(|e| ListItem {
                path: e.path,
                is_dir: e.is_dir,
                size: e.size,
                mtime: e.mtime,
                comp_size: None,
                method: String::new(),
            })
            .collect(),
        Format::Zip => zip::zip_list(archive_path)?
            .into_iter()
            .map(|z| ListItem {
                path: z.name,
                is_dir: z.is_dir,
                size: z.size,
                mtime: z.mtime,
                comp_size: Some(z.comp_size),
                method: match z.method {
                    0 => "store".into(),
                    8 => "deflate".into(),
                    m => format!("method-{}", m),
                },
            })
            .collect(),
        Format::Tar => tar::tar_index_file(archive_path)?
            .into_iter()
            .map(|t| ListItem {
                path: t.name,
                is_dir: t.is_dir,
                size: t.size,
                mtime: t.mtime,
                comp_size: None,
                method: String::new(),
            })
            .collect(),
        Format::TarGz => {
            let data = fs::read(archive_path).map_err(|e| format!("cannot read: {}", e))?;
            let tb = gzip::gzip_decompress(&data)?;
            let v = tar::tar_list_bytes(&tb)?;
            v.into_iter()
                .map(|t| ListItem {
                    path: t.name,
                    is_dir: t.is_dir,
                    size: t.size,
                    mtime: t.mtime,
                    comp_size: None,
                    method: String::new(),
                })
                .collect()
        }
    };
    Ok((fmt, items))
}

/// Like [`extract`], but reports progress in bytes via `cb(done, total)` and stops with
/// `Ok(None)` when `cancel` is set (files written so far stay on disk; the caller removes them).
pub fn extract_cb(
    archive_path: &Path,
    outdir: &Path,
    password: Option<&str>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<ExtractSummary>, String> {
    use std::sync::atomic::Ordering;
    let head = read_head(archive_path, 512)?;
    let fmt = detect_format(&head)?;
    if password.is_some() && fmt != Format::Fuck {
        return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
    }
    let files = match fmt {
        Format::Fuck => match format::extract_fuck_cb(archive_path, outdir, password, cb, cancel)? {
            Some(n) => n,
            None => return Ok(None),
        },
        Format::Zip => {
            let items = zip::zip_list_from_file(archive_path)?;
            let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
            let rels = archive::validate_extract_paths(&names)?;
            let total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
            fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
            cb(0, total);
            let mut done = 0u64;
            let mut files = 0usize;
            for (it, rel) in items.iter().zip(rels.iter()) {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let dest = outdir.join(rel);
                if it.is_dir {
                    fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
                    continue;
                }
                let bytes = zip::zip_entry_from_file(archive_path, &items, &it.name)?;
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
                }
                fs::write(&dest, &bytes).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
                files += 1;
                done = done.saturating_add(it.size);
                cb(done.min(total), total);
            }
            cb(total, total);
            files
        }
        Format::Tar => match tar_extract_file(archive_path, outdir, cb, cancel)? {
            Some(n) => n,
            None => return Ok(None),
        },
        Format::TarGz => {
            let raw = fs::read(archive_path).map_err(|e| format!("cannot read {}: {}", archive_path.display(), e))?;
            let data = gzip::gzip_decompress(&raw)?;
            match tar_extract_cb(&data, outdir, cb, cancel)? {
                Some(n) => n,
                None => return Ok(None),
            }
        }
    };
    Ok(Some(ExtractSummary { format: fmt, files, outdir: outdir.to_path_buf() }))
}

fn tar_extract_cb(
    data: &[u8],
    outdir: &Path,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<usize>, String> {
    use std::sync::atomic::Ordering;
    let items = tar::tar_list_bytes(data)?;
    let items: Vec<&tar::TarItem> = items
        .iter()
        .filter(|it| {
            let trimmed = it.name.trim_start_matches("./");
            !(trimmed.is_empty() || trimmed == "." || it.name == "." || it.name == "./")
        })
        .collect();
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let rels = archive::validate_extract_paths(&names)?;
    let total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.data.len() as u64).sum();
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    cb(0, total);
    let mut done = 0u64;
    let mut files = 0usize;
    for (it, rel) in items.iter().zip(rels.iter()) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let dest = outdir.join(rel);
        if it.is_dir {
            fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        fs::write(&dest, &it.data).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
        files += 1;
        done = done.saturating_add(it.data.len() as u64);
        cb(done.min(total), total);
    }
    cb(total, total);
    Ok(Some(files))
}

/// File-based tar extraction (reads headers once, then each entry's range on demand).
fn tar_extract_file(
    path: &Path,
    outdir: &Path,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<usize>, String> {
    use std::sync::atomic::Ordering;
    let all = tar::tar_index_file(path)?;
    let items: Vec<&tar::TarIndex> = all
        .iter()
        .filter(|it| {
            let trimmed = it.name.trim_start_matches("./");
            !(trimmed.is_empty() || trimmed == "." || it.name == "." || it.name == "./")
        })
        .collect();
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let rels = archive::validate_extract_paths(&names)?;
    let total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.stored_len as u64).sum();
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    cb(0, total);
    let mut done = 0u64;
    let mut files = 0usize;
    for (it, rel) in items.iter().zip(rels.iter()) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let dest = outdir.join(rel);
        if it.is_dir {
            fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        let bytes = tar::tar_read_index_file(path, &all, &it.name)?;
        fs::write(&dest, &bytes).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
        files += 1;
        done = done.saturating_add(bytes.len() as u64);
        cb(done.min(total), total);
    }
    cb(total, total);
    Ok(Some(files))
}

/// Read one entry's original bytes from any supported archive (for preview etc.).
pub fn read_entry(archive_path: &Path, entry_path: &str, password: Option<&str>) -> Result<Vec<u8>, String> {
    let head = read_head(archive_path, 512)?;
    let fmt = detect_format(&head)?;
    if password.is_some() && fmt != Format::Fuck {
        return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
    }
    match fmt {
        Format::Fuck => format::read_entry_fuck(archive_path, entry_path, password),
        Format::Zip => zip::zip_read_entry(archive_path, entry_path),
        Format::Tar => {
            let items = tar::tar_index_file(archive_path)?;
            tar::tar_read_index_file(archive_path, &items, entry_path)
        }
        Format::TarGz => {
            let data = fs::read(archive_path).map_err(|e| format!("cannot read {}: {}", archive_path.display(), e))?;
            let tb = gzip::gzip_decompress(&data)?;
            tar::tar_read_entry_bytes(&tb, entry_path)
        }
    }
}

/// Read one entry with all cores: payload segments they touch are decoded in parallel (lazy
/// single-threaded decode of a 40+ MB entry takes minutes). `cb(done, total)` reports monotonic
/// progress in original entry bytes. Returns `Ok(None)` when `cancel` is set.
pub fn read_entry_fast(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    let head = read_head(archive_path, 512)?;
    let fmt = detect_format(&head)?;
    if password.is_some() && fmt != Format::Fuck {
        return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
    }
    match fmt {
        Format::Fuck => format::read_entry_parallel(archive_path, entry_path, password, cb, cancel),
        _ => {
            let bytes = read_entry(archive_path, entry_path, password)?;
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(None);
            }
            cb(bytes.len() as u64, bytes.len() as u64);
            Ok(Some(bytes))
        }
    }
}

enum ReaderInner {
    Fuck(FuckLazy),
    /// zip/tar are read on demand from disk: only the index (central directory / tar headers)
    /// is kept in memory, never the whole archive.
    Zip { path: PathBuf, items: Vec<zip::ZipItem> },
    Tar { path: PathBuf, items: Vec<tar::TarIndex> },
    /// tar.gz must stay decompressed in memory (gzip is not seekable).
    TarGz { data: Vec<u8>, items: Vec<tar::TarIndex> },
}

/// Incremental decoder for the two context-mixing codecs (full FCM / FCM-Lite).
enum ActiveFcm {
    Full(fcm::PartialFcm),
    Lite(fcm_lite::PartialFcmLite),
}

impl ActiveFcm {
    fn raw_len(&self) -> usize {
        match self {
            ActiveFcm::Full(p) => p.raw_len(),
            ActiveFcm::Lite(p) => p.raw_len(),
        }
    }
    fn produced_len(&self) -> usize {
        match self {
            ActiveFcm::Full(p) => p.produced_len(),
            ActiveFcm::Lite(p) => p.produced_len(),
        }
    }
    fn ensure_cb(&mut self, target: usize, cb: &mut dyn FnMut(usize, usize) -> bool) -> Result<bool, String> {
        match self {
            ActiveFcm::Full(p) => p.ensure_cb(target, cb),
            ActiveFcm::Lite(p) => p.ensure_cb(target, cb),
        }
    }
    fn slice(&self, start: usize, end: usize) -> Result<&[u8], String> {
        match self {
            ActiveFcm::Full(p) => p.slice(start, end),
            ActiveFcm::Lite(p) => p.slice(start, end),
        }
    }
    fn into_data(self) -> Vec<u8> {
        match self {
            ActiveFcm::Full(p) => p.into_data(),
            ActiveFcm::Lite(p) => p.into_data(),
        }
    }
}

struct FuckLazy {
    entries: Vec<archive::Entry>,
    blob: Vec<u8>,
    segments: Vec<format::PayloadSegment>,
    seg_starts: Vec<u64>,
    /// Fully decoded segment cache (LZC segments and FCM segments that have been decoded to the end).
    decoded: Vec<Option<Vec<u8>>>,
    /// The FCM/FCM-Lite segment currently being decoded incrementally (one at a time).
    active: Option<(usize, ActiveFcm)>,
    /// Total bytes held in `decoded` (bounded by `DECODED_CACHE_MAX`).
    decoded_bytes: usize,
}

/// Upper bound for cached decoded segments in one open `.fuck` session. When exceeded the other
/// cached segments are dropped (they can be decoded again on demand) so memory does not grow
/// without bound while browsing a large archive on a phone.
const DECODED_CACHE_MAX: usize = 48 << 20;

impl FuckLazy {
    fn cache_put(&mut self, si: usize, d: Vec<u8>) {
        if let Some(old) = self.decoded[si].take() {
            self.decoded_bytes = self.decoded_bytes.saturating_sub(old.len());
        }
        self.decoded_bytes = self.decoded_bytes.saturating_add(d.len());
        self.decoded[si] = Some(d);
        if self.decoded_bytes > DECODED_CACHE_MAX {
            for i in 0..self.decoded.len() {
                if i != si {
                    if let Some(old) = self.decoded[i].take() {
                        self.decoded_bytes = self.decoded_bytes.saturating_sub(old.len());
                    }
                }
            }
        }
    }

    fn drop_caches(&mut self) {
        for d in self.decoded.iter_mut() {
            *d = None;
        }
        self.decoded_bytes = 0;
        self.active = None;
    }

    fn seg_index_for(&self, pos: u64) -> Option<usize> {
        let idx = match self.seg_starts.binary_search(&pos) {
            Ok(i) => i,
            Err(i) => i.checked_sub(1)?,
        };
        if pos < self.seg_starts[idx] + self.segments[idx].raw_len {
            Some(idx)
        } else {
            None
        }
    }

    #[allow(dead_code)]
    fn segment_slice(&mut self, si: usize, off: usize, len: usize) -> Result<Vec<u8>, String> {
        self.segment_slice_cb(si, off, len, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    /// Like `segment_slice`, with a progress/cancel callback forwarded to the FCM decoder
    /// (`cb(produced_in_segment, target_in_segment) -> keep_going`). `Ok(None)` means cancelled;
    /// work done so far stays cached for the next call.
    fn segment_slice_cb(
        &mut self,
        si: usize,
        off: usize,
        len: usize,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let seg = self.segments[si].clone();
        if (off as u64 + len as u64) > seg.raw_len {
            return Err("fuck: segment slice out of range".into());
        }
        if seg.codec == format::CODEC_STORE {
            let s = seg.comp_off + off;
            let e = s + len;
            if e > seg.comp_off + seg.comp_len {
                return Err("fuck: store slice out of range".into());
            }
            return Ok(Some(self.blob[s..e].to_vec()));
        }
        if let Some(d) = &self.decoded[si] {
            return Ok(Some(d[off..off + len].to_vec()));
        }
        match seg.codec {
            format::CODEC_LZC => {
                let piece = &self.blob[seg.comp_off..seg.comp_off + seg.comp_len];
                let d = lzc::decompress(piece, seg.raw_len)?;
                if d.len() as u64 != seg.raw_len {
                    return Err("fuck: segment raw length mismatch".into());
                }
                let out = d[off..off + len].to_vec();
                self.cache_put(si, d);
                Ok(Some(out))
            }
            format::CODEC_FCM | format::CODEC_FCM_LITE => {
                let need = off + len;
                let same = matches!(&self.active, Some((a, _)) if *a == si);
                if !same {
                    let piece = &self.blob[seg.comp_off..seg.comp_off + seg.comp_len];
                    let pf = if seg.codec == format::CODEC_FCM {
                        ActiveFcm::Full(fcm::PartialFcm::new(piece)?)
                    } else {
                        ActiveFcm::Lite(fcm_lite::PartialFcmLite::new(piece)?)
                    };
                    if pf.raw_len() as u64 != seg.raw_len {
                        return Err("fuck: segment raw length mismatch".into());
                    }
                    self.active = Some((si, pf));
                }
                let mut finished = false;
                let out;
                {
                    let pf = &mut self.active.as_mut().unwrap().1;
                    if !pf.ensure_cb(need, cb)? {
                        return Ok(None);
                    }
                    out = pf.slice(off, need)?.to_vec();
                    if pf.produced_len() as u64 == seg.raw_len {
                        finished = true;
                    }
                }
                if finished {
                    if let Some((_, pf)) = self.active.take() {
                        self.cache_put(si, pf.into_data());
                    }
                }
                Ok(Some(out))
            }
            other => Err(format!("fuck: unsupported segment codec {}", other)),
        }
    }

    #[allow(dead_code)]
    fn read_range(&mut self, start: u64, size: u64) -> Result<Vec<u8>, String> {
        self.read_range_cb(start, size, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    /// Read `size` bytes at `start` of the solid stream. `cb(done, total)` reports progress
    /// across the whole requested range (monotonic; a multi-segment read no longer restarts
    /// at 0 on every segment); returning `false` cancels and returns `Ok(None)`.
    fn read_range_cb(
        &mut self,
        start: u64,
        size: u64,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let end = start
            .checked_add(size)
            .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        let total = usize::try_from(size).map_err(|_| "fuck: entry too large".to_string())?;
        let mut out = Vec::with_capacity(total.min(64 << 20));
        let mut pos = start;
        let mut base = 0usize; // bytes of the requested range covered by finished segments
        while pos < end {
            let si = self
                .seg_index_for(pos)
                .ok_or_else(|| "fuck: entry outside payload segments".to_string())?;
            let seg_start = self.seg_starts[si];
            let seg_raw = self.segments[si].raw_len;
            let off = (pos - seg_start) as usize;
            let seg_end = seg_start + seg_raw;
            let take_end = end.min(seg_end);
            let len = (take_end - pos) as usize;
            let piece = {
                // The FCM decoders speak (produced_in_segment, target_in_segment). Decoding this
                // segment has to produce `need = off + len` raw bytes (off bytes before the range
                // are pre-roll); map that work proportionally onto `len` range bytes so the bar
                // moves from the very first byte instead of sitting at 0% until the range start.
                let need = off + len;
                let mut seg_cb = |produced: usize, _target: usize| {
                    let in_seg = if need == 0 {
                        0
                    } else {
                        ((len as u128 * produced.min(need) as u128) / need as u128) as usize
                    };
                    cb(base + in_seg, total)
                };
                self.segment_slice_cb(si, off, len, &mut seg_cb)?
            };
            let Some(piece) = piece else {
                return Ok(None);
            };
            out.extend_from_slice(&piece);
            pos = take_end;
            base += len;
            // store / LZC / cached segments never hit the FCM callback: report completion here.
            if !cb(base, total) {
                return Ok(None);
            }
        }
        Ok(Some(out))
    }

    /// Rough single-core ETA in seconds for producing the first `need` bytes of `name`
    /// (FCM ≈ 0.3 MB/s, FCM-Lite ≈ 0.9 MB/s; at least 1 second).
    fn entry_decode_eta_secs(&self, name: &str, need: u64) -> u64 {
        let Some(e) = self.entries.iter().find(|e| e.path == name) else { return 1 };
        let total = e.size.min(need);
        let end = e.stream_offset.saturating_add(total);
        let mut pos = e.stream_offset;
        let (mut fcm, mut lite) = (0u64, 0u64);
        while pos < end {
            let Some(si) = self.seg_index_for(pos) else { break };
            let seg = &self.segments[si];
            let seg_start = self.seg_starts[si];
            let seg_end = seg_start.saturating_add(seg.raw_len);
            let take_end = end.min(seg_end);
            if self.decoded[si].is_none() {
                let want = (take_end - seg_start) as usize;
                let produced = match &self.active {
                    Some((a, pf)) if *a == si => pf.produced_len(),
                    _ => 0,
                };
                if want > produced {
                    let c = (want - produced) as u64;
                    if seg.codec == format::CODEC_FCM {
                        fcm = fcm.saturating_add(c);
                    } else if seg.codec == format::CODEC_FCM_LITE {
                        lite = lite.saturating_add(c);
                    }
                }
            }
            pos = take_end;
        }
        let secs = fcm.saturating_add(299_999) / 300_000 + lite.saturating_add(899_999) / 900_000;
        secs.max(1)
    }

    /// Raw bytes the FCM decoders must still produce before the first `need` bytes of this
    /// entry are available (0 for stored/LZC data or already-decoded segments). Also used as a
    /// time proxy: one FCM core decodes roughly 0.3 MB/s on a laptop.
    fn entry_decode_cost_prefix(&self, name: &str, need: u64) -> u64 {
        self.entry_decode_cost_segments(name, need).0
    }

    /// Whole-entry estimate, see [`FuckLazy::entry_decode_cost_prefix`].
    fn entry_decode_cost(&self, name: &str) -> u64 {
        let size = self.entries.iter().find(|e| e.path == name).map(|e| e.size).unwrap_or(0);
        self.entry_decode_cost_prefix(name, size)
    }

    /// (total, largest single segment) of the FCM bytes that must be decoded before the first
    /// `need` bytes of `name` are available. Decoding in parallel only pays off when the work
    /// spans several segments: expected speedup ≈ total / largest.
    fn entry_decode_cost_segments(&self, name: &str, need: u64) -> (u64, u64) {
        let Some(e) = self.entries.iter().find(|e| e.path == name) else { return (0, 0) };
        let total = e.size.min(need);
        let end = e.stream_offset.saturating_add(total);
        let mut pos = e.stream_offset;
        let mut sum = 0u64;
        let mut max_seg = 0u64;
        while pos < end {
            let Some(si) = self.seg_index_for(pos) else { break };
            let seg = &self.segments[si];
            let seg_start = self.seg_starts[si];
            let seg_end = seg_start.saturating_add(seg.raw_len);
            let take_end = end.min(seg_end);
            if matches!(seg.codec, format::CODEC_FCM | format::CODEC_FCM_LITE) && self.decoded[si].is_none() {
                let want = (take_end - seg_start) as usize;
                let produced = match &self.active {
                    Some((a, pf)) if *a == si => pf.produced_len(),
                    _ => 0,
                };
                if want > produced {
                    let c = (want - produced) as u64;
                    sum = sum.saturating_add(c);
                    max_seg = max_seg.max(c);
                }
            }
            pos = take_end;
        }
        (sum, max_seg)
    }

    #[allow(dead_code)]
    fn read_entry(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.read_entry_cb(name, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    /// Cancellable read. `cb(done_in_entry, entry_size)` reports monotonic progress across the
    /// whole entry (no longer per segment); returning `false` aborts and returns `Ok(None)`.
    fn read_entry_cb(
        &mut self,
        name: &str,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let e = self
            .entries
            .iter()
            .find(|e| e.path == name)
            .cloned()
            .ok_or_else(|| format!("entry not found: {}", name))?;
        if e.is_dir {
            return Err("entry is a directory".into());
        }
        let Some(raw) = self.read_range_cb(e.stream_offset, e.size, cb)? else {
            return Ok(None);
        };
        finish_entry_verify(&e, raw).map(Some)
    }

    /// Preview read: produce at most `max_bytes` of the entry, stopping the decode as soon as
    /// the prefix is available (a huge text/binary file never waits for its tail). If the entry
    /// fits in `max_bytes` the inverse filter + CRC32 + SHA-256 are verified (`complete = true`);
    /// a truncated prefix is returned best-effort (`complete = false`).
    fn preview_entry_cb(
        &mut self,
        name: &str,
        max_bytes: usize,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<PreviewRead>, String> {
        let e = self
            .entries
            .iter()
            .find(|e| e.path == name)
            .cloned()
            .ok_or_else(|| format!("entry not found: {}", name))?;
        if e.is_dir {
            return Err("entry is a directory".into());
        }
        if e.filter != bcj::FILTER_NONE && e.filter != bcj::FILTER_X86 {
            return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
        }
        // Validate the whole declared range, not just the prefix: a malformed entry claiming
        // bytes past the end of the payload must not yield a (CRC-invalid) prefix preview.
        let total_raw = self
            .segments
            .iter()
            .try_fold(0u64, |a, s| a.checked_add(s.raw_len))
            .ok_or_else(|| "fuck: payload raw length overflow".to_string())?;
        let end = e
            .stream_offset
            .checked_add(e.size)
            .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        if end > total_raw {
            return Err(format!("fuck: entry {} out of range", e.path));
        }
        let whole = e.size <= max_bytes as u64;
        let want = if whole { e.size } else { max_bytes as u64 };
        let total_size = e.size;
        let Some(raw) = self.read_range_cb(e.stream_offset, want, cb)? else {
            return Ok(None);
        };
        if whole {
            let bytes = finish_entry_verify(&e, raw)?;
            Ok(Some(PreviewRead { bytes, complete: true, total_size }))
        } else {
            // Best-effort inverse filter on the prefix (an x86 jump straddling the cut may be
            // wrong; harmless for preview).
            let bytes = if e.filter == bcj::FILTER_X86 {
                let mut v = raw;
                bcj::x86_backward(&mut v);
                v
            } else {
                raw
            };
            Ok(Some(PreviewRead { bytes, complete: false, total_size }))
        }
    }
}

/// Result of a preview read: `bytes` may be only a prefix of the entry (`complete == false`);
/// `total_size` is the real uncompressed entry size.
pub struct PreviewRead {
    pub bytes: Vec<u8>,
    pub complete: bool,
    pub total_size: u64,
}

/// Inverse per-file filter + CRC32 + SHA-256 verification shared by every full-entry reader.
fn finish_entry_verify(e: &archive::Entry, raw: Vec<u8>) -> Result<Vec<u8>, String> {
    let data = if e.filter == bcj::FILTER_X86 {
        let mut v = raw;
        bcj::x86_backward(&mut v);
        v
    } else if e.filter == bcj::FILTER_NONE {
        raw
    } else {
        return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
    };
    if crc::crc32(&data) != e.crc32 {
        return Err(format!("fuck: crc mismatch for {}", e.path));
    }
    if crc::sha256(&data) != e.sha256 {
        return Err(format!("fuck: sha256 mismatch for {}", e.path));
    }
    Ok(data)
}

/// An opened archive that reads entries lazily: for `.fuck` only the requested byte range is
/// decoded (FCM segments are decoded incrementally up to the needed offset and cached), so
/// previewing a file no longer decompresses the whole archive.
pub struct ArchiveReader {
    inner: ReaderInner,
}

impl ArchiveReader {
    pub fn open(path: &Path, password: Option<&str>) -> Result<ArchiveReader, String> {
        let head = read_head(path, 512)?;
        let fmt = detect_format(&head)?;
        if password.is_some() && fmt != Format::Fuck {
            return Err(format!("密码只支持 .fuck 格式（{} 格式不支持加密）", fmt.label()));
        }
        let inner = match fmt {
            Format::Fuck => {
                let (entries, blob, segments) = format::open_fuck_payload(path, password)?;
                let mut seg_starts = Vec::with_capacity(segments.len());
                let mut acc = 0u64;
                for s in &segments {
                    seg_starts.push(acc);
                    acc = acc.saturating_add(s.raw_len);
                }
                let decoded = (0..segments.len()).map(|_| None).collect();
                ReaderInner::Fuck(FuckLazy {
                    entries,
                    blob,
                    segments,
                    seg_starts,
                    decoded,
                    active: None,
                    decoded_bytes: 0,
                })
            }
            Format::Zip => {
                let items = zip::zip_list_from_file(path)?;
                ReaderInner::Zip { path: path.to_path_buf(), items }
            }
            Format::Tar => {
                let items = tar::tar_index_file(path)?;
                ReaderInner::Tar { path: path.to_path_buf(), items }
            }
            Format::TarGz => {
                // gzip streams cannot be indexed without decompressing; gzip_decompress enforces
                // the decompression budget (and a tighter cap on iOS) so a tiny bomb is refused.
                let raw = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
                let data = gzip::gzip_decompress(&raw)?;
                let items = tar::parse_tar_index(&data)?;
                ReaderInner::TarGz { data, items }
            }
        };
        Ok(ArchiveReader { inner })
    }

    pub fn read_entry(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.read_entry_cb(name, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    /// Bytes of FCM data that must still be decoded before `name` can be read (0 = instant/cached).
    pub fn entry_decode_cost(&mut self, name: &str) -> u64 {
        match &self.inner {
            ReaderInner::Fuck(lz) => lz.entry_decode_cost(name),
            _ => 0,
        }
    }

    /// Raw FCM bytes that must still be decoded before the first `need` bytes of `name` are ready.
    pub fn entry_decode_cost_prefix(&mut self, name: &str, need: u64) -> u64 {
        match &self.inner {
            ReaderInner::Fuck(lz) => lz.entry_decode_cost_prefix(name, need),
            _ => 0,
        }
    }

    /// (total, largest single segment) FCM decode cost for the first `need` bytes of `name`.
    pub fn entry_decode_cost_segments(&mut self, name: &str, need: u64) -> (u64, u64) {
        match &self.inner {
            ReaderInner::Fuck(lz) => lz.entry_decode_cost_segments(name, need),
            _ => (0, 0),
        }
    }

    /// Rough single-core ETA in seconds for the first `need` bytes of `name` (>= 1).
    pub fn entry_decode_eta_secs(&mut self, name: &str, need: u64) -> u64 {
        match &self.inner {
            ReaderInner::Fuck(lz) => lz.entry_decode_eta_secs(name, need),
            _ => 1,
        }
    }

    /// Cancellable read; `cb(done_in_entry, entry_size)` reports monotonic progress and cancels
    /// when it returns `false` (result is `Ok(None)`).
    pub fn read_entry_cb(
        &mut self,
        name: &str,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        match &mut self.inner {
            ReaderInner::Fuck(lz) => lz.read_entry_cb(name, cb),
            ReaderInner::Zip { path, items } => zip::zip_entry_from_file(path, items, name).map(Some),
            ReaderInner::Tar { path, items } => tar::tar_read_index_file(path, items, name).map(Some),
            ReaderInner::TarGz { data, items } => {
                let it = items
                    .iter()
                    .find(|i| i.name == name)
                    .ok_or_else(|| format!("tar: entry not found: {}", name))?;
                if it.is_dir {
                    return Err("entry is a directory".into());
                }
                Ok(Some(data[it.offset..it.offset + it.stored_len].to_vec()))
            }
        }
    }

    /// Drop cached decoded segments (called on iOS memory warnings).
    pub fn drop_caches(&mut self) {
        if let ReaderInner::Fuck(lz) = &mut self.inner {
            lz.drop_caches();
        }
    }

    /// Preview read; see [`FuckLazy::preview_entry_cb`]. zip/tar entries are read as a prefix
    /// only (stored slice / streaming prefix inflate / range read) — the whole entry is never
    /// materialised just to show its first bytes.
    pub fn preview_entry_cb(
        &mut self,
        name: &str,
        max_bytes: usize,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<PreviewRead>, String> {
        match &mut self.inner {
            ReaderInner::Fuck(lz) => lz.preview_entry_cb(name, max_bytes, cb),
            ReaderInner::Zip { path, items } => {
                let (bytes, complete, total_size) = zip::zip_preview_from_file(path, items, name, max_bytes)?;
                Ok(Some(PreviewRead { bytes, complete, total_size }))
            }
            ReaderInner::Tar { path, items } => {
                let (bytes, complete, total_size) = tar::tar_preview_index_file(path, items, name, max_bytes)?;
                Ok(Some(PreviewRead { bytes, complete, total_size }))
            }
            ReaderInner::TarGz { data, items } => {
                let it = items
                    .iter()
                    .find(|i| i.name == name)
                    .ok_or_else(|| format!("tar: entry not found: {}", name))?;
                if it.is_dir {
                    return Err("entry is a directory".into());
                }
                let want = it.stored_len.min(max_bytes);
                let bytes = data[it.offset..it.offset + want].to_vec();
                let complete = it.stored_len <= max_bytes;
                Ok(Some(PreviewRead { bytes, complete, total_size: it.size.max(it.stored_len as u64) }))
            }
        }
    }
}

#[allow(dead_code)]
fn truncate_preview(mut full: Vec<u8>, max_bytes: usize) -> PreviewRead {
    let total_size = full.len() as u64;
    if full.len() > max_bytes {
        full.truncate(max_bytes);
        PreviewRead { bytes: full, complete: false, total_size }
    } else {
        PreviewRead { bytes: full, complete: true, total_size }
    }
}
