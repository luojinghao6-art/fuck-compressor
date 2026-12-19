//! FCM-Lite: fast bucketized context-mixing codec (new codec id 5) for the "balanced" tier.
//!
//! Same bit-level architecture family as FCM (bit-history states -> StateMap -> logistic
//! mixer -> APM/SSE -> 12-bit binary arithmetic coder), but the context tables are stored as
//! 16-byte hash buckets (1 checksum byte + 15 nibble-tree states) and are much smaller, so the
//! hot working set fits in cache and each nibble does one random lookup per context instead of
//! one per bit. Seven context models: order 0/1/2/3/4/6 + word, plus a match model.
//!
//! Stream layout: [raw_len u64 LE][arithmetic-coded bitstream] (same framing as FCM).

const SQUASH_T: [i32; 33] = [
    1, 2, 3, 6, 10, 16, 27, 45, 73, 120, 194, 310, 488, 747, 1101, 1546, 2047, 2549, 2994, 3348,
    3607, 3785, 3901, 3975, 4024, 4050, 4068, 4079, 4085, 4089, 4092, 4093, 4094,
];

const fn squash(d: i32) -> i32 {
    if d > 2047 {
        return 4095;
    }
    if d < -2047 {
        return 0;
    }
    let i = ((d >> 7) + 16) as usize;
    let w = d & 127;
    (SQUASH_T[i] * (128 - w) + SQUASH_T[i + 1] * w + 64) >> 7
}

const STRETCH: [i16; 4096] = build_stretch();

const fn build_stretch() -> [i16; 4096] {
    let mut stretch = [0i16; 4096];
    let mut pi = 0i32;
    let mut x = -2047i32;
    while x <= 2047 {
        let p = squash(x);
        while pi <= p && pi < 4096 {
            stretch[pi as usize] = x as i16;
            pi += 1;
        }
        x += 1;
    }
    while pi < 4096 {
        stretch[pi as usize] = 2047;
        pi += 1;
    }
    stretch
}

#[inline(always)]
fn stretch(p: i32) -> i32 {
    let i = if p < 0 { 0 } else if p > 4095 { 4095 } else { p } as usize;
    STRETCH[i] as i32
}

const NEXT: [[u8; 2]; 256] = build_next();

const fn build_next() -> [[u8; 2]; 256] {
    let mut next = [[0u8; 2]; 256];
    let mut s = 0usize;
    while s < 256 {
        let n0 = (s & 15) as u8;
        let n1 = (s >> 4) as u8;
        let (mut a0, mut a1) = (n0, n1);
        if a1 < 15 {
            a1 += 1;
        }
        if a0 > 2 {
            a0 = (a0 >> 1) + 1;
        }
        next[s][1] = (a1 << 4) | (a0 & 15);
        let (mut b0, mut b1) = (n0, n1);
        if b0 < 15 {
            b0 += 1;
        }
        if b1 > 2 {
            b1 = (b1 >> 1) + 1;
        }
        next[s][0] = (b1 << 4) | (b0 & 15);
        s += 1;
    }
    next
}

const RATE_TABLE: [u32; 1024] = {
    let mut t = [0u32; 1024];
    let mut i = 0usize;
    while i < 1024 {
        t[i] = 65536 / (i as u32 + 2);
        i += 1;
    }
    t
};

#[inline(always)]
fn sm_update(e: &mut u32, bit: u32) {
    let p = (*e >> 10) as i64;
    let cnt = (*e & 1023) as i64;
    let target: i64 = if bit == 1 { (1 << 22) - 1 } else { 0 };
    let rate = RATE_TABLE[cnt as usize] as i64;
    let np = p + (((target - p) * rate) >> 16);
    let nc = (cnt + 1).min(1023);
    *e = ((np as u32) << 10) | (nc as u32);
}

// ---------------- models / table sizes ----------------

/// context models: o0 (direct), then 6 bucketed: o1, o2, o3, o4, o6, word
const NCTX: usize = 7;
const NINPUTS: usize = NCTX + 2; // + match + bias
const NBUCKET_CTX: usize = 6;

const ELEM: usize = 16; // 1 checksum byte + 15 nibble-tree states

