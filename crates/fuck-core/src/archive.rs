//! Archive entries and input collection.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::crc::{crc32, sha256};

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,       // forward-slash archive path; dirs end with '/'
    pub is_dir: bool,
    pub mtime: u64,
    pub size: u64,
    pub crc32: u32,
    pub sha256: [u8; 32],
    pub stream_offset: u64, // offset inside the uncompressed solid stream
    pub filter: u8,         // pre-compression filter applied to data (bcj::FILTER_*)
    pub data: Vec<u8>,      // file contents (empty for dirs)
}

pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn mtime_of(md: &fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn collect_dir(dir: &Path, arc_prefix: &str, out: &mut Vec<Entry>) -> Result<(), String> {
    let md = fs::metadata(dir).map_err(|e| format!("cannot stat {}: {}", dir.display(), e))?;
    out.push(Entry {
        path: format!("{}/", arc_prefix.trim_end_matches('/')),
        is_dir: true,
        mtime: mtime_of(&md),
        size: 0,
        crc32: 0,
        sha256: [0u8; 32],
        stream_offset: 0,
        filter: 0,
        data: Vec::new(),
    });
    let mut items: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("cannot read dir {}: {}", dir.display(), e))?
        .filter_map(|r| r.ok().map(|e| e.path()))
        .collect();
    items.sort();
    for item in items {
        let name = item
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let arc = format!("{}/{}", arc_prefix.trim_end_matches('/'), name);
        let md = fs::symlink_metadata(&item).map_err(|e| format!("cannot stat {}: {}", item.display(), e))?;
        if md.is_dir() {
            collect_dir(&item, &arc, out)?;
        } else if md.is_file() {
            let data = fs::read(&item).map_err(|e| format!("cannot read {}: {}", item.display(), e))?;
            out.push(Entry {
                path: arc,
                is_dir: false,
                mtime: mtime_of(&md),
                size: data.len() as u64,
                crc32: crc32(&data),
                sha256: sha256(&data),
                stream_offset: 0,
                filter: 0,
                data,
            });
        }
        // symlinks / devices skipped in v1
    }
    Ok(())
}

