//! tar (ustar) reader/writer + tar.gz helpers.

use crate::archive::{sanitize_path, Entry};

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
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s.trim(), 8).map_err(|_| format!("tar: bad octal field {:?}", s))
}

fn build_header(name: &str, size: u64, mtime: u64, is_dir: bool) -> Result<[u8; 512], String> {
    let mut h = [0u8; 512];
    let name = if is_dir && !name.ends_with('/') {
        format!("{}/", name)
    } else {
        name.to_string()
    };
    let nb = name.as_bytes();
    if nb.len() <= 100 {
        h[..nb.len()].copy_from_slice(nb);
    } else {
        // split into prefix/name
        let mut split = None;
        for (i, &b) in nb.iter().enumerate().rev() {
            if b == b'/' && i <= 155 && nb.len() - i - 1 <= 100 && nb.len() - i - 1 > 0 {
                split = Some(i);
                break;
            }
        }
        let i = split.ok_or_else(|| format!("tar: path too long: {}", name))?;
        h[..i].copy_from_slice(&nb[..i]);
        h[345..345 + (nb.len() - i - 1)].copy_from_slice(&nb[i + 1..]);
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
    Ok(h)
}

pub fn tar_create_bytes(entries: &[Entry]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for e in entries {
        if e.is_dir {
            let h = build_header(&e.path, 0, e.mtime, true)?;
            out.extend_from_slice(&h);
        } else {
            let h = build_header(&e.path, e.data.len() as u64, e.mtime, false)?;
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
    pub data: Vec<u8>,
}

fn parse_tar(data: &[u8]) -> Result<Vec<TarItem>, String> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 512 <= data.len() {
        let h = &data[p..p + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        // checksum
        let stored = parse_octal(&h[148..156])?;
        let mut sum = 0u32;
        for (i, &b) in h.iter().enumerate() {
            sum += if (148..156).contains(&i) { b' ' as u32 } else { b as u32 };
        }
        if sum != stored as u32 {
            return Err("tar: header checksum mismatch".into());
        }
        let name_raw = &h[0..100];
        let name_len = name_raw.iter().position(|&b| b == 0).unwrap_or(100);
        let name0 = String::from_utf8_lossy(&name_raw[..name_len]).to_string();
        let prefix_raw = &h[345..500];
        let prefix_len = prefix_raw.iter().position(|&b| b == 0).unwrap_or(155);
        let prefix = String::from_utf8_lossy(&prefix_raw[..prefix_len]).to_string();
        let name = if !prefix.is_empty() {
            format!("{}/{}", prefix, name0)
        } else {
            name0
        };
        let size = parse_octal(&h[124..136])?;
        let typeflag = h[156];
        let is_dir = typeflag == b'5' || name.ends_with('/');
        p += 512;
        let data_len = if is_dir || typeflag == b'0' || typeflag == 0 {
            size as usize
        } else {
            size as usize // skip linked/etc data if any
        };
        if p + data_len > data.len() {
            return Err("tar: truncated entry data".into());
        }
        if typeflag == b'0' || typeflag == 0 || is_dir {
            out.push(TarItem {
                name,
                is_dir,
                size,
                data: if is_dir { Vec::new() } else { data[p..p + data_len].to_vec() },
            });
        }
        p += data_len;
        let pad = (512 - (data_len % 512)) % 512;
        p += pad;
    }
    Ok(out)
}

pub fn tar_list(path: &std::path::Path) -> Result<Vec<TarItem>, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_tar(&data)
}

pub fn tar_extract_bytes(data: &[u8], outdir: &std::path::Path) -> Result<usize, String> {
    let items = parse_tar(data)?;
    std::fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for it in &items {
        let rel = sanitize_path(&it.name)?;
        let dest = outdir.join(&rel);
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
