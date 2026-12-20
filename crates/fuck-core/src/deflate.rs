//! DEFLATE (RFC 1951) self-developed encoder + decoder, used for ZIP / gzip / tar.gz compatibility.

pub const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
pub const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
pub const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
pub const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

// ---------------- Bit writer ----------------

struct BitWriter {
    out: Vec<u8>,
    bitbuf: u32,
    bitcnt: u32,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter {
            out: Vec::new(),
            bitbuf: 0,
            bitcnt: 0,
        }
    }
    #[inline]
    fn write_bits(&mut self, val: u32, n: u32) {
        self.bitbuf |= (val & ((1u32 << n) - 1)) << self.bitcnt;
        self.bitcnt += n;
        while self.bitcnt >= 8 {
            self.out.push((self.bitbuf & 0xFF) as u8);
            self.bitbuf >>= 8;
            self.bitcnt -= 8;
        }
    }
    /// Write a huffman code (MSB first in the stream).
    #[inline]
    fn write_code(&mut self, code: u32, len: u32) {
        for i in (0..len).rev() {
            self.write_bits((code >> i) & 1, 1);
        }
    }
    fn align(&mut self) {
        if self.bitcnt > 0 {
            self.out.push((self.bitbuf & 0xFF) as u8);
            self.bitbuf = 0;
            self.bitcnt = 0;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}

// ---------------- Canonical huffman ----------------

fn build_codes(lengths: &[u8]) -> Vec<u32> {
    let mut bl_count = [0u32; 16];
    for &l in lengths {
        if l > 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut next_code = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..=15 {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut codes = vec![0u32; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            codes[sym] = next_code[l as usize];
            next_code[l as usize] += 1;
        }
    }
    codes
}

/// Length-limited huffman code lengths via package-merge (optimal, complete code).
fn build_lengths(freqs: &[u32], max_bits: usize, min_symbols: usize) -> Vec<u8> {
    let n = freqs.len();
    let mut lens = vec![0u8; n];
    let mut used: Vec<usize> = (0..n).filter(|&i| freqs[i] > 0).collect();
    if used.len() < min_symbols {
        for i in 0..n {
            if freqs[i] == 0 && !used.contains(&i) {
                used.push(i);
                if used.len() >= min_symbols {
                    break;
                }
            }
        }
    }
    if used.is_empty() {
        return lens;
    }
    if used.len() == 1 {
        lens[used[0]] = 1;
        return lens;
    }
    // leaves sorted by weight ascending
    let mut sorted: Vec<(u64, usize)> = used.iter().map(|&s| (freqs[s] as u64, s)).collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let leaves: Vec<(u64, Vec<u16>)> = sorted
        .iter()
        .map(|&(w, s)| (w, vec![s as u16]))
        .collect();
    let mut coins: Vec<(u64, Vec<u16>)> = leaves.clone();
    for _ in 0..max_bits.saturating_sub(1) {
        let mut packages: Vec<(u64, Vec<u16>)> = Vec::with_capacity(coins.len() / 2);
        let mut j = 0usize;
        while j + 1 < coins.len() {
            let mut syms = coins[j].1.clone();
            syms.extend_from_slice(&coins[j + 1].1);
            packages.push((coins[j].0 + coins[j + 1].0, syms));
            j += 2;
        }
        // merge leaves (sorted) and packages (already sorted since coins sorted) by weight
        let mut merged: Vec<(u64, Vec<u16>)> = Vec::with_capacity(leaves.len() + packages.len());
        let (mut a, mut b) = (0usize, 0usize);
        while a < leaves.len() || b < packages.len() {
            let take_leaf = if a >= leaves.len() {
                false
            } else if b >= packages.len() {
                true
            } else {
                leaves[a].0 <= packages[b].0
            };
            if take_leaf {
                merged.push(leaves[a].clone());
                a += 1;
            } else {
                merged.push(packages[b].clone());
                b += 1;
            }
        }
        coins = merged;
    }
    let take = 2 * used.len() - 2;
    for item in coins.iter().take(take) {
        for &sym in &item.1 {
            lens[sym as usize] += 1;
        }
    }
    lens
}

// ---------------- LZ77 tokenizer ----------------

enum Tok {
    Lit(u8),
    Match(u16, u16), // len, dist
}

const HASH_BITS: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const WINDOW: usize = 32768;

fn hash3(data: &[u8], pos: usize) -> usize {
    let v = ((data[pos] as u32) << 16) | ((data[pos + 1] as u32) << 8) | data[pos + 2] as u32;
    ((v.wrapping_mul(0x1E35_A7BD)) >> (32 - HASH_BITS)) as usize
}

struct Lz77<'a> {
    data: &'a [u8],
    head: Vec<i32>,
    prev: Vec<i32>,
    depth: u32,
}

impl<'a> Lz77<'a> {
    fn new(data: &'a [u8], depth: u32) -> Self {
        Lz77 {
            data,
            head: vec![-1; HASH_SIZE],
            prev: vec![-1; data.len()],
            depth,
        }
    }
    #[inline]
    fn insert(&mut self, pos: usize) {
        if pos + 2 >= self.data.len() {
            return;
        }
        let h = hash3(self.data, pos);
        self.prev[pos] = self.head[h];
        self.head[h] = pos as i32;
    }
    fn find(&self, pos: usize) -> (usize, usize) {
        let data = self.data;
        let n = data.len();
        if pos + 3 > n {
            return (0, 0);
        }
        let h = hash3(data, pos);
        let mut cur = self.head[h];
        let max_len = 258.min(n - pos);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let mut steps = self.depth;
        while cur >= 0 && steps > 0 {
            let p = cur as usize;
            if p >= pos {
                break;
            }
            let dist = pos - p;
            if dist > WINDOW {
                break;
            }
            steps -= 1;
            if data[p] == data[pos]
                && data[p + 1] == data[pos + 1]
                && data[p + 2] == data[pos + 2]
                && (best_len == 0 || (p + best_len < n && data[p + best_len] == data[pos + best_len]))
            {
                let mut l = 3usize;
                while l < max_len && data[p + l] == data[pos + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len >= max_len {
                        break;
                    }
                }
            }
            cur = self.prev[p];
        }
        (best_len, best_dist)
    }
}

fn tokenize(data: &[u8], level: u32) -> Vec<Tok> {
    let depth: u32 = match level {
        0..=1 => 2,
        2 => 4,
        3 => 8,
        4 => 12,
        5 => 16,
        6 => 24,
        7 => 32,
        8 => 48,
        _ => 64,
    };
    let mut lz = Lz77::new(data, depth);
    let mut toks = Vec::with_capacity(data.len() / 2 + 1);
    let n = data.len();
    let mut pos = 0usize;
    while pos < n {
        let (mut blen, bdist) = lz.find(pos);
        lz.insert(pos);
        if blen >= 3 && blen < 258 && pos + 1 < n {
            let (l2, _d2) = lz.find(pos + 1);
            if l2 > blen {
                toks.push(Tok::Lit(data[pos]));
                pos += 1;
                continue;
            }
        }
        if blen < 3 {
            toks.push(Tok::Lit(data[pos]));
            pos += 1;
        } else {
            if blen > 258 {
                blen = 258;
            }
            if bdist == 0 {
                blen = 0;
            }
            if blen >= 3 {
                toks.push(Tok::Match(blen as u16, bdist as u16));
                for p in pos + 1..pos + blen {
                    lz.insert(p);
                }
                pos += blen;
            } else {
                toks.push(Tok::Lit(data[pos]));
                pos += 1;
            }
        }
    }
    toks
}

#[inline]
fn len_symbol(len: u16) -> (u16, u8, u16) {
    // returns (symbol, extra_bits, extra_val)
    for i in (0..29).rev() {
        if len >= LEN_BASE[i] {
            return (257 + i as u16, LEN_EXTRA[i], len - LEN_BASE[i]);
        }
    }
    (257, 0, 0)
}

#[inline]
fn dist_symbol(dist: u16) -> (u16, u8, u16) {
    for i in (0..30).rev() {
        if dist >= DIST_BASE[i] {
            return (i as u16, DIST_EXTRA[i], dist - DIST_BASE[i]);
        }
    }
    (0, 0, 0)
}

// ---------------- Encoder ----------------

fn fixed_lit_lengths() -> Vec<u8> {
    let mut l = vec![0u8; 288];
    for i in 0..288 {
        l[i] = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    l
}

fn write_tokens(
    bw: &mut BitWriter,
    toks: &[Tok],
    lit_lens: &[u8],
    lit_codes: &[u32],
    dist_lens: &[u8],
    dist_codes: &[u32],
) {
    for t in toks {
        match *t {
            Tok::Lit(b) => {
                bw.write_code(lit_codes[b as usize], lit_lens[b as usize] as u32);
            }
            Tok::Match(len, dist) => {
                let (sym, eb, ev) = len_symbol(len);
                bw.write_code(lit_codes[sym as usize], lit_lens[sym as usize] as u32);
                if eb > 0 {
                    bw.write_bits(ev as u32, eb as u32);
                }
                let (dsym, deb, dev) = dist_symbol(dist);
                bw.write_code(dist_codes[dsym as usize], dist_lens[dsym as usize] as u32);
                if deb > 0 {
                    bw.write_bits(dev as u32, deb as u32);
                }
            }
        }
    }
    bw.write_code(lit_codes[256], lit_lens[256] as u32); // EOB
}

fn encode_fixed(toks: &[Tok]) -> Vec<u8> {
    let lit_lens = fixed_lit_lengths();
    let lit_codes = build_codes(&lit_lens);
    let dist_lens = vec![5u8; 32];
    let dist_codes = build_codes(&dist_lens);
    let mut bw = BitWriter::new();
    bw.write_bits(1, 1); // BFINAL
    bw.write_bits(1, 2); // BTYPE=01 fixed
    write_tokens(&mut bw, toks, &lit_lens, &lit_codes, &dist_lens, &dist_codes);
    bw.finish()
}

fn encode_dynamic(toks: &[Tok]) -> Vec<u8> {
    let mut lit_freq = vec![0u32; 286];
    let mut dist_freq = vec![0u32; 30];
    for t in toks {
        match *t {
            Tok::Lit(b) => lit_freq[b as usize] += 1,
            Tok::Match(len, dist) => {
                let (sym, _, _) = len_symbol(len);
                lit_freq[sym as usize] += 1;
                let (dsym, _, _) = dist_symbol(dist);
                dist_freq[dsym as usize] += 1;
            }
        }
    }
    lit_freq[256] += 1;

    let mut lit_lens = build_lengths(&lit_freq, 15, 2);
    let mut dist_lens = build_lengths(&dist_freq, 15, 1);
    lit_lens.resize(286, 0);
    dist_lens.resize(30, 0);
    // If no distance codes at all, give code 0 length 1.
    if dist_lens.iter().all(|&x| x == 0) {
        dist_lens[0] = 1;
    }

    // HLIT / HDIST
    let mut hlit = 286usize;
    while hlit > 257 && lit_lens[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = 30usize;
    while hdist > 1 && dist_lens[hdist - 1] == 0 {
        hdist -= 1;
    }

    // Combined sequence RLE
    let mut seq: Vec<u8> = Vec::with_capacity(hlit + hdist);
    seq.extend_from_slice(&lit_lens[..hlit]);
    seq.extend_from_slice(&dist_lens[..hdist]);

    let mut cl_freq = vec![0u32; 19];
    let mut rle: Vec<(u8, u8, u8)> = Vec::new(); // (sym, extra_bits, extra_val)
    let mut i = 0usize;
    while i < seq.len() {
        let v = seq[i];
        let mut run = 1usize;
        while i + run < seq.len() && seq[i + run] == v {
            run += 1;
        }
        if v == 0 {
            let mut r = run;
            while r > 0 {
                if r >= 11 {
                    let c = r.min(138);
                    rle.push((18, 7, (c - 11) as u8));
                    cl_freq[18] += 1;
                    r -= c;
                } else if r >= 3 {
                    rle.push((17, 3, (r - 3) as u8));
                    cl_freq[17] += 1;
                    r = 0;
                } else {
                    rle.push((0, 0, 0));
                    cl_freq[0] += 1;
                    r -= 1;
                }
            }
        } else {
            rle.push((v, 0, 0));
            cl_freq[v as usize] += 1;
            let mut r = run - 1;
            while r > 0 {
                if r >= 3 {
                    let c = r.min(6);
                    rle.push((16, 2, (c - 3) as u8));
                    cl_freq[16] += 1;
                    r -= c;
                } else {
                    rle.push((v, 0, 0));
                    cl_freq[v as usize] += 1;
                    r -= 1;
                }
            }
        }
        i += run;
    }

    let cl_lens = build_lengths(&cl_freq, 7, 2);
    let cl_codes = build_codes(&cl_lens);

    let mut hclen = 19usize;
    while hclen > 4 && cl_lens[CL_ORDER[hclen - 1]] == 0 {
        hclen -= 1;
    }

    let lit_codes = build_codes(&lit_lens);
    let dist_codes = build_codes(&dist_lens);

    let mut bw = BitWriter::new();
    bw.write_bits(1, 1);
    bw.write_bits(2, 2);
    bw.write_bits((hlit - 257) as u32, 5);
    bw.write_bits((hdist - 1) as u32, 5);
    bw.write_bits((hclen - 4) as u32, 4);
    for k in 0..hclen {
        bw.write_bits(cl_lens[CL_ORDER[k]] as u32, 3);
    }
    for &(sym, eb, ev) in &rle {
        bw.write_code(cl_codes[sym as usize], cl_lens[sym as usize] as u32);
        if eb > 0 {
            bw.write_bits(ev as u32, eb as u32);
        }
    }
    write_tokens(&mut bw, toks, &lit_lens, &lit_codes, &dist_lens, &dist_codes);
    bw.finish()
}

fn encode_stored(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > 65535 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() + 5);
    out.push(1); // BFINAL=1, BTYPE=00
    let l = data.len() as u16;
    out.extend_from_slice(&l.to_le_bytes());
    out.extend_from_slice(&(!l).to_le_bytes());
    out.extend_from_slice(data);
    Some(out)
}

/// Raw deflate compression (single final block, best of fixed/dynamic/stored for tiny inputs).
pub fn deflate_compress(data: &[u8], level: u32) -> Vec<u8> {
    if data.is_empty() {
        // fixed empty block: 1 (BFINAL) + 01 (BTYPE) + EOB(7 bits zero) -> bytes [0x03, 0x00]
        return vec![0x03, 0x00];
    }
    let toks = tokenize(data, level.clamp(0, 9));
    let fixed = encode_fixed(&toks);
    let dynamic = encode_dynamic(&toks);
    let mut best = if dynamic.len() <= fixed.len() { dynamic } else { fixed };
    if let Some(stored) = encode_stored(data) {
        if stored.len() < best.len() {
            best = stored;
        }
    }
    best
}

// ---------------- Decoder ----------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bitbuf: u32,
    bitcnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            pos: 0,
            bitbuf: 0,
            bitcnt: 0,
        }
    }
    #[inline]
    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        while self.bitcnt < n {
            if self.pos >= self.data.len() {
                return Err("deflate: unexpected end of stream".into());
            }
            self.bitbuf |= (self.data[self.pos] as u32) << self.bitcnt;
            self.pos += 1;
            self.bitcnt += 8;
        }
        let v = self.bitbuf & ((1u32 << n) - 1);
        self.bitbuf >>= n;
        self.bitcnt -= n;
        Ok(v)
    }
    fn align(&mut self) {
        self.bitbuf = 0;
        self.bitcnt = 0;
    }
}

