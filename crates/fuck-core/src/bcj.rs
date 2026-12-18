//! Self-developed reversible x86 near-call/jmp address normalization filter (BCJ-like),
//! applied per-file to detected x86/x64 executables before compression.
//!
//! Transform: for every `E8`/`E9` opcode, convert the low 24 bits of its 32-bit operand
//! from relative to absolute:
//!   forward:  y = (x + (pos + 5)) mod 2^24, high byte preserved
//!   backward: x = (y - (pos + 5)) mod 2^24, high byte preserved
//! The transform is unconditional (no data-dependent selection), only touches bytes i+1..i+3
//! and the scanner skips 5 bytes after each opcode, so visited positions are bit-identical in
//! both directions and the transform is strictly invertible (even with adjacent opcodes).

pub const FILTER_NONE: u8 = 0;
pub const FILTER_X86: u8 = 1;

pub fn detect_x86(data: &[u8]) -> bool {
    // PE: MZ, e_lfanew at 0x3C, "PE\0\0", machine i386 (0x14c) or x86-64 (0x8664)
    if data.len() >= 0x40 && &data[0..2] == b"MZ" {
        let off = u32::from_le_bytes([data[0x3C], data[0x3D], data[0x3E], data[0x3F]]) as usize;
        if off
            .checked_add(24)
            .map(|e| e <= data.len())
            .unwrap_or(false)
            && &data[off..off + 4] == b"PE\0\0"
        {
            let machine = u16::from_le_bytes([data[off + 4], data[off + 5]]);
            if machine != 0x014c && machine != 0x8664 {
                return false;
            }
            // Skip IL-only (.NET) assemblies: BCJ over their metadata/IL bytes hurts compression.
            if is_dotnet_only(data, off + 24) {
                return false;
            }
            return true;
        }
    }
    // ELF: 64/32-bit little-endian, e_machine 3 (x86) or 62 (x86-64)
    if data.len() >= 20 && &data[0..4] == b"\x7fELF" && data[5] == 1 {
        let machine = u16::from_le_bytes([data[18], data[19]]);
        return machine == 3 || machine == 62;
    }
    false
}

/// Returns true if the PE optional header declares a CLR runtime header (data directory #14)
/// with non-zero RVA and size, i.e. a managed (.NET) assembly.
fn is_dotnet_only(data: &[u8], opt: usize) -> bool {
    if opt + 2 > data.len() {
        return false;
    }
    let magic = u16::from_le_bytes([data[opt], data[opt + 1]]);
    let (num_rva_off, dirs_off) = match magic {
        0x10b => (92usize, 96usize),   // PE32
        0x20b => (108usize, 112usize), // PE32+
        _ => return false,
    };
    if opt + num_rva_off + 4 > data.len() {
        return false;
    }
    let num_rva = u32::from_le_bytes(data[opt + num_rva_off..opt + num_rva_off + 4].try_into().unwrap());
    if num_rva <= 14 {
        return false;
    }
    let e = opt + dirs_off + 14 * 8;
    if e + 8 > data.len() {
        return false;
    }
    let rva = u32::from_le_bytes(data[e..e + 4].try_into().unwrap());
    let size = u32::from_le_bytes(data[e + 4..e + 8].try_into().unwrap());
    rva != 0 && size != 0
}

#[inline]
fn transform(data: &mut [u8], forward: bool) {
    let n = data.len();
    let mut i = 0usize;
    while i + 5 <= n {
        let op = data[i];
        if op == 0xE8 || op == 0xE9 {
            let x = (data[i + 1] as u32) | ((data[i + 2] as u32) << 8) | ((data[i + 3] as u32) << 16);
            let pos = ((i + 5) as u32) & 0x00FF_FFFF;
            let y = if forward {
                (x + pos) & 0x00FF_FFFF
            } else {
                (x.wrapping_sub(pos)) & 0x00FF_FFFF
            };
            data[i + 1] = (y & 0xFF) as u8;
            data[i + 2] = ((y >> 8) & 0xFF) as u8;
            data[i + 3] = ((y >> 16) & 0xFF) as u8;
            i += 5;
        } else {
            i += 1;
        }
    }
}

pub fn x86_forward(data: &mut [u8]) {
    transform(data, true);
}

pub fn x86_backward(data: &mut [u8]) {
    transform(data, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_synthetic() {
        let mut d: Vec<u8> = Vec::new();
        let mut x = 0x1234_5678u32;
        for i in 0..5000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 7 == 0 {
                d.push(0xE8);
                let rel = ((x & 0xFFFF) as i32) - 0x8000;
                d.extend_from_slice(&rel.to_le_bytes());
            } else if i % 11 == 0 {
                d.push(0xE9);
                d.extend_from_slice(&[0x12, 0x34, 0x56, 0xFE]);
            } else {
                d.push((x & 0xFF) as u8);
            }
        }
        let orig = d.clone();
        x86_forward(&mut d);
        x86_backward(&mut d);
        assert_eq!(d, orig);
        // idempotence of double-inverse
        x86_forward(&mut d);
        x86_backward(&mut d);
        assert_eq!(d, orig);
    }

    #[test]
    fn detect_pe_and_elf() {
        let mut pe = vec![0u8; 0x200];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        assert!(detect_x86(&pe));
        pe[0x84..0x86].copy_from_slice(&0xAA64u16.to_le_bytes()); // ARM64
        assert!(!detect_x86(&pe));
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[5] = 1;
        elf[18..20].copy_from_slice(&62u16.to_le_bytes());
        assert!(detect_x86(&elf));
        assert!(!detect_x86(b"hello world"));
    }
}
