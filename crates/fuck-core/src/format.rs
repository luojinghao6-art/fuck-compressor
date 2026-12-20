//! Native .fuck container (v1): header + encrypted/plain index + solid-stream payload with chunked AEAD.

use std::fs;
use std::path::Path;

use zeroize::Zeroize;

use crate::archive::{decode_index, encode_index, validate_extract_paths, Entry};
use crate::bcj;
use crate::crc::{crc32, ct_eq, sha256};
use crate::crypto::{
    chunk_nonce, derive_kek, derive_subkey, open, random_bytes, seal, CIPHER_NONE,
    CIPHER_XCHACHA20POLY1305, KDF_ARGON2ID, KDF_NONE,
};
use crate::deflate::inflate_limited;
use crate::fcm;
use crate::fcm_lite;
use crate::lzc;

pub const MAGIC: [u8; 4] = *b"FUCK";
pub const VERSION: u8 = 3;
const BODY_LEN: usize = 254;
pub const HEADER_LEN: usize = BODY_LEN + 32; // 286

pub const CODEC_STORE: u8 = 0;
pub const CODEC_LZC: u8 = 1;
pub const CODEC_DEFLATE: u8 = 2;
pub const CODEC_FCM: u8 = 3;
pub const CODEC_MIXED: u8 = 4; // payload is a sequence of independently compressed segments
pub const CODEC_FCM_LITE: u8 = 5; // faster bucketized CM variant ("balanced" tier)

const FLAG_ENCRYPTED: u8 = 1;

// Sanity limits (anti-DoS on malicious headers)
const MAX_KDF_M_KIB: u32 = 262_144; // 256 MiB
const MAX_KDF_T: u32 = 16;
const MAX_KDF_P: u32 = 8;
const MIN_CHUNK: u64 = 4096;
const MAX_CHUNK: u64 = 1 << 28;
// 4 GiB absolute decompressed cap on desktop; phones (no swap, strict jetsam) get a tighter cap.
const MAX_RAW_ABS: u64 = if cfg!(target_os = "ios") { 1 << 30 } else { 4 << 30 };
const INDEX_RAW_ABS: u64 = if cfg!(target_os = "ios") { 64 << 20 } else { 512 << 20 };
const FCM_RAW_ABS: u64 = if cfg!(target_os = "ios") { 256 << 20 } else { 1 << 30 };

pub fn codec_name(c: u8) -> &'static str {
    match c {
        CODEC_STORE => "store",
        CODEC_LZC => "lzc",
        CODEC_DEFLATE => "deflate",
        CODEC_FCM => "fcm",
        CODEC_MIXED => "mixed",
        CODEC_FCM_LITE => "fcm-lite",
        _ => "unknown",
    }
}

/// Decompression budget guard against tiny compressed data claiming huge output.
pub fn check_decompress_budget(comp_len: u64, raw_len: u64) -> Result<(), String> {
    let budget = comp_len.saturating_mul(256).saturating_add(16 << 20);
    if raw_len > budget || raw_len > MAX_RAW_ABS {
        return Err(format!(
            "decompression budget exceeded: {} bytes requested from {} compressed bytes",
            raw_len, comp_len
        ));
    }
    Ok(())
}