const TB_ORDER1: u32 = 12;
const TB_ORDER2: u32 = 15;
const TB_ORDER3: u32 = 16;
const TB_ORDER4: u32 = 16;
const TB_ORDER6: u32 = 17;
const TB_WORD: u32 = 16;
const TB_MATCH: u32 = 19;
const APM2_BITS: u32 = 13; // 8192 contexts (vs 65536 in full FCM)

const BUCKET_BITS: [u32; NBUCKET_CTX] = [
    TB_ORDER1, TB_ORDER2, TB_ORDER3, TB_ORDER4, TB_ORDER6, TB_WORD,
];

// ---------------- Mixer ----------------

struct Mixer {
    w: Vec<i32>,
    x: [i32; NINPUTS],
    ctx: usize,
    pr: i32,
}

impl Mixer {
    fn new(nctx: usize) -> Self {
        Mixer {
            w: vec![16384; nctx * NINPUTS],
            x: [0; NINPUTS],
            ctx: 0,
            pr: 2048,
        }
    }

    #[inline(always)]
    fn predict(&mut self, ctx: usize, inputs: &[i32; NINPUTS]) -> i32 {
        self.ctx = ctx;
        self.x = *inputs;
        let base = ctx * NINPUTS;
        let mut sum: i64 = 0;
        unsafe {
            let w = self.w.get_unchecked(base..base + NINPUTS);
            for i in 0..NINPUTS {
                sum += (*w.get_unchecked(i) as i64) * (*inputs.get_unchecked(i) as i64);
            }
        }
        let dot = (sum >> 16).clamp(-2047, 2047) as i32;
        self.pr = squash(dot);
        self.pr
    }

    #[inline(always)]
    fn update(&mut self, bit: u32) {
        let err = (((bit as i32) << 12) - self.pr) * 7;
        let base = self.ctx * NINPUTS;
        unsafe {
            let x = &self.x;
            let w = self.w.get_unchecked_mut(base..base + NINPUTS);
            for i in 0..NINPUTS {
                let d = (*x.get_unchecked(i) * err) >> 16;
                let wi = w.get_unchecked_mut(i);
                *wi = (*wi + d).clamp(-(1 << 22), 1 << 22);
            }
        }
    }
}

// ---------------- APM / SSE ----------------

struct Apm {
    t: Vec<u16>,
    idx: usize,
    rate: u32,
}

impl Apm {
    fn new(n: usize) -> Self {
        let mut t = vec![0u16; n * 33];
        for i in 0..n {
            for j in 0..33 {
                t[i * 33 + j] = (squash((j as i32 - 16) * 128) * 16) as u16;
            }
        }
        Apm { t, idx: 0, rate: 7 }
    }

    #[inline(always)]
    fn pp(&mut self, pr: i32, cx: usize, rate: u32) -> i32 {
        let s = stretch(pr) + 2048;
        let w = s & 127;
        let j = (s >> 7) as usize;
        let idx = cx * 33 + j;
        self.idx = idx;
        self.rate = rate;
        let v = unsafe {
            let t0 = *self.t.get_unchecked(idx) as i32;
            let t1 = *self.t.get_unchecked(idx + 1) as i32;
            (t0 * (128 - w) + t1 * w) >> 11
        };
        v.clamp(1, 4095)
    }

    #[inline(always)]
    fn update(&mut self, bit: u32) {
        let g = if bit == 1 { (1 << 16) + (1 << self.rate) - 2 } else { 0 };
        let r = self.rate;
        let idx = self.idx;
        unsafe {
            let p = self.t.as_mut_ptr();
            let a = &mut *p.add(idx);
            *a = (*a as i32 + ((g - *a as i32) >> r)) as u16;
            let b = &mut *p.add(idx + 1);
            *b = (*b as i32 + ((g - *b as i32) >> r)) as u16;
        }
    }
}

// ---------------- arithmetic coder (same framing as fcm.rs) ----------------

struct Encoder {
    x1: u32,
    x2: u32,
    out: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Encoder { x1: 0, x2: 0xFFFF_FFFF, out: Vec::new() }
    }
    #[inline(always)]
    fn encode(&mut self, bit: u32, p: u32) {
        let p = p.clamp(1, 4095);
        let xmid = self.x1 + ((self.x2 - self.x1) >> 12) * p;
        if bit == 1 {
            self.x2 = xmid;
        } else {
            self.x1 = xmid + 1;
        }
        while (self.x1 ^ self.x2) & 0xFF00_0000 == 0 {
            self.out.push((self.x2 >> 24) as u8);
            self.x1 <<= 8;
            self.x2 = (self.x2 << 8) | 0xFF;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        for _ in 0..4 {
            self.out.push((self.x1 >> 24) as u8);
            self.x1 <<= 8;
        }
        self.out
    }
}

