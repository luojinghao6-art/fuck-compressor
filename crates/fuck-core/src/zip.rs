//! ZIP container (read/write) using self-developed Store/Deflate codecs. No zip64, no zip encryption in v1.

use std::fs;
use std::path::Path;

use crate::archive::{sanitize_path, Entry};
use crate::crc::crc32;
use crate::deflate::{deflate_compress, inflate_limited};

fn dos_datetime(unix: u64) -> (u16, u16) {
    // returns (time, date)
    let secs = unix as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let time = (((rem / 3600) as u16) << 11) | ((((rem % 3600) / 60) as u16) << 5) | ((rem % 60) as u16 / 2);
    let date = ((((y - 1980).max(0)) as u16) << 9) | ((m as u16) << 5) | (d as u16);
    (time, date)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

pub fn create_zip(out_path: &Path, entries: &[Entry], level: u32) -> Result<(), String> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut count: u32 = 0;
    for e in entries {
        if e.path.is_empty() {
            continue;
        }
        let name = e.path.as_bytes();
        if name.len() > 65535 {
            return Err("zip: file name too long".into());
        }
        let (time, date) = dos_datetime(e.mtime);
        let (method, comp): (u16, Vec<u8>) = if e.is_dir {
            (0, Vec::new())
        } else {
            let c = deflate_compress(&e.data, level);
            if c.len() < e.data.len() {
                (8, c)
            } else {
                (0, e.data.clone())
            }
        };
        let crc = if e.is_dir { 0 } else { e.crc32 };
        let local_off = out.len() as u64;
        if local_off > 0xFFFF_FFFE || comp.len() as u64 > 0xFFFF_FFFE || e.data.len() as u64 > 0xFFFF_FFFE {
            return Err("zip: file too large for v1 zip writer (no zip64)".into());
        }
        // local header
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(if e.is_dir { 0u32 } else { e.data.len() as u32 }).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name);
        out.extend_from_slice(&comp);
        // central directory record
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        central.extend_from_slice(&(if e.is_dir { 0u32 } else { e.data.len() as u32 }).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        let ext_attr: u32 = if e.is_dir { 0x10 } else { 0 };
        central.extend_from_slice(&ext_attr.to_le_bytes());
        central.extend_from_slice(&(local_off as u32).to_le_bytes());
        central.extend_from_slice(name);
        count += 1;
        if count > 65535 {
            return Err("zip: too many entries for v1 (no zip64)".into());
        }
    }
    let cd_off = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    fs::write(out_path, &out).map_err(|e| format!("cannot write {}: {}", out_path.display(), e))?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ZipItem {
    pub name: String,
    pub is_dir: bool,
    pub method: u16,
    pub crc: u32,
    pub comp_size: u64,
    pub size: u64,
    pub local_offset: u64,
    pub flags: u16,
}

fn rd_u16(d: &[u8], p: usize) -> Result<u16, String> {
    if p + 2 > d.len() {
        return Err("zip: truncated".into());
    }
    Ok(u16::from_le_bytes([d[p], d[p + 1]]))
}
fn rd_u32(d: &[u8], p: usize) -> Result<u32, String> {
    if p + 4 > d.len() {
        return Err("zip: truncated".into());
    }
    Ok(u32::from_le_bytes(d[p..p + 4].try_into().unwrap()))
}

fn parse_central(data: &[u8]) -> Result<Vec<ZipItem>, String> {
    if data.len() < 22 {
        return Err("zip: file too small".into());
    }
    // find EOCD
    let min_pos = data.len().saturating_sub(22 + 65535);
    let mut eocd = None;
    let mut i = data.len() - 22;
    loop {
        if rd_u32(data, i)? == 0x06054b50 {
            eocd = Some(i);
            break;
        }
        if i == min_pos {
            break;
        }
        i -= 1;
    }
    let e = eocd.ok_or_else(|| "zip: end of central directory not found".to_string())?;
    let total = rd_u16(data, e + 10)? as usize;
    let cd_size = rd_u32(data, e + 12)? as usize;
    let cd_off = rd_u32(data, e + 16)? as usize;
    if rd_u16(data, e + 4)? != 0 || rd_u16(data, e + 6)? != 0 {
        return Err("zip: multi-disk archives not supported".into());
    }
    if total == 0xFFFF || cd_off == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
        return Err("zip: zip64 archives not supported in v1".into());
    }
    if cd_off + cd_size > data.len() {
        return Err("zip: central directory out of range".into());
    }
    let mut items = Vec::with_capacity(total);
    let mut p = cd_off;
    for _ in 0..total {
        if rd_u32(data, p)? != 0x02014b50 {
            return Err("zip: bad central directory signature".into());
        }
        let flags = rd_u16(data, p + 8)?;
        let method = rd_u16(data, p + 10)?;
        let crc = rd_u32(data, p + 16)?;
        let comp_size = rd_u32(data, p + 20)? as u64;
        let size = rd_u32(data, p + 24)? as u64;
        let name_len = rd_u16(data, p + 28)? as usize;
        let extra_len = rd_u16(data, p + 30)? as usize;
        let comment_len = rd_u16(data, p + 32)? as usize;
        let local_offset = rd_u32(data, p + 42)? as u64;
        if p + 46 + name_len > data.len() {
            return Err("zip: truncated name".into());
        }
        let name_bytes = &data[p + 46..p + 46 + name_len];
        let name = String::from_utf8_lossy(name_bytes).to_string();
        // skip zip64 extra field content check: reject if sizes are sentinel
        if comp_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            return Err("zip: zip64 entries not supported in v1".into());
        }
        items.push(ZipItem {
            name: name.clone(),
            is_dir: name.ends_with('/'),
            method,
            crc,
            comp_size,
            size,
            local_offset,
            flags,
        });
        p += 46 + name_len + extra_len + comment_len;
    }
    Ok(items)
}

