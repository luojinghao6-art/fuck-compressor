//! fuck-core: self-developed compression engine + .fuck container + zip/tar/tar.gz compatibility.

pub mod archive;
pub mod bcj;
pub mod crc;
pub mod crypto;
pub mod deflate;
pub mod fcm;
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
    cb: &mut dyn FnMut(u64, u64),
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
    Fuck { entries: Vec<archive::Entry>, solid: Vec<u8> },
    Zip { data: Vec<u8>, items: Vec<zip::ZipItem> },
    Tar { data: Vec<u8> },
}

/// An opened archive whose decoded contents are cached in memory, so reading several entries
/// (e.g. for preview) is instant instead of decompressing the whole archive each time.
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
                let (entries, solid) = format::read_all_fuck(path, password)?;
                ReaderInner::Fuck { entries, solid }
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

    pub fn read_entry(&self, name: &str) -> Result<Vec<u8>, String> {
        match &self.inner {
            ReaderInner::Fuck { entries, solid } => format::entry_from_solid(entries, solid, name),
            ReaderInner::Zip { data, items } => zip::zip_entry_from(data, items, name),
            ReaderInner::Tar { data } => tar::tar_read_entry_bytes(data, name),
        }
    }
}