struct Decoder<'a> {
    x1: u32,
    x2: u32,
    x: u32,
    data: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        let mut d = Decoder { x1: 0, x2: 0xFFFF_FFFF, x: 0, data, pos: 0 };
        for _ in 0..4 {
            let Some(&b) = d.data.get(d.pos) else {
                return Err("fcm-lite: truncated stream".into());
            };
            d.pos += 1;
            d.x = (d.x << 8) | b as u32;
        }
        Ok(d)
    }
    #[inline(always)]
    fn decode(&mut self, p: u32) -> Result<u32, String> {
        let p = p.clamp(1, 4095);
        let xmid = self.x1 + ((self.x2 - self.x1) >> 12) * p;
        let bit = if self.x <= xmid {
            self.x2 = xmid;
            1u32
        } else {
            self.x1 = xmid + 1;
            0u32
        };
        while (self.x1 ^ self.x2) & 0xFF00_0000 == 0 {
            self.x1 <<= 8;
            self.x2 = (self.x2 << 8) | 0xFF;
            let Some(&b) = self.data.get(self.pos) else {
                return Err("fcm-lite: truncated stream".into());
            };
            self.x = (self.x << 8) | b as u32;
            self.pos += 1;
        }
        Ok(bit)
    }
}

// ---------------- Predictor ----------------

#[inline(always)]
fn mix_idx(base: u32, c0: u32, mask: u32) -> usize {
    let h = base.wrapping_mul(0x9E37_79B1) ^ c0.wrapping_mul(0x85EB_CA77);
    let h = h ^ (h >> 15);
    (h & mask) as usize
}

#[inline(always)]
fn bucket_hash(base: u32, c0: u32, mask: u32) -> (usize, u8) {
    let h = base.wrapping_mul(0x9E37_79B1) ^ c0.wrapping_mul(0x85EB_CA77);
    let h = h ^ (h >> 15);
    let chk = (h >> 24) as u8 | 1; // never zero on a fresh table? zero is fine too, but keep distinct
    ((h & mask) as usize, chk)
}