/// Tighter budget for the (normally tiny) encrypted/compressed index blob.
pub fn check_index_budget(comp_len: u64, raw_len: u64) -> Result<(), String> {
    let budget = comp_len.saturating_mul(64).saturating_add(4 << 20);
    if raw_len > budget || raw_len > INDEX_RAW_ABS {
        return Err(format!(
            "index decompression budget exceeded: {} bytes requested from {} compressed bytes",
            raw_len, comp_len
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strategy {
    Size,     // FCM context-mixing (best ratio)
    Balanced, // FCM-Lite: bucketized smaller-table CM, several times faster
    Fast,     // LZC level 3
    Lzc,      // LZC at requested level (default 9)
    Store,
}

impl Strategy {
    pub fn parse(s: &str) -> Result<Strategy, String> {
        match s.to_ascii_lowercase().as_str() {
            "size" | "auto" | "best" | "fcm" => Ok(Strategy::Size),
            "balanced" | "balance" | "bal" | "lite" | "fcm-lite" => Ok(Strategy::Balanced),
            "fast" => Ok(Strategy::Fast),
            "lzc" | "lz" => Ok(Strategy::Lzc),
            "store" | "none" => Ok(Strategy::Store),
            _ => Err(format!(
                "unknown strategy: {} (use size|balanced|fast|lzc|store)",
                s
            )),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Strategy::Size => "size",
            Strategy::Balanced => "balanced",
            Strategy::Fast => "fast",
            Strategy::Lzc => "lzc",
            Strategy::Store => "store",
        }
    }
}

pub struct FuckOptions {
    pub password: Option<String>,
    pub strategy: Strategy,
    pub level: Option<u32>,
    pub chunk_size: usize,
}

impl Default for FuckOptions {
    fn default() -> Self {
        FuckOptions {
            password: None,
            strategy: Strategy::Size,
            level: None,
            chunk_size: 1 << 20,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FuckInfo {
    pub version: u8,
    pub encrypted: bool,
    pub cipher: u8,
    pub kdf: u8,
    pub kdf_m_kib: u32,
    pub kdf_t: u32,
    pub kdf_p: u32,
    pub index_codec: u8,
    pub index_comp_len: u64,
    pub index_raw_len: u64,
    pub payload_codec: u8,
    pub payload_comp_len: u64,
    pub payload_raw_len: u64,
    pub payload_stored_len: u64,
    pub chunk_size: u64,
    pub archive_id: [u8; 16],
}

#[derive(Clone)]
struct HeaderRaw {
    flags: u8,
    cipher: u8,
    kdf: u8,
    kdf_m: u32,
    kdf_t: u32,
    kdf_p: u32,
    salt: [u8; 16],
    wrap_nonce: [u8; 24],
    wrapped: [u8; 48],
    nonce_prefix: [u8; 8],
    archive_id: [u8; 16],
    index_codec: u8,
    index_comp_len: u64,
    index_raw_len: u64,
    index_stored_len: u64,
    index_comp_sha: [u8; 32],
    payload_codec: u8,
    payload_comp_len: u64,
    payload_raw_len: u64,
    payload_stored_len: u64,
    payload_comp_sha: [u8; 32],
    chunk_size: u64,
}

fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}

impl HeaderRaw {
    fn serialize_body(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(BODY_LEN);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(self.flags);
        v.push(self.cipher);
        v.push(self.kdf);
        push_u32(&mut v, self.kdf_m);
        push_u32(&mut v, self.kdf_t);
        push_u32(&mut v, self.kdf_p);
        v.extend_from_slice(&self.salt);
        v.extend_from_slice(&self.wrap_nonce);
        v.extend_from_slice(&self.wrapped);
        v.extend_from_slice(&self.nonce_prefix);
        v.extend_from_slice(&self.archive_id);
        v.push(self.index_codec);
        push_u64(&mut v, self.index_comp_len);
        push_u64(&mut v, self.index_raw_len);
        push_u64(&mut v, self.index_stored_len);
        v.extend_from_slice(&self.index_comp_sha);
        v.push(self.payload_codec);
        push_u64(&mut v, self.payload_comp_len);
        push_u64(&mut v, self.payload_raw_len);
        push_u64(&mut v, self.payload_stored_len);
        v.extend_from_slice(&self.payload_comp_sha);
        push_u64(&mut v, self.chunk_size);
        debug_assert_eq!(v.len(), BODY_LEN);
        v
    }

    fn serialize(&self) -> Vec<u8> {
        let mut v = self.serialize_body();
        let digest = sha256(&v);
        v.extend_from_slice(&digest);
        debug_assert_eq!(v.len(), HEADER_LEN);
        v
    }

    fn parse(data: &[u8]) -> Result<HeaderRaw, String> {
        if data.len() < 4 || &data[0..4] != MAGIC {
            return Err("fuck: bad magic".into());
        }
        if data.len() < 5 {
            return Err("fuck: file too small for header".into());
        }
        // v0.1.0 legacy archive (198-byte header, sha256 over first 166 bytes)
        if data.len() >= 198 && data[4] == 1 && ct_eq(&sha256(&data[..166]), &data[166..198]) {
            return Err(
                "fuck: v0.1.0 旧格式存档不兼容 (198 字节头)，请用旧版程序解压或重新压缩".to_string(),
            );
        }
        if data[4] != VERSION {
            // v0.2.x / v0.3.x share the 286-byte header layout: verify their header checksum first
            // so corrupted current-format files are not misreported as old-format archives.
            if data.len() >= HEADER_LEN
                && !ct_eq(&sha256(&data[..BODY_LEN]), &data[BODY_LEN..HEADER_LEN])
            {
                return Err("fuck: header checksum mismatch (corrupted file)".into());
            }
            if data[4] == 1 {
                return Err(
                    "fuck: v0.2.x 旧格式存档不兼容 (version 1, 索引无 filter 字段)，请用旧版程序解压或重新压缩"
                        .to_string(),
                );
            }
            if data[4] == 2 {
                return Err(
                    "fuck: v0.3.x 旧格式存档不兼容 (version 2, 单段 payload)，请用旧版程序解压或重新压缩"
                        .to_string(),
                );
            }
            return Err(format!("fuck: unsupported version {}", data[4]));
        }
        if data.len() < HEADER_LEN {
            return Err("fuck: file too small for header".into());
        }
        let body = &data[..BODY_LEN];
        let digest = sha256(body);
        if !ct_eq(&digest, &data[BODY_LEN..HEADER_LEN]) {
            return Err("fuck: header checksum mismatch (corrupted file)".into());
        }
        struct Cur<'a> {
            d: &'a [u8],
            p: usize,
        }
        impl<'a> Cur<'a> {
            fn u8(&mut self) -> u8 {
                let x = self.d[self.p];
                self.p += 1;
                x
            }
            fn u32(&mut self) -> u32 {
                let x = u32::from_le_bytes(self.d[self.p..self.p + 4].try_into().unwrap());
                self.p += 4;
                x
            }
            fn u64(&mut self) -> u64 {
                let x = u64::from_le_bytes(self.d[self.p..self.p + 8].try_into().unwrap());
                self.p += 8;
                x
            }
            fn take(&mut self, n: usize) -> &'a [u8] {
                let s = &self.d[self.p..self.p + n];
                self.p += n;
                s
            }
        }
        let mut c = Cur { d: body, p: 5 };
        let flags = c.u8();
        let cipher = c.u8();
        let kdf = c.u8();
        let kdf_m = c.u32();
        let kdf_t = c.u32();
        let kdf_p = c.u32();
        let mut salt = [0u8; 16];
        salt.copy_from_slice(c.take(16));
        let mut wrap_nonce = [0u8; 24];
        wrap_nonce.copy_from_slice(c.take(24));
        let mut wrapped = [0u8; 48];
        wrapped.copy_from_slice(c.take(48));
        let mut nonce_prefix = [0u8; 8];
        nonce_prefix.copy_from_slice(c.take(8));
        let mut archive_id = [0u8; 16];
        archive_id.copy_from_slice(c.take(16));
        let index_codec = c.u8();
        let index_comp_len = c.u64();
        let index_raw_len = c.u64();
        let index_stored_len = c.u64();
        let mut index_comp_sha = [0u8; 32];
        index_comp_sha.copy_from_slice(c.take(32));
        let payload_codec = c.u8();
        let payload_comp_len = c.u64();
        let payload_raw_len = c.u64();
        let payload_stored_len = c.u64();
        let mut payload_comp_sha = [0u8; 32];
        payload_comp_sha.copy_from_slice(c.take(32));
        let chunk_size = c.u64();
        debug_assert_eq!(c.p, BODY_LEN);
        Ok(HeaderRaw {
            flags,
            cipher,
            kdf,
            kdf_m,
            kdf_t,
            kdf_p,
            salt,
            wrap_nonce,
            wrapped,
            nonce_prefix,
            archive_id,
            index_codec,
            index_comp_len,
            index_raw_len,
            index_stored_len,
            index_comp_sha,
            payload_codec,
            payload_comp_len,
            payload_raw_len,
            payload_stored_len,
            payload_comp_sha,
            chunk_size,
        })
    }

    fn validate(&self) -> Result<(), String> {
        let encrypted = self.flags & FLAG_ENCRYPTED != 0;
        if self.flags & !FLAG_ENCRYPTED != 0 {
            return Err("fuck: unknown header flags".into());
        }
        if encrypted {
            if self.cipher != CIPHER_XCHACHA20POLY1305 || self.kdf != KDF_ARGON2ID {
                return Err("fuck: unsupported cipher/kdf".into());
            }
            if self.kdf_m < 8 || self.kdf_m > MAX_KDF_M_KIB {
                return Err(format!(
                    "fuck: kdf memory parameter out of range ({})",
                    self.kdf_m
                ));
            }
            if self.kdf_t < 1 || self.kdf_t > MAX_KDF_T {
                return Err(format!("fuck: kdf iterations out of range ({})", self.kdf_t));
            }
            if self.kdf_p < 1 || self.kdf_p > MAX_KDF_P {
                return Err(format!("fuck: kdf parallelism out of range ({})", self.kdf_p));
            }
            let nchunks = chunk_count(self.payload_comp_len, self.chunk_size);
            if self.index_stored_len != self.index_comp_len.saturating_add(16)
                || self.payload_stored_len
                    != self
                        .payload_comp_len
                        .saturating_add(16u64.saturating_mul(nchunks))
            {
                return Err("fuck: stored length fields inconsistent".into());
            }
        } else {
            if self.cipher != CIPHER_NONE
                || self.kdf != KDF_NONE
                || self.kdf_m != 0
                || self.kdf_t != 0
                || self.kdf_p != 0
                || self.salt != [0u8; 16]
                || self.wrap_nonce != [0u8; 24]
                || self.wrapped != [0u8; 48]
            {
                return Err("fuck: inconsistent cipher flags in plaintext archive".into());
            }
            if self.index_stored_len != self.index_comp_len
                || self.payload_stored_len != self.payload_comp_len
            {
                return Err("fuck: stored length fields inconsistent".into());
            }
            if self.archive_id != [0u8; 16] || self.nonce_prefix != [0u8; 8] || self.chunk_size != 0 {
                return Err("fuck: non-canonical fields in plaintext archive".into());
            }
        }
        if encrypted && (self.chunk_size < MIN_CHUNK || self.chunk_size > MAX_CHUNK) {
            return Err("fuck: bad chunk size in header".into());
        }
        if self.index_codec > CODEC_FCM {
            return Err("fuck: unknown index codec id in header".into());
        }
        if self.payload_codec != CODEC_MIXED {
            return Err("fuck: unsupported payload codec id in header".into());
        }
        if self.index_raw_len > MAX_RAW_ABS || self.payload_raw_len > MAX_RAW_ABS {
            return Err("fuck: declared raw size too large".into());
        }
        Ok(())
    }
}

fn chunk_count(comp_len: u64, chunk_size: u64) -> u64 {
    if comp_len == 0 {
        0
    } else if chunk_size == 0 {
        u64::MAX
    } else {
        (comp_len - 1) / chunk_size + 1
    }
}

/// Global decompression budget for the segmented payload (bases counted ONCE, not per segment).
fn check_segments_budget(table: &[(u8, u64, u64)], total_raw: u64) -> Result<(), String> {
    let mut comp_lzc: u64 = 0;
    let mut comp_fcm: u64 = 0;
    let mut comp_store: u64 = 0;
    let mut raw_fcm: u64 = 0;
    for &(codec, raw, comp) in table {
        match codec {
            CODEC_STORE => {
                if raw != comp {
                    return Err("fuck: store segment length mismatch".into());
                }
                comp_store = comp_store.saturating_add(comp);
            }
            CODEC_LZC => comp_lzc = comp_lzc.saturating_add(comp),
            CODEC_FCM | CODEC_FCM_LITE => {
                comp_fcm = comp_fcm.saturating_add(comp);
                raw_fcm = raw_fcm.saturating_add(raw);
            }
            _ => return Err(format!("fuck: unsupported segment codec {}", codec)),
        }
    }
    let budget = comp_store
        .saturating_add(comp_lzc.saturating_mul(4096))
        .saturating_add(comp_fcm.saturating_mul(128))
        .saturating_add((64 << 20) + (4 << 20));
    if total_raw > budget || total_raw > MAX_RAW_ABS || raw_fcm > FCM_RAW_ABS {
        return Err(format!(
            "decompression budget exceeded: {} bytes requested from {} compressed bytes (lzc={}, fcm={})",
            total_raw,
            comp_store.saturating_add(comp_lzc).saturating_add(comp_fcm),
            comp_lzc,
            comp_fcm
        ));
    }
    Ok(())
}

fn decompress_codec(codec: u8, comp: &[u8], raw_len: u64) -> Result<Vec<u8>, String> {
    match codec {
        CODEC_STORE => {
            if comp.len() as u64 != raw_len {
                return Err("fuck: store length mismatch".into());
            }
            Ok(comp.to_vec())
        }
        CODEC_LZC => lzc::decompress(comp, raw_len),
        CODEC_DEFLATE => inflate_limited(comp, raw_len),
        CODEC_FCM => fcm::decompress(comp, raw_len),
        CODEC_FCM_LITE => fcm_lite::decompress(comp, raw_len),
        _ => Err(format!("fuck: unknown codec {}", codec)),
    }
}

/// Probe a single file: if a sample doesn't shrink at all, classify it as incompressible (raw).
fn file_incompressible(data: &[u8]) -> bool {
    if data.len() < 32 * 1024 {
        return false;
    }
    const SEG: usize = 256 << 10;
    let sample: Vec<u8>;
    let probe: &[u8] = if data.len() <= 3 * SEG {
        data
    } else {
        let mid = data.len() / 2 - SEG / 2;
        sample = [&data[..SEG], &data[mid..mid + SEG], &data[data.len() - SEG..]].concat();
        &sample
    };
    let c = lzc::compress(probe, 1);
    c.len() >= probe.len() * 995 / 1000
}

fn looks_incompressible(data: &[u8]) -> bool {
    if data.len() < 4096 {
        return false;
    }
    const SEG: usize = 256 << 10;
    let sample: Vec<u8>;
    let probe: &[u8] = if data.len() <= 3 * SEG {
        data
    } else {
        let mid = data.len() / 2 - SEG / 2;
        sample = [&data[..SEG], &data[mid..mid + SEG], &data[data.len() - SEG..]].concat();
        &sample
    };
    let c = lzc::compress(probe, 1);
    c.len() >= probe.len() * 995 / 1000
}

struct Segment {
    start: usize,
    end: usize,
    raw: bool,
}

/// Partition the solid stream into segments aligned to file boundaries.
/// Consecutive incompressible files form raw (stored) segments; the rest are compressible.
fn build_segments(entries: &[Entry], solid: &[u8], strategy: Strategy) -> Vec<Segment> {
    let solid_len = solid.len();
    let mut files: Vec<(u64, u64)> = entries
        .iter()
        .filter(|e| !e.is_dir && e.size > 0)
        .map(|e| (e.stream_offset, e.size))
        .collect();
    files.sort();
    // verify the files tile the solid stream exactly
    let mut expected = 0u64;
    let mut ok = true;
    for &(off, size) in &files {
        if off != expected {
            ok = false;
            break;
        }
        expected = match expected.checked_add(size) {
            Some(v) => v,
            None => {
                ok = false;
                break;
            }
        };
    }
    if !ok || expected != solid_len as u64 {
        // fallback: split the whole stream into fixed 16 MiB compressible segments
        let mut out = Vec::new();
        let mut p = 0usize;
        while p < solid_len {
            let q = (p + (16 << 20)).min(solid_len);
            out.push(Segment { start: p, end: q, raw: false });
            p = q;
        }
        return out;
    }
    // group consecutive files by class, then split oversized groups
    let mut groups: Vec<Segment> = Vec::new();
    for &(off, size) in &files {
        let start = off as usize;
        let end = start + size as usize;
        let raw = if strategy == Strategy::Store {
            true // pure store: no probing, group into raw segments
        } else {
            file_incompressible(&solid[start..end])
        };
        if let Some(last) = groups.last_mut() {
            let limit = if raw { 64 << 20 } else { 16 << 20 };
            if last.raw == raw && end - last.start <= limit {
                last.end = end;
                continue;
            }
        }
        groups.push(Segment { start, end, raw });
    }
    // split oversized single-file segments
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        let limit = if g.raw { 64 << 20 } else { 16 << 20 };
        let mut p = g.start;
        while p < g.end {
            let q = (p + limit).min(g.end);
            out.push(Segment { start: p, end: q, raw: g.raw });
            p = q;
        }
    }
    out
}

/// Compress one segment with the requested strategy; returns (codec, compressed bytes).
fn compress_segment(
    data: &[u8],
    raw_class: bool,
    strategy: Strategy,
    level_override: Option<u32>,
    cb: &mut dyn FnMut(usize),
) -> (u8, Vec<u8>) {
    if data.is_empty() || raw_class || strategy == Strategy::Store {
        cb(data.len());
        return (CODEC_STORE, data.to_vec());
    }
    match strategy {
        Strategy::Store => {
            cb(data.len());
            (CODEC_STORE, data.to_vec())
        }
        Strategy::Size => {
            if looks_incompressible(data) {
                cb(data.len());
                return (CODEC_STORE, data.to_vec());
            }
            // FCM first (its tables are dropped when compress() returns), then a cheap LZC-1 probe
            // decides whether running the slow LZC-9 candidate is worthwhile (only when it is close
            // to FCM, e.g. highly repetitive data where LZC may win).
            let _ = level_override;
            let fc = if (data.len() as u64) <= (1u64 << 30) {
                Some(fcm::compress_cb(data, &mut |p| cb(p)))
            } else {
                None
            };
            let lz1 = lzc::compress(data, 1);
            let lz9 = match &fc {
                Some(fc) if (lz1.len() as f64) <= (fc.len() as f64) * 1.08 => {
                    Some(lzc::compress_cb(data, 9, &mut |p| cb(p)))
                }
                None => Some(lzc::compress_cb(data, 9, &mut |p| cb(p))),
                _ => None,
            };
            cb(data.len());
            let best = match (fc, lz9) {
                (Some(fc), Some(lz)) if lz.len() < fc.len() => (CODEC_LZC, lz),
                (Some(fc), _) => (CODEC_FCM, fc),
                (None, Some(lz)) => (CODEC_LZC, lz),
                (None, None) => (CODEC_STORE, data.to_vec()),
            };
            if best.1.len() < data.len() {
                best
            } else {
                (CODEC_STORE, data.to_vec())
            }
        }
        Strategy::Balanced => {
            if looks_incompressible(data) {
                cb(data.len());
                return (CODEC_STORE, data.to_vec());
            }
            let _ = level_override;
            let lite = fcm_lite::compress_cb(data, &mut |p| cb(p));
            // Cheap LZC-1 probe: for very repetitive data LZC still wins, compare with LZC-9 then.
            let lz1 = lzc::compress(data, 1);
            let lz9 = if (lz1.len() as f64) <= (lite.len() as f64) * 1.05 {
                Some(lzc::compress_cb(data, 9, &mut |p| cb(p)))
            } else {
                None
            };
            cb(data.len());
            let best = match lz9 {
                Some(lz) if lz.len() < lite.len() => (CODEC_LZC, lz),
                _ => (CODEC_FCM_LITE, lite),
            };
            if best.1.len() < data.len() {
                best
            } else {
                (CODEC_STORE, data.to_vec())
            }
        }
        Strategy::Fast | Strategy::Lzc => {
            if looks_incompressible(data) {
                cb(data.len());
                return (CODEC_STORE, data.to_vec());
            }
            let level = level_override
                .unwrap_or(match strategy {
                    Strategy::Fast => 3,
                    _ => 9,
                })
                .clamp(1, 9);
            let c = lzc::compress_cb(data, level, &mut |p| cb(p));
            cb(data.len());
            if c.len() < data.len() {
                (CODEC_LZC, c)
            } else {
                (CODEC_STORE, data.to_vec())
            }
        }
    }
}

/// Compress the solid stream into the v3 segmented payload blob:
/// [u32 seg_count] then per segment [codec u8, raw_len u64, comp_len u64] then concatenated data.
/// Compressible runs are split into blocks of this size so they can be compressed in parallel
/// (each block is independently compressed, exactly like the old 16 MiB segments).
const PAR_BLOCK: usize = 4 << 20;

fn compress_segmented(
    entries: &[Entry],
    solid: &[u8],
    strategy: Strategy,
    level_override: Option<u32>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
) -> Vec<u8> {
    let segs = build_segments(entries, solid, strategy);
    // Split compressible segments into PAR_BLOCK chunks; raw segments stay whole.
    let mut units: Vec<(usize, usize, bool)> = Vec::new();
    for seg in &segs {
        if seg.raw || strategy == Strategy::Store {
            units.push((seg.start, seg.end, seg.raw));
        } else {
            let mut p = seg.start;
            while p < seg.end {
                let q = (p + PAR_BLOCK).min(seg.end);
                units.push((p, q, false));
                p = q;
            }
        }
    }
    let total_raw = solid.len() as u64;
    let results: Vec<std::sync::Mutex<Option<(u8, Vec<u8>)>>> = (0..units.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    let nthreads = if units.len() <= 1 || strategy == Strategy::Store {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(12)
            .min(crate::thread_cap())
            .min(units.len())
    };
    cb(0, total_raw);
    if nthreads <= 1 {
        let mut done = 0u64;
        for (i, &(s, e, raw)) in units.iter().enumerate() {
            let data = &solid[s..e];
            let seg_len = data.len() as u64;
            let (codec, comp) = compress_segment(data, raw, strategy, level_override, &mut |p| {
                cb(done.saturating_add((p as u64).min(seg_len)), total_raw);
            });
            done += seg_len;
            cb(done.min(total_raw), total_raw);
            *results[i].lock().unwrap() = Some((codec, comp));
        }
        cb(total_raw, total_raw);
    } else {
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let done_bytes = AtomicU64::new(0);
        let finished = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(nthreads);
            for _ in 0..nthreads {
                handles.push(scope.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= units.len() {
                        break;
                    }
                    let (s, e, raw) = units[i];
                    let data = &solid[s..e];
                    let seg_len = (e - s) as u64;
                    let mut last = 0u64;
                    let (codec, comp) =
                        compress_segment(data, raw, strategy, level_override, &mut |p| {
                            let pp = (p as u64).min(seg_len);
                            if pp > last {
                                done_bytes.fetch_add(pp - last, Ordering::Relaxed);
                                last = pp;
                            }
                        });
                    if seg_len > last {
                        done_bytes.fetch_add(seg_len - last, Ordering::Relaxed);
                    }
                    *results[i].lock().unwrap() = Some((codec, comp));
                }));
            }
            // progress reporter owns the callback while workers only touch atomics
            let rep = scope.spawn(|| {
                loop {
                    cb(done_bytes.load(Ordering::Relaxed).min(total_raw), total_raw);
                    if finished.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                cb(total_raw, total_raw);
            });
            for h in handles {
                let _ = h.join();
            }
            finished.store(true, Ordering::Relaxed);
            let _ = rep.join();
        });
    }

    let mut table: Vec<u8> = Vec::with_capacity(4 + units.len() * 17);
    let mut blobs: Vec<Vec<u8>> = Vec::with_capacity(units.len());
    table.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for (i, &(s, e, _)) in units.iter().enumerate() {
        let (codec, comp) = results[i]
            .lock()
            .unwrap()
            .take()
            .unwrap_or((CODEC_STORE, solid[s..e].to_vec()));
        table.push(codec);
        table.extend_from_slice(&((e - s) as u64).to_le_bytes());
        table.extend_from_slice(&(comp.len() as u64).to_le_bytes());
        blobs.push(comp);
    }
    let total_len: usize = table.len() + blobs.iter().map(|b| b.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&table);
    for b in blobs {
        out.extend_from_slice(&b);
    }
    out
}

/// Parse and decompress the v3 segmented payload blob into the full solid stream.
/// One entry of the v3 payload segment table.
#[derive(Clone, Debug)]
pub struct PayloadSegment {
    pub codec: u8,
    pub raw_len: u64,
    pub comp_off: usize,
    pub comp_len: usize,
}

/// Parse + validate the v3 payload segment table (bounds, codec allow-list, global budget).
pub fn parse_segment_table(comp: &[u8], expected_raw: u64) -> Result<Vec<PayloadSegment>, String> {
    if comp.len() < 4 {
        return Err("fuck: payload table truncated".into());
    }
    let n = u32::from_le_bytes(comp[0..4].try_into().unwrap()) as usize;
    if n > 1_000_000 {
        return Err("fuck: too many payload segments".into());
    }
    let table_len = 4usize
        .checked_add(
            n.checked_mul(17)
                .ok_or_else(|| "fuck: segment table overflow".to_string())?,
        )
        .ok_or_else(|| "fuck: segment table overflow".to_string())?;
    if table_len > comp.len() {
        return Err("fuck: payload table truncated".into());
    }
    let mut table: Vec<(u8, u64, u64)> = Vec::with_capacity(n);
    let mut sum_raw: u64 = 0;
    let mut sum_comp: u64 = 0;
    let mut tp = 4usize;
    for _ in 0..n {
        let codec = comp[tp];
        let raw_len = u64::from_le_bytes(comp[tp + 1..tp + 9].try_into().unwrap());
        let comp_len = u64::from_le_bytes(comp[tp + 9..tp + 17].try_into().unwrap());
        tp += 17;
        if codec != CODEC_STORE && codec != CODEC_LZC && codec != CODEC_FCM && codec != CODEC_FCM_LITE {
            return Err(format!("fuck: unsupported segment codec {}", codec));
        }
        sum_raw = sum_raw
            .checked_add(raw_len)
            .ok_or_else(|| "fuck: raw length overflow".to_string())?;
        sum_comp = sum_comp
            .checked_add(comp_len)
            .ok_or_else(|| "fuck: compressed length overflow".to_string())?;
        table.push((codec, raw_len, comp_len));
    }
    if sum_raw != expected_raw {
        return Err("fuck: segment raw lengths do not match header".into());
    }
    if (table_len as u64)
        .checked_add(sum_comp)
        .map(|v| v != comp.len() as u64)
        .unwrap_or(true)
    {
        return Err("fuck: segment compressed lengths do not match payload".into());
    }
    check_segments_budget(&table, expected_raw)?;
    let mut out = Vec::with_capacity(n);
    let mut off = table_len;
    for (codec, raw_len, comp_len) in table {
        let clen = usize::try_from(comp_len).map_err(|_| "fuck: segment too large".to_string())?;
        let end = off
            .checked_add(clen)
            .ok_or_else(|| "fuck: segment offset overflow".to_string())?;
        if end > comp.len() {
            return Err("fuck: segment data truncated".into());
        }
        out.push(PayloadSegment { codec, raw_len, comp_off: off, comp_len: clen });
        off = end;
    }
    Ok(out)
}

fn decompress_segmented(comp: &[u8], expected_raw: u64) -> Result<Vec<u8>, String> {
    let table = parse_segment_table(comp, expected_raw)?;
    let expected = usize::try_from(expected_raw).map_err(|_| "fuck: payload too large".to_string())?;
    let decompress_one = |seg: &PayloadSegment| -> Result<Vec<u8>, String> {
        let piece = &comp[seg.comp_off..seg.comp_off + seg.comp_len];
        let d = decompress_codec(seg.codec, piece, seg.raw_len)?;
        if d.len() as u64 != seg.raw_len {
            return Err("fuck: segment raw length mismatch".into());
        }
        Ok(d)
    };
    // Decode independent segments in parallel (FCM segments are the slow ones).
    let nthreads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8)
            .min(crate::thread_cap())
        .min(table.len().max(1));
    if nthreads <= 1 || table.len() <= 1 {
        let mut out: Vec<u8> = Vec::with_capacity(expected.min(256 << 20));
        for seg in &table {
            out.extend_from_slice(&decompress_one(seg)?);
        }
        if out.len() != expected {
            return Err("fuck: payload raw length mismatch".into());
        }
        return Ok(out);
    }
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let parts: Vec<std::sync::Mutex<Option<Result<Vec<u8>, String>>>> =
        (0..table.len()).map(|_| std::sync::Mutex::new(None)).collect();
    let first_err: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..nthreads {
            scope.spawn(|| loop {
                if first_err.lock().unwrap().is_some() {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= table.len() {
                    break;
                }
                let r = decompress_one(&table[i]);
                match &r {
                    Err(e) => {
                        let mut fe = first_err.lock().unwrap();
                        if fe.is_none() {
                            *fe = Some(e.clone());
                        }
                    }
                    Ok(d) if d.len() as u64 != table[i].raw_len => {
                        let mut fe = first_err.lock().unwrap();
                        if fe.is_none() {
                            *fe = Some("fuck: segment raw length mismatch".into());
                        }
                    }
                    _ => {}
                }
                *parts[i].lock().unwrap() = Some(r);
            });
        }
    });
    if let Some(e) = first_err.into_inner().unwrap() {
        return Err(e);
    }
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(256 << 20));
    for (i, part) in parts.into_iter().enumerate() {
        let d = part
            .into_inner()
            .unwrap()
            .ok_or_else(|| format!("fuck: segment {} was not decoded", i))?
            ?;
        out.extend_from_slice(&d);
    }
    if out.len() != expected {
        return Err("fuck: payload raw length mismatch".into());
    }
    Ok(out)
}

