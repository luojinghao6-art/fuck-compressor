//! LZC: self-developed LZ77 + adaptive binary range coder (solid-stream codec, .fuck native).

use crate::rangecoder::{
    decode_tree, encode_tree, RangeDecoder, RangeEncoder, PROB_INIT,
};

const HASH_BITS: u32 = 20;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MAX_MATCH: usize = 273;
const MIN_MATCH: usize = 3;
const MAX_DIST: usize = 1 << 26; // 64 MiB window
const NONE: u32 = u32::MAX;

struct Probs {
    is_match: Vec<u16>,  // 2 prev types * 4 pos states
    is_rep: Vec<u16>,    // 4 pos states
    lit: Vec<u16>,       // 256 contexts * 256 tree nodes
    len: Vec<u16>,       // 4 pos states * 512
    dist_nbits: Vec<u16>, // 4 len classes * 32
}

impl Probs {
    fn new() -> Self {
        Probs {
            is_match: vec![PROB_INIT; 8],
            is_rep: vec![PROB_INIT; 4],
            lit: vec![PROB_INIT; 256 * 256],
            len: vec![PROB_INIT; 4 * 512],
            dist_nbits: vec![PROB_INIT; 4 * 32],
        }
    }
}

#[inline]
fn hash3(data: &[u8], pos: usize) -> usize {
    let v = ((data[pos] as u32) << 16) | ((data[pos + 1] as u32) << 8) | data[pos + 2] as u32;
    ((v.wrapping_mul(0x9E37_79B1)) >> (32 - HASH_BITS)) as usize
}

const DEPTH_BY_LEVEL: [u32; 10] = [0, 8, 12, 16, 24, 32, 48, 64, 96, 128];
const NICE_BY_LEVEL: [usize; 10] = [0, 16, 24, 32, 48, 64, 96, 128, 192, 273];

struct MatchFinder<'a> {
    data: &'a [u8],
    head: Vec<u32>,
    prev: Vec<u32>,
    inserted: usize,
}

impl<'a> MatchFinder<'a> {
    fn new(data: &'a [u8]) -> Self {
        MatchFinder {
            data,
            head: vec![NONE; HASH_SIZE],
            prev: vec![NONE; data.len()],
            inserted: 0,
        }
    }

    #[inline]
    fn insert_pos(&mut self, pos: usize) {
        if pos + 2 >= self.data.len() {
            return;
        }
        let h = hash3(self.data, pos);
        self.prev[pos] = self.head[h];
        self.head[h] = pos as u32;
    }

    #[inline]
    fn insert_until(&mut self, end: usize) {
        let n = self.data.len();
        while self.inserted < end && self.inserted < n {
            let p = self.inserted;
            self.insert_pos(p);
            self.inserted += 1;
        }
    }

    /// Find the best match at `pos`. All positions < pos must already be inserted.
    fn find(&self, pos: usize, depth: u32, nice: usize) -> (usize, usize) {
        let data = self.data;
        let n = data.len();
        if pos + MIN_MATCH > n {
            return (0, 0);
        }
        let h = hash3(data, pos);
        let mut cur = self.head[h];
        if cur == pos as u32 {
            cur = self.prev[pos];
        }
        let limit = pos.saturating_sub(MAX_DIST);
        let max_len = MAX_MATCH.min(n - pos);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let mut steps = depth;
        while cur != NONE && steps > 0 {
            let p = cur as usize;
            if p >= pos || p < limit {
                break;
            }
            steps -= 1;
            // quick check on byte at current best length
            if best_len == 0 || data[p + best_len] == data[pos + best_len] {
                if data[p] == data[pos] && data[p + 1] == data[pos + 1] && data[p + 2] == data[pos + 2] {
                    let mut l = 3;
                    while l < max_len && data[p + l] == data[pos + l] {
                        l += 1;
                    }
                    if l > best_len {
                        best_len = l;
                        best_dist = pos - p;
                        if best_len >= nice || best_len >= max_len {
                            break;
                        }
                    }
                }
            }
            cur = self.prev[p];
        }
        (best_len, best_dist)
    }
}

fn match_len_at(data: &[u8], pos: usize, dist: usize) -> usize {
    if dist == 0 || dist > pos {
        return 0;
    }
    let max_len = MAX_MATCH.min(data.len() - pos);
    let mut l = 0;
    while l < max_len && data[pos - dist + l] == data[pos + l] {
        l += 1;
    }
    l
}

pub fn compress(data: &[u8], level: u32) -> Vec<u8> {
    compress_cb(data, level, &mut |_| {})
}

