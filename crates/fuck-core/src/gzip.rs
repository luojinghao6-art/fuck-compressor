//! gzip wrapper (RFC 1952) around self-developed DEFLATE.

use crate::crc::crc32;
use crate::deflate::{deflate_compress, inflate_limited};

pub fn gzip_compress(data: &[u8], level: u32, mtime: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 32);
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00]); // ID1 ID2 CM=deflate FLG=0
    out.extend_from_slice(&mtime.to_le_bytes());
    out.push(0x00); // XFL
    out.push(0x03); // OS = Unix
    let comp = deflate_compress(data, level);
    out.extend_from_slice(&comp);
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

pub fn gzip_decompress(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b {
        return Err("gzip: bad magic".into());
    }
    if data[2] != 0x08 {
        return Err("gzip: unsupported compression method".into());
    }
    let flg = data[3];
    let mut p = 10usize;
    if flg & 0x04 != 0 {
        if p + 2 > data.len() {
            return Err("gzip: truncated FEXTRA".into());
        }
        let xlen = u16::from_le_bytes([data[p], data[p + 1]]) as usize;
        p += 2 + xlen;
    }
    if flg & 0x08 != 0 {
        while p < data.len() && data[p] != 0 {
            p += 1;
        }
        p += 1;
    }
    if flg & 0x10 != 0 {
        while p < data.len() && data[p] != 0 {
            p += 1;
        }
        p += 1;
    }
    if flg & 0x02 != 0 {
        p += 2;
    }
    if p > data.len() || data.len() < p + 8 {
        return Err("gzip: truncated stream".into());
    }
    let trailer = &data[data.len() - 8..];
    let crc = u32::from_le_bytes(trailer[0..4].try_into().unwrap());
    let isize_ = u32::from_le_bytes(trailer[4..8].try_into().unwrap());
    let comp = &data[p..data.len() - 8];
    crate::format::check_decompress_budget(comp.len() as u64, isize_ as u64)?;
    // gzip streams are not seekable, so a tar.gz is always decompressed whole: cap that on iOS.
    let gz_abs: u64 = if cfg!(target_os = "ios") { 256 << 20 } else { 4 << 30 };
    if isize_ as u64 > gz_abs {
        return Err("gzip: decompressed size exceeds the limit".into());
    }
    let out = inflate_limited(comp, isize_ as u64)?;
    if crc32(&out) != crc {
        return Err("gzip: crc mismatch".into());
    }
    if out.len() as u64 != isize_ as u64 {
        return Err("gzip: size mismatch".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let data = b"hello gzip hello gzip hello gzip 1234567890 ".repeat(500);
        let g = gzip_compress(&data, 6, 12345);
        let d = gzip_decompress(&g).unwrap();
        assert_eq!(d, data);
    }
}