fn make_aad(body_hash: &[u8; 32], kind: &[u8; 3], idx: u64, total: u64) -> Vec<u8> {
    let mut a = Vec::with_capacity(51);
    a.extend_from_slice(body_hash);
    a.extend_from_slice(kind);
    a.extend_from_slice(&idx.to_le_bytes());
    a.extend_from_slice(&total.to_le_bytes());
    a
}

pub struct WriteResult {
    pub info: FuckInfo,
    pub payload_raw_len: u64,
    pub payload_comp_len: u64,
}

/// Build and write a .fuck archive.
pub fn write_fuck(
    out_path: &Path,
    entries: &mut [Entry],
    opts: &FuckOptions,
    solid_stream: &[u8],
) -> Result<WriteResult, String> {
    write_fuck_cb(out_path, entries, opts, solid_stream, &mut |_, _| {})
}

/// Like [`write_fuck`], reporting progress (raw bytes processed / total raw bytes).
pub fn write_fuck_cb(
    out_path: &Path,
    entries: &mut [Entry],
    opts: &FuckOptions,
    solid_stream: &[u8],
    cb: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<WriteResult, String> {
    if let Some(pwd) = &opts.password {
        if pwd.is_empty() {
            return Err("empty password is not allowed".into());
        }
    }
    let payload_codec = CODEC_MIXED;
    let payload_comp = compress_segmented(entries, solid_stream, opts.strategy, opts.level, cb);
    let index_raw = encode_index(entries);
    let idx_lzc = lzc::compress(&index_raw, 9);
    let (index_codec, index_comp) = if idx_lzc.len() < index_raw.len() {
        (CODEC_LZC, idx_lzc)
    } else {
        (CODEC_STORE, index_raw.clone())
    };

    let encrypted = opts.password.is_some();
    let chunk_size = if encrypted {
        (opts.chunk_size as u64).max(MIN_CHUNK).min(MAX_CHUNK)
    } else {
        0
    };
    let nchunks = chunk_count(payload_comp.len() as u64, chunk_size);

    let mut archive_id = [0u8; 16];
    let mut nonce_prefix = [0u8; 8];
    if encrypted {
        random_bytes(&mut archive_id)?;
        random_bytes(&mut nonce_prefix)?;
    }
    let mut salt = [0u8; 16];
    let mut wrap_nonce = [0u8; 24];
    let mut wrapped = [0u8; 48];
    let (kdf_m, kdf_t, kdf_p) = if encrypted {
        (65536u32, 3u32, 1u32)
    } else {
        (0, 0, 0)
    };

    let mut dek = [0u8; 32];
    if encrypted {
        let pwd = opts.password.as_ref().unwrap();
        if pwd.is_empty() {
            return Err("empty password is not allowed".into());
        }
        random_bytes(&mut salt)?;
        random_bytes(&mut wrap_nonce)?;
        random_bytes(&mut dek)?;
        let mut kek = derive_kek(pwd.as_bytes(), &salt, kdf_m, kdf_t, kdf_p)?;
        let w = seal(&kek, &wrap_nonce, b"FUCK-DEK-v1", &dek)?;
        kek.zeroize();
        wrapped.copy_from_slice(&w);
    }

    let index_stored_len = index_comp.len() as u64 + if encrypted { 16 } else { 0 };
    let payload_stored_len =
        payload_comp.len() as u64 + if encrypted { 16 * nchunks } else { 0 };

    let hdr = HeaderRaw {
        flags: if encrypted { FLAG_ENCRYPTED } else { 0 },
        cipher: if encrypted {
            CIPHER_XCHACHA20POLY1305
        } else {
            CIPHER_NONE
        },
        kdf: if encrypted { KDF_ARGON2ID } else { KDF_NONE },
        kdf_m,
        kdf_t,
        kdf_p,
        salt,
        wrap_nonce,
        wrapped,
        nonce_prefix,
        archive_id,
        index_codec,
        index_comp_len: index_comp.len() as u64,
        index_raw_len: index_raw.len() as u64,
        index_stored_len,
        index_comp_sha: sha256(&index_comp),
        payload_codec,
        payload_comp_len: payload_comp.len() as u64,
        payload_raw_len: solid_stream.len() as u64,
        payload_stored_len,
        payload_comp_sha: sha256(&payload_comp),
        chunk_size,
    };
    let body = hdr.serialize_body();
    let body_hash = sha256(&body);
    let header = hdr.serialize();

    let index_blob: Vec<u8>;
    let payload_blob: Vec<u8>;
    if encrypted {
        let idx_key = derive_subkey(&dek, b"FUCK-INDEX-v1");
        let pay_key = derive_subkey(&dek, b"FUCK-PAYLOAD-v1");
        let inonce = chunk_nonce(&nonce_prefix, u64::MAX);
        index_blob = seal(&idx_key, &inonce, &make_aad(&body_hash, b"IDX", 0, 0), &index_comp)?;
        let mut blob = Vec::with_capacity(payload_stored_len as usize);
        for (i, chunk) in payload_comp.chunks(chunk_size as usize).enumerate() {
            let n = chunk_nonce(&nonce_prefix, i as u64);
            let aad = make_aad(&body_hash, b"PAY", i as u64, nchunks);
            blob.extend_from_slice(&seal(&pay_key, &n, &aad, chunk)?);
        }
        payload_blob = blob;
    } else {
        index_blob = index_comp.clone();
        payload_blob = payload_comp.clone();
    }
    dek.zeroize();

    let mut out = Vec::with_capacity(header.len() + index_blob.len() + payload_blob.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&index_blob);
    out.extend_from_slice(&payload_blob);
    fs::write(out_path, &out).map_err(|e| format!("cannot write {}: {}", out_path.display(), e))?;

    Ok(WriteResult {
        info: FuckInfo {
            version: VERSION,
            encrypted,
            cipher: hdr.cipher,
            kdf: hdr.kdf,
            kdf_m_kib: hdr.kdf_m,
            kdf_t: hdr.kdf_t,
            kdf_p: hdr.kdf_p,
            index_codec: hdr.index_codec,
            index_comp_len: hdr.index_comp_len,
            index_raw_len: hdr.index_raw_len,
            payload_codec: hdr.payload_codec,
            payload_comp_len: hdr.payload_comp_len,
            payload_raw_len: hdr.payload_raw_len,
            payload_stored_len: hdr.payload_stored_len,
            chunk_size: hdr.chunk_size,
            archive_id: hdr.archive_id,
        },
        payload_raw_len: solid_stream.len() as u64,
        payload_comp_len: payload_comp.len() as u64,
    })
}

struct Parsed {
    hdr: HeaderRaw,
    body_hash: [u8; 32],
    data: Vec<u8>,
    index_start: usize,
    payload_start: usize,
    key: Option<[u8; 32]>, // DEK when encrypted
}

impl Drop for Parsed {
    fn drop(&mut self) {
        if let Some(k) = &mut self.key {
            k.zeroize();
        }
    }
}

fn parse_and_unlock(path: &Path, password: Option<&str>) -> Result<Parsed, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let hdr = HeaderRaw::parse(&data)?;
    hdr.validate()?;
    let total = data.len() as u64;
    let expected = (HEADER_LEN as u64)
        .checked_add(hdr.index_stored_len)
        .and_then(|x| x.checked_add(hdr.payload_stored_len))
        .ok_or_else(|| "fuck: header length overflow".to_string())?;
    if expected != total {
        return Err("fuck: file length does not match header (truncated or corrupted)".into());
    }
    let encrypted = hdr.flags & FLAG_ENCRYPTED != 0;
    let mut key = None;
    if encrypted {
        let pwd = password
            .ok_or_else(|| "this archive is encrypted; password required (-p)".to_string())?;
        let mut kek = derive_kek(pwd.as_bytes(), &hdr.salt, hdr.kdf_m, hdr.kdf_t, hdr.kdf_p)?;
        let res = open(&kek, &hdr.wrap_nonce, b"FUCK-DEK-v1", &hdr.wrapped);
        kek.zeroize();
        let mut dek_vec = res.map_err(|_| "wrong password or corrupted archive".to_string())?;
        if dek_vec.len() != 32 {
            dek_vec.zeroize();
            return Err("fuck: bad wrapped key".into());
        }
        let mut dek = [0u8; 32];
        dek.copy_from_slice(&dek_vec);
        dek_vec.zeroize();
        key = Some(dek);
    } else if password.is_some() {
        return Err("archive is not encrypted (remove -p)".into());
    }
    let body_hash = sha256(&data[..BODY_LEN]);
    let index_start = HEADER_LEN;
    let payload_start = index_start + hdr.index_stored_len as usize;
    Ok(Parsed {
        hdr,
        body_hash,
        data,
        index_start,
        payload_start,
        key,
    })
}