/// Like [`compress`], reporting progress (input bytes processed) through `cb`.
pub fn compress_cb(data: &[u8], level: u32, cb: &mut dyn FnMut(usize)) -> Vec<u8> {
    let level = level.clamp(1, 9) as usize;
    let depth = DEPTH_BY_LEVEL[level];
    let nice = NICE_BY_LEVEL[level];
    let n = data.len();
    let mut out = Vec::with_capacity(8 + n / 2 + 16);
    out.extend_from_slice(&(n as u64).to_le_bytes());

    let mut rc = RangeEncoder::new();
    let mut pr = Probs::new();
    let mut mf = MatchFinder::new(data);
    let mut pos = 0usize;
    let mut prev_type = 0usize; // 0 = literal, 1 = match
    let mut last_dist = 0usize;
    let mut lazy_done_for = usize::MAX; // indicates pos was already inserted during lookahead

    while pos < n {
        if pos & 0x7fff == 0 {
            cb(pos);
        }
        // Make sure all positions < pos are in the hash chains, except self.
        if lazy_done_for == pos {
            // pos was inserted by lookahead
        } else {
            mf.insert_until(pos);
        }

        let pos_state = pos & 3;
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if pos + MIN_MATCH <= n {
            let (l, d) = mf.find(pos, depth, nice);
            best_len = l;
            best_dist = d;
        }
        // rep0 check
        let mut rep_len = 0usize;
        if last_dist > 0 && last_dist <= pos {
            rep_len = match_len_at(data, pos, last_dist);
        }
        let use_rep = rep_len >= MIN_MATCH && (rep_len + 1 >= best_len);
        if use_rep {
            best_len = rep_len;
            best_dist = last_dist;
        }

        if best_len >= MIN_MATCH {
            // lazy: check next position only for normal matches
            let mut take_literal = false;
            if !use_rep && best_len < nice && pos + 1 < n {
                mf.insert_until(pos + 1);
                lazy_done_for = pos + 1;
                let (l2, _d2) = mf.find(pos + 1, depth, nice);
                // also compare rep at pos+1
                let mut l2 = l2;
                if last_dist > 0 && last_dist <= pos + 1 {
                    let r2 = match_len_at(data, pos + 1, last_dist);
                    if r2 >= MIN_MATCH && r2 + 1 >= l2 {
                        l2 = r2;
                    }
                }
                if l2 > best_len + 1 {
                    take_literal = true;
                }
            }
            if take_literal {
                let im_ctx = prev_type * 4 + pos_state;
                rc.encode_bit(&mut pr.is_match[im_ctx], 0);
                emit_literal(&mut rc, &mut pr, data, pos);
                pos += 1;
                prev_type = 0;
                continue;
            }
            // emit match
            let im_ctx = prev_type * 4 + pos_state;
            rc.encode_bit(&mut pr.is_match[im_ctx], 1);
            if use_rep {
                rc.encode_bit(&mut pr.is_rep[pos_state], 1);
            } else {
                rc.encode_bit(&mut pr.is_rep[pos_state], 0);
            }
            let len_val = (best_len - MIN_MATCH) as u32;
            let lctx = pos_state;
            encode_tree(&mut rc, &mut pr.len[lctx * 512..lctx * 512 + 512], 9, len_val);
            if !use_rep {
                let d = best_dist as u32;
                let nbits = 32 - d.leading_zeros(); // 1..=26
                let lclass = (best_len - MIN_MATCH).min(3);
                encode_tree(&mut rc, &mut pr.dist_nbits[lclass * 32..lclass * 32 + 32], 5, nbits);
                let extra = d - (1u32 << (nbits - 1));
                rc.encode_direct(extra, nbits - 1);
                last_dist = best_dist;
            }
            pos += best_len;
            prev_type = 1;
            // ensure remaining positions of the match get inserted next round via insert_until(pos)
        } else {
            let im_ctx = prev_type * 4 + pos_state;
            rc.encode_bit(&mut pr.is_match[im_ctx], 0);
            emit_literal(&mut rc, &mut pr, data, pos);
            pos += 1;
            prev_type = 0;
        }
    }
    cb(n);
    let coded = rc.finish();
    out.extend_from_slice(&coded);
    out
}

#[inline]
fn emit_literal(rc: &mut RangeEncoder, pr: &mut Probs, data: &[u8], pos: usize) {
    let ctx = if pos == 0 { 0 } else { data[pos - 1] as usize };
    encode_tree(
        rc,
        &mut pr.lit[ctx * 256..ctx * 256 + 256],
        8,
        data[pos] as u32,
    );
}

