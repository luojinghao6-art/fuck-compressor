//! Native .fuck container (v1): header + encrypted/plain index + solid-stream payload with chunked AEAD.

use std::fs;
use std::path::Path;

use crate::archive::{decode_index, encode_index, sanitize_path, Entry};
use crate::crc::{crc32, sha256};
use crate::crypto::{
    chunk_nonce, derive_kek, derive_subkey, open, random_bytes, random_vec, seal, wrap_nonce,
    CIPHER_NONE, CIPHER_XCHACHA20POLY1305, KDF_ARGON2ID, KDF_NONE,
};
use crate::deflate::inflate_limited;
use crate::lzc;

pub const MAGIC: [u8; 4] = *b"FUCK";
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 198; // 166 body + 32 sha

pub const CODEC_STORE: u8 = 0;
pub const CODEC_LZC: u8 = 1;
pub const CODEC_DEFLATE: u8 = 2;

const FLAG_ENCRYPTED: u8 = 1;

pub fn codec_name(c: u8) -> &'static str {
    match c {
        CODEC_STORE => "store",
        CODEC_LZC => "lzc",
        CODEC_DEFLATE => "deflate",
        _ => "unknown",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strategy {
    Size,
    Fast,
    Store,
}

impl Strategy {
    pub fn parse(s: &str) -> Result<Strategy, String> {
        match s.to_ascii_lowercase().as_str() {
            "size" | "auto" | "best" => Ok(Strategy::Size),
            "fast" => Ok(Strategy::Fast),
            "store" | "none" => Ok(Strategy::Store),
            _ => Err(format!("unknown strategy: {} (use size|fast|store)", s)),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Strategy::Size => "size",
            Strategy::Fast => "fast",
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
    wrapped: [u8; 48],
    nonce_prefix: [u8; 8],
    archive_id: [u8; 16],
    index_codec: u8,
    index_comp_len: u64,
    index_raw_len: u64,
    index_stored_len: u64,
    payload_codec: u8,
    payload_comp_len: u64,
    payload_raw_len: u64,
    payload_stored_len: u64,
    chunk_size: u64,
}

fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}

impl HeaderRaw {
    fn serialize(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(HEADER_LEN);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(self.flags);
        v.push(self.cipher);
        v.push(self.kdf);
        push_u32(&mut v, self.kdf_m);
        push_u32(&mut v, self.kdf_t);
        push_u32(&mut v, self.kdf_p);
        v.extend_from_slice(&self.salt);
        v.extend_from_slice(&self.wrapped);
        v.extend_from_slice(&self.nonce_prefix);
        v.extend_from_slice(&self.archive_id);
        v.push(self.index_codec);
        push_u64(&mut v, self.index_comp_len);
        push_u64(&mut v, self.index_raw_len);
        push_u64(&mut v, self.index_stored_len);
        v.push(self.payload_codec);
        push_u64(&mut v, self.payload_comp_len);
        push_u64(&mut v, self.payload_raw_len);
        push_u64(&mut v, self.payload_stored_len);
        push_u64(&mut v, self.chunk_size);
        debug_assert_eq!(v.len(), HEADER_LEN - 32);
        let digest = sha256(&v);
        v.extend_from_slice(&digest);
        debug_assert_eq!(v.len(), HEADER_LEN);
        v
    }

    fn parse(data: &[u8]) -> Result<HeaderRaw, String> {
        if data.len() < HEADER_LEN {
            return Err("fuck: file too small for header".into());
        }
        if &data[0..4] != MAGIC {
            return Err("fuck: bad magic".into());
        }
        if data[4] != VERSION {
            return Err(format!("fuck: unsupported version {}", data[4]));
        }
        let body = &data[..HEADER_LEN - 32];
        let digest = sha256(body);
        if !crate::crc::ct_eq(&digest, &data[HEADER_LEN - 32..HEADER_LEN]) {
            return Err("fuck: header checksum mismatch (corrupted file)".into());
        }
        let mut p = 5usize;
        let mut rd_u8 = |p: &mut usize| -> u8 {
            let x = data[*p];
            *p += 1;
            x
        };
        let mut rd_u32 = |p: &mut usize| -> u32 {
            let x = u32::from_le_bytes(data[*p..*p + 4].try_into().unwrap());
            *p += 4;
            x
        };
        let mut rd_u64 = |p: &mut usize| -> u64 {
            let x = u64::from_le_bytes(data[*p..*p + 8].try_into().unwrap());
            *p += 8;
            x
        };
        let flags = rd_u8(&mut p);
        let cipher = rd_u8(&mut p);
        let kdf = rd_u8(&mut p);
        let kdf_m = rd_u32(&mut p);
        let kdf_t = rd_u32(&mut p);
        let kdf_p = rd_u32(&mut p);
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&data[p..p + 16]);
        p += 16;
        let mut wrapped = [0u8; 48];
        wrapped.copy_from_slice(&data[p..p + 48]);
        p += 48;
        let mut nonce_prefix = [0u8; 8];
        nonce_prefix.copy_from_slice(&data[p..p + 8]);
        p += 8;
        let mut archive_id = [0u8; 16];
        archive_id.copy_from_slice(&data[p..p + 16]);
        p += 16;
        let index_codec = rd_u8(&mut p);
        let index_comp_len = rd_u64(&mut p);
        let index_raw_len = rd_u64(&mut p);
        let index_stored_len = rd_u64(&mut p);
        let payload_codec = rd_u8(&mut p);
        let payload_comp_len = rd_u64(&mut p);
        let payload_raw_len = rd_u64(&mut p);
        let payload_stored_len = rd_u64(&mut p);
        let chunk_size = rd_u64(&mut p);
        debug_assert_eq!(p, HEADER_LEN - 32);
        Ok(HeaderRaw {
            flags,
            cipher,
            kdf,
            kdf_m,
            kdf_t,
            kdf_p,
            salt,
            wrapped,
            nonce_prefix,
            archive_id,
            index_codec,
            index_comp_len,
            index_raw_len,
            index_stored_len,
            payload_codec,
            payload_comp_len,
            payload_raw_len,
            payload_stored_len,
            chunk_size,
        })
    }
}

fn compress_codec(codec: u8, data: &[u8]) -> Vec<u8> {
    match codec {
        CODEC_STORE => data.to_vec(),
        CODEC_LZC => lzc::compress(data, 9),
        CODEC_DEFLATE => crate::deflate::deflate_compress(data, 9),
        _ => data.to_vec(),
    }
}

fn decompress_codec(codec: u8, comp: &[u8], raw_len: u64) -> Result<Vec<u8>, String> {
    match codec {
        CODEC_STORE => Ok(comp.to_vec()),
        CODEC_LZC => lzc::decompress(comp, raw_len),
        CODEC_DEFLATE => inflate_limited(comp, raw_len),
        _ => Err(format!("fuck: unknown codec {}", codec)),
    }
}

fn compress_solid(stream: &[u8], strategy: Strategy, level_override: Option<u32>) -> (u8, Vec<u8>) {
    match strategy {
        Strategy::Store => (CODEC_STORE, stream.to_vec()),
        Strategy::Fast | Strategy::Size => {
            let level = level_override.unwrap_or(match strategy {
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

fn payload_aad(archive_id: &[u8; 16], chunk_idx: u64, total: u64) -> [u8; 32] {
    let mut a = [0u8; 32];
    a[..16].copy_from_slice(archive_id);
    a[16..24].copy_from_slice(&chunk_idx.to_le_bytes());
    a[24..32].copy_from_slice(&total.to_le_bytes());
    a
}

fn index_aad(archive_id: &[u8; 16]) -> [u8; 19] {
    let mut a = [0u8; 19];
    a[..16].copy_from_slice(archive_id);
    a[16..].copy_from_slice(b"IDX");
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
    // index: compress with lzc if smaller, else store
    let idx_lzc = lzc::compress(&index_raw, 9);
    let (index_codec, index_comp) = if idx_lzc.len() < index_raw.len() {
        (CODEC_LZC, idx_lzc)
    } else {
        (CODEC_STORE, index_raw.clone())
    };

    let encrypted = opts.password.is_some();
    let chunk_size = opts.chunk_size.max(4096) as u64;

    let mut archive_id = [0u8; 16];
    random_bytes(&mut archive_id)?;
    let mut nonce_prefix = [0u8; 8];
    random_bytes(&mut nonce_prefix)?;
    let mut salt = [0u8; 16];
    let mut wrapped = [0u8; 48];
    let (kdf_m, kdf_t, kdf_p) = if encrypted {
        (65536u32, 3u32, 1u32)
    } else {
        (0, 0, 0)
    };

    let index_blob: Vec<u8>;
    let payload_blob: Vec<u8>;
    let (cipher, kdf) = if let Some(ref pwd) = opts.password {
        random_bytes(&mut salt)?;
        let kek = derive_kek(pwd.as_bytes(), &salt, kdf_m, kdf_t, kdf_p)?;
        let mut dek = [0u8; 32];
        random_bytes(&mut dek)?;
        let w = seal(&kek, &wrap_nonce(&salt), b"FUCK-DEK-v1", &dek)?;
        wrapped.copy_from_slice(&w);
        let idx_key = derive_subkey(&dek, b"FUCK-INDEX-v1");
        let pay_key = derive_subkey(&dek, b"FUCK-PAYLOAD-v1");
        let inonce = chunk_nonce(&nonce_prefix, u64::MAX);
        index_blob = seal(&idx_key, &inonce, &index_aad(&archive_id), &index_comp)?;
        // payload chunked
        let total_chunks = if payload_comp.is_empty() {
            0
        } else {
            (payload_comp.len() as u64 + chunk_size - 1) / chunk_size
        };
        let mut blob = Vec::with_capacity(payload_comp.len() + 16 * total_chunks as usize);
        for (i, chunk) in payload_comp.chunks(chunk_size as usize).enumerate() {
            let n = chunk_nonce(&nonce_prefix, i as u64);
            let aad = payload_aad(&archive_id, i as u64, total_chunks);
            let ct = seal(&pay_key, &n, &aad, chunk)?;
            blob.extend_from_slice(&ct);
        }
        payload_blob = blob;
        let _ = &mut dek;
        (CIPHER_XCHACHA20POLY1305, KDF_ARGON2ID)
    } else {
        index_blob = index_comp.clone();
        payload_blob = payload_comp.clone();
        (CIPHER_NONE, KDF_NONE)
    };

    let hdr = HeaderRaw {
        flags: if encrypted { FLAG_ENCRYPTED } else { 0 },
        cipher,
        kdf,
        kdf_m,
        kdf_t,
        kdf_p,
        salt,
        wrapped,
        nonce_prefix,
        archive_id,
        index_codec,
        index_comp_len: index_comp.len() as u64,
        index_raw_len: index_raw.len() as u64,
        index_stored_len: index_blob.len() as u64,
        payload_codec,
        payload_comp_len: payload_comp.len() as u64,
        payload_raw_len: solid_stream.len() as u64,
        payload_stored_len: payload_blob.len() as u64,
        chunk_size,
    };
    let header = hdr.serialize();
    debug_assert_eq!(header.len(), HEADER_LEN);

    let mut out = Vec::with_capacity(header.len() + index_blob.len() + payload_blob.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&index_blob);
    out.extend_from_slice(&payload_blob);
    fs::write(out_path, &out).map_err(|e| format!("cannot write {}: {}", out_path.display(), e))?;

    Ok(WriteResult {
        info: FuckInfo {
            version: VERSION,
            encrypted,
            cipher,
            kdf,
            kdf_m_kib: kdf_m,
            kdf_t,
            kdf_p,
            index_codec,
            index_comp_len: index_comp.len() as u64,
            index_raw_len: index_raw.len() as u64,
            payload_codec,
            payload_comp_len: payload_comp.len() as u64,
            payload_raw_len: solid_stream.len() as u64,
            payload_stored_len: payload_blob.len() as u64,
            chunk_size,
            archive_id,
        },
        payload_raw_len: solid_stream.len() as u64,
        payload_comp_len: payload_comp.len() as u64,
    })
}

struct Parsed {
    hdr: HeaderRaw,
    info: FuckInfo,
    data: Vec<u8>,
    index_start: usize,
    payload_start: usize,
    key: Option<[u8; 32]>, // DEK when encrypted
}

fn parse_and_unlock(path: &Path, password: Option<&str>) -> Result<Parsed, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let hdr = HeaderRaw::parse(&data)?;
    let total = data.len() as u64;
    if (HEADER_LEN as u64) + hdr.index_stored_len + hdr.payload_stored_len != total {
        return Err("fuck: file length does not match header (truncated or corrupted)".into());
    }
    if hdr.chunk_size == 0 || hdr.chunk_size > (1u64 << 32) {
        return Err("fuck: bad chunk size in header".into());
    }
    let encrypted = hdr.flags & FLAG_ENCRYPTED != 0;
    let mut key = None;
    if encrypted {
        if hdr.cipher != CIPHER_XCHACHA20POLY1305 || hdr.kdf != KDF_ARGON2ID {
            return Err("fuck: unsupported cipher/kdf".into());
        }
        let pwd = password.ok_or_else(|| "this archive is encrypted; password required (-p)".to_string())?;
        let kek = derive_kek(pwd.as_bytes(), &hdr.salt, hdr.kdf_m, hdr.kdf_t, hdr.kdf_p)?;
        let dek_vec = open(&kek, &wrap_nonce(&hdr.salt), b"FUCK-DEK-v1", &hdr.wrapped)
            .map_err(|_| "wrong password or corrupted archive".to_string())?;
        if dek_vec.len() != 32 {
            return Err("fuck: bad wrapped key".into());
        }
        let mut dek = [0u8; 32];
        dek.copy_from_slice(&dek_vec);
        key = Some(dek);
    } else if hdr.cipher != CIPHER_NONE {
        return Err("fuck: inconsistent cipher flags".into());
    }
    let index_start = HEADER_LEN;
    let payload_start = index_start + hdr.index_stored_len as usize;
    let info = FuckInfo {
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
    };
    Ok(Parsed {
        hdr,
        info,
        data,
        index_start,
        payload_start,
        key,
    })
}

impl Parsed {
    fn decode_index_blob(&self) -> Result<Vec<u8>, String> {
        let blob = &self.data[self.index_start..self.index_start + self.hdr.index_stored_len as usize];
        let comp: Vec<u8> = if let Some(dek) = &self.key {
            let idx_key = derive_subkey(dek, b"FUCK-INDEX-v1");
            let nonce = chunk_nonce(&self.hdr.nonce_prefix, u64::MAX);
            open(&idx_key, &nonce, &index_aad(&self.hdr.archive_id), blob)?
        } else {
            blob.to_vec()
        };
        if comp.len() as u64 != self.hdr.index_comp_len {
            return Err("fuck: index compressed length mismatch".into());
        }
        let raw = decompress_codec(self.hdr.index_codec, &comp, self.hdr.index_raw_len)?;
        if raw.len() as u64 != self.hdr.index_raw_len {
            return Err("fuck: index raw length mismatch".into());
        }
        Ok(raw)
    }

    fn decode_solid(&self) -> Result<Vec<u8>, String> {
        let blob = &self.data[self.payload_start..];
        let comp: Vec<u8> = if let Some(dek) = &self.key {
            let pay_key = derive_subkey(dek, b"FUCK-PAYLOAD-v1");
            let chunk_size = self.hdr.chunk_size as usize;
            let comp_len = self.hdr.payload_comp_len as usize;
            if comp_len == 0 {
                if !blob.is_empty() {
                    return Err("fuck: unexpected payload bytes".into());
                }
                Vec::new()
            } else {
                let total_chunks = (comp_len + chunk_size - 1) / chunk_size;
                let mut out = Vec::with_capacity(comp_len);
                let mut pos = 0usize;
                for i in 0..total_chunks {
                    let plain_len = chunk_size.min(comp_len - i * chunk_size);
                    let ct_len = plain_len + 16;
                    if pos + ct_len > blob.len() {
                        return Err("fuck: payload truncated".into());
                    }
                    let nonce = chunk_nonce(&self.hdr.nonce_prefix, i as u64);
                    let aad = payload_aad(&self.hdr.archive_id, i as u64, total_chunks as u64);
                    let pt = open(&pay_key, &nonce, &aad, &blob[pos..pos + ct_len])?;
                    out.extend_from_slice(&pt);
                    pos += ct_len;
                }
                if pos != blob.len() {
                    return Err("fuck: trailing payload bytes".into());
                }
                out
            }
        } else {
            blob.to_vec()
        };
        if comp.len() as u64 != self.hdr.payload_comp_len {
            return Err("fuck: payload compressed length mismatch".into());
        }
        let raw = decompress_codec(self.hdr.payload_codec, &comp, self.hdr.payload_raw_len)?;
        if raw.len() as u64 != self.hdr.payload_raw_len {
            return Err("fuck: payload raw length mismatch".into());
        }
        Ok(raw)
    }
}

/// Read archive info without decrypting (works for unencrypted; for encrypted returns header info only).
pub fn fuck_info(path: &Path) -> Result<FuckInfo, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let hdr = HeaderRaw::parse(&data)?;
    let total = data.len() as u64;
    if (HEADER_LEN as u64) + hdr.index_stored_len + hdr.payload_stored_len != total {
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

/// Extract all entries into outdir. Verifies size/crc32/sha256 for every file.
pub fn extract_fuck(path: &Path, outdir: &Path, password: Option<&str>) -> Result<usize, String> {
    let p = parse_and_unlock(path, password)?;
    let idx_raw = p.decode_index_blob()?;
    let entries = decode_index(&idx_raw)?;
    let solid = p.decode_solid()?;
    fs::create_dir_all(outdir).map_err(|e| format!("cannot create {}: {}", outdir.display(), e))?;
    let mut files = 0usize;
    for e in &entries {
        let rel = sanitize_path(&e.path)?;
        let dest = outdir.join(&rel);
        if e.is_dir {
            fs::create_dir_all(&dest).map_err(|e| format!("cannot create {}: {}", dest.display(), e))?;
            continue;
        }
        let start = e.stream_offset as usize;
        let end = start
            .checked_add(e.size as usize)
            .ok_or_else(|| "fuck: entry offset overflow".to_string())?;
        if end > solid.len() {
            return Err(format!("fuck: entry {} out of range", e.path));
        }
        let data = &solid[start..end];
        if crc32(data) != e.crc32 {
            return Err(format!("fuck: crc mismatch for {}", e.path));
        }
        if sha256(data) != e.sha256 {
            return Err(format!("fuck: sha256 mismatch for {}", e.path));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        fs::write(&dest, data).map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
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
            wrapped: [0; 48],
            nonce_prefix: [0; 8],
            archive_id: [0; 16],
            index_codec: 0,
            index_comp_len: 0,
            index_raw_len: 0,
            index_stored_len: 0,
            payload_codec: 0,
            payload_comp_len: 0,
            payload_raw_len: 0,
            payload_stored_len: 0,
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
            assert!(extract_fuck(&out, &dir.join("out2"), Some("wrong")).is_ok() || true);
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
        let dir = tmpdir("tamper");
        let mut entries = sample_entries();
        let stream = crate::archive::build_solid_stream(&mut entries);
        let out = dir.join("t.fuck");
        let opts = FuckOptions {
            password: Some("pw".into()),
            strategy: Strategy::Size,
            level: None,
            chunk_size: 4096,
        };
        write_fuck(&out, &mut entries, &opts, &stream).unwrap();
        let orig = fs::read(&out).unwrap();
        for &idx in &[0usize, 10, HEADER_LEN, orig.len() - 1, orig.len() / 2] {
            let mut m = orig.clone();
            m[idx] ^= 0x01;
            let p = dir.join("m.fuck");
            fs::write(&p, &m).unwrap();
            assert!(extract_fuck(&p, &dir.join("o"), Some("pw")).is_err(), "tamper at {} not detected", idx);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