pub fn zip_list(path: &Path) -> Result<Vec<ZipItem>, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_central(&data)
}

struct ZipData {
    items: Vec<ZipItem>,
    data: Vec<u8>,
}

fn zip_open(path: &Path) -> Result<ZipData, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let items = parse_central(&data)?;
    Ok(ZipData { items, data })
}

impl ZipData {
    fn entry_bytes(&self, it: &ZipItem) -> Result<Vec<u8>, String> {
        if it.flags & 1 != 0 {
            return Err(format!("zip: entry {} is encrypted (unsupported in v1)", it.name));
        }
        let off = it.local_offset as usize;
        if off + 30 > self.data.len() || rd_u32(&self.data, off)? != 0x04034b50 {
            return Err(format!("zip: bad local header for {}", it.name));
        }
        let nlen = rd_u16(&self.data, off + 26)? as usize;
        let elen = rd_u16(&self.data, off + 28)? as usize;
        let start = off + 30 + nlen + elen;
        let end = start
            .checked_add(it.comp_size as usize)
            .ok_or_else(|| "zip: entry range overflow".to_string())?;
        if end > self.data.len() {
            return Err(format!("zip: entry {} truncated", it.name));
        }
        let raw = &self.data[start..end];
        let out = match it.method {
            0 => raw.to_vec(),
            8 => inflate_limited(raw, it.size.max(1 << 30))?,
            m => return Err(format!("zip: unsupported compression method {} for {}", m, it.name)),
        };
        if out.len() as u64 != it.size {
            return Err(format!("zip: size mismatch for {}", it.name));
        }
        if crc32(&out) != it.crc {
            return Err(format!("zip: crc mismatch for {}", it.name));
        }
        Ok(out)
    }
}

pub fn zip_extract(path: &Path, outdir: &Path) -> Result<usize, String> {
    let z = zip_open(path)?;
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for it in &z.items {
        let rel = sanitize_path(&it.name)?;
        let dest = outdir.join(&rel);
        if it.is_dir {
            fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        let bytes = z.entry_bytes(it)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        fs::write(&dest, &bytes).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
        files += 1;
    }
    Ok(files)
}
