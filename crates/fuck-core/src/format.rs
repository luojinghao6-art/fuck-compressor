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
use crate::lzc;

pub const MAGIC: [u8; 4] = *b"FUCK";
pub const VERSION: u8 = 2;
const BODY_LEN: usize = 254;
pub const HEADER_LEN: usize = BODY_LEN + 32; // 286

pub const CODEC_STORE: u8 = 0;
pub const CODEC_LZC: u8 = 1;
pub const CODEC_DEFLATE: u8 = 2;
pub const CODEC_FCM: u8 = 3;

const FLAG_ENCRYPTED: u8 = 1;

// Sanity limits (anti-DoS on malicious headers)
const MAX_KDF_M_KIB: u32 = 262_144; // 256 MiB
const MAX_KDF_T: u32 = 16;
const MAX_KDF_P: u32 = 8;
const MIN_CHUNK: u64 = 4096;
const MAX_CHUNK: u64 = 1 << 28;
const MAX_RAW_ABS: u64 = 16 << 30; // 16 GiB absolute decompressed cap in v1

pub fn codec_name(c: u8) -> &'static str {
    match c {
        CODEC_STORE => "store",
        CODEC_LZC => "lzc",
        CODEC_DEFLATE => "deflate",
        CODEC_FCM => "fcm",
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
    if raw_len > budget || raw_len > (512 << 20) {
        return Err(format!(
            "index decompression budget exceeded: {} bytes requested from {} compressed bytes",
            raw_len, comp_len
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strategy {
    Size,  // FCM context-mixing (best ratio)
    Fast,  // LZC level 3
    Lzc,   // LZC at requested level (default 9)
    Store,
}

impl Strategy {
    pub fn parse(s: &str) -> Result<Strategy, String> {
        match s.to_ascii_lowercase().as_str() {
            "size" | "auto" | "best" | "fcm" => Ok(Strategy::Size),
            "fast" => Ok(Strategy::Fast),
            "lzc" | "lz" => Ok(Strategy::Lzc),
            "store" | "none" => Ok(Strategy::Store),
            _ => Err(format!("unknown strategy: {} (use size|fast|lzc|store)", s)),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Strategy::Size => "size",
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
        // v0.1.0 legacy archive (198-byte header, sha256 over first 166 bytes)
        if data.len() >= 198 && data[4] == 1 && ct_eq(&sha256(&data[..166]), &data[166..198]) {
            return Err(
                "fuck: v0.1.0 旧格式存档不兼容 (198 字节头)，请用旧版程序解压或重新压缩".to_string(),
            );
        }
        if data.len() < HEADER_LEN {
            return Err("fuck: file too small for header".into());
        }
        if data[4] != VERSION {
            if data[4] == 1 {
                return Err(
                    "fuck: v0.2.x 旧格式存档不兼容 (version 1, 索引无 filter 字段)，请用旧版程序解压或重新压缩"
                        .to_string(),
                );
            }
            return Err(format!("fuck: unsupported version {}", data[4]));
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
        if self.index_codec > CODEC_FCM || self.payload_codec > CODEC_FCM {
            return Err("fuck: unknown codec id in header".into());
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

/// Per-codec decompression budget (balances compression bombs vs. legitimately extreme ratios).
pub fn check_codec_budget(codec: u8, comp_len: u64, raw_len: u64) -> Result<(), String> {
    let (budget, cap, name) = match codec {
        CODEC_FCM => (
            comp_len.saturating_mul(512).saturating_add(4 << 20),
            1u64 << 30,
            "fcm",
        ),
        CODEC_LZC => (
            comp_len.saturating_mul(4096).saturating_add(64 << 20),
            2u64 << 30,
            "lzc",
        ),
        _ => (
            comp_len.saturating_mul(512).saturating_add(32 << 20),
            4u64 << 30,
            "deflate/store",
        ),
    };
    if raw_len > budget || raw_len > cap {
        return Err(format!(
            "{} decompression budget exceeded: {} bytes requested from {} compressed bytes",
            name, raw_len, comp_len
        ));
    }
    Ok(())
}

fn decompress_codec(codec: u8, comp: &[u8], raw_len: u64) -> Result<Vec<u8>, String> {
    check_codec_budget(codec, comp.len() as u64, raw_len)?;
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
        _ => Err(format!("fuck: unknown codec {}", codec)),
    }
}

/// Quick compressibility probe: if a sample doesn't shrink at all, store the whole stream.
/// For large streams samples start / middle / end (non-overlapping, 256 KiB each).
fn looks_incompressible(stream: &[u8]) -> bool {
    if stream.len() < 4096 {
        return false;
    }
    const SEG: usize = 256 << 10;
    if stream.len() <= 3 * SEG {
        let c = lzc::compress(stream, 1);
        return c.len() >= stream.len() * 995 / 1000;
    }
    let mid = stream.len() / 2 - SEG / 2;
    let mut sample = Vec::with_capacity(3 * SEG);
    sample.extend_from_slice(&stream[..SEG]);
    sample.extend_from_slice(&stream[mid..mid + SEG]);
    sample.extend_from_slice(&stream[stream.len() - SEG..]);
    let c = lzc::compress(&sample, 1);
    c.len() >= sample.len() * 995 / 1000
}

fn compress_solid(stream: &[u8], strategy: Strategy, level_override: Option<u32>) -> (u8, Vec<u8>) {
    match strategy {
        Strategy::Store => (CODEC_STORE, stream.to_vec()),
        Strategy::Size => {
            if looks_incompressible(stream) {
                return (CODEC_STORE, stream.to_vec());
            }
            // size strategy ignores -l: always uses LZC level 9 as the fallback candidate.
            // Run FCM first (its tables are dropped when compress() returns), then LZC, so peak
            // memory is max(FCM, LZC) instead of the sum. FCM is skipped above 1 GiB (its
            // decompression budget cap), leaving LZC as the result.
            let _ = level_override;
            let fc = if (stream.len() as u64) <= (1u64 << 30) {
                Some(fcm::compress(stream))
            } else {
                None
            };
            let lz = lzc::compress(stream, 9);
            let best = match fc {
                Some(fc) if fc.len() <= lz.len() => (CODEC_FCM, fc),
                _ => (CODEC_LZC, lz),
            };
            if best.1.len() < stream.len() {
                best
            } else {
                (CODEC_STORE, stream.to_vec())
            }
        }
        Strategy::Fast | Strategy::Lzc => {
            if looks_incompressible(stream) {
                return (CODEC_STORE, stream.to_vec());
            }
            let level = level_override
                .unwrap_or(match strategy {
                    Strategy::Fast => 3,
                    _ => 9,
                })
                .clamp(1, 9);
            let c = lzc::compress(stream, level);
            if c.len() < stream.len() {
                (CODEC_LZC, c)
            } else {
                (CODEC_STORE, stream.to_vec())
            }
        }
    }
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
    let (payload_codec, payload_comp) = compress_solid(solid_stream, opts.strategy, opts.level);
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

    fn decode_solid(&self) -> Result<Vec<u8>, String> {
        let blob = &self.data[self.payload_start..];
        let comp: Vec<u8> = if let Some(dek) = &self.key {
            let mut pay_key = derive_subkey(dek, b"FUCK-PAYLOAD-v1");
            let chunk_size = self.hdr.chunk_size as usize;
            let comp_len = self.hdr.payload_comp_len as usize;
            let total_chunks = chunk_count(comp_len as u64, self.hdr.chunk_size) as usize;
            check_codec_budget(self.hdr.payload_codec, comp_len as u64, self.hdr.payload_raw_len)?;
            let mut out = Vec::with_capacity(comp_len.min(256 << 20));
            let mut pos = 0usize;
            for i in 0..total_chunks {
                let plain_len = chunk_size.min(comp_len - i * chunk_size);
                let ct_len = plain_len + 16;
                if pos
                    .checked_add(ct_len)
                    .map(|e| e > blob.len())
                    .unwrap_or(true)
                {
                    return Err("fuck: payload truncated".into());
                }
                let nonce = chunk_nonce(&self.hdr.nonce_prefix, i as u64);
                let aad = make_aad(&self.body_hash, b"PAY", i as u64, total_chunks as u64);
                let pt = open(&pay_key, &nonce, &aad, &blob[pos..pos + ct_len])?;
                out.extend_from_slice(&pt);
                pos += ct_len;
            }
            pay_key.zeroize();
            if pos != blob.len() {
                return Err("fuck: trailing payload bytes".into());
            }
            out
        } else {
            blob.to_vec()
        };
        if comp.len() as u64 != self.hdr.payload_comp_len
            || !ct_eq(&sha256(&comp), &self.hdr.payload_comp_sha)
        {
            return Err("fuck: payload integrity check failed".into());
        }
        let raw = decompress_codec(self.hdr.payload_codec, &comp, self.hdr.payload_raw_len)?;
        if raw.len() as u64 != self.hdr.payload_raw_len {
            return Err("fuck: payload raw length mismatch".into());
        }
        Ok(raw)
    }
}

/// Read archive info without decrypting.
pub fn fuck_info(path: &Path) -> Result<FuckInfo, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let hdr = HeaderRaw::parse(&data)?;
    hdr.validate()?;
    let total = data.len() as u64;
    let expected = (HEADER_LEN as u64)
        .checked_add(hdr.index_stored_len)
        .and_then(|x| x.checked_add(hdr.payload_stored_len))
        .ok_or_else(|| "fuck: header length overflow".to_string())?;
    if expected != total {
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

/// List entries (requires password if encrypted).
pub fn list_fuck(path: &Path, password: Option<&str>) -> Result<Vec<Entry>, String> {
    let p = parse_and_unlock(path, password)?;
    let raw = p.decode_index_blob()?;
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
        roundtrip("plain_fast", None, Strategy::Fast);
        roundtrip("plain_store", None, Strategy::Store);
    }

    #[test]
    fn encrypted() {
        roundtrip("enc", Some("hunter2"), Strategy::Size);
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