pub fn decompress(comp: &[u8], max_out: u64) -> Result<Vec<u8>, String> {
    if comp.len() < 8 {
        return Err("lzc: stream too short".into());
    }
    let raw_len = u64::from_le_bytes(comp[..8].try_into().unwrap());
    if raw_len > max_out {
        return Err(format!("lzc: declared size {} exceeds limit", raw_len));
    }
    let raw_len = raw_len as usize;
    let mut out: Vec<u8> = Vec::with_capacity(raw_len.min(64 << 20));
    let mut rd = RangeDecoder::new(&comp[8..]);
    let mut pr = Probs::new();
    let mut prev_type = 0usize;
    let mut last_dist = 0usize;

    while out.len() < raw_len {
        if rd.zeros_read() > 8 {
            return Err("lzc: truncated stream".into());
        }
        let pos = out.len();
        let pos_state = pos & 3;
        let im_ctx = prev_type * 4 + pos_state;
        let is_match = rd.decode_bit(&mut pr.is_match[im_ctx]);
        if is_match == 0 {
            let ctx = if pos == 0 { 0 } else { out[pos - 1] as usize };
            let b = decode_tree(
                &mut rd,
                &mut pr.lit[ctx * 256..ctx * 256 + 256],
                8,
            ) as u8;
            out.push(b);
            prev_type = 0;
        } else {
            let is_rep = rd.decode_bit(&mut pr.is_rep[pos_state]);
            let len_val = decode_tree(
                &mut rd,
                &mut pr.len[pos_state * 512..pos_state * 512 + 512],
                9,
            ) as usize;
            let len = len_val + MIN_MATCH;
            if len > MAX_MATCH {
                return Err("lzc: bad length".into());
            }
            let dist;
            if is_rep == 1 {
                if last_dist == 0 || last_dist > pos {
                    return Err("lzc: bad rep distance".into());
                }
                dist = last_dist;
            } else {
                let lclass = len_val.min(3);
                let nbits =
                    decode_tree(&mut rd, &mut pr.dist_nbits[lclass * 32..lclass * 32 + 32], 5);
                if nbits == 0 || nbits > 27 {
                    return Err("lzc: bad distance code".into());
                }
                let extra = rd.decode_direct(nbits - 1);
                let d = ((1u32 << (nbits - 1)) + extra) as usize;
                dist = d;
                if dist == 0 || dist > pos || dist > MAX_DIST {
                    return Err("lzc: distance out of range".into());
                }
                last_dist = dist;
            }
            if pos + len > raw_len {
                return Err("lzc: match overruns output".into());
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
            prev_type = 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(data: &[u8], level: u32) {
        let c = compress(data, level);
        let d = decompress(&c, u64::MAX).unwrap();
        assert_eq!(d.len(), data.len());
        assert!(d == data, "roundtrip mismatch");
    }

    #[test]
    fn empty() {
        roundtrip(b"", 5);
    }

    #[test]
    fn tiny() {
        roundtrip(b"a", 5);
        roundtrip(b"ab", 5);
        roundtrip(b"abc", 5);
        roundtrip(b"aaaa", 5);
        roundtrip(b"hello hello hello hello", 9);
    }

    #[test]
    fn text_patterns() {
        let mut s = String::new();
        for i in 0..500 {
            s.push_str(&format!("the quick brown fox jumps over the lazy dog {} {}\n", i, i * 2));
        }
        let data = s.as_bytes();
        roundtrip(data, 5);
        let c = compress(data, 9);
        assert!(c.len() < data.len(), "should compress text: {} vs {}", c.len(), data.len());
    }

    #[test]
    fn binary_pseudo_random() {
        let mut x = 0x1234_5678u32;
        let data: Vec<u8> = (0..20000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x & 0xFF) as u8
            })
            .collect();
        roundtrip(&data, 1);
        roundtrip(&data, 9);
    }

    #[test]
    fn repetitive_long() {
        let data = vec![b'z'; 200_000];
        roundtrip(&data, 9);
        let c = compress(&data, 9);
        assert!(c.len() < 1000, "long run should compress massively, got {}", c.len());
    }

    #[test]
    fn corrupt_is_error_not_panic() {
        let data = b"hello world hello world hello world hello world".to_vec();
        let c = compress(&data, 5);
        for cut in 0..c.len() {
            let _ = decompress(&c[..cut], 1 << 20);
        }
        for i in 0..c.len() {
            let mut m = c.clone();
            m[i] ^= 0x55;
            let _ = decompress(&m, 1 << 20);
        }
    }
}
