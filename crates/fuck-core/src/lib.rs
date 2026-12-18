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
        Format::Tar => tar::tar_list(archive_path)?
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
        Format::Tar => tar::tar_read_entry(archive_path, entry_path),
        Format::TarGz => {
            let data = fs::read(archive_path).map_err(|e| format!("cannot read {}: {}", archive_path.display(), e))?;
            let tb = gzip::gzip_decompress(&data)?;
            tar::tar_read_entry_bytes(&tb, entry_path)
        }
    }
}

enum ReaderInner {
    Fuck(FuckLazy),
    Zip { data: Vec<u8>, items: Vec<zip::ZipItem> },
    Tar { data: Vec<u8> },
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
}

impl FuckLazy {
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
                self.decoded[si] = Some(d);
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
                        self.decoded[si] = Some(pf.into_data());
                    }
                }
                Ok(Some(out))
            }
            other => Err(format!("fuck: unsupported segment codec {}", other)),
        }
    }

    fn read_range(&mut self, start: u64, size: u64) -> Result<Vec<u8>, String> {
        self.read_range_cb(start, size, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    fn read_range_cb(
        &mut self,
        start: u64,
        size: u64,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let end = start
            .checked_add(size)
            .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        let mut out = Vec::with_capacity((size as usize).min(64 << 20));
        let mut pos = start;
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
            let Some(piece) = self.segment_slice_cb(si, off, len, cb)? else {
                return Ok(None);
            };
            out.extend_from_slice(&piece);
            pos = take_end;
        }
        Ok(Some(out))
    }

    /// Estimated number of FCM-compressed bytes that still have to be decoded before this entry
    /// can be read (0 for stored/LZC data or already-decoded segments).
    fn entry_decode_cost(&self, name: &str) -> u64 {
        let Some(e) = self.entries.iter().find(|e| e.path == name) else { return 0 };
        let end = e.stream_offset.saturating_add(e.size);
        let mut pos = e.stream_offset;
        let mut cost = 0u64;
        while pos < end {
            let Some(si) = self.seg_index_for(pos) else { break };
            let seg = &self.segments[si];
            let seg_start = self.seg_starts[si];
            let seg_end = seg_start.saturating_add(seg.raw_len);
            let take_end = end.min(seg_end);
            if matches!(seg.codec, format::CODEC_FCM | format::CODEC_FCM_LITE) && self.decoded[si].is_none() {
                let need = (take_end - seg_start) as usize;
                let produced = match &self.active {
                    Some((a, pf)) if *a == si => pf.produced_len(),
                    _ => 0,
                };
                if need > produced {
                    cost = cost.saturating_add((need - produced) as u64);
                }
            }
            pos = take_end;
        }
        cost
    }

    fn read_entry(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.read_entry_cb(name, &mut |_, _| true)?
            .ok_or_else(|| "fuck: decode cancelled".to_string())
    }

    /// Cancellable read. `cb(produced_in_current_segment, target_in_current_segment)` reports
    /// decode progress for slow (FCM) segments; returning `false` aborts and returns `Ok(None)`.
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
        Ok(Some(data))
    }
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
                })
            }
            Format::Zip => {
                let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
                let items = zip::parse_zip_central(&data)?;
                ReaderInner::Zip { data, items }
            }
            Format::Tar => {
                let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
                ReaderInner::Tar { data }
            }
            Format::TarGz => {
                let raw = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
                let data = gzip::gzip_decompress(&raw)?;
                ReaderInner::Tar { data }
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

    /// Cancellable read; `cb(produced_in_segment, target_in_segment)` reports progress for
    /// slow FCM segments and cancels when it returns `false` (result is `Ok(None)`).
    pub fn read_entry_cb(
        &mut self,
        name: &str,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Option<Vec<u8>>, String> {
        match &mut self.inner {
            ReaderInner::Fuck(lz) => lz.read_entry_cb(name, cb),
            ReaderInner::Zip { data, items } => zip::zip_entry_from(data, items, name).map(Some),
            ReaderInner::Tar { data } => tar::tar_read_entry_bytes(data, name).map(Some),
        }
    }
}