impl Parsed {
    fn decode_index_blob(&self) -> Result<Vec<u8>, String> {
        let blob =
            &self.data[self.index_start..self.index_start + self.hdr.index_stored_len as usize];
        let comp: Vec<u8> = if let Some(dek) = &self.key {
            let mut idx_key = derive_subkey(dek, b"FUCK-INDEX-v1");
            let nonce = chunk_nonce(&self.hdr.nonce_prefix, u64::MAX);
            let r = open(&idx_key, &nonce, &make_aad(&self.body_hash, b"IDX", 0, 0), blob);
            idx_key.zeroize();
            r?
        } else {
            blob.to_vec()
        };
        if comp.len() as u64 != self.hdr.index_comp_len
            || !ct_eq(&sha256(&comp), &self.hdr.index_comp_sha)
        {
            return Err("fuck: index integrity check failed".into());
        }
        check_index_budget(comp.len() as u64, self.hdr.index_raw_len)?;
        let raw = decompress_codec(self.hdr.index_codec, &comp, self.hdr.index_raw_len)?;
        if raw.len() as u64 != self.hdr.index_raw_len {
            return Err("fuck: index raw length mismatch".into());
        }
        Ok(raw)
    }

    /// Decrypt (if needed) and integrity-check the compressed payload blob (segment table + data).
    fn payload_blob(&self) -> Result<Vec<u8>, String> {
        let blob = &self.data[self.payload_start..];
        let comp: Vec<u8> = if let Some(dek) = &self.key {
            let mut pay_key = derive_subkey(dek, b"FUCK-PAYLOAD-v1");
            let nonce_prefix = self.hdr.nonce_prefix;
            let body_hash = self.body_hash;
            let chunk_size = self.hdr.chunk_size as usize;
            let comp_len = self.hdr.payload_comp_len as usize;
            let total_chunks = chunk_count(comp_len as u64, self.hdr.chunk_size) as usize;
            let expected_blob = comp_len
                .checked_add(total_chunks.checked_mul(16).ok_or_else(|| "fuck: payload size overflow".to_string())?)
                .ok_or_else(|| "fuck: payload size overflow".to_string())?;
            if blob.len() != expected_blob {
                pay_key.zeroize();
                return Err(if blob.len() < expected_blob {
                    "fuck: payload truncated".into()
                } else {
                    "fuck: trailing payload bytes".into()
                });
            }
            // Chunks are independent (own nonce/AAD): decrypt them in parallel into disjoint
            // byte ranges of one preallocated output buffer.
            let mut out: Vec<u8> = vec![0u8; comp_len];
            let nthreads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(8)
            .min(crate::thread_cap())
                .min(total_chunks.max(1));
            let decrypt_range = |out_slice: &mut [u8], first: usize, last: usize, first_byte: usize| -> Result<(), String> {
                let mut pos = first_byte; // ciphertext offset (includes the 16-byte tag of each chunk)
                let mut off = 0usize;     // plaintext offset inside out_slice (no tags!)
                for i in first..last {
                    let plain_len = chunk_size.min(comp_len - i * chunk_size);
                    let ct_len = plain_len + 16;
                    let end = pos
                        .checked_add(ct_len)
                        .ok_or_else(|| "fuck: payload offset overflow".to_string())?;
                    let nonce = chunk_nonce(&nonce_prefix, i as u64);
                    let aad = make_aad(&body_hash, b"PAY", i as u64, total_chunks as u64);
                    let pt = open(&pay_key, &nonce, &aad, &blob[pos..end])?;
                    if off + pt.len() > out_slice.len() {
                        return Err("fuck: payload length overflow".into());
                    }
                    out_slice[off..off + pt.len()].copy_from_slice(&pt);
                    pos = end;
                    off += plain_len;
                }
                Ok(())
            };
            if nthreads <= 1 || total_chunks <= 1 {
                decrypt_range(&mut out, 0, total_chunks, 0)?;
            } else {
                let chunks_per = (total_chunks + nthreads - 1) / nthreads;
                // (first chunk, last chunk, plaintext byte offset of `first`, ciphertext byte
                // offset of `first`). Plaintext chunks are chunk_size apart; ciphertext chunks
                // are (chunk_size + 16) apart because every chunk carries a 16-byte AEAD tag.
                let mut bounds: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(nthreads);
                for t in 0..nthreads {
                    let first = t * chunks_per;
                    if first >= total_chunks {
                        break;
                    }
                    let last = ((t + 1) * chunks_per).min(total_chunks);
                    let p_first = first
                        .checked_mul(chunk_size)
                        .ok_or_else(|| "fuck: payload size overflow".to_string())?;
                    let c_first = first
                        .checked_mul(chunk_size + 16)
                        .ok_or_else(|| "fuck: payload size overflow".to_string())?;
                    bounds.push((first, last, p_first, c_first));
                }
                let first_err: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
                let mut rest: &mut [u8] = out.as_mut_slice();
                std::thread::scope(|scope| {
                    for &(first, last, p_first, c_first) in &bounds {
                        let p_last = (last * chunk_size).min(comp_len);
                        let (slice, tail) = rest.split_at_mut(p_last - p_first);
                        rest = tail;
                        let first_err = &first_err;
                        scope.spawn(move || {
                            if let Err(e) = decrypt_range(slice, first, last, c_first) {
                                let mut fe = first_err.lock().unwrap();
                                if fe.is_none() {
                                    *fe = Some(e);
                                }
                            }
                        });
                    }
                });
                if let Some(e) = first_err.into_inner().unwrap() {
                    pay_key.zeroize();
                    return Err(e);
                }
            }
            pay_key.zeroize();
            out
        } else {
            blob.to_vec()
        };
        if comp.len() as u64 != self.hdr.payload_comp_len
            || !ct_eq(&sha256(&comp), &self.hdr.payload_comp_sha)
        {
            return Err("fuck: payload integrity check failed".into());
        }
        Ok(comp)
    }

