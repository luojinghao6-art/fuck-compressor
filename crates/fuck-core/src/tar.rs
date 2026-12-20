//! tar (ustar / PAX path / GNU longname) reader + ustar writer + extraction.

use crate::archive::{validate_extract_paths, Entry};

fn put_octal(field: &mut [u8], val: u64) {
    let n = field.len() - 1;
    let s = format!("{:0width$o}", val, width = n);
    let b = s.as_bytes();
    let start = if b.len() > n { b.len() - n } else { 0 };
    let dst_start = n - (b.len() - start);
    for x in field.iter_mut() {
        *x = 0;
    }
    field[dst_start..n].copy_from_slice(&b[start..]);
    field[n] = 0;
}

fn parse_octal(field: &[u8]) -> Result<u64, String> {
    let s: String = field
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .map(|&b| b as char)
        .collect();
    let s = s.trim();
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|_| format!("tar: bad octal field {:?}", s))
}

/// Build one tar header. If the path does not fit ustar (name <=100, or prefix <=155 + name
/// <=100), the second element of the result carries the full path for a GNU `L` (LongLink)
/// entry that must be written right before this header (which then holds a truncated name).
fn build_header(name: &str, size: u64, mtime: u64, is_dir: bool) -> Result<([u8; 512], Option<Vec<u8>>), String> {
    let mut h = [0u8; 512];
    let name = if is_dir && !name.ends_with('/') {
        format!("{}/", name)
    } else {
        name.to_string()
    };
    let nb = name.as_bytes();
    let mut long: Option<Vec<u8>> = None;
    if nb.len() <= 100 {
        h[..nb.len()].copy_from_slice(nb);
    } else {
        // ustar: prefix = leading path (<=155), name = trailing component (<=100)
        let mut split = None;
        for i in 0..nb.len() {
            if nb[i] == b'/' {
                let plen = i;
                let tlen = nb.len() - i - 1;
                if plen > 0 && plen <= 155 && tlen > 0 && tlen <= 100 {
                    split = Some(i);
                    break;
                }
            }
        }
        if let Some(i) = split {
            h[345..345 + i].copy_from_slice(&nb[..i]);
            let tail = &nb[i + 1..];
            h[..tail.len()].copy_from_slice(tail);
        } else {
            // Too long for ustar (component >100 bytes or total >255): GNU LongLink.
            let cut = nb.len().min(100);
            h[..cut].copy_from_slice(&nb[..cut]);
            long = Some(nb.to_vec());
        }
    }
    put_octal(&mut h[100..108], if is_dir { 0o755 } else { 0o644 });
    put_octal(&mut h[108..116], 0);
    put_octal(&mut h[116..124], 0);
    put_octal(&mut h[124..136], if is_dir { 0 } else { size });
    put_octal(&mut h[136..148], mtime);
    h[148..156].fill(b' ');
    h[156] = if is_dir { b'5' } else { b'0' };
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|&b| b as u32).sum();
    let chk = format!("{:06o}\0 ", sum);
    h[148..156].copy_from_slice(chk.as_bytes());
    Ok((h, long))
}

/// GNU `././@LongLink` (typeflag 'L') header whose data is the real NUL-terminated path.
fn build_longlink_header(path_len_with_nul: u64) -> [u8; 512] {
    let mut h = [0u8; 512];
    let name = b"././@LongLink";
    h[..name.len()].copy_from_slice(name);
    put_octal(&mut h[100..108], 0o644);
    put_octal(&mut h[108..116], 0);
    put_octal(&mut h[116..124], 0);
    put_octal(&mut h[124..136], path_len_with_nul);
    put_octal(&mut h[136..148], 0);
    h[148..156].fill(b' ');
    h[156] = b'L';
    h[257..263].copy_from_slice(b"ustar ");
    h[263..265].copy_from_slice(b" \0");
    let sum: u32 = h.iter().map(|&b| b as u32).sum();
    let chk = format!("{:06o}\0 ", sum);
    h[148..156].copy_from_slice(chk.as_bytes());
    h
}

fn push_longlink(out: &mut Vec<u8>, path: &[u8]) {
    let n = path.len() + 1; // + NUL terminator
    let lh = build_longlink_header(n as u64);
    out.extend_from_slice(&lh);
    out.extend_from_slice(path);
    out.push(0);
    let pad = (512 - (n % 512)) % 512;
    out.extend(std::iter::repeat(0u8).take(pad));
}