/// Collect input paths into entries. Returns entries sorted by path; file data loaded in memory.
/// Top-level name collisions between inputs are auto-renamed ("name (2)") instead of dropping data.
pub fn collect_inputs(inputs: &[PathBuf]) -> Result<Vec<Entry>, String> {
    if inputs.is_empty() {
        return Err("no input files".into());
    }
    let mut out: Vec<Entry> = Vec::new();
    let mut used_top: Vec<String> = Vec::new();
    for inp in inputs {
        let md = fs::symlink_metadata(inp).map_err(|e| format!("cannot stat {}: {}", inp.display(), e))?;
        let base_name = inp
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        let mut name = base_name.clone();
        let mut n = 2u32;
        while used_top.iter().any(|u| u == &name.to_lowercase()) {
            name = match base_name.rfind('.') {
                Some(dot) if dot > 0 => format!("{} ({}){}", &base_name[..dot], n, &base_name[dot..]),
                _ => format!("{} ({})", base_name, n),
            };
            n += 1;
        }
        used_top.push(name.to_lowercase());
        if md.is_dir() {
            collect_dir(inp, &name, &mut out)?;
        } else if md.is_file() {
            let data = fs::read(inp).map_err(|e| format!("cannot read {}: {}", inp.display(), e))?;
            out.push(Entry {
                path: name,
                is_dir: false,
                mtime: mtime_of(&md),
                size: data.len() as u64,
                crc32: crc32(&data),
                sha256: sha256(&data),
                stream_offset: 0,
                filter: 0,
                data,
            });
        } else {
            return Err(format!("{} is not a regular file or directory", inp.display()));
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Order files for the solid stream: grouped by extension then path.
pub fn solid_order(entries: &[Entry]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..entries.len()).filter(|&i| !entries[i].is_dir).collect();
    idx.sort_by(|&a, &b| {
        let ea = Path::new(&entries[a].path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let eb = Path::new(&entries[b].path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        ea.cmp(&eb).then(entries[a].path.cmp(&entries[b].path))
    });
    idx
}

/// Assign stream offsets and build the solid stream buffer.
pub fn build_solid_stream(entries: &mut [Entry]) -> Vec<u8> {
    let order = solid_order(entries);
    let total: usize = order.iter().map(|&i| entries[i].data.len()).sum();
    let mut stream = Vec::with_capacity(total);
    // map idx -> position in order
    let mut offs = vec![0u64; entries.len()];
    for &i in &order {
        offs[i] = stream.len() as u64;
        stream.extend_from_slice(&entries[i].data);
    }
    for i in 0..entries.len() {
        entries[i].stream_offset = offs[i];
    }
    stream
}

/// Serialize the index.
pub fn encode_index(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        let pb = e.path.as_bytes();
        out.extend_from_slice(&(pb.len() as u32).to_le_bytes());
        out.extend_from_slice(pb);
        out.push(if e.is_dir { 1 } else { 0 });
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&e.mtime.to_le_bytes());
        out.extend_from_slice(&e.stream_offset.to_le_bytes());
        out.push(e.filter);
        out.extend_from_slice(&e.crc32.to_le_bytes());
        out.extend_from_slice(&e.sha256);
    }
    out
}

pub fn decode_index(data: &[u8]) -> Result<Vec<Entry>, String> {
    let mut pos = 0usize;
    fn take<'a>(d: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
        if *pos + n > d.len() {
            return Err("index truncated".into());
        }
        let s = &d[*pos..*pos + n];
        *pos += n;
        Ok(s)
    }
    let n = u32::from_le_bytes(take(data, &mut pos, 4)?.try_into().unwrap()) as usize;
    if n > 10_000_000 {
        return Err("index entry count too large".into());
    }
    let mut out = Vec::with_capacity(n.min(100_000));
    for _ in 0..n {
        let plen = u32::from_le_bytes(take(data, &mut pos, 4)?.try_into().unwrap()) as usize;
        if plen > 65536 {
            return Err("index path too long".into());
        }
        let path = String::from_utf8(take(data, &mut pos, plen)?.to_vec())
            .map_err(|_| "index path not utf8".to_string())?;
        let is_dir = take(data, &mut pos, 1)?[0] != 0;
        let size = u64::from_le_bytes(take(data, &mut pos, 8)?.try_into().unwrap());
        let mtime = u64::from_le_bytes(take(data, &mut pos, 8)?.try_into().unwrap());
        let stream_offset = u64::from_le_bytes(take(data, &mut pos, 8)?.try_into().unwrap());
        let filter = take(data, &mut pos, 1)?[0];
        if filter > 1 {
            return Err(format!("index: unknown filter id {}", filter));
        }
        let crc = u32::from_le_bytes(take(data, &mut pos, 4)?.try_into().unwrap());
        let mut sha = [0u8; 32];
        sha.copy_from_slice(take(data, &mut pos, 32)?);
        out.push(Entry {
            path,
            is_dir,
            mtime,
            size,
            crc32: crc,
            sha256: sha,
            stream_offset,
            filter,
            data: Vec::new(),
        });
    }
    Ok(out)
}

/// Sanitize an archive path for extraction; returns the relative safe path or an error.
/// Platform rules: absolute paths, `..` components, empty paths and backslashes are always
/// rejected. Windows additionally rejects drive letters/colons, trailing dots/spaces and
/// reserved device names (CON, NUL, ...); on POSIX (Linux/Android) those are legal file names.
pub fn sanitize_path(p: &str) -> Result<PathBuf, String> {
    let p = p.replace('\\', "/");
    if p.starts_with('/') {
        return Err(format!("unsafe archive path: {}", p));
    }
    #[cfg(windows)]
    if p.contains(':') {
        return Err(format!("unsafe archive path: {}", p));
    }
    let mut out = PathBuf::new();
    for comp in p.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." {
            return Err(format!("unsafe archive path: {}", p));
        }
        #[cfg(windows)]
        {
            if comp.ends_with('.') || comp.ends_with(' ') {
                return Err(format!("unsafe archive path (trailing dot/space): {}", p));
            }
            let stem = comp.split('.').next().unwrap_or("").to_ascii_uppercase();
            const RESERVED: [&str; 22] = [
                "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
                "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
            ];
            if RESERVED.contains(&stem.as_str()) {
                return Err(format!("unsafe archive path (reserved device name): {}", p));
            }
        }
        out.push(comp);
    }
    if out.as_os_str().is_empty() {
        return Err(format!("empty archive path: {}", p));
    }
    Ok(out)
}

/// Validate all archive paths before extraction (all-or-nothing, no partial writes).
/// On case-insensitive file systems (Windows, iOS/macOS APFS default) also rejects
/// case-insensitive collisions at any directory level, so `A.txt` + `a.txt` cannot silently
/// overwrite each other. Linux/Android (case-sensitive) keeps both.
const CASE_INSENSITIVE_FS: bool = cfg!(any(windows, target_os = "ios", target_os = "macos"));

pub fn validate_extract_paths(paths: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut casing: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let rel = sanitize_path(p)?;
        if CASE_INSENSITIVE_FS {
            let comps: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
            let mut lower_acc = String::new();
            let mut actual_acc = String::new();
            for c in &comps {
                if !lower_acc.is_empty() {
                    lower_acc.push('/');
                    actual_acc.push('/');
                }
                lower_acc.push_str(&c.to_lowercase());
                actual_acc.push_str(c);
                match casing.get(&lower_acc) {
                    Some(prev) if prev != &actual_acc => {
                        return Err(format!(
                            "refusing to extract '{}': case-insensitive name collision with '{}'",
                            actual_acc, prev
                        ));
                    }
                    Some(_) => {}
                    None => {
                        casing.insert(lower_acc.clone(), actual_acc.clone());
                    }
                }
            }
        }
        out.push(rel);
    }
    Ok(out)
}