    fn decode_solid(&self) -> Result<Vec<u8>, String> {
        let comp = self.payload_blob()?;
        decompress_segmented(&comp, self.hdr.payload_raw_len)
    }
}

/// Read a single file's original bytes from a .fuck archive (inverse filter applied, CRC32+SHA-256 verified).
pub fn read_entry_fuck(path: &Path, entry_path: &str, password: Option<&str>) -> Result<Vec<u8>, String> {
    let (entries, solid) = read_all_fuck(path, password)?;
    entry_from_solid(&entries, &solid, entry_path)
}

/// Decode the whole archive into (index entries, uncompressed solid stream). Used by [`ArchiveReader`].
pub fn read_all_fuck(path: &Path, password: Option<&str>) -> Result<(Vec<Entry>, Vec<u8>), String> {
    let p = parse_and_unlock(path, password)?;
    let idx_raw = p.decode_index_blob()?;
    let entries = decode_index(&idx_raw)?;
    let solid = p.decode_solid()?;
    Ok((entries, solid))
}

/// Open a .fuck archive lazily: decode header + index + decrypted payload blob and validate the
/// segment table, but do NOT decompress any segment yet (used by `ArchiveReader` for fast previews).
pub fn open_fuck_payload(
    path: &Path,
    password: Option<&str>,
) -> Result<(Vec<Entry>, Vec<u8>, Vec<PayloadSegment>), String> {
    let p = parse_and_unlock(path, password)?;
    let idx_raw = p.decode_index_blob()?;
    let entries = decode_index(&idx_raw)?;
    let blob = p.payload_blob()?;
    let segs = parse_segment_table(&blob, p.hdr.payload_raw_len)?;
    Ok((entries, blob, segs))
}