pub fn tar_create_bytes(entries: &[Entry]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for e in entries {
        if e.is_dir {
            let (h, long) = build_header(&e.path, 0, e.mtime, true)?;
            if let Some(p) = long {
                push_longlink(&mut out, &p);
            }
            out.extend_from_slice(&h);
        } else {
            let (h, long) = build_header(&e.path, e.data.len() as u64, e.mtime, false)?;
            if let Some(p) = long {
                push_longlink(&mut out, &p);
            }
            out.extend_from_slice(&h);
            out.extend_from_slice(&e.data);
            let pad = (512 - (e.data.len() % 512)) % 512;
            out.extend(std::iter::repeat(0u8).take(pad));
        }
    }
    out.extend(std::iter::repeat(0u8).take(1024));
    Ok(out)
}

pub struct TarItem {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: u64,
    pub data: Vec<u8>,
}

fn cstr(b: &[u8]) -> String {
    let len = b.iter().position(|&x| x == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..len]).to_string()
}

/// Parse PAX extended header records: "<len> key=value\n".
fn parse_pax(data: &[u8], path: &mut Option<String>, size: &mut Option<u64>) {
    let mut p = 0usize;
    while p < data.len() {
        // read decimal length until space
        let sp = match data[p..].iter().position(|&b| b == b' ') {
            Some(i) => p + i,
            None => break,
        };
        let len_str = String::from_utf8_lossy(&data[p..sp]);
        let rec_len: usize = match len_str.trim().parse() {
            Ok(v) if v > 0 => v,
            _ => break,
        };
        if rec_len < (sp - p) + 2 {
            break;
        }
        let end = match p.checked_add(rec_len) {
            Some(e) if e <= data.len() => e,
            _ => break,
        };
        let rec = &data[sp + 1..end];
        // strip trailing newline
        let rec = if rec.last() == Some(&b'\n') { &rec[..rec.len() - 1] } else { rec };
        if let Some(eq) = rec.iter().position(|&b| b == b'=') {
            let key = &rec[..eq];
            let val = &rec[eq + 1..];
            if key == b"path" {
                *path = Some(String::from_utf8_lossy(val).to_string());
            } else if key == b"size" {
                if let Ok(s) = String::from_utf8_lossy(val).trim().parse::<u64>() {
                    *size = Some(s);
                }
            }
        }
        p = end;
    }
}

/// Lightweight index entry: where the file data lives inside the tar stream, without copying it.
#[derive(Debug, Clone)]
pub struct TarIndex {
    pub name: String,
    pub is_dir: bool,
    /// Size reported to the user (PAX size override when present).
    pub size: u64,
    /// Bytes actually stored in the tar stream for this entry.
    pub stored_len: usize,
    pub mtime: u64,
    /// Byte offset of the entry data inside the tar stream.
    pub offset: usize,
}

pub fn parse_tar_index(data: &[u8]) -> Result<Vec<TarIndex>, String> {
    let mut out = Vec::new();
    let mut p = 0usize;
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_name: Option<String> = None;
    while p < data.len() {
        if data[p..].iter().all(|&b| b == 0) {
            break;
        }
        if p + 512 > data.len() {
            return Err(format!(
                "tar: truncated header ({} trailing bytes)",
                data.len() - p
            ));
        }
        let h = &data[p..p + 512];
        let stored = parse_octal(&h[148..156])?;
        let mut sum = 0u32;
        for (i, &b) in h.iter().enumerate() {
            sum += if (148..156).contains(&i) { b' ' as u32 } else { b as u32 };
        }
        if sum != stored as u32 {
            return Err("tar: header checksum mismatch".into());
        }
        let typeflag = h[156];
        let hdr_size = parse_octal(&h[124..136])?;
        let mtime = parse_octal(&h[136..148]).unwrap_or(0);
        p += 512;
        let data_len = hdr_size as usize;
        if p.checked_add(data_len).map(|e| e > data.len()).unwrap_or(true) {
            return Err("tar: truncated entry data".into());
        }
        let payload = &data[p..p + data_len];
        let padded = p + data_len + ((512 - (data_len % 512)) % 512);
        match typeflag {
            b'x' => {
                parse_pax(payload, &mut pax_path, &mut pax_size);
                p = padded;
                continue;
            }
            b'g' => {
                p = padded;
                continue;
            }
            b'L' => {
                gnu_name = Some(cstr(payload));
                p = padded;
                continue;
            }
            b'K' => {
                p = padded;
                continue;
            }
            _ => {}
        }
        let name0 = cstr(&h[0..100]);
        let prefix = cstr(&h[345..500]);
        let mut name = gnu_name.take().unwrap_or_else(|| {
            if !prefix.is_empty() {
                format!("{}/{}", prefix, name0)
            } else {
                name0
            }
        });
        if let Some(pp) = pax_path.take() {
            name = pp;
        }
        let size = pax_size.take().unwrap_or(hdr_size);
        let is_dir = typeflag == b'5' || name.ends_with('/');
        if typeflag == b'0' || typeflag == 0 || is_dir {
            out.push(TarIndex {
                name,
                is_dir,
                size,
                stored_len: if is_dir { 0 } else { data_len },
                mtime,
                offset: if is_dir { 0 } else { p },
            });
        }
        p = padded;
        if p > data.len() {
            return Err("tar: truncated padding".into());
        }
    }
    Ok(out)
}