struct Huff {
    count: [u32; 16],
    first_code: [u32; 16],
    first_sym: [u32; 16],
    syms: Vec<u16>,
    max_len: usize,
}

impl Huff {
    fn build(lengths: &[u8]) -> Result<Huff, String> {
        let mut count = [0u32; 16];
        for &l in lengths {
            if l as usize > 15 {
                return Err("deflate: code length > 15".into());
            }
            if l > 0 {
                count[l as usize] += 1;
            }
        }
        let mut first_code = [0u32; 16];
        let mut first_sym = [0u32; 16];
        let mut code = 0u32;
        let mut idx = 0u32;
        let mut max_len = 0usize;
        for len in 1..=15 {
            first_code[len] = code;
            first_sym[len] = idx;
            code = (code + count[len]) << 1;
            idx += count[len];
            if count[len] > 0 {
                max_len = len;
            }
        }
        let mut syms = vec![0u16; idx as usize];
        let mut fill = [0u32; 16];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let p = (first_sym[l as usize] + fill[l as usize]) as usize;
                if p < syms.len() {
                    syms[p] = sym as u16;
                }
                fill[l as usize] += 1;
            }
        }
        Ok(Huff {
            count,
            first_code,
            first_sym,
            syms,
            max_len,
        })
    }
    fn decode(&self, br: &mut BitReader) -> Result<u16, String> {
        if self.max_len == 0 {
            return Err("deflate: empty huffman code".into());
        }
        let mut code = 0u32;
        for len in 1..=self.max_len {
            code = (code << 1) | br.read_bits(1)?;
            let c = self.count[len];
            if c > 0 {
                let fc = self.first_code[len];
                if code >= fc && code - fc < c {
                    let p = (self.first_sym[len] + (code - fc)) as usize;
                    return Ok(self.syms[p]);
                }
            }
        }
        Err("deflate: invalid huffman code".into())
    }
}

