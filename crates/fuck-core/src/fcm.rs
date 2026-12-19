//! FCM: self-developed bit-level context-mixing codec (v2 main codec for .fuck "size" strategy).
//!
//! Architecture (all fixed-point integer, deterministic across platforms):
//!   history buffer -> byte-boundary context hashes (order 0/1/2/3/4/6 + word + match model)
//!   -> per-bit: state lookup -> StateMap probabilities -> stretch -> logistic mixer
//!   -> 2 APM/SSE stages -> binary arithmetic coder.
//!
//! Stream layout: [raw_len u64 LE][arithmetic-coded bitstream]

const TB_ORDER2: u32 = 22;
const TB_ORDER3: u32 = 22;
const TB_ORDER4: u32 = 22;
const TB_ORDER6: u32 = 22;
const TB_WORD: u32 = 21;
const TB_ORDER8: u32 = 22;
const TB_SPARSE: u32 = 21;
const TB_MATCH: u32 = 22;

// order0, order1, order2, order3, order4, order6, word, order8, sparse1..4
const NMODELS: usize = 12;
const NINPUTS: usize = NMODELS + 2; // + match + bias

// ---------------- stretch / squash tables (integer, deterministic) ----------------

const SQUASH_T: [i32; 33] = [
    1, 2, 3, 6, 10, 16, 27, 45, 73, 120, 194, 310, 488, 747, 1101, 1546, 2047, 2549, 2994, 3348,
    3607, 3785, 3901, 3975, 4024, 4050, 4068, 4079, 4085, 4089, 4092, 4093, 4094,
];

#[inline]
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

// ---------------- bit-history state machine ----------------

const NEXT: [[u8; 2]; 256] = build_next();