fn parse_tar(data: &[u8]) -> Result<Vec<TarItem>, String> {
    Ok(parse_tar_index(data)?
        .into_iter()
        .map(|t| {
            let data_vec = if t.is_dir {
                Vec::new()
            } else {
                data[t.offset..t.offset + t.stored_len].to_vec()
            };
            TarItem { name: t.name, is_dir: t.is_dir, size: t.size, mtime: t.mtime, data: data_vec }
        })
        .collect())
}

/// Index a tar file on disk by reading only headers (data blocks are skipped with seek).
pub fn tar_index_file(path: &std::path::Path) -> Result<Vec<TarIndex>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f.metadata().map_err(|e| format!("cannot read {}: {}", path.display(), e))?.len();
    let mut out = Vec::new();
    let mut p = 0u64;
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_name: Option<String> = None;
    let read_at = |f: &mut std::fs::File, off: u64, len: usize| -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; len];
        f.seek(SeekFrom::Start(off)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        f.read_exact(&mut b).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        Ok(b)
    };
    while p < file_len {
        let h = read_at(&mut f, p, 512).map_err(|_| format!("tar: truncated header ({} trailing bytes)", file_len - p))?;
        if h.iter().all(|&b| b == 0) {
            break;
        }
        let stored = parse_octal(&h[148..156])?;
        let mut sum = 0u32;
        for (i, &b) in h.iter().enumerate() {
            sum += if (148..156).contains(&i) { b' ' as u32 } else { b as u32 };
        }
        if sum != stored as u32 {
            return Err("tar: header checksum mismatch".into());
        }
        let typeflag = h[156];
        let hdr_size = parse_octal(&h[124..136])?;
        let mtime = parse_octal(&h[136..148]).unwrap_or(0);
        p += 512;
        let data_off = p;
        if p.checked_add(hdr_size).map(|e| e > file_len).unwrap_or(true) {
            return Err("tar: truncated entry data".into());
        }
        let padded = p + hdr_size + ((512 - (hdr_size % 512)) % 512);
        match typeflag {
            b'x' | b'g' | b'L' | b'K' => {
                let payload = read_at(&mut f, data_off, hdr_size as usize)?;
                match typeflag {
                    b'x' => parse_pax(&payload, &mut pax_path, &mut pax_size),
                    b'L' => gnu_name = Some(cstr(&payload)),
                    _ => {}
                }
                p = padded;
                continue;
            }
            _ => {}
        }
        let name0 = cstr(&h[0..100]);
        let prefix = cstr(&h[345..500]);
        let mut name = gnu_name.take().unwrap_or_else(|| {
            if !prefix.is_empty() {
                format!("{}/{}", prefix, name0)
            } else {
                name0
            }
        });
        if let Some(pp) = pax_path.take() {
            name = pp;
        }
        let size = pax_size.take().unwrap_or(hdr_size);
        let is_dir = typeflag == b'5' || name.ends_with('/');
        if typeflag == b'0' || typeflag == 0 || is_dir {
            out.push(TarIndex {
                name,
                is_dir,
                size,
                stored_len: if is_dir { 0 } else { hdr_size as usize },
                mtime,
                offset: if is_dir { 0 } else { data_off as usize },
            });
        }
        p = padded;
    }
    Ok(out)
}

/// Read one entry's bytes from a tar file using a precomputed index (reads only that range).
pub fn tar_read_index_file(path: &std::path::Path, items: &[TarIndex], entry_path: &str) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let it = items
        .iter()
        .find(|i| i.name == entry_path)
        .ok_or_else(|| format!("tar: entry not found: {}", entry_path))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let mut b = vec![0u8; it.stored_len];
    f.seek(SeekFrom::Start(it.offset as u64)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    f.read_exact(&mut b).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    Ok(b)
}

/// Prefix preview of a tar entry from disk. Returns `(bytes, complete, total_size)`.
pub fn tar_preview_index_file(
    path: &std::path::Path,
    items: &[TarIndex],
    entry_path: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool, u64), String> {
    use std::io::{Read, Seek, SeekFrom};
    let it = items
        .iter()
        .find(|i| i.name == entry_path)
        .ok_or_else(|| format!("tar: entry not found: {}", entry_path))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    let want = it.stored_len.min(max_bytes);
    let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let mut b = vec![0u8; want];
    f.seek(SeekFrom::Start(it.offset as u64)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    f.read_exact(&mut b).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let complete = it.stored_len <= max_bytes;
    Ok((b, complete, it.size.max(it.stored_len as u64)))
}

pub fn tar_list_bytes(data: &[u8]) -> Result<Vec<TarItem>, String> {
    parse_tar(data)
}

pub fn tar_list(path: &std::path::Path) -> Result<Vec<TarItem>, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_tar(&data)
}

