//! ZIP container (read/write) using self-developed Store/Deflate codecs. No zip64, no zip encryption in v1.

use std::fs;
use std::path::Path;

use crate::archive::{validate_extract_paths, Entry};
use crate::crc::crc32;
use crate::deflate::{deflate_compress, inflate_limited};
use crate::format::check_decompress_budget;

fn dos_datetime(unix: u64) -> (u16, u16) {
    // returns (time, date) in local time (Windows) or UTC (otherwise)
    let secs = unix as i64 + local_offset_secs();
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let time = (((rem / 3600) as u16) << 11)
        | ((((rem % 3600) / 60) as u16) << 5)
        | ((rem % 60) as u16 / 2);
    let date = ((((y - 1980).max(0)) as u16) << 9) | ((m as u16) << 5) | (d as u16);
    (time, date)
}

#[cfg(windows)]
fn local_offset_secs() -> i64 {
    // Use GetTimeZoneInformation: bias in minutes = Bias + (StandardBias or DaylightBias)
    // UTC = local + bias  =>  local = UTC - bias
    #[repr(C)]
    struct SystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    extern "system" {
        fn GetTimeZoneInformation(tz: *mut TimeZoneInfo) -> u32;
    }
    let mut tz: TimeZoneInfo = unsafe { std::mem::zeroed() };
    let r = unsafe { GetTimeZoneInformation(&mut tz) };
    let bias = match r {
        2 => tz.bias + tz.daylight_bias, // TIME_ZONE_ID_DAYLIGHT
        _ => tz.bias + tz.standard_bias,
    };
    -(bias as i64) * 60
}

#[cfg(all(unix, not(target_os = "macos")))]
fn local_offset_secs() -> i64 {
    // glibc / musl `struct tm` (x86_64): tm_gmtoff is seconds east of UTC for the current TZ.
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: core::ffi::c_long,
        tm_zone: *const u8,
    }
    extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !localtime_r(&now, &mut tm).is_null() };
    if ok {
        tm.tm_gmtoff as i64
    } else {
        0
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn local_offset_secs() -> i64 {
    0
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
    create_zip_cb(out_path, entries, level, &mut |_, _| {})
}

pub fn create_zip_cb(
    out_path: &Path,
    entries: &[Entry],
    level: u32,
    cb: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<(), String> {
    let total: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.data.len() as u64).sum();
    let mut done: u64 = 0;
    cb(0, total);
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
        if local_off > 0xFFFF_FFFE
            || comp.len() as u64 > 0xFFFF_FFFE
            || e.data.len() as u64 > 0xFFFF_FFFE
        {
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
        if !e.is_dir {
            done += e.data.len() as u64;
            cb(done, total);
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
    pub raw_name: Vec<u8>,
    pub is_dir: bool,
    pub method: u16,
    pub crc: u32,
    pub comp_size: u64,
    pub size: u64,
    pub local_offset: u64,
    pub flags: u16,
    pub mtime: u64,
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn dos_to_unix(date: u16, time: u16) -> u64 {
    let d = (date & 0x1F) as i64;
    let m = ((date >> 5) & 0x0F) as i64;
    let y = ((date >> 9) & 0x7F) as i64 + 1980;
    let sec = (time & 0x1F) as i64 * 2;
    let min = ((time >> 5) & 0x3F) as i64;
    let hr = ((time >> 11) & 0x1F) as i64;
    if m == 0 || d == 0 {
        return 0;
    }
    let days = days_from_civil(y, m, d);
    (days * 86400 + hr * 3600 + min * 60 + sec).max(0) as u64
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
/// Look for an Info-ZIP Unicode Path extra field (0x7075) and return its valid name.
fn unicode_path_extra(extra: &[u8], raw_name: &[u8]) -> Option<String> {
    let mut p = 0usize;
    while p + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[p], extra[p + 1]]);
        let len = u16::from_le_bytes([extra[p + 2], extra[p + 3]]) as usize;
        p += 4;
        if p + len > extra.len() {
            break;
        }
        if id == 0x7075 && len >= 5 && extra[p] == 1 {
            let crc = u32::from_le_bytes(extra[p + 1..p + 5].try_into().unwrap());
            if crc == crc32(raw_name) {
                let name = String::from_utf8_lossy(&extra[p + 5..p + len]).to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        p += len;
    }
    None
}

pub fn parse_zip_central(data: &[u8]) -> Result<Vec<ZipItem>, String> {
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
    let disk_no = rd_u16(data, e + 4)?;
    let cd_disk = rd_u16(data, e + 6)?;
    let total = rd_u16(data, e + 10)? as usize;
    let cd_size = rd_u32(data, e + 12)? as usize;
    let cd_off = rd_u32(data, e + 16)? as usize;
    if disk_no != 0 || cd_disk != 0 {
        return Err("zip: multi-disk archives not supported".into());
    }
    if total == 0xFFFF || cd_off == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
        return Err("zip: zip64 archives not supported in v1".into());
    }
    if cd_off.checked_add(cd_size).map(|x| x > data.len()).unwrap_or(true) {
        return Err("zip: central directory out of range".into());
    }
    let mut items = Vec::with_capacity(total.min(4096));
    let mut p = cd_off;
    for _ in 0..total {
        if p + 46 > data.len() || rd_u32(data, p)? != 0x02014b50 {
            return Err("zip: bad central directory signature".into());
        }
        let flags = rd_u16(data, p + 8)?;
        let method = rd_u16(data, p + 10)?;
        let dos_time = rd_u16(data, p + 12)?;
        let dos_date = rd_u16(data, p + 14)?;
        let mtime = dos_to_unix(dos_date, dos_time);
        let crc = rd_u32(data, p + 16)?;
        let comp_size = rd_u32(data, p + 20)? as u64;
        let size = rd_u32(data, p + 24)? as u64;
        let name_len = rd_u16(data, p + 28)? as usize;
        let extra_len = rd_u16(data, p + 30)? as usize;
        let comment_len = rd_u16(data, p + 32)? as usize;
        let local_offset = rd_u32(data, p + 42)? as u64;
        let name_start = p + 46;
        let name_end = name_start + name_len;
        let extra_end = name_end + extra_len;
        if extra_end > data.len() {
            return Err("zip: truncated name".into());
        }
        let name_bytes = &data[name_start..name_end];
        let mut name = String::from_utf8_lossy(name_bytes).to_string();
        if let Some(u) = unicode_path_extra(&data[name_end..extra_end], name_bytes) {
            name = u;
        }
        if comp_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            return Err("zip: zip64 entries not supported in v1".into());
        }
        items.push(ZipItem {
            is_dir: name.ends_with('/'),
            name,
            raw_name: name_bytes.to_vec(),
            method,
            crc,
            comp_size,
            size,
            local_offset,
            flags,
            mtime,
        });
        p = extra_end + comment_len;
    }
    if p != cd_off + cd_size {
        return Err("zip: central directory size mismatch with entry count".into());
    }
    Ok(items)
}

pub fn zip_list(path: &Path) -> Result<Vec<ZipItem>, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_zip_central(&data)
}

struct ZipData {
    items: Vec<ZipItem>,
    data: Vec<u8>,
}

fn zip_open(path: &Path) -> Result<ZipData, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let items = parse_zip_central(&data)?;
    Ok(ZipData { items, data })
}

