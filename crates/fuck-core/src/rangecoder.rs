//! Self-developed binary range coder (LZMA-style carry handling, 11-bit adaptive probabilities).

pub const PROB_BITS: u32 = 11;
pub const PROB_TOTAL: u32 = 1 << PROB_BITS;
pub const PROB_INIT: u16 = (PROB_TOTAL / 2) as u16;
const TOP: u32 = 1 << 24;
const MOVE_BITS: u32 = 5;

#[inline(always)]
pub fn update_prob(prob: &mut u16, bit: u32) {
    let p = *prob as u32;
    if bit == 0 {
        *prob = (p + ((PROB_TOTAL - p) >> MOVE_BITS)) as u16;
    } else {
        *prob = (p - (p >> MOVE_BITS)) as u16;
    }
}

pub struct RangeEncoder {
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
    out: Vec<u8>,
}

impl RangeEncoder {
    pub fn new() -> Self {
        RangeEncoder {
            low: 0,
            range: 0xFFFF_FFFF,
            cache: 0,
            cache_size: 1,
            out: Vec::new(),
        }
    }

    #[inline(always)]
    pub fn encode_bit(&mut self, prob: &mut u16, bit: u32) {
        let p = *prob as u32;
        let bound = (self.range >> PROB_BITS) * p;
        if bit == 0 {
            self.range = bound;
            update_prob(prob, 0);
        } else {
            self.low += bound as u64;
            self.range -= bound;
            update_prob(prob, 1);
        }
        if self.range < TOP {
            self.range <<= 8;
            self.shift_low();
        }
    }

    #[inline(always)]
    pub fn encode_direct(&mut self, value: u32, nbits: u32) {
        for i in (0..nbits).rev() {
            self.range >>= 1;
            if (value >> i) & 1 != 0 {
                self.low += self.range as u64;
            }
            if self.range < TOP {
                self.range <<= 8;
                self.shift_low();
            }
        }
    }

    #[inline(always)]
    fn shift_low(&mut self) {
        let low32 = self.low as u32;
        if low32 < 0xFF00_0000 || (self.low >> 32) != 0 {
            let mut temp = self.cache;
            loop {
                self.out.push(temp.wrapping_add((self.low >> 32) as u8));
                temp = 0xFF;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = ((self.low >> 24) & 0xFF) as u8;
        }
        self.cache_size += 1;
        self.low = ((low32 & 0x00FF_FFFF) << 8) as u64;
    }

    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift_low();
        }
        self.out
    }
}

impl Default for RangeEncoder {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RangeDecoder<'a> {
    range: u32,
    code: u32,
    data: &'a [u8],
    pos: usize,
    zeros_read: usize,
}

impl<'a> RangeDecoder<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        let mut d = RangeDecoder {
            range: 0xFFFF_FFFF,
            code: 0,
            data,
            pos: 0,
            zeros_read: 0,
        };
        for _ in 0..5 {
            d.code = (d.code << 8) | d.read_byte() as u32;
        }
        d
    }

    #[inline(always)]
    fn read_byte(&mut self) -> u8 {
        if self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            b
        } else {
            self.zeros_read += 1;
            0
        }
    }

    /// Number of zero bytes synthesized because the compressed stream was exhausted.
    /// Legit streams need at most a few (final flush lookahead); many more means truncation.
    pub fn zeros_read(&self) -> usize {
        self.zeros_read
    }

    #[inline(always)]
    pub fn decode_bit(&mut self, prob: &mut u16) -> u32 {
        let p = *prob as u32;
        let bound = (self.range >> PROB_BITS) * p;
        let bit;
        if self.code < bound {
            self.range = bound;
            update_prob(prob, 0);
            bit = 0;
        } else {
            self.range -= bound;
            self.code -= bound;
            update_prob(prob, 1);
            bit = 1;
        }
        if self.range < TOP {
            self.range <<= 8;
            self.code = (self.code << 8) | self.read_byte() as u32;
        }
        bit
    }

    #[inline(always)]
    pub fn decode_direct(&mut self, nbits: u32) -> u32 {
        let mut res = 0u32;
        for _ in 0..nbits {
            self.range >>= 1;
            let bit;
            if self.code >= self.range {
                self.code -= self.range;
                bit = 1;
                res = (res << 1) | 1;
            } else {
                bit = 0;
                res <<= 1;
            }
            let _ = bit;
            if self.range < TOP {
                self.range <<= 8;
                self.code = (self.code << 8) | self.read_byte() as u32;
            }
        }
        res
    }
}

/// Bit-tree encoding over `bits` bits using a slice of probabilities (2^bits entries from offset).
#[inline]
pub fn encode_tree(rc: &mut RangeEncoder, probs: &mut [u16], bits: u32, symbol: u32) {
    let mut idx = 1usize;
    for i in (0..bits).rev() {
        let bit = (symbol >> i) & 1;
        let p = &mut probs[idx];
        // encode without borrowing conflict: inline manual
        let pv = *p as u32;
        let bound = (rc.range >> PROB_BITS) * pv;
        if bit == 0 {
            rc.range = bound;
            update_prob(p, 0);
        } else {
            rc.low += bound as u64;
            rc.range -= bound;
            update_prob(p, 1);
        }
        if rc.range < TOP {
            rc.range <<= 8;
            rc.shift_low();
        }
        idx = (idx << 1) | bit as usize;
    }
}

#[inline]
pub fn decode_tree(rd: &mut RangeDecoder, probs: &mut [u16], bits: u32) -> u32 {
    let mut idx = 1usize;
    for _ in 0..bits {
        let p = &mut probs[idx];
        let pv = *p as u32;
        let bound = (rd.range >> PROB_BITS) * pv;
        let bit;
        if rd.code < bound {
            rd.range = bound;
            update_prob(p, 0);
            bit = 0u32;
        } else {
            rd.range -= bound;
            rd.code -= bound;
            update_prob(p, 1);
            bit = 1u32;
        }
        if rd.range < TOP {
            rd.range <<= 8;
            rd.code = (rd.code << 8) | rd.read_byte() as u32;
        }
        idx = (idx << 1) | bit as usize;
    }
    (idx - (1usize << bits)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_bits_and_direct() {
        let bits: Vec<(u32, bool)> = (0..2000).map(|i| (i * 7 % 3, i % 5 == 0)).collect();
        let mut enc = RangeEncoder::new();
        let mut probs = [PROB_INIT; 8];
        for &(b, d) in &bits {
            enc.encode_bit(&mut probs[b as usize], if d { 1 } else { 0 });
            enc.encode_direct((b * 12345) & 63, 6);
        }
        let data = enc.finish();
        let mut dec = RangeDecoder::new(&data);
        let mut probs2 = [PROB_INIT; 8];
        for &(b, d) in &bits {
            let got = dec.decode_bit(&mut probs2[b as usize]);
            assert_eq!(got, if d { 1 } else { 0 });
            let got = dec.decode_direct(6);
            assert_eq!(got, (b * 12345) & 63);
        }
    }

    #[test]
    fn roundtrip_tree() {
        let syms: Vec<u32> = (0..500).map(|i| (i * 37) % 271).collect();
        let mut enc = RangeEncoder::new();
        let mut probs = [PROB_INIT; 512];
        for &s in &syms {
            encode_tree(&mut enc, &mut probs, 9, s);
        }
        let data = enc.finish();
        let mut dec = RangeDecoder::new(&data);
        let mut probs2 = [PROB_INIT; 512];
        for &s in &syms {
            assert_eq!(decode_tree(&mut dec, &mut probs2, 9), s);
        }
    }
}