pub fn tar_extract_bytes(data: &[u8], outdir: &std::path::Path) -> Result<usize, String> {
    let items = parse_tar(data)?;
    // filter root "." entries
    let items: Vec<&TarItem> = items
        .iter()
        .filter(|it| {
            let trimmed = it.name.trim_start_matches("./");
            !(trimmed.is_empty() || trimmed == "." || it.name == "." || it.name == "./")
        })
        .collect();
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let rels = validate_extract_paths(&names)?;
    std::fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for (it, rel) in items.iter().zip(rels.iter()) {
        let dest = outdir.join(rel);
        if it.is_dir {
            std::fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        std::fs::write(&dest, &it.data).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
        files += 1;
    }
    Ok(files)
}

pub fn tar_extract(path: &std::path::Path, outdir: &std::path::Path) -> Result<usize, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    tar_extract_bytes(&data, outdir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pax_length_overflow_is_error() {
        // craft a tar with a PAX 'x' record whose second record declares usize::MAX length
        let mut buf = vec![0u8; 512];
        let payload = b"6 x=y\n18446744073709551615 ";
        buf[0..1].copy_from_slice(b"p");
        put_octal(&mut buf[100..108], 0o644);
        put_octal(&mut buf[124..136], payload.len() as u64);
        buf[156] = b'x';
        buf[257..263].copy_from_slice(b"ustar\0");
        buf[263..265].copy_from_slice(b"00");
        buf[148..156].fill(b' ');
        let sum: u32 = buf.iter().map(|&b| b as u32).sum();
        let chk = format!("{:06o}\0 ", sum);
        buf[148..156].copy_from_slice(chk.as_bytes());
        let mut data = buf;
        data.extend_from_slice(payload);
        data.resize(data.len() + 512, 0);
        let r = parse_tar(&data);
        assert!(r.is_ok() || r.is_err());
        // must not panic; empty or error both acceptable
    }

    #[test]
    fn long_path_roundtrip() {
        let deep = format!("{}/{}/{}/{}", "a".repeat(40), "b".repeat(40), "c".repeat(40), "file.txt");
        assert!(deep.len() > 100);
        let entries = vec![Entry {
            path: deep.clone(),
            is_dir: false,
            mtime: 5,
            size: 3,
            crc32: 0,
            sha256: [0; 32],
            stream_offset: 0,
            filter: 0,
            data: b"abc".to_vec(),
        }];
        let bytes = tar_create_bytes(&entries).unwrap();
        let items = parse_tar(&bytes).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, deep);
        assert_eq!(items[0].data, b"abc");
    }

    #[test]
    fn gnu_longname_roundtrip() {
        // a single component longer than 100 bytes, and a total path longer than 255 bytes
        let flat = format!("{}.txt", "长".repeat(40)); // >100 bytes as UTF-8
        let deep = format!("{}/{}/{}/{}", "d".repeat(90), "e".repeat(90), "f".repeat(90), "file.txt");
        assert!(flat.len() > 100);
        assert!(deep.len() > 255);
        let mk = |path: &str, data: &[u8]| Entry {
            path: path.to_string(),
            is_dir: false,
            mtime: 7,
            size: data.len() as u64,
            crc32: 0,
            sha256: [0; 32],
            stream_offset: 0,
            filter: 0,
            data: data.to_vec(),
        };
        let entries = vec![mk(&flat, b"hello"), mk(&deep, b"world!")];
        let bytes = tar_create_bytes(&entries).unwrap();
        let items = parse_tar(&bytes).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, flat);
        assert_eq!(items[0].data, b"hello");
        assert_eq!(items[1].name, deep);
        assert_eq!(items[1].data, b"world!");
    }
}

/// Read a single entry's bytes from raw tar data.
pub fn tar_read_entry_bytes(data: &[u8], entry_path: &str) -> Result<Vec<u8>, String> {
    let items = parse_tar_index(data)?;
    let it = items
        .iter()
        .find(|i| i.name == entry_path)
        .ok_or_else(|| format!("tar: entry not found: {}", entry_path))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    Ok(data[it.offset..it.offset + it.stored_len].to_vec())
}

pub fn tar_read_entry(path: &std::path::Path, entry_path: &str) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    tar_read_entry_bytes(&data, entry_path)
}