/// Decode a segment into its raw bytes, at least `target` of them (FCM/FCM-Lite stop as soon
/// as `target` bytes are produced; store/LZC always yield the whole segment). For FCM codecs
/// `report(produced)` is called about every 8 KiB; returning `false` cancels → `Ok(None)`.
fn decode_segment_cb(
    blob: &[u8],
    seg: &PayloadSegment,
    target: usize,
    report: &mut dyn FnMut(usize) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let piece = &blob[seg.comp_off..seg.comp_off + seg.comp_len];
    let raw_len = usize::try_from(seg.raw_len).map_err(|_| "fuck: segment too large".to_string())?;
    if target > raw_len {
        return Err("fuck: segment decode target out of range".into());
    }
    match seg.codec {
        CODEC_STORE => {
            if seg.comp_len != raw_len {
                return Err("fuck: store segment length mismatch".into());
            }
            Ok(Some(piece.to_vec()))
        }
        CODEC_LZC => {
            let d = lzc::decompress(piece, seg.raw_len)?;
            if d.len() != raw_len {
                return Err("fuck: segment raw length mismatch".into());
            }
            Ok(Some(d))
        }
        CODEC_FCM | CODEC_FCM_LITE => {
            // Reject a codec stream whose declared raw length disagrees with the segment table
            // BEFORE constructing the decoder (PartialFcm::new would otherwise trust it and
            // allocate buffers sized from untrusted data). The lazy reader does the same check.
            if piece.len() < 8 || u64::from_le_bytes(piece[..8].try_into().unwrap()) != seg.raw_len {
                return Err("fuck: segment raw length mismatch".into());
            }
            let mut cb = |produced: usize, _t: usize| report(produced);
            let (ok, data) = if seg.codec == CODEC_FCM {
                let mut pf = fcm::PartialFcm::new(piece)?;
                if pf.raw_len() as u64 != seg.raw_len {
                    return Err("fuck: segment raw length mismatch".into());
                }
                let ok = pf.ensure_cb(target, &mut cb)?;
                (ok, pf.into_data())
            } else {
                let mut pf = fcm_lite::PartialFcmLite::new(piece)?;
                if pf.raw_len() as u64 != seg.raw_len {
                    return Err("fuck: segment raw length mismatch".into());
                }
                let ok = pf.ensure_cb(target, &mut cb)?;
                (ok, pf.into_data())
            };
            if !ok {
                return Ok(None);
            }
            if data.len() < target {
                return Err("fuck: segment raw length mismatch".into());
            }
            Ok(Some(data))
        }
        other => Err(format!("fuck: unsupported segment codec {}", other)),
    }
}

/// Read one entry with a worker pool: every payload segment the entry touches is decoded in
/// parallel (FCM/FCM-Lite included) instead of one segment at a time on the calling thread.
/// `cb(done, total)` reports monotonic progress in original entry bytes; setting `cancel`
/// aborts the decode and returns `Ok(None)`.
pub fn read_entry_parallel(
    path: &Path,
    entry_path: &str,
    password: Option<&str>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    let (entries, blob, segs) = open_fuck_payload(path, password)?;
    let e = entries
        .iter()
        .find(|e| e.path == entry_path)
        .cloned()
        .ok_or_else(|| format!("entry not found: {}", entry_path))?;
    if e.is_dir {
        return Err("entry is a directory".into());
    }
    if e.filter != bcj::FILTER_NONE && e.filter != bcj::FILTER_X86 {
        return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
    }
    let start = e.stream_offset;
    let end = start.checked_add(e.size).ok_or_else(|| "fuck: entry offset overflow".to_string())?;
    let total_raw = segs
        .iter()
        .try_fold(0u64, |a, s| a.checked_add(s.raw_len))
        .ok_or_else(|| "fuck: payload raw length overflow".to_string())?;
    if end > total_raw {
        return Err(format!("fuck: entry {} out of range", e.path));
    }
    // (segment index, lo, hi): the part [lo, hi) of each overlapping segment this entry needs.
    let mut need: Vec<(usize, usize, usize)> = Vec::new();
    let mut seg_start = 0u64;
    for (si, s) in segs.iter().enumerate() {
        let seg_end = seg_start.saturating_add(s.raw_len);
        let a = start.max(seg_start);
        let b = end.min(seg_end);
        if a < b {
            need.push((si, (a - seg_start) as usize, (b - seg_start) as usize));
        }
        seg_start = seg_end;
    }
    let results: Vec<std::sync::Mutex<Option<Vec<u8>>>> = need.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let first_err: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let next_k = AtomicUsize::new(0);
    let done_bytes = AtomicU64::new(0);
    let finished = AtomicBool::new(false);
    let cancelled = AtomicBool::new(false);
    let aborted = AtomicBool::new(false);
    let nthreads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8)
            .min(crate::thread_cap())
        .min(need.len().max(1));
    cb(0, e.size);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(nthreads);
        for _ in 0..nthreads {
            handles.push(scope.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) {
                    cancelled.store(true, Ordering::Relaxed);
                    break;
                }
                if aborted.load(Ordering::Relaxed) {
                    break;
                }
                let k = next_k.fetch_add(1, Ordering::Relaxed);
                if k >= need.len() {
                    break;
                }
                let (si, lo, hi) = need[k];
                let overlap = (hi - lo) as u64;
                let seg = &segs[si];
                let mut last_done = 0u64;
                let mut report = |produced: usize| -> bool {
                    if cancel.load(Ordering::Relaxed) || aborted.load(Ordering::Relaxed) {
                        return false;
                    }
                    let cur = if hi > 0 { overlap * (produced as u64).min(hi as u64) / hi as u64 } else { overlap };
                    if cur > last_done {
                        done_bytes.fetch_add(cur - last_done, Ordering::Relaxed);
                        last_done = cur;
                    }
                    true
                };
                // Only decode the part of the segment this entry actually needs (hi bytes from
                // the segment start), not necessarily the whole segment.
                match decode_segment_cb(&blob, seg, hi, &mut report) {
                    Ok(Some(d)) => {
                        if overlap > last_done {
                            done_bytes.fetch_add(overlap - last_done, Ordering::Relaxed);
                        }
                        *results[k].lock().unwrap() = Some(d);
                    }
                    Ok(None) => {
                        // cancelled by `cancel` (or by a sibling's error via `aborted`):
                        // stop the remaining workers either way.
                        if aborted.load(Ordering::Relaxed) {
                            break;
                        }
                        cancelled.store(true, Ordering::Relaxed);
                        break;
                    }
                    Err(err) => {
                        let mut fe = first_err.lock().unwrap();
                        if fe.is_none() {
                            *fe = Some(err);
                        }
                        drop(fe);
                        // don't make the caller wait for unrelated segments after a failure
                        aborted.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }));
        }
        // Progress reporter owns `cb`; workers only touch atomics.
        let rep = scope.spawn(|| {
            loop {
                cb(done_bytes.load(Ordering::Relaxed).min(e.size), e.size);
                if finished.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            // Final report carries what was actually decoded: on error/cancel this is NOT 100%.
            // (On success the workers have already accounted for every entry byte.)
            cb(done_bytes.load(Ordering::Relaxed).min(e.size), e.size);
        });
        for h in handles {
            let _ = h.join();
        }
        finished.store(true, Ordering::Relaxed);
        let _ = rep.join();
    });
    if let Some(err) = first_err.into_inner().unwrap() {
        return Err(err);
    }
    if cancelled.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mut out: Vec<u8> = Vec::with_capacity((e.size as usize).min(64 << 20));
    for (k, &(_, lo, hi)) in need.iter().enumerate() {
        let d = results[k]
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| "fuck: segment was not decoded".to_string())?;
        out.extend_from_slice(&d[lo..hi]);
    }
    if out.len() as u64 != e.size {
        return Err("fuck: entry size mismatch".into());
    }
    let data = if e.filter == bcj::FILTER_X86 {
        let mut v = out;
        bcj::x86_backward(&mut v);
        v
    } else {
        out
    };
    if crc32(&data) != e.crc32 {
        return Err(format!("fuck: crc mismatch for {}", e.path));
    }
    if sha256(&data) != e.sha256 {
        return Err(format!("fuck: sha256 mismatch for {}", e.path));
    }
    Ok(Some(data))
}

/// Read one entry out of an already-decoded index + solid stream (inverse filter applied, CRC/SHA verified).
pub fn entry_from_solid(entries: &[Entry], solid: &[u8], entry_path: &str) -> Result<Vec<u8>, String> {
    let e = entries
        .iter()
        .find(|e| e.path == entry_path)
        .ok_or_else(|| format!("entry not found: {}", entry_path))?;
    if e.is_dir {
        return Err("entry is a directory".into());
    }
    let start = usize::try_from(e.stream_offset).map_err(|_| "fuck: entry offset too large".to_string())?;
    let size = usize::try_from(e.size).map_err(|_| "fuck: entry size too large".to_string())?;
    let end = start
        .checked_add(size)
        .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
    if end > solid.len() {
        return Err(format!("fuck: entry {} out of range", e.path));
    }
    let raw = &solid[start..end];
    let data: Vec<u8> = if e.filter == bcj::FILTER_X86 {
        let mut v = raw.to_vec();
        bcj::x86_backward(&mut v);
        v
    } else if e.filter == bcj::FILTER_NONE {
        raw.to_vec()
    } else {
        return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
    };
    if crc32(&data) != e.crc32 {
        return Err(format!("fuck: crc mismatch for {}", e.path));
    }
    if sha256(&data) != e.sha256 {
        return Err(format!("fuck: sha256 mismatch for {}", e.path));
    }
    Ok(data)
}