#[inline(always)]
fn hash_bytes(buf: &[u8], k: usize) -> u32 {
    let n = buf.len();
    let start = n.saturating_sub(k);
    let mut h: u32 = 0x811C_9DC5;
    for &b in &buf[start..] {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    h ^ (k as u32).wrapping_mul(0x9E37_79B1)
}

struct Predictor {
    t0: [u8; 256],
    tabs: [Vec<u8>; NBUCKET_CTX],
    elem_off: [usize; NBUCKET_CTX],
    sm: Vec<u32>, // (NCTX + 1) * 256
    mixer: Mixer,
    apm1: Apm,
    apm2: Apm,
    buf: Vec<u8>,
    base: [u32; NBUCKET_CTX],
    states: [u8; NCTX],
    word_hash: u32,
    // match model
    mt: Vec<u32>,
    m_active: bool,
    m_valid: bool,
    m_ptr: usize,
    m_len: u32,
    m_pred_byte: u8,
    m_idx: usize,
    m_predbit: u32,
    x: [i32; NINPUTS],
    pr: i32,
    slot: usize,
}

impl Predictor {
    fn new() -> Self {
        let mut sm = vec![0u32; (NCTX + 1) * 256];
        for m in 0..NCTX {
            for s in 0..256usize {
                let n0 = (s & 15) as u32;
                let n1 = (s >> 4) as u32;
                let p22 = ((n1 * 2 + 1) << 22) / ((n0 + n1) * 2 + 2);
                let cnt = (n0 + n1).min(63);
                sm[m * 256 + s] = (p22.clamp(1, (1 << 22) - 1) << 10) | cnt;
            }
        }
        for i in 0..64 {
            sm[NCTX * 256 + i] = (1u32 << 21) << 10;
        }
        let tabs = [
            vec![0u8; (1usize << TB_ORDER1) * ELEM],
            vec![0u8; (1usize << TB_ORDER2) * ELEM],
            vec![0u8; (1usize << TB_ORDER3) * ELEM],
            vec![0u8; (1usize << TB_ORDER4) * ELEM],
            vec![0u8; (1usize << TB_ORDER6) * ELEM],
            vec![0u8; (1usize << TB_WORD) * ELEM],
        ];
        let mut p = Predictor {
            t0: [0u8; 256],
            tabs,
            elem_off: [0; NBUCKET_CTX],
            sm,
            mixer: Mixer::new(32),
            apm1: Apm::new(256),
            apm2: Apm::new(1usize << APM2_BITS),
            buf: Vec::new(),
            base: [0; NBUCKET_CTX],
            states: [0; NCTX],
            word_hash: 0,
            mt: vec![0u32; 1usize << TB_MATCH],
            m_active: false,
            m_valid: false,
            m_ptr: 0,
            m_len: 0,
            m_pred_byte: 0,
            m_idx: 0,
            m_predbit: 0,
            x: [0; NINPUTS],
            pr: 2048,
            slot: 0,
        };
        p.update_byte_contexts();
        p
    }

    fn update_byte_contexts(&mut self) {
        let buf = &self.buf;
        let n = buf.len();
        self.base[0] = if n >= 1 { buf[n - 1] as u32 } else { 0 };
        self.base[1] = hash_bytes(buf, 2);
        self.base[2] = hash_bytes(buf, 3);
        self.base[3] = hash_bytes(buf, 4);
        self.base[4] = hash_bytes(buf, 6);
        self.base[5] = self.word_hash;
    }

    fn byte_update(&mut self, byte: u8) {
        self.buf.push(byte);
        if byte.is_ascii_alphanumeric() || byte >= 0x80 {
            let lc = if byte.is_ascii_uppercase() { byte + 32 } else { byte };
            self.word_hash = self
                .word_hash
                .wrapping_mul(0x9E37_79B1)
                .wrapping_add(lc as u32 + 1);
        } else {
            self.word_hash = 0;
        }
        self.update_byte_contexts();

        let pos = self.buf.len();
        if self.m_active {
            if self.m_pred_byte == byte {
                self.m_ptr += 1;
                if self.m_len < 65535 {
                    self.m_len += 1;
                }
            } else {
                self.m_active = false;
                self.m_len = 0;
            }
        }
        if pos >= 8 {
            let start = pos - 8;
            let mut h: u32 = 0x811C_9DC5;
            for &b in &self.buf[start..pos] {
                h = (h ^ b as u32).wrapping_mul(0x0100_0193);
            }
            let mi = (h & ((1u32 << TB_MATCH) - 1)) as usize;
            if !self.m_active {
                let entry = self.mt[mi];
                if entry > 0 {
                    let cand = (entry - 1) as usize;
                    if cand < pos {
                        let mut k = 0usize;
                        while k < 4 && k < cand && self.buf[cand - 1 - k] == self.buf[pos - 1 - k] {
                            k += 1;
                        }
                        if k >= 4 {
                            self.m_ptr = cand;
                            self.m_len = k as u32;
                            self.m_active = true;
                        }
                    }
                }
            }
            if pos < u32::MAX as usize {
                self.mt[mi] = (pos as u32) + 1;
            }
        }
        if self.m_active {
            self.m_pred_byte = if self.m_ptr < self.buf.len() {
                self.buf[self.m_ptr]
            } else {
                0
            };
        }
        self.m_valid = self.m_active;
    }

    fn byte_start(&mut self) {
        self.m_valid = self.m_active;
        if self.m_active {
            if self.m_ptr < self.buf.len() {
                self.m_pred_byte = self.buf[self.m_ptr];
            } else {
                self.m_active = false;
                self.m_valid = false;
                self.m_len = 0;
            }
        }
    }

    /// Look up the nibble bucket for every bucketed context and remember the nibble tree slot.
    #[inline(always)]
    fn nibble_start(&mut self, c0: u32, bitpos: u32) {
        let d = bitpos & 3;
        self.slot = ((1usize << d) | (c0 as usize & ((1usize << d) - 1))) - 1;
        if d == 0 {
            for i in 0..NBUCKET_CTX {
                let mask = (1u32 << BUCKET_BITS[i]) - 1;
                let (idx, chk) = bucket_hash(unsafe { *self.base.get_unchecked(i) }, c0, mask);
                let off = idx * ELEM;
                let tab = unsafe { self.tabs.get_unchecked_mut(i) };
                unsafe {
                    let ck = tab.get_unchecked_mut(off);
                    if *ck != chk {
                        *ck = chk;
                        for j in 1..ELEM {
                            *tab.get_unchecked_mut(off + j) = 0;
                        }
                    }
                }
                self.elem_off[i] = off;
            }
        }
    }

    #[inline(always)]
    fn predict(&mut self, c0: u32, bitpos: u32) -> i32 {
        self.nibble_start(c0, bitpos);
        let slot = self.slot;
        let last = if self.buf.is_empty() {
            0usize
        } else {
            unsafe { *self.buf.get_unchecked(self.buf.len() - 1) as usize }
        };
        let mut states = [0u8; NCTX];
        unsafe {
            states[0] = *self.t0.get_unchecked((c0 & 255) as usize);
            for i in 0..NBUCKET_CTX {
                let off = *self.elem_off.get_unchecked(i) + 1 + slot;
                states[1 + i] = *self.tabs.get_unchecked(i).get_unchecked(off);
            }
        }
        self.states = states;

        let mut x = [0i32; NINPUTS];
        {
            let sm = &self.sm;
            for m in 0..NCTX {
                let e = unsafe { *sm.get_unchecked(m * 256 + states[m] as usize) };
                x[m] = stretch((e >> 20) as i32);
            }
        }
        // match model
        let mut match_state = 0usize;
        if self.m_active {
            if self.m_valid {
                let pb = ((self.m_pred_byte >> (7 - bitpos)) & 1) as u32;
                self.m_predbit = pb;
                match_state = 2 + pb as usize;
                let lenb = self.m_len.min(31) as usize;
                let pidx = (lenb << 1) | pb as usize;
                self.m_idx = pidx;
                let q = (self.sm[NCTX * 256 + pidx] >> 20) as i32;
                if pb == 1 {
                    x[NCTX] = stretch(q);
                } else {
                    x[NCTX] = stretch(4096 - q);
                }
            } else {
                match_state = 1;
                x[NCTX] = 0;
            }
        } else {
            x[NCTX] = 0;
        }
        x[NINPUTS - 1] = 256; // bias
        self.x = x;
        let mix_ctx = (bitpos as usize) * 4 + match_state;
        let pr0 = self.mixer.predict(mix_ctx, &x);
        let p1 = self.apm1.pp(pr0, (c0 & 255) as usize, 7);
        let pr1 = (pr0 + 3 * p1) >> 2;
        let apm2_ctx = (((last as u32) << 5) | (c0 & 31)) as usize & ((1usize << APM2_BITS) - 1);
        let p2 = self.apm2.pp(pr1, apm2_ctx, 7);
        let pr = (pr1 + 3 * p2) >> 2;
        self.pr = pr.clamp(1, 4095);
        self.pr
    }

    #[inline(always)]
    fn update(&mut self, bit: u32, c0: u32, bitpos: u32) {
        let b = bit as usize;
        let slot = self.slot;
        {
            let sm = &mut self.sm;
            let st = self.states;
            // model 0: order-0 direct table
            let s0 = st[0] as usize;
            let e0 = unsafe { sm.get_unchecked_mut(s0) };
            sm_update(e0, bit);
            unsafe { *self.t0.get_unchecked_mut((c0 & 255) as usize) = *NEXT.get_unchecked(s0).get_unchecked(b); }
            // bucket models 1..6
            for i in 0..NBUCKET_CTX {
                let m = 1 + i;
                let s = st[m] as usize;
                let e = unsafe { sm.get_unchecked_mut(m * 256 + s) };
                sm_update(e, bit);
                let ns = NEXT[s][b];
                unsafe {
                    let off = *self.elem_off.get_unchecked(i) + 1 + slot;
                    *self.tabs.get_unchecked_mut(i).get_unchecked_mut(off) = ns;
                }
            }
            if self.m_active && self.m_valid {
                let ok = (self.m_predbit == bit) as u32;
                let e = unsafe { sm.get_unchecked_mut(NCTX * 256 + self.m_idx) };
                sm_update(e, ok);
                if bit != self.m_predbit {
                    self.m_valid = false;
                }
            }
        }
        let _ = (bitpos, slot);
        self.mixer.update(bit);
        self.apm1.update(bit);
        self.apm2.update(bit);
        let nc0 = (c0 << 1) | bit;
        if nc0 >= 256 {
            let byte = (nc0 & 255) as u8;
            self.byte_update(byte);
            self.byte_start();
        }
    }
}

pub fn compress(data: &[u8]) -> Vec<u8> {
    compress_cb(data, &mut |_| {})
}

/// Like [`compress`], reporting input bytes processed through `cb`.
pub fn compress_cb(data: &[u8], cb: &mut dyn FnMut(usize)) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + data.len() / 3 + 64);
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    if data.is_empty() {
        return out;
    }
    let mut enc = Encoder::new();
    let mut pred = Predictor::new();
    pred.buf.reserve(data.len());
    pred.byte_start();
    for (idx, &byte) in data.iter().enumerate() {
        if idx & 0x7fff == 0 {
            cb(idx);
        }
        let mut c0: u32 = 1;
        for bitpos in 0..8u32 {
            let bit = ((byte >> (7 - bitpos)) & 1) as u32;
            let p = pred.predict(c0, bitpos);
            enc.encode(bit, p as u32);
            pred.update(bit, c0, bitpos);
            c0 = (c0 << 1) | bit;
        }
    }
    cb(data.len());
    let coded = enc.finish();
    out.extend_from_slice(&coded);
    out
}