const fn build_next() -> [[u8; 2]; 256] {
    let mut next = [[0u8; 2]; 256];
    let mut s = 0usize;
    while s < 256 {
        let n0 = (s & 15) as u8;
        let n1 = (s >> 4) as u8;
        // bit = 1
        let (mut a0, mut a1) = (n0, n1);
        if a1 < 15 {
            a1 += 1;
        }
        if a0 > 2 {
            a0 = (a0 >> 1) + 1;
        }
        next[s][1] = (a1 << 4) | (a0 & 15);
        // bit = 0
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

// ---------------- StateMap: state -> adaptive probability ----------------

/// floor(65536 / (cnt + 2)) for cnt in 0..=1023: avoids integer division in the hot loop.
const RATE_TABLE: [u32; 1024] = {
    let mut t = [0u32; 1024];
    let mut i = 0usize;
    while i < 1024 {
        t[i] = 65536 / (i as u32 + 2);
        i += 1;
    }
    t
};

/// StateMap entry update: adaptive probability `e = (p22 << 10) | count`.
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

    #[inline]
    fn predict(&mut self, ctx: usize, inputs: &[i32; NINPUTS]) -> i32 {
        self.ctx = ctx;
        self.x = *inputs;
        let base = ctx * NINPUTS;
        let mut sum: i64 = 0;
        for i in 0..NINPUTS {
            sum += (self.w[base + i] as i64) * (inputs[i] as i64);
        }
        let dot = (sum >> 16).clamp(-2047, 2047) as i32;
        self.pr = squash(dot);
        self.pr
    }

    #[inline]
    fn update(&mut self, bit: u32) {
        let err = (((bit as i32) << 12) - self.pr) * 7;
        let base = self.ctx * NINPUTS;
        for i in 0..NINPUTS {
            let d = (self.x[i] * err) >> 16;
            let w = &mut self.w[base + i];
            *w = (*w + d).clamp(-(1 << 22), 1 << 22);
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

    #[inline]
    fn pp(&mut self, pr: i32, cx: usize, rate: u32) -> i32 {
        let s = stretch(pr) + 2048; // 0..4095
        let w = s & 127;
        let j = (s >> 7) as usize; // 0..31
        let idx = cx * 33 + j;
        self.idx = idx;
        self.rate = rate;
        let v = ((self.t[idx] as i32) * (128 - w) + (self.t[idx + 1] as i32) * w) >> 11;
        v.clamp(1, 4095)
    }

    #[inline]
    fn update(&mut self, bit: u32) {
        let g = if bit == 1 {
            (1 << 16) + (1 << self.rate) - 2
        } else {
            0
        };
        let r = self.rate;
        let t = &mut self.t;
        let idx = self.idx;
        t[idx] = (t[idx] as i32 + ((g - t[idx] as i32) >> r)) as u16;
        t[idx + 1] = (t[idx + 1] as i32 + ((g - t[idx + 1] as i32) >> r)) as u16;
    }
}

// ---------------- arithmetic coder (12-bit probability of bit==1) ----------------

struct Encoder {
    x1: u32,
    x2: u32,
    out: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Encoder {
            x1: 0,
            x2: 0xFFFF_FFFF,
            out: Vec::new(),
        }
    }
    #[inline]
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
        let mut d = Decoder {
            x1: 0,
            x2: 0xFFFF_FFFF,
            x: 0,
            data,
            pos: 0,
        };
        for _ in 0..4 {
            let b = d
                .next_byte()
                .ok_or_else(|| "fcm: truncated stream".to_string())?;
            d.x = (d.x << 8) | b as u32;
        }
        Ok(d)
    }
    #[inline]
    fn next_byte(&mut self) -> Option<u8> {
        if self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }
    #[inline]
    fn decode(&mut self, p: u32) -> Result<u32, String> {
        let p = p.clamp(1, 4095);
        let xmid = self.x1 + ((self.x2 - self.x1) >> 12) * p;
        let bit = if self.x <= xmid { 1 } else { 0 };
        if bit == 1 {
            self.x2 = xmid;
        } else {
            self.x1 = xmid + 1;
        }
        while (self.x1 ^ self.x2) & 0xFF00_0000 == 0 {
            self.x1 <<= 8;
            self.x2 = (self.x2 << 8) | 0xFF;
            let b = self
                .next_byte()
                .ok_or_else(|| "fcm: truncated stream".to_string())?;
            self.x = (self.x << 8) | b as u32;
        }
        Ok(bit)
    }
}

// ---------------- Context model ----------------

struct Tables_ {
    t0: Vec<u8>,  // order-0: 256
    t1: Vec<u8>,  // order-1: 65536
    t2: Vec<u8>,  // order-2 hashed
    t3: Vec<u8>,  // order-3 hashed
    t4: Vec<u8>,  // order-4 hashed
    t6: Vec<u8>,  // order-6 hashed
    tw: Vec<u8>,  // word hashed
    t8: Vec<u8>,  // order-8 hashed
    ts1: Vec<u8>, // sparse (-2,-4)
    ts2: Vec<u8>, // sparse (-1,-3)
    ts3: Vec<u8>, // sparse (-1,-4)
    ts4: Vec<u8>, // sparse (-2,-3,-5)
    mt: Vec<u32>, // match hash table (stores pos+1)
}

impl Tables_ {
    fn new() -> Self {
        Tables_ {
            t0: vec![0u8; 256],
            t1: vec![0u8; 65536],
            t2: vec![0u8; 1 << TB_ORDER2],
            t3: vec![0u8; 1 << TB_ORDER3],
            t4: vec![0u8; 1 << TB_ORDER4],
            t6: vec![0u8; 1 << TB_ORDER6],
            tw: vec![0u8; 1 << TB_WORD],
            t8: vec![0u8; 1 << TB_ORDER8],
            ts1: vec![0u8; 1 << TB_SPARSE],
            ts2: vec![0u8; 1 << TB_SPARSE],
            ts3: vec![0u8; 1 << TB_SPARSE],
            ts4: vec![0u8; 1 << TB_SPARSE],
            mt: vec![0u32; 1 << TB_MATCH],
        }
    }
}

#[inline]
fn hash_bytes(buf: &[u8], k: usize) -> u32 {
    let n = buf.len();
    let start = n.saturating_sub(k);
    let mut h: u32 = 0x811C_9DC5;
    for &b in &buf[start..] {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    h ^ (k as u32).wrapping_mul(0x9E37_79B1)
}

/// Hash of bytes at fixed negative offsets relative to the end of buf (zeros if unavailable).
#[inline]
fn sparse_hash(buf: &[u8], offs: &[usize], seed: u32) -> u32 {
    let n = buf.len();
    let mut h: u32 = 0x811C_9DC5 ^ seed;
    for (k, &off) in offs.iter().enumerate() {
        let b = if n >= off { buf[n - off] } else { 0 };
        h = (h ^ (b as u32 + 1)).wrapping_mul(0x0100_0193).wrapping_add(k as u32);
    }
    h ^ (offs.len() as u32).wrapping_mul(0x9E37_79B1)
}

#[inline]
fn mix_idx(base: u32, c0: u32, mask: u32) -> usize {
    let h = base.wrapping_mul(0x9E37_79B1) ^ c0.wrapping_mul(0x85EB_CA77);
    let h = h ^ (h >> 15);
    (h & mask) as usize
}

struct Predictor {
    tb: Tables_,
    /// NMODELS + 1 (match) flat state maps, 256 entries each: (p22 << 10) | count.
    sm: Vec<u32>,
    mixer: Mixer,
    apm1: Apm,
    apm2: Apm,
    buf: Vec<u8>,
    base: [u32; NMODELS], // context hashes: o0, o1(prev byte), o2, o3, o4, o6, word
    idx: [usize; NMODELS],
    states: [u8; NMODELS],
    word_hash: u32,
    // match model
    m_active: bool,
    m_valid: bool,
    m_ptr: usize,
    m_len: u32,
    m_pred_byte: u8,
    m_idx: usize,
    m_predbit: u32,
    x: [i32; NINPUTS],
    pr: i32,
}

impl Predictor {
    fn new() -> Self {
        let mut sm = vec![0u32; (NMODELS + 1) * 256];
        for m in 0..NMODELS {
            for s in 0..256usize {
                let n0 = (s & 15) as u32;
                let n1 = (s >> 4) as u32;
                let p22 = ((n1 * 2 + 1) << 22) / ((n0 + n1) * 2 + 2);
                let cnt = (n0 + n1).min(63);
                sm[m * 256 + s] = (p22.clamp(1, (1 << 22) - 1) << 10) | cnt;
            }
        }
        // match model map: flat 0.5 probability
        for i in 0..64 {
            sm[NMODELS * 256 + i] = (1u32 << 21) << 10;
        }
        let mut p = Predictor {
            tb: Tables_::new(),
            sm,
            mixer: Mixer::new(32), // bitpos(8) * match_state(4)
            apm1: Apm::new(256),
            apm2: Apm::new(65536),
            buf: Vec::new(),
            base: [0; NMODELS],
            idx: [0; NMODELS],
            states: [0; NMODELS],
            word_hash: 0,
            m_active: false,
            m_valid: false,
            m_ptr: 0,
            m_len: 0,
            m_pred_byte: 0,
            m_idx: 0,
            m_predbit: 0,
            x: [0; NINPUTS],
            pr: 2048,
        };
        p.update_byte_contexts();
        p
    }

    fn update_byte_contexts(&mut self) {
        let buf = &self.buf;
        let n = buf.len();
        self.base[0] = 0;
        self.base[1] = if n >= 1 { buf[n - 1] as u32 } else { 0 };
        self.base[2] = hash_bytes(buf, 2);
        self.base[3] = hash_bytes(buf, 3);
        self.base[4] = hash_bytes(buf, 4);
        self.base[5] = hash_bytes(buf, 6);
        self.base[6] = self.word_hash;
        self.base[7] = hash_bytes(buf, 8);
        self.base[8] = sparse_hash(buf, &[2, 4], 0x1111_1111);
        self.base[9] = sparse_hash(buf, &[1, 3], 0x2222_2222);
        self.base[10] = sparse_hash(buf, &[1, 4], 0x3333_3333);
        self.base[11] = sparse_hash(buf, &[2, 3, 5], 0x4444_4444);
    }

    /// Called at each byte boundary with the freshly completed byte.
    fn byte_update(&mut self, byte: u8) {
        self.buf.push(byte);
        // word model hash update
        if byte.is_ascii_alphanumeric() || byte >= 0x80 {
            let lc = if byte.is_ascii_uppercase() {
                byte + 32
            } else {
                byte
            };
            self.word_hash = self
                .word_hash
                .wrapping_mul(0x9E37_79B1)
                .wrapping_add(lc as u32 + 1);
        } else {
            self.word_hash = 0;
        }
        self.update_byte_contexts();

        // match model update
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
            let mi = (h & ((1 << TB_MATCH) - 1)) as usize;
            if !self.m_active {
                let entry = self.tb.mt[mi];
                if entry > 0 {
                    let cand = (entry - 1) as usize;
                    if cand < pos {
                        // verify at least 4 bytes match backwards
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
                self.tb.mt[mi] = (pos as u32) + 1;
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
        // called when c0 == 1 at bitpos 0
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

    /// Predict probability (12-bit, P(bit==1)) for next bit given c0 and bitpos.
    #[inline(always)]
    fn predict(&mut self, c0: u32, bitpos: u32) -> i32 {
        let last = if self.buf.is_empty() {
            0usize
        } else {
            unsafe { *self.buf.get_unchecked(self.buf.len() - 1) as usize }
        };
        let idx0 = c0 as usize & 255;
        let idx1 = (last << 8) | (c0 as usize & 255);
        let idxs: [usize; NMODELS] = [
            idx0,
            idx1,
            mix_idx(self.base[2], c0, (1 << TB_ORDER2) - 1),
            mix_idx(self.base[3], c0, (1 << TB_ORDER3) - 1),
            mix_idx(self.base[4], c0, (1 << TB_ORDER4) - 1),
            mix_idx(self.base[5], c0, (1 << TB_ORDER6) - 1),
            mix_idx(self.base[6], c0, (1 << TB_WORD) - 1),
            mix_idx(self.base[7], c0, (1 << TB_ORDER8) - 1),
            mix_idx(self.base[8], c0, (1 << TB_SPARSE) - 1),
            mix_idx(self.base[9], c0, (1 << TB_SPARSE) - 1),
            mix_idx(self.base[10], c0, (1 << TB_SPARSE) - 1),
            mix_idx(self.base[11], c0, (1 << TB_SPARSE) - 1),
        ];
        self.idx = idxs;
        let states: [u8; NMODELS] = unsafe {
            let tb = &self.tb;
            [
                *tb.t0.get_unchecked(idxs[0]),
                *tb.t1.get_unchecked(idxs[1]),
                *tb.t2.get_unchecked(idxs[2]),
                *tb.t3.get_unchecked(idxs[3]),
                *tb.t4.get_unchecked(idxs[4]),
                *tb.t6.get_unchecked(idxs[5]),
                *tb.tw.get_unchecked(idxs[6]),
                *tb.t8.get_unchecked(idxs[7]),
                *tb.ts1.get_unchecked(idxs[8]),
                *tb.ts2.get_unchecked(idxs[9]),
                *tb.ts3.get_unchecked(idxs[10]),
                *tb.ts4.get_unchecked(idxs[11]),
            ]
        };
        self.states = states;

        let mut x = [0i32; NINPUTS];
        {
            let sm = &self.sm;
            for m in 0..NMODELS {
                let e = unsafe { *sm.get_unchecked(m * 256 + states[m] as usize) };
                x[m] = stretch((e >> 20) as i32);
            }
        }
        // match model
        let mut match_state = 0usize; // 0 none, 1 active but invalid, 2 predbit=0, 3 predbit=1
        if self.m_active {
            if self.m_valid {
                let pb = ((self.m_pred_byte >> (7 - bitpos)) & 1) as u32;
                self.m_predbit = pb;
                match_state = 2 + pb as usize;
                let lenb = self.m_len.min(31) as usize;
                let pidx = (lenb << 1) | pb as usize;
                self.m_idx = pidx;
                let q = (self.sm[NMODELS * 256 + pidx] >> 20) as i32; // P(bit == predbit)
                if pb == 1 {
                    x[NMODELS] = stretch(q);
                } else {
                    x[NMODELS] = stretch(4096 - q);
                }
            } else {
                match_state = 1;
                x[NMODELS] = 0;
            }
        } else {
            x[NMODELS] = 0;
        }
        x[NINPUTS - 1] = 256; // bias
        self.x = x;
        let mix_ctx = (bitpos as usize) * 4 + match_state;
        let pr0 = self.mixer.predict(mix_ctx, &x);
        let p1 = self.apm1.pp(pr0, (c0 & 255) as usize, 7);
        let pr1 = (pr0 + 3 * p1) >> 2;
        let apm2_ctx = (((last as u32) << 8) | (c0 & 255)) as usize & 0xFFFF;
        let p2 = self.apm2.pp(pr1, apm2_ctx, 7);
        let pr = (pr1 + 3 * p2) >> 2;
        self.pr = pr.clamp(1, 4095);
        self.pr
    }

    #[inline(always)]
    fn update(&mut self, bit: u32, c0: u32) {
        let b = bit as usize;
        {
            let tb = &mut self.tb;
            let sm = &mut self.sm;
            let st = self.states;
            let idx = self.idx;
            macro_rules! step {
                ($m:expr, $tab:ident) => {{
                    let s = st[$m] as usize;
                    let e = unsafe { sm.get_unchecked_mut($m * 256 + s) };
                    sm_update(e, bit);
                    let ns = NEXT[s][b];
                    unsafe { *tb.$tab.get_unchecked_mut(idx[$m]) = ns; }
                }};
            }
            step!(0, t0);
            step!(1, t1);
            step!(2, t2);
            step!(3, t3);
            step!(4, t4);
            step!(5, t6);
            step!(6, tw);
            step!(7, t8);
            step!(8, ts1);
            step!(9, ts2);
            step!(10, ts3);
            step!(11, ts4);
            // match model statemap
            if self.m_active && self.m_valid {
                let ok = (self.m_predbit == bit) as u32;
                let e = unsafe { sm.get_unchecked_mut(NMODELS * 256 + self.m_idx) };
                sm_update(e, ok);
                if bit != self.m_predbit {
                    self.m_valid = false;
                }
            }
        }
        // mixer + apm
        self.mixer.update(bit);
        self.apm1.update(bit);
        self.apm2.update(bit);
        // finished byte? (c0 is the pre-bit prefix; the new prefix is (c0<<1)|bit)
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

/// Like [`compress`], reporting progress (input bytes processed) through `cb`.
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
            pred.update(bit, c0);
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
        return Err("fcm: stream too short".into());
    }
    let raw_len = u64::from_le_bytes(comp[..8].try_into().unwrap());
    if raw_len > max_out {
        return Err(format!("fcm: declared size {} exceeds limit", raw_len));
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
            pred.update(bit, c0);
            c0 = (c0 << 1) | bit;
        }
        out.push((c0 & 255) as u8);
    }
    Ok(out)
}

/// Incremental FCM decoder: produces output bytes on demand, so callers can stop early
/// (e.g. previewing a file near the start of a large segment without decoding the whole thing).
pub struct PartialFcm {
    pred: Option<Predictor>,
    raw_len: usize,
    data: Vec<u8>,
    pos: usize,
    x1: u32,
    x2: u32,
    x: u32,
    out: Vec<u8>,
}

impl PartialFcm {
    pub fn new(comp: &[u8]) -> Result<Self, String> {
        if comp.len() < 8 {
            return Err("fcm: stream too short".into());
        }
        let raw_len = u64::from_le_bytes(comp[..8].try_into().unwrap()) as usize;
        let data = comp[8..].to_vec();
        let mut p = PartialFcm {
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
                return Err("fcm: truncated stream".into());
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

    /// Decode until at least `target` bytes have been produced (clamped to raw_len).
    pub fn ensure(&mut self, target: usize) -> Result<(), String> {
        self.ensure_cb(target, &mut |_, _| true).map(|_| ())
    }

    /// Like [`ensure`], but periodically invokes `cb(produced, target)` (about every 8 KiB).
    /// Returning `false` from `cb` cancels decoding; the bytes produced so far are kept, so a
    /// later call resumes where it stopped. Returns `Ok(false)` when cancelled.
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
                    return Err("fcm: decoder exhausted".into());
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
                    pred.update(bit, c0);
                    c0 = (c0 << 1) | bit;
                }
            }
            self.x1 = x1;
            self.x2 = x2;
            self.x = x;
            self.pos = pos;
            if err {
                return Err("fcm: truncated stream".into());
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
            return Err("fcm: slice out of range".into());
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
    }

    #[test]
    fn empty() {
        roundtrip(b"");
    }

    #[test]
    fn small() {
        roundtrip(b"a");
        roundtrip(b"hello hello hello hello hello");
        roundtrip(b"abcabcabcabcabcabcabcabc");
    }

    #[test]
    fn text() {
        let mut s = String::new();
        for i in 0..300 {
            s.push_str(&format!(
                "the quick brown fox jumps over the lazy dog {} value={}\n",
                i,
                i * 7919 % 1000
            ));
        }
        roundtrip(s.as_bytes());
    }

    #[test]
    fn partial_decoder_matches() {
        let data: Vec<u8> = b"the quick brown fox jumps over the lazy dog. ".iter().cloned().cycle().take(50000).collect();
        let c = compress(&data);
        let mut pf = PartialFcm::new(&c).unwrap();
        assert_eq!(pf.raw_len(), data.len());
        pf.ensure(100).unwrap();
        assert_eq!(pf.slice(0, 100).unwrap(), &data[..100]);
        pf.ensure(30000).unwrap();
        assert_eq!(pf.slice(29990, 30000).unwrap(), &data[29990..30000]);
        pf.ensure(data.len()).unwrap();
        assert_eq!(pf.into_data(), data);
    }

    #[test]
    fn binary() {
        let mut x = 0x1234_5678u32;
        let data: Vec<u8> = (0..4096)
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