fn fixed_huff() -> (Huff, Huff) {
    let lit = fixed_lit_lengths();
    let lit_h = Huff::build(&lit).unwrap();
    let dist_h = Huff::build(&[5u8; 32]).unwrap();
    (lit_h, dist_h)
}

pub fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    inflate_limited(data, 8 << 30)
}

pub fn inflate_limited(data: &[u8], max_out: u64) -> Result<Vec<u8>, String> {
    inflate_core(data, max_out, false)
}

/// Like `inflate_limited`, but stops successfully as soon as `max_out` bytes have been
/// produced (prefix preview of a deflated zip entry without inflating the whole entry).
pub fn inflate_prefix(data: &[u8], max_out: u64) -> Result<Vec<u8>, String> {
    inflate_core(data, max_out, true)
}

fn inflate_core(data: &[u8], max_out: u64, prefix: bool) -> Result<Vec<u8>, String> {
    let mut br = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        let (lit_h, dist_h) = match btype {
            0 => {
                br.align();
                if br.pos + 4 > br.data.len() {
                    return Err("deflate: truncated stored block".into());
                }
                let len = u16::from_le_bytes([br.data[br.pos], br.data[br.pos + 1]]) as usize;
                let nlen = u16::from_le_bytes([br.data[br.pos + 2], br.data[br.pos + 3]]);
                br.pos += 4;
                if (len as u16) != !nlen {
                    return Err("deflate: stored length mismatch".into());
                }
                if br.pos + len > br.data.len() {
                    return Err("deflate: truncated stored data".into());
                }
                if out.len() as u64 + len as u64 > max_out {
                    if !prefix {
                        return Err("deflate: output limit exceeded".into());
                    }
                    let take = (max_out - out.len() as u64) as usize;
                    out.extend_from_slice(&br.data[br.pos..br.pos + take]);
                    return Ok(out);
                }
                out.extend_from_slice(&br.data[br.pos..br.pos + len]);
                br.pos += len;
                if bfinal == 1 {
                    break;
                }
                continue;
            }
            1 => fixed_huff(),
            2 => {
                let hlit = br.read_bits(5)? as usize + 257;
                let hdist = br.read_bits(5)? as usize + 1;
                let hclen = br.read_bits(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return Err("deflate: bad dynamic header counts".into());
                }
                let mut cl_lens = [0u8; 19];
                for k in 0..hclen {
                    cl_lens[CL_ORDER[k]] = br.read_bits(3)? as u8;
                }
                let cl_h = Huff::build(&cl_lens)?;
                let total = hlit + hdist;
                let mut lens = vec![0u8; total];
                let mut i = 0usize;
                while i < total {
                    let sym = cl_h.decode(&mut br)?;
                    if sym < 16 {
                        lens[i] = sym as u8;
                        i += 1;
                    } else if sym == 16 {
                        if i == 0 {
                            return Err("deflate: repeat with no previous length".into());
                        }
                        let rep = br.read_bits(2)? as usize + 3;
                        let prev = lens[i - 1];
                        if i + rep > total {
                            return Err("deflate: repeat overrun".into());
                        }
                        for _ in 0..rep {
                            lens[i] = prev;
                            i += 1;
                        }
                    } else if sym == 17 {
                        let rep = br.read_bits(3)? as usize + 3;
                        if i + rep > total {
                            return Err("deflate: zero repeat overrun".into());
                        }
                        i += rep;
                    } else if sym == 18 {
                        let rep = br.read_bits(7)? as usize + 11;
                        if i + rep > total {
                            return Err("deflate: zero repeat overrun".into());
                        }
                        i += rep;
                    } else {
                        return Err("deflate: bad code length symbol".into());
                    }
                }
                let lit_h = Huff::build(&lens[..hlit])?;
                let dist_h = Huff::build(&lens[hlit..])?;
                (lit_h, dist_h)
            }
            _ => return Err("deflate: reserved block type".into()),
        };

        loop {
            let sym = lit_h.decode(&mut br)?;
            if sym < 256 {
                if out.len() as u64 + 1 > max_out {
                    if !prefix {
                        return Err("deflate: output limit exceeded".into());
                    }
                    return Ok(out);
                }
                out.push(sym as u8);
                if prefix && out.len() as u64 >= max_out {
                    return Ok(out);
                }
            } else if sym == 256 {
                break;
            } else if sym <= 285 {
                let li = (sym - 257) as usize;
                let len = LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li] as u32)? as usize;
                let dsym = dist_h.decode(&mut br)? as usize;
                if dsym >= 30 {
                    return Err("deflate: bad distance symbol".into());
                }
                let dist =
                    DIST_BASE[dsym] as usize + br.read_bits(DIST_EXTRA[dsym] as u32)? as usize;
                if dist == 0 || dist > out.len() {
                    return Err("deflate: distance beyond output".into());
                }
                if out.len() as u64 + len as u64 > max_out {
                    if !prefix {
                        return Err("deflate: output limit exceeded".into());
                    }
                    let take = (max_out - out.len() as u64) as usize;
                    for _ in 0..take {
                        let b = out[out.len() - dist];
                        out.push(b);
                    }
                    return Ok(out);
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                if prefix && out.len() as u64 >= max_out {
                    return Ok(out);
                }
            } else {
                return Err("deflate: bad literal/length symbol".into());
            }
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(data: &[u8]) {
        for lvl in [1u32, 6, 9] {
            let c = deflate_compress(data, lvl);
            let d = inflate(&c).expect("inflate failed");
            assert_eq!(d, data, "roundtrip mismatch at level {}", lvl);
        }
    }

    #[test]
    fn empty_and_small() {
        roundtrip(b"");
        roundtrip(b"a");
        roundtrip(b"ab");
        roundtrip(b"hello");
        roundtrip(b"hello hello hello hello hello");
        roundtrip(&vec![b'x'; 100000]);
    }

    #[test]
    fn text() {
        let mut s = String::new();
        for i in 0..2000 {
            s.push_str(&format!("line {}: the quick brown fox jumps over the lazy dog\n", i * 7919));
        }
        roundtrip(s.as_bytes());
    }

    #[test]
    fn large_mixed_text() {
        let mut data = Vec::new();
        let mut x = 0x12345678u32;
        for i in 0..40000u32 {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            let line = format!("fn item_{} () {{ let value_{} = {}; // comment {} \n", i, x % 977, (x >> 8) % 100000, i % 13);
            data.extend_from_slice(line.as_bytes());
        }
        for lvl in [1u32, 6, 9] {
            let c = deflate_compress(&data, lvl);
            let d = inflate(&c).expect("inflate failed");
            assert!(d == data, "large roundtrip mismatch at level {}", lvl);
        }
    }

    #[test]
    fn kraft_valid() {
        // pseudo-random weights with a wide range, force length limiting
        let mut x = 12345u64;
        let freqs: Vec<u32> = (0..286)
            .map(|i| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((x >> 33) as u32) >> (i % 20) })
            .collect();
        let lens = build_lengths(&freqs, 15, 2);
        let kraft: f64 = lens.iter().filter(|&&l| l > 0).map(|&l| 2f64.powi(-(l as i32))).sum();
        assert!((kraft - 1.0).abs() < 1e-9, "kraft = {}", kraft);
        assert!(lens.iter().all(|&l| l <= 15));
    }

    #[test]
    fn random_data() {
        let mut x = 0xDEAD_BEEFu32;
        let data: Vec<u8> = (0..70000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x & 0xFF) as u8
            })
            .collect();
        roundtrip(&data);
    }
}

