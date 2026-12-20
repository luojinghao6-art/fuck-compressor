//! ZIP container (read/write) using self-developed Store/Deflate codecs. No zip64, no zip encryption in v1.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::archive::{validate_extract_paths, Entry};
use crate::crc::crc32;
use crate::deflate::{deflate_compress, inflate_limited, inflate_prefix};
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

struct ZipEocd {
    total: usize,
    cd_size: usize,
    cd_off: u64,
}

/// Locate the end-of-central-directory record in `tail` (the last <= 65557 bytes of a file whose
/// absolute start offset is `tail_base`). `file_len` is the full file size.
fn find_eocd_in(tail: &[u8], tail_base: u64, file_len: u64) -> Result<ZipEocd, String> {
    if tail.len() < 22 {
        return Err("zip: file too small".into());
    }
    let mut pos = None;
    let mut i = tail.len() - 22;
    loop {
        if rd_u32(tail, i)? == 0x06054b50 {
            pos = Some(i);
            break;
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    let e = pos.ok_or_else(|| "zip: end of central directory not found".to_string())?;
    let disk_no = rd_u16(tail, e + 4)?;
    let cd_disk = rd_u16(tail, e + 6)?;
    let total = rd_u16(tail, e + 10)? as usize;
    let cd_size = rd_u32(tail, e + 12)? as usize;
    let cd_off = rd_u32(tail, e + 16)? as u64;
    if disk_no != 0 || cd_disk != 0 {
        return Err("zip: multi-disk archives not supported".into());
    }
    if total == 0xFFFF || cd_off == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
        return Err("zip: zip64 archives not supported in v1".into());
    }
    // the central directory must lie inside the file and before the EOCD record
    let eocd_abs = tail_base + e as u64;
    if cd_off.checked_add(cd_size as u64).map(|x| x > eocd_abs.min(file_len)).unwrap_or(true) {
        return Err("zip: central directory out of range".into());
    }
    Ok(ZipEocd { total, cd_size, cd_off })
}

/// Parse the central directory bytes (starting at cd_off) into items.
fn parse_zip_cd(cd: &[u8], total: usize) -> Result<Vec<ZipItem>, String> {
    let mut items = Vec::with_capacity(total.min(4096));
    let mut p = 0usize;
    for _ in 0..total {
        if p + 46 > cd.len() || rd_u32(cd, p)? != 0x02014b50 {
            return Err("zip: bad central directory signature".into());
        }
        let flags = rd_u16(cd, p + 8)?;
        let method = rd_u16(cd, p + 10)?;
        let dos_time = rd_u16(cd, p + 12)?;
        let dos_date = rd_u16(cd, p + 14)?;
        let mtime = dos_to_unix(dos_date, dos_time);
        let crc = rd_u32(cd, p + 16)?;
        let comp_size = rd_u32(cd, p + 20)? as u64;
        let size = rd_u32(cd, p + 24)? as u64;
        let name_len = rd_u16(cd, p + 28)? as usize;
        let extra_len = rd_u16(cd, p + 30)? as usize;
        let comment_len = rd_u16(cd, p + 32)? as usize;
        let local_offset = rd_u32(cd, p + 42)? as u64;
        let name_start = p + 46;
        let name_end = name_start + name_len;
        let extra_end = name_end + extra_len;
        if extra_end > cd.len() {
            return Err("zip: truncated name".into());
        }
        let name_bytes = &cd[name_start..name_end];
        let mut name = String::from_utf8_lossy(name_bytes).to_string();
        if let Some(u) = unicode_path_extra(&cd[name_end..extra_end], name_bytes) {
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
    if p != cd.len() {
        return Err("zip: central directory size mismatch with entry count".into());
    }
    Ok(items)
}

pub fn parse_zip_central(data: &[u8]) -> Result<Vec<ZipItem>, String> {
    let e = find_eocd_in(data, 0, data.len() as u64)?;
    let start = e.cd_off as usize;
    let end = start + e.cd_size;
    parse_zip_cd(&data[start..end], e.total)
}

/// Read only the EOCD + central directory from a zip file (never the whole file).
pub fn zip_list_from_file(path: &Path) -> Result<Vec<ZipItem>, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f.metadata().map_err(|e| format!("cannot read {}: {}", path.display(), e))?.len();
    if file_len < 22 {
        return Err("zip: file too small".into());
    }
    let tail_len = file_len.min(22 + 65535) as usize;
    let tail_base = file_len - tail_len as u64;
    let mut tail = vec![0u8; tail_len];
    f.seek(SeekFrom::Start(tail_base)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    f.read_exact(&mut tail).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let e = find_eocd_in(&tail, tail_base, file_len)?;
    let mut cd = vec![0u8; e.cd_size];
    f.seek(SeekFrom::Start(e.cd_off)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    f.read_exact(&mut cd).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_zip_cd(&cd, e.total)
}

pub fn zip_list(path: &Path) -> Result<Vec<ZipItem>, String> {
    zip_list_from_file(path)
}

/// Validate the local header at `it.local_offset` and return the compressed data range
/// `(start, end)` inside the file.
fn local_data_range(f: &mut fs::File, it: &ZipItem) -> Result<(u64, u64), String> {
    let mut h = [0u8; 30];
    f.seek(SeekFrom::Start(it.local_offset)).map_err(|e| format!("zip: cannot read local header for {}: {}", it.name, e))?;
    f.read_exact(&mut h).map_err(|_| format!("zip: bad local header for {}", it.name))?;
    if u32::from_le_bytes([h[0], h[1], h[2], h[3]]) != 0x04034b50 {
        return Err(format!("zip: bad local header for {}", it.name));
    }
    let nlen = u16::from_le_bytes([h[26], h[27]]) as u64;
    let elen = u16::from_le_bytes([h[28], h[29]]) as u64;
    let mut name = vec![0u8; nlen as usize];
    f.read_exact(&mut name).map_err(|_| format!("zip: truncated local header name for {}", it.name))?;
    if name != it.raw_name {
        return Err(format!("zip: local header name does not match central directory for {}", it.name));
    }
    let start = it
        .local_offset
        .checked_add(30)
        .and_then(|x| x.checked_add(nlen))
        .and_then(|x| x.checked_add(elen))
        .ok_or_else(|| "zip: entry range overflow".to_string())?;
    let end = start
        .checked_add(it.comp_size)
        .ok_or_else(|| "zip: entry range overflow".to_string())?;
    Ok((start, end))
}

fn decode_entry(it: &ZipItem, raw: &[u8]) -> Result<Vec<u8>, String> {
    if it.flags & 1 != 0 {
        return Err(format!("zip: entry {} is encrypted (unsupported in v1)", it.name));
    }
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
            return Err(format!("zip: unsupported compression method {} for {}", m, it.name));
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

/// Read one entry from a zip file on disk: reads only the local header + that entry's data.
pub fn zip_entry_from_file(path: &Path, items: &[ZipItem], name: &str) -> Result<Vec<u8>, String> {
    let it = items
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| format!("zip: entry not found: {}", name))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    if it.flags & 1 != 0 {
        return Err(format!("zip: entry {} is encrypted (unsupported in v1)", it.name));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f.metadata().map_err(|e| format!("cannot read {}: {}", path.display(), e))?.len();
    let (start, end) = local_data_range(&mut f, it)?;
    if end > file_len {
        return Err(format!("zip: entry {} truncated", it.name));
    }
    let mut raw = vec![0u8; (end - start) as usize];
    f.seek(SeekFrom::Start(start)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    f.read_exact(&mut raw).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    decode_entry(it, &raw)
}

/// Preview up to `max_bytes` of an entry directly from the file: for stored entries a prefix
/// slice, for deflate entries a streaming prefix inflate (the whole entry is never materialised
/// just to show its first few KiB). Returns `(bytes, complete, total_size)`.
pub fn zip_preview_from_file(
    path: &Path,
    items: &[ZipItem],
    name: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool, u64), String> {
    let it = items
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| format!("zip: entry not found: {}", name))?;
    if it.is_dir {
        return Err("entry is a directory".into());
    }
    if it.flags & 1 != 0 {
        return Err(format!("zip: entry {} is encrypted (unsupported in v1)", it.name));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f.metadata().map_err(|e| format!("cannot read {}: {}", path.display(), e))?.len();
    let (start, end) = local_data_range(&mut f, it)?;
    if end > file_len {
        return Err(format!("zip: entry {} truncated", it.name));
    }
    let comp_len = (end - start) as usize;
    let whole = it.size <= max_bytes as u64;
    match it.method {
        0 => {
            if comp_len as u64 != it.size {
                return Err(format!("zip: stored size mismatch for {}", it.name));
            }
            let want = if whole { comp_len } else { max_bytes.min(comp_len) };
            let mut raw = vec![0u8; want];
            f.seek(SeekFrom::Start(start)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
            f.read_exact(&mut raw).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
            if whole {
                if crc32(&raw) != it.crc {
                    return Err(format!("zip: crc mismatch for {}", it.name));
                }
                Ok((raw, true, it.size))
            } else {
                Ok((raw, false, it.size))
            }
        }
        8 => {
            check_decompress_budget(comp_len as u64, it.size)?;
            let mut raw = vec![0u8; comp_len];
            f.seek(SeekFrom::Start(start)).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
            f.read_exact(&mut raw).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
            if whole {
                let out = inflate_limited(&raw, it.size)?;
                if out.len() as u64 != it.size {
                    return Err(format!("zip: size mismatch for {}", it.name));
                }
                if crc32(&out) != it.crc {
                    return Err(format!("zip: crc mismatch for {}", it.name));
                }
                Ok((out, true, it.size))
            } else {
                let out = inflate_prefix(&raw, max_bytes as u64)?;
                Ok((out, false, it.size))
            }
        }
        m => Err(format!("zip: unsupported compression method {} for {}", m, it.name)),
    }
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
    if it.flags & 1 != 0 {
        return Err(format!("zip: entry {} is encrypted (unsupported in v1)", it.name));
    }
    let off = it.local_offset as usize;
    if off + 30 > data.len() || rd_u32(data, off)? != 0x04034b50 {
        return Err(format!("zip: bad local header for {}", it.name));
    }
    let nlen = rd_u16(data, off + 26)? as usize;
    let elen = rd_u16(data, off + 28)? as usize;
    let lname_end = off + 30 + nlen;
    if lname_end > data.len() {
        return Err(format!("zip: truncated local header name for {}", it.name));
    }
    if &data[off + 30..lname_end] != it.raw_name.as_slice() {
        return Err(format!("zip: local header name does not match central directory for {}", it.name));
    }
    let start = lname_end + elen;
    let end = start
        .checked_add(it.comp_size as usize)
        .ok_or_else(|| "zip: entry range overflow".to_string())?;
    if end > data.len() {
        return Err(format!("zip: entry {} truncated", it.name));
    }
    decode_entry(it, &data[start..end])
}

pub fn zip_extract(path: &Path, outdir: &Path) -> Result<usize, String> {
    let items = zip_list_from_file(path)?;
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    let rels = validate_extract_paths(&names)?;
    // pass 1: decode and verify every entry (crc/size/method) before touching the filesystem
    let mut payloads: Vec<Option<Vec<u8>>> = Vec::with_capacity(items.len());
    for it in &items {
        if it.is_dir {
            payloads.push(None);
        } else {
            payloads.push(Some(zip_entry_from_file(path, &items, &it.name)?));
        }
    }
    // pass 2: write
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for ((it, rel), payload) in items.iter().zip(rels.iter()).zip(payloads.into_iter()) {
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
    let items = zip_list_from_file(path)?;
    zip_entry_from_file(path, &items, entry_path)
}