/// Read archive info without decrypting (reads only the 286-byte header).
pub fn fuck_info(path: &Path) -> Result<FuckInfo, String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f
        .metadata()
        .map_err(|e| format!("cannot stat {}: {}", path.display(), e))?
        .len();
    let mut head = [0u8; HEADER_LEN];
    let mut got = 0usize;
    while got < HEADER_LEN {
        match f.read(&mut head[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) => return Err(format!("cannot read {}: {}", path.display(), e)),
        }
    }
    let hdr = HeaderRaw::parse(&head[..got])?;
    hdr.validate()?;
    let expected = (HEADER_LEN as u64)
        .checked_add(hdr.index_stored_len)
        .and_then(|x| x.checked_add(hdr.payload_stored_len))
        .ok_or_else(|| "fuck: header length overflow".to_string())?;
    if expected != file_len {
        return Err("fuck: file length does not match header".into());
    }
    Ok(FuckInfo {
        version: VERSION,
        encrypted: hdr.flags & FLAG_ENCRYPTED != 0,
        cipher: hdr.cipher,
        kdf: hdr.kdf,
        kdf_m_kib: hdr.kdf_m,
        kdf_t: hdr.kdf_t,
        kdf_p: hdr.kdf_p,
        index_codec: hdr.index_codec,
        index_comp_len: hdr.index_comp_len,
        index_raw_len: hdr.index_raw_len,
        payload_codec: hdr.payload_codec,
        payload_comp_len: hdr.payload_comp_len,
        payload_raw_len: hdr.payload_raw_len,
        payload_stored_len: hdr.payload_stored_len,
        chunk_size: hdr.chunk_size,
        archive_id: hdr.archive_id,
    })
}

/// List entries (requires password if encrypted). Reads only header + index blob, not the payload.
pub fn list_fuck(path: &Path, password: Option<&str>) -> Result<Vec<Entry>, String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let file_len = f
        .metadata()
        .map_err(|e| format!("cannot stat {}: {}", path.display(), e))?
        .len();
    let mut head = [0u8; HEADER_LEN];
    let mut got = 0usize;
    while got < HEADER_LEN {
        match f.read(&mut head[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) => return Err(format!("cannot read {}: {}", path.display(), e)),
        }
    }
    let hdr = HeaderRaw::parse(&head[..got])?;
    hdr.validate()?;
    let expected = (HEADER_LEN as u64)
        .checked_add(hdr.index_stored_len)
        .and_then(|x| x.checked_add(hdr.payload_stored_len))
        .ok_or_else(|| "fuck: header length overflow".to_string())?;
    if expected != file_len {
        return Err("fuck: file length does not match header (truncated or corrupted)".into());
    }
    let idx_len = usize::try_from(hdr.index_stored_len)
        .map_err(|_| "fuck: index too large".to_string())?;
    let mut data = Vec::with_capacity(HEADER_LEN + idx_len);
    data.extend_from_slice(&head[..HEADER_LEN]);
    if idx_len > 0 {
        let start = data.len();
        data.resize(start + idx_len, 0);
        f.read_exact(&mut data[start..])
            .map_err(|e| format!("cannot read index: {}", e))?;
    }
    let encrypted = hdr.flags & FLAG_ENCRYPTED != 0;
    let mut key = None;
    if encrypted {
        let pwd = password
            .ok_or_else(|| "this archive is encrypted; password required (-p)".to_string())?;
        let mut kek = derive_kek(pwd.as_bytes(), &hdr.salt, hdr.kdf_m, hdr.kdf_t, hdr.kdf_p)?;
        let res = open(&kek, &hdr.wrap_nonce, b"FUCK-DEK-v1", &hdr.wrapped);
        kek.zeroize();
        let dek_vec = res.map_err(|_| "wrong password or corrupted archive".to_string())?;
        if dek_vec.len() != 32 {
            return Err("fuck: bad wrapped key".into());
        }
        let mut dek = [0u8; 32];
        dek.copy_from_slice(&dek_vec);
        key = Some(dek);
    } else if password.is_some() {
        return Err("archive is not encrypted (remove -p)".into());
    }
    let body_hash = sha256(&head[..BODY_LEN]);
    let parsed = Parsed {
        hdr,
        body_hash,
        data,
        index_start: HEADER_LEN,
        payload_start: HEADER_LEN + idx_len,
        key,
    };
    let raw = parsed.decode_index_blob()?;
    decode_index(&raw)
}

/// Extract all entries into outdir. All entries are validated (path, range, filter, crc32, sha256)
/// before anything is written, so failures never leave partial output.
pub fn extract_fuck(path: &Path, outdir: &Path, password: Option<&str>) -> Result<usize, String> {
    let p = parse_and_unlock(path, password)?;
    let idx_raw = p.decode_index_blob()?;
    let entries = decode_index(&idx_raw)?;
    let solid = p.decode_solid()?;
    let names: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    let rels = validate_extract_paths(&names)?;

    // pass 1: validate + decode every entry
    let mut payloads: Vec<Option<std::borrow::Cow<[u8]>>> = Vec::with_capacity(entries.len());
    for (e, _rel) in entries.iter().zip(rels.iter()) {
        if e.is_dir {
            payloads.push(None);
            continue;
        }
        let start = usize::try_from(e.stream_offset).map_err(|_| "fuck: entry offset too large".to_string())?;
        let size = usize::try_from(e.size).map_err(|_| "fuck: entry size too large".to_string())?;
        let end = start
            .checked_add(size)
            .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        if end > solid.len() {
            return Err(format!("fuck: entry {} out of range", e.path));
        }
        let raw_slice = &solid[start..end];
        let data: std::borrow::Cow<[u8]> = if e.filter == bcj::FILTER_X86 {
            let mut v = raw_slice.to_vec();
            bcj::x86_backward(&mut v);
            std::borrow::Cow::Owned(v)
        } else if e.filter == bcj::FILTER_NONE {
            std::borrow::Cow::Borrowed(raw_slice)
        } else {
            return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
        };
        if crc32(&data) != e.crc32 {
            return Err(format!("fuck: crc mismatch for {}", e.path));
        }
        if sha256(&data) != e.sha256 {
            return Err(format!("fuck: sha256 mismatch for {}", e.path));
        }
        payloads.push(Some(data));
    }

    // pass 2: write
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for ((e, rel), payload) in entries.iter().zip(rels.iter()).zip(payloads.into_iter()) {
        let dest = outdir.join(rel);
        if e.is_dir {
            fs::create_dir_all(&dest)
                .map_err(|err| format!("cannot create {}: {}", dest.display(), err))?;
            continue;
        }
        let data = payload.unwrap();
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("cannot create {}: {}", parent.display(), err))?;
        }
        fs::write(&dest, &data).map_err(|err| format!("cannot write {}: {}", dest.display(), err))?;
        files += 1;
    }
    Ok(files)
}