pub fn decompress(comp: &[u8], max_out: u64) -> Result<Vec<u8>, String> {
    if comp.len() < 8 {
        return Err("fcm-lite: stream too short".into());
    }
    let raw_len = u64::from_le_bytes(comp[..8].try_into().unwrap());
    if raw_len > max_out {
        return Err(format!("fcm-lite: declared size {} exceeds limit", raw_len));
    }
    let raw_len = raw_len as usize;
    if raw_len == 0 {
        return Ok(Vec::new());
    }
    let mut out: Vec<u8> = Vec::with_capacity(raw_len.min(64 << 20));
    let mut dec = Decoder::new(&comp[8..])?;
    let mut pred = Predictor::new();
    pred.buf.reserve(raw_len);
    pred.byte_start();
    while out.len() < raw_len {
        let mut c0: u32 = 1;
        for bitpos in 0..8u32 {
            let p = pred.predict(c0, bitpos);
            let bit = dec.decode(p as u32)?;
            pred.update(bit, c0, bitpos);
            c0 = (c0 << 1) | bit;
        }
        out.push((c0 & 255) as u8);
    }
    Ok(out)
}

/// Incremental FCM-Lite decoder (same contract as `fcm::PartialFcm`).
pub struct PartialFcmLite {
    pred: Option<Predictor>,
    raw_len: usize,
    data: Vec<u8>,
    pos: usize,
    x1: u32,
    x2: u32,
    x: u32,
    out: Vec<u8>,
}