impl ZipData {
    fn entry_bytes(&self, it: &ZipItem) -> Result<Vec<u8>, String> {
        entry_bytes_in(&self.data, it)
    }
}

fn entry_bytes_in(data: &[u8], it: &ZipItem) -> Result<Vec<u8>, String> {
        if it.flags & 1 != 0 {
            return Err(format!(
                "zip: entry {} is encrypted (unsupported in v1)",
                it.name
            ));
        }
        let off = it.local_offset as usize;
        if off + 30 > data.len() || rd_u32(&data, off)? != 0x04034b50 {
            return Err(format!("zip: bad local header for {}", it.name));
        }
        let nlen = rd_u16(&data, off + 26)? as usize;
        let elen = rd_u16(&data, off + 28)? as usize;
        let lname_end = off + 30 + nlen;
        if lname_end > data.len() {
            return Err(format!("zip: truncated local header name for {}", it.name));
        }
        if &data[off + 30..lname_end] != it.raw_name.as_slice() {
            return Err(format!(
                "zip: local header name does not match central directory for {}",
                it.name
            ));
        }
        let start = lname_end + elen;
        let end = start
            .checked_add(it.comp_size as usize)
            .ok_or_else(|| "zip: entry range overflow".to_string())?;
        if end > data.len() {
            return Err(format!("zip: entry {} truncated", it.name));
        }
        let raw = &data[start..end];
        let out = match it.method {
            0 => {
                if raw.len() as u64 != it.size {
                    return Err(format!("zip: stored size mismatch for {}", it.name));
                }
                raw.to_vec()
            }
            8 => {
                check_decompress_budget(raw.len() as u64, it.size)?;
                inflate_limited(raw, it.size)?
            }
            m => {
                return Err(format!(
                    "zip: unsupported compression method {} for {}",
                    m, it.name
                ))
            }
        };
        if out.len() as u64 != it.size {
            return Err(format!("zip: size mismatch for {}", it.name));
        }
        if crc32(&out) != it.crc {
            return Err(format!("zip: crc mismatch for {}", it.name));
        }
        Ok(out)
}

/// Read one entry from already-loaded zip bytes + central directory list.
pub fn zip_entry_from(data: &[u8], items: &[ZipItem], name: &str) -> Result<Vec<u8>, String> {
    let it = items
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| format!("zip: entry not found: {}", name))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    entry_bytes_in(data, it)
}

pub fn zip_extract(path: &Path, outdir: &Path) -> Result<usize, String> {
    let z = zip_open(path)?;
    let names: Vec<&str> = z.items.iter().map(|i| i.name.as_str()).collect();
    let rels = validate_extract_paths(&names)?;
    // pass 1: decode and verify every entry (crc/size/method) before touching the filesystem
    let mut payloads: Vec<Option<Vec<u8>>> = Vec::with_capacity(z.items.len());
    for it in &z.items {
        if it.is_dir {
            payloads.push(None);
        } else {
            payloads.push(Some(z.entry_bytes(it)?));
        }
    }
    // pass 2: write
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for ((it, rel), payload) in z.items.iter().zip(rels.iter()).zip(payloads.into_iter()) {
        let dest = outdir.join(rel);
        if it.is_dir {
            fs::create_dir_all(&dest)
                .map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        let bytes = payload.unwrap();
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        fs::write(&dest, &bytes).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
        files += 1;
    }
    Ok(files)
}

/// Read a single entry's bytes from a zip archive (verified).
pub fn zip_read_entry(path: &Path, entry_path: &str) -> Result<Vec<u8>, String> {
    let z = zip_open(path)?;
    let it = z
        .items
        .iter()
        .find(|i| i.name == entry_path)
        .ok_or_else(|| format!("zip: entry not found: {}", entry_path))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    z.entry_bytes(it)
}