/// Extract a .fuck archive with progress and cancellation.
/// `cb(done, total)` reports work in bytes (segment decode bytes + entry verify/write bytes).
/// Returns `Ok(None)` when `cancel` is set (some files may already have been written).
pub fn extract_fuck_cb(
    path: &Path,
    outdir: &Path,
    password: Option<&str>,
    cb: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<usize>, String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    let p = parse_and_unlock(path, password)?;
    let idx_raw = p.decode_index_blob()?;
    let entries = decode_index(&idx_raw)?;
    let blob = p.payload_blob()?;
    let segs = parse_segment_table(&blob, p.hdr.payload_raw_len)?;
    let names: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    let rels = validate_extract_paths(&names)?;
    let solid_len = usize::try_from(p.hdr.payload_raw_len).map_err(|_| "fuck: payload too large".to_string())?;
    let files_total: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    let total = (solid_len as u64).saturating_add(files_total);
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    // ---- phase 1: decode all payload segments in parallel, reporting decoded bytes ----
    let nthreads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8)
            .min(crate::thread_cap())
        .min(segs.len().max(1));
    let parts: Vec<std::sync::Mutex<Option<Result<Vec<u8>, String>>>> =
        (0..segs.len()).map(|_| std::sync::Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let done = AtomicU64::new(0);
    let cancelled = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    let first_err: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    cb(0, total);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(nthreads);
        for _ in 0..nthreads {
            handles.push(scope.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) {
                    cancelled.store(true, Ordering::Relaxed);
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= segs.len() {
                    break;
                }
                let seg = &segs[i];
                let mut last = 0u64;
                let mut report = |produced: usize| -> bool {
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    let cur = (produced as u64).min(seg.raw_len);
                    if cur > last {
                        done.fetch_add(cur - last, Ordering::Relaxed);
                        last = cur;
                    }
                    true
                };
                let target = usize::try_from(seg.raw_len).unwrap_or(usize::MAX);
                match decode_segment_cb(&blob, seg, target, &mut report) {
                    Ok(Some(d)) => {
                        if seg.raw_len > last {
                            done.fetch_add(seg.raw_len - last, Ordering::Relaxed);
                        }
                        *parts[i].lock().unwrap() = Some(Ok(d));
                    }
                    Ok(None) => {
                        cancelled.store(true, Ordering::Relaxed);
                        break;
                    }
                    Err(e) => {
                        let mut fe = first_err.lock().unwrap();
                        if fe.is_none() {
                            *fe = Some(e);
                        }
                        drop(fe);
                        break;
                    }
                }
            }));
        }
        let rep = scope.spawn(|| {
            loop {
                cb(done.load(Ordering::Relaxed).min(total), total);
                if finished.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            cb(done.load(Ordering::Relaxed).min(total), total);
        });
        for h in handles {
            let _ = h.join();
        }
        finished.store(true, Ordering::Relaxed);
        let _ = rep.join();
    });
    if let Some(e) = first_err.into_inner().unwrap() {
        return Err(e);
    }
    if cancelled.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mut solid: Vec<u8> = Vec::with_capacity(solid_len.min(256 << 20));
    for (i, part) in parts.into_iter().enumerate() {
        let d = part
            .into_inner()
            .unwrap()
            .ok_or_else(|| format!("fuck: segment {} was not decoded", i))??;
        solid.extend_from_slice(&d);
    }
    if solid.len() != solid_len {
        return Err("fuck: payload raw length mismatch".into());
    }

    // ---- phase 2: verify each entry (filter + CRC32 + SHA-256) and write it ----
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    let mut progressed = solid_len as u64;
    let mut last_emit = std::time::Instant::now();
    for (e, rel) in entries.iter().zip(rels.iter()) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let dest = outdir.join(rel);
        if e.is_dir {
            fs::create_dir_all(&dest).map_err(|err| format!("cannot create {}: {}", dest.display(), err))?;
            continue;
        }
        let start = usize::try_from(e.stream_offset).map_err(|_| "fuck: entry offset too large".to_string())?;
        let size = usize::try_from(e.size).map_err(|_| "fuck: entry size too large".to_string())?;
        let end = start.checked_add(size).ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        if end > solid.len() {
            return Err(format!("fuck: entry {} out of range", e.path));
        }
        let raw_slice = &solid[start..end];
        let data: std::borrow::Cow<[u8]> = if e.filter == bcj::FILTER_X86 {
            let mut v = raw_slice.to_vec();
            bcj::x86_backward(&mut v);
            std::borrow::Cow::Owned(v)
        } else if e.filter == bcj::FILTER_NONE {
            std::borrow::Cow::Borrowed(raw_slice)
        } else {
            return Err(format!("fuck: unknown filter {} for {}", e.filter, e.path));
        };
        if crc32(&data) != e.crc32 {
            return Err(format!("fuck: crc mismatch for {}", e.path));
        }
        if sha256(&data) != e.sha256 {
            return Err(format!("fuck: sha256 mismatch for {}", e.path));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("cannot create {}: {}", parent.display(), err))?;
        }
        fs::write(&dest, &data).map_err(|err| format!("cannot write {}: {}", dest.display(), err))?;
        files += 1;
        progressed = progressed.saturating_add(e.size);
        if last_emit.elapsed().as_millis() >= 50 || progressed >= total {
            cb(progressed.min(total), total);
            last_emit = std::time::Instant::now();
        }
    }
    cb(total, total);
    Ok(Some(files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fuck_test_{}_{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_entries() -> Vec<Entry> {
        let mut v = vec![
            Entry {
                path: "dir/".into(),
                is_dir: true,
                mtime: 0,
                size: 0,
                crc32: 0,
                sha256: [0u8; 32],
                stream_offset: 0,
                filter: 0,
                data: Vec::new(),
            },
            Entry {
                path: "dir/a.txt".into(),
                is_dir: false,
                mtime: 1700000000,
                size: 0,
                crc32: 0,
                sha256: [0u8; 32],
                stream_offset: 0,
                filter: 0,
                data: b"hello world hello world hello world hello world\n".repeat(50),
            },
            Entry {
                path: "dir/b.bin".into(),
                is_dir: false,
                mtime: 1700000001,
                size: 0,
                crc32: 0,
                sha256: [0u8; 32],
                stream_offset: 0,
                filter: 0,
                data: (0..5000u32).map(|i| (i * 31 % 251) as u8).collect(),
            },
        ];
        for e in v.iter_mut() {
            if !e.is_dir {
                e.size = e.data.len() as u64;
                e.crc32 = crc32(&e.data);
                e.sha256 = sha256(&e.data);
            }
        }
        v
    }

    #[test]
    fn header_layout_len() {
        let h = HeaderRaw {
            flags: 0,
            cipher: 0,
            kdf: 0,
            kdf_m: 0,
            kdf_t: 0,
            kdf_p: 0,
            salt: [0; 16],
            wrap_nonce: [0; 24],
            wrapped: [0; 48],
            nonce_prefix: [0; 8],
            archive_id: [0; 16],
            index_codec: 0,
            index_comp_len: 0,
            index_raw_len: 0,
            index_stored_len: 0,
            index_comp_sha: [0; 32],
            payload_codec: 0,
            payload_comp_len: 0,
            payload_raw_len: 0,
            payload_stored_len: 0,
            payload_comp_sha: [0; 32],
            chunk_size: 1 << 20,
        };
        let v = h.serialize();
        assert_eq!(v.len(), HEADER_LEN);
        let p = HeaderRaw::parse(&v).unwrap();
        assert_eq!(p.chunk_size, 1 << 20);
    }

    fn roundtrip(tag: &str, password: Option<&str>, strategy: Strategy) {
        let dir = tmpdir(tag);
        let mut entries = sample_entries();
        let stream = crate::archive::build_solid_stream(&mut entries);
        let out = dir.join("test.fuck");
        let opts = FuckOptions {
            password: password.map(|s| s.to_string()),
            strategy,
            level: None,
            chunk_size: 4096,
        };
        let res = write_fuck(&out, &mut entries, &opts, &stream).unwrap();
        assert!(res.info.payload_comp_len > 0);
        let listed = list_fuck(&out, password).unwrap();
        assert_eq!(listed.len(), 3);
        let ex = dir.join("out");
        let n = extract_fuck(&out, &ex, password).unwrap();
        assert_eq!(n, 2);
        let a = fs::read(ex.join("dir").join("a.txt")).unwrap();
        assert_eq!(a, entries[1].data);
        let b = fs::read(ex.join("dir").join("b.bin")).unwrap();
        assert_eq!(b, entries[2].data);
        if password.is_none() {
            assert!(extract_fuck(&out, &dir.join("out2"), Some("wrong")).is_err());
        } else {
            assert!(extract_fuck(&out, &dir.join("bad"), Some("wrong")).is_err());
            assert!(list_fuck(&out, None).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_size() {
        roundtrip("plain_size", None, Strategy::Size);
        roundtrip("plain_balanced", None, Strategy::Balanced);
        roundtrip("plain_fast", None, Strategy::Fast);
        roundtrip("plain_store", None, Strategy::Store);
    }

    #[test]
    fn encrypted() {
        roundtrip("enc", Some("hunter2"), Strategy::Size);
    }

    #[test]
    fn mixed_incompressible_segments() {
        // text file + incompressible pseudo-random file => raw segment stored, text compressed
        let dir = tmpdir("segmix");
        let mut v = vec![
            Entry {
                path: "a_text.txt".into(),
                is_dir: false,
                mtime: 1,
                size: 0,
                crc32: 0,
                sha256: [0u8; 32],
                stream_offset: 0,
                filter: 0,
                data: b"the quick brown fox jumps over the lazy dog. ".repeat(4000),
            },
            Entry {
                path: "b_rand.bin".into(),
                is_dir: false,
                mtime: 1,
                size: 0,
                crc32: 0,
                sha256: [0u8; 32],
                stream_offset: 0,
                filter: 0,
                data: {
                    let mut x = 0x9E37_79B9u32;
                    (0..150_000)
                        .map(|_| {
                            x ^= x << 13;
                            x ^= x >> 17;
                            x ^= x << 5;
                            (x & 0xFF) as u8
                        })
                        .collect()
                },
            },
        ];
        for e in v.iter_mut() {
            e.size = e.data.len() as u64;
            e.crc32 = crc32(&e.data);
            e.sha256 = sha256(&e.data);
        }
        let stream = crate::archive::build_solid_stream(&mut v);
        let out = dir.join("m.fuck");
        let opts = FuckOptions::default();
        write_fuck(&out, &mut v, &opts, &stream).unwrap();
        let ex = dir.join("out");
        extract_fuck(&out, &ex, None).unwrap();
        assert_eq!(fs::read(ex.join("a_text.txt")).unwrap(), v[0].data);
        assert_eq!(fs::read(ex.join("b_rand.bin")).unwrap(), v[1].data);
        // verify the random file landed in a store segment
        let data = fs::read(&out).unwrap();
        let idx_stored = u64::from_le_bytes(data[149..157].try_into().unwrap()) as usize;
        let pstart = HEADER_LEN + idx_stored;
        let blob = &data[pstart..];
        let n = u32::from_le_bytes(blob[0..4].try_into().unwrap()) as usize;
        let mut saw_store = false;
        for i in 0..n {
            let codec = blob[4 + i * 17];
            if codec == CODEC_STORE {
                saw_store = true;
            }
        }
        assert!(saw_store, "expected a raw/store segment for the random file");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tamper_detection() {
        for &pw in &[None, Some("pw")] {
            let dir = tmpdir(if pw.is_some() {
                "tamper_enc"
            } else {
                "tamper_plain"
            });
            let mut entries = sample_entries();
            let stream = crate::archive::build_solid_stream(&mut entries);
            let out = dir.join("t.fuck");
            let opts = FuckOptions {
                password: pw.map(|s| s.to_string()),
                strategy: Strategy::Size,
                level: None,
                chunk_size: 4096,
            };
            write_fuck(&out, &mut entries, &opts, &stream).unwrap();
            let orig = fs::read(&out).unwrap();
            for &idx in &[
                0usize,
                10,
                20,
                100,
                BODY_LEN,
                HEADER_LEN,
                HEADER_LEN + 5,
                orig.len() - 1,
                orig.len() / 2,
            ] {
                let mut m = orig.clone();
                m[idx] ^= 0x01;
                let p = dir.join("m.fuck");
                fs::write(&p, &m).unwrap();
                assert!(
                    extract_fuck(&p, &dir.join("o"), pw).is_err(),
                    "tamper at {} not detected (pw={:?})",
                    idx,
                    pw
                );
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