impl PartialFcmLite {
    pub fn new(comp: &[u8]) -> Result<Self, String> {
        if comp.len() < 8 {
            return Err("fcm-lite: stream too short".into());
        }
        let raw_len = u64::from_le_bytes(comp[..8].try_into().unwrap()) as usize;
        let data = comp[8..].to_vec();
        let mut p = PartialFcmLite {
            pred: None,
            raw_len,
            data,
            pos: 0,
            x1: 0,
            x2: 0xFFFF_FFFF,
            x: 0,
            out: Vec::new(),
        };
        if raw_len == 0 {
            return Ok(p);
        }
        for _ in 0..4 {
            if p.pos >= p.data.len() {
                return Err("fcm-lite: truncated stream".into());
            }
            let b = p.data[p.pos];
            p.pos += 1;
            p.x = (p.x << 8) | b as u32;
        }
        let mut pred = Predictor::new();
        pred.buf.reserve(raw_len.min(1 << 20)); // header is untrusted: cap the initial reservation
        pred.byte_start();
        p.pred = Some(pred);
        Ok(p)
    }

    pub fn raw_len(&self) -> usize {
        self.raw_len
    }

    pub fn produced_len(&self) -> usize {
        self.out.len()
    }

    pub fn ensure(&mut self, target: usize) -> Result<(), String> {
        self.ensure_cb(target, &mut |_, _| true).map(|_| ())
    }

    pub fn ensure_cb(
        &mut self,
        target: usize,
        cb: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<bool, String> {
        let target = target.min(self.raw_len);
        let mut next_report = self.out.len().saturating_add(8192);
        while self.out.len() < target {
            if self.out.len() >= next_report {
                if !cb(self.out.len(), target) {
                    return Ok(false);
                }
                next_report = self.out.len().saturating_add(8192);
            }
            let mut x1 = self.x1;
            let mut x2 = self.x2;
            let mut x = self.x;
            let mut pos = self.pos;
            let mut c0: u32 = 1;
            let mut err = false;
            {
                let Some(pred) = self.pred.as_mut() else {
                    return Err("fcm-lite: decoder exhausted".into());
                };
                for bitpos in 0..8u32 {
                    let p = pred.predict(c0, bitpos).clamp(1, 4095) as u32;
                    let xmid = x1 + ((x2 - x1) >> 12) * p;
                    let bit = if x <= xmid { 1u32 } else { 0u32 };
                    if bit == 1 {
                        x2 = xmid;
                    } else {
                        x1 = xmid + 1;
                    }
                    while (x1 ^ x2) & 0xFF00_0000 == 0 {
                        x1 <<= 8;
                        x2 = (x2 << 8) | 0xFF;
                        if pos >= self.data.len() {
                            err = true;
                            break;
                        }
                        x = (x << 8) | self.data[pos] as u32;
                        pos += 1;
                    }
                    if err {
                        break;
                    }
                    pred.update(bit, c0, bitpos);
                    c0 = (c0 << 1) | bit;
                }
            }
            self.x1 = x1;
            self.x2 = x2;
            self.x = x;
            self.pos = pos;
            if err {
                return Err("fcm-lite: truncated stream".into());
            }
            self.out.push((c0 & 255) as u8);
        }
        if !cb(self.out.len(), target) {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn slice(&self, start: usize, end: usize) -> Result<&[u8], String> {
        if end > self.out.len() || start > end {
            return Err("fcm-lite: slice out of range".into());
        }
        Ok(&self.out[start..end])
    }

    pub fn into_data(self) -> Vec<u8> {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(data: &[u8]) {
        let c = compress(data);
        let d = decompress(&c, u64::MAX).unwrap();
        assert_eq!(d.len(), data.len(), "len mismatch");
        assert!(d == data, "roundtrip mismatch");
        let mut pf = PartialFcmLite::new(&c).unwrap();
        assert_eq!(pf.raw_len(), data.len());
        if data.len() > 100 {
            pf.ensure(100).unwrap();
            assert_eq!(pf.slice(0, 100).unwrap(), &data[..100]);
            pf.ensure(data.len()).unwrap();
            assert_eq!(pf.into_data(), data);
        }
    }

    #[test]
    fn empty_and_small() {
        roundtrip(b"");
        roundtrip(b"a");
        roundtrip(b"hello hello hello hello hello");
        roundtrip(b"abcabcabcabcabcabcabcabc");
    }

    #[test]
    fn text_and_binary() {
        let text: Vec<u8> = (0..40000)
            .map(|i| b"the quick brown fox jumps over the lazy dog 0123456789\n"[i % 55])
            .collect();
        roundtrip(&text);
        let mut x = 0x1234_5678u32;
        let bin: Vec<u8> = (0..20000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x & 0xFF) as u8
            })
            .collect();
        roundtrip(&bin);
    }

    #[test]
    fn partial_matches() {
        let data: Vec<u8> = (0..50000).map(|i| ((i * 31 + i / 7) % 251) as u8).collect();
        let c = compress(&data);
        let mut pf = PartialFcmLite::new(&c).unwrap();
        pf.ensure(100).unwrap();
        assert_eq!(pf.slice(0, 100).unwrap(), &data[..100]);
        pf.ensure(30000).unwrap();
        assert_eq!(pf.slice(29990, 30000).unwrap(), &data[29990..30000]);
        pf.ensure(data.len()).unwrap();
        assert_eq!(pf.into_data(), data);
    }
}
