// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AUX_CH (DP2 3.4, 2.11): transaction messages (native and I2C-over-AUX requests and replies), the Manchester-II line coding down to half-bit levels (pre-charge, AUX_SYNC, body, STOP)
//! and the receive side that turns timed levels back into a burst. Times are picoseconds.

/// Nominal bit time of the AUX_CH in ps (1 Mbps: two Manchester unit intervals of 0.5 us, DP2 3.4, Table 3-5).
pub const UI_PS: u64 = 1_000_000;
/// Manchester unit interval (one half bit) limits in ps (Table 3-5 UIMAN, 0.4..0.6 us).
pub const UI_MIN_PS: u64 = 400_000;
pub const UI_MAX_PS: u64 = 600_000;

/// Which end drives a burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The DPTX (requester).
    Source,
    /// The DPRX (replier).
    Sink,
}

// ---- messages ------------------------------------------------------------------------------------------------------------

pub const COMM_NATIVE_WRITE: u8 = 0b1000;
pub const COMM_NATIVE_READ: u8 = 0b1001;
pub const REPLY_ACK: u8 = 0;
pub const REPLY_NACK: u8 = 1;
pub const REPLY_DEFER: u8 = 2;

/// A request transaction (DP2 2.11.3): the 4-bit command, the 20-bit address, the length byte (absent in an address-only request) and the data bytes of a write.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Req {
    pub comm: u8,
    pub addr: u32,
    pub len: Option<u8>,
    pub data: Vec<u8>,
}

impl Req {
    pub fn native_write(addr: u32, data: &[u8]) -> Req {
        Req { comm: COMM_NATIVE_WRITE, addr, len: Some((data.len() - 1) as u8), data: data.to_vec() }
    }

    pub fn native_read(addr: u32, n: usize) -> Req {
        Req { comm: COMM_NATIVE_READ, addr, len: Some((n - 1) as u8), data: vec![] }
    }

    /// I2C-over-AUX write of `data` to the 7-bit I2C address `a7` (`mot`: the I2C transaction continues).
    pub fn i2c_write(a7: u8, mot: bool, data: &[u8]) -> Req {
        Req { comm: u8::from(mot) << 2, addr: u32::from(a7), len: Some((data.len() - 1) as u8), data: data.to_vec() }
    }

    pub fn i2c_read(a7: u8, mot: bool, n: usize) -> Req {
        Req { comm: u8::from(mot) << 2 | 1, addr: u32::from(a7), len: Some((n - 1) as u8), data: vec![] }
    }

    /// An address-only I2C request (a START with the address, or a STOP when `mot` is false).
    pub fn i2c_addr_only(a7: u8, mot: bool, read: bool) -> Req {
        Req { comm: u8::from(mot) << 2 | u8::from(read), addr: u32::from(a7), len: None, data: vec![] }
    }

    pub fn i2c_status(a7: u8, mot: bool) -> Req {
        Req { comm: u8::from(mot) << 2 | 2, addr: u32::from(a7), len: Some(0), data: vec![] }
    }

    pub fn is_native(&self) -> bool {
        self.comm & 8 != 0
    }

    /// Native: bits 2:0 = 000 write; I2C: bits 1:0 = 00 write.
    pub fn is_write(&self) -> bool {
        if self.is_native() { self.comm & 7 == 0 } else { self.comm & 3 == 0 }
    }

    pub fn is_read(&self) -> bool {
        if self.is_native() { self.comm & 7 == 1 } else { self.comm & 3 == 1 }
    }

    pub fn is_status(&self) -> bool {
        !self.is_native() && self.comm & 3 == 2
    }

    pub fn mot(&self) -> bool {
        !self.is_native() && self.comm & 4 != 0
    }

    /// Defined command (Tables 2-171, 2-173).
    pub fn comm_defined(&self) -> bool {
        if self.is_native() { self.comm & 7 <= 1 } else { self.comm & 3 != 3 }
    }

    /// Bytes requested (read) or written (write): LEN + 1.
    pub fn count(&self) -> usize {
        self.len.map_or(0, |l| usize::from(l) + 1)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.comm << 4 | ((self.addr >> 16) & 15) as u8, (self.addr >> 8) as u8, self.addr as u8];
        if let Some(l) = self.len {
            b.push(l);
        }
        b.extend_from_slice(&self.data);
        b
    }

    /// Parse a received request body (at least the three command / address bytes).
    pub fn parse(b: &[u8]) -> Option<Req> {
        if b.len() < 3 {
            return None;
        }
        Some(Req {
            comm: b[0] >> 4,
            addr: u32::from(b[0] & 15) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]),
            len: b.get(3).copied(),
            data: if b.len() > 4 { b[4..].to_vec() } else { vec![] },
        })
    }
}

/// A reply transaction (DP2 2.11.4): the native reply field (bits 1:0 of the command), the I2C reply field (bits 3:2), the zero low nibble and the data bytes.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Rep {
    pub native: u8,
    pub i2c: u8,
    pub low: u8,
    pub data: Vec<u8>,
}

impl Rep {
    pub fn ack(data: &[u8]) -> Rep {
        Rep { data: data.to_vec(), ..Default::default() }
    }

    pub fn nack(m: Option<u8>) -> Rep {
        Rep { native: REPLY_NACK, data: m.into_iter().collect(), ..Default::default() }
    }

    pub fn defer() -> Rep {
        Rep { native: REPLY_DEFER, ..Default::default() }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![(self.i2c << 2 | self.native) << 4 | (self.low & 15)];
        b.extend_from_slice(&self.data);
        b
    }

    pub fn parse(b: &[u8]) -> Option<Rep> {
        let c = *b.first()?;
        Some(Rep { native: (c >> 4) & 3, i2c: (c >> 6) & 3, low: c & 15, data: b[1..].to_vec() })
    }
}

// ---- line coding ---------------------------------------------------------------------------------------------------------

/// The half-bit levels of a transaction: pre-charge and preamble zeros (`zeros` Manchester zeros, 26..32), the sync end (high x4, low x4), the body bits (1 = high, low; 0 = low, high),
/// the STOP (high x4, low x4).
pub fn encode_halves(body: &[u8], zeros: usize) -> Vec<bool> {
    let mut h = Vec::new();
    for _ in 0..zeros {
        h.extend([false, true]);
    }
    h.extend([true; 4]);
    h.extend([false; 4]);
    for byte in body {
        for i in (0..8).rev() {
            if byte >> i & 1 != 0 {
                h.extend([true, false]);
            } else {
                h.extend([false, true]);
            }
        }
    }
    h.extend([true; 4]);
    h.extend([false; 4]);
    h
}

/// Run-length form (level, duration ps) of half-bit levels at `half_ps` per half bit.
pub fn runs_of(h: &[bool], half_ps: u64) -> Vec<(bool, u64)> {
    let mut r: Vec<(bool, u64)> = Vec::new();
    for &l in h {
        match r.last_mut() {
            Some((lv, d)) if *lv == l => *d += half_ps,
            _ => r.push((l, half_ps)),
        }
    }
    r
}

/// A burst on the line: who drove it, when the first edge was and the release time, and the run lengths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Burst {
    pub side: Side,
    pub start: u64,
    pub end: u64,
    pub runs: Vec<(bool, u64)>,
}

impl Burst {
    /// A well-formed burst of `body` starting at `start` with 26..32 `zeros` and bit time `ui` (ps).
    pub fn new(side: Side, start: u64, body: &[u8], zeros: usize, ui: u64) -> Burst {
        let runs = runs_of(&encode_halves(body, zeros), ui / 2);
        let end = start + runs.iter().map(|r| r.1).sum::<u64>();
        Burst { side, start, end, runs }
    }
}

/// The defects of a burst the line decoder can find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    pub body: Vec<u8>,
    /// Consecutive preamble zeros before the sync end.
    pub zeros: usize,
    pub sync_end: bool,
    pub stop: bool,
    /// Number of body bits (not a multiple of 8: a rule A5 defect).
    pub bits: usize,
    /// A run (or a preamble run) whose bit time is outside 0.4..0.6 us.
    pub ui_bad: bool,
}

/// Decode a burst (DP2 3.4.1): estimate the half-bit time from the preamble, expand the runs into half bits, find the sync end, decode Manchester pairs until the first pair that is
/// not one, and check the rest is the STOP.
pub fn decode(b: &Burst) -> Decoded {
    let mut d = Decoded::default();
    // half bit estimate: the median of the first eight runs (the preamble alternates)
    let mut first: Vec<u64> = b.runs.iter().take(8).map(|r| r.1).collect();
    first.sort_unstable();
    let half = first.get(first.len() / 2).copied().unwrap_or(UI_PS / 2).max(1);
    let mut h: Vec<bool> = Vec::new();
    for (i, &(lv, dur)) in b.runs.iter().enumerate() {
        let n = ((dur + half / 2) / half).max(1);
        // the unit interval of this run: a run of n halves lasts n unit intervals
        let ui = dur / n;
        if !(crate::mutation::limu("A_ui_min", UI_MIN_PS)..=crate::mutation::limu("A_ui_max", UI_MAX_PS)).contains(&ui) && !(i == b.runs.len() - 1) {
            d.ui_bad = true;
        }
        h.extend(std::iter::repeat_n(lv, n as usize));
    }
    let mut p = 0;
    while p + 1 < h.len() && !h[p] && h[p + 1] {
        p += 2;
    }
    d.zeros = p / 2;
    if h.len() < p + 8 || !h[p..p + 4].iter().all(|&x| x) || !h[p + 4..p + 8].iter().all(|&x| !x) {
        return d;
    }
    d.sync_end = true;
    p += 8;
    let mut bits: Vec<bool> = Vec::new();
    while p + 1 < h.len() && h[p] != h[p + 1] {
        bits.push(h[p]);
        p += 2;
    }
    d.bits = bits.len();
    d.stop = h.len() == p + 8 && h[p..p + 4].iter().all(|&x| x) && h[p + 4..].iter().all(|&x| !x);
    for ch in bits.chunks_exact(8) {
        d.body.push(ch.iter().fold(0u8, |a, &x| a << 1 | u8::from(x)));
    }
    d
}

/// Sample-driven receive side: feed it the line every clock; when the line is released it returns the finished burst.
#[derive(Clone, Debug, Default)]
pub struct Rx {
    side: Option<Side>,
    start: u64,
    cur: Option<(bool, u64)>,
    runs: Vec<(bool, u64)>,
}

impl Rx {
    /// `driven`: some end drives the line, `level`: its level, `side`: who drives it (known to the observer from the output enables).
    pub fn sample(&mut self, t: u64, driven: bool, level: bool, side: Side) -> Option<Burst> {
        if driven {
            if self.side.is_none() {
                self.side = Some(side);
                self.start = t;
                self.cur = Some((level, t));
                return None;
            }
            if let Some((lv, t0)) = self.cur
                && lv != level
            {
                self.runs.push((lv, t - t0));
                self.cur = Some((level, t));
            }
            return None;
        }
        let s = self.side.take()?;
        if let Some((lv, t0)) = self.cur.take() {
            self.runs.push((lv, t - t0));
        }
        Some(Burst { side: s, start: self.start, end: t, runs: std::mem::take(&mut self.runs) })
    }

    pub fn busy(&self) -> bool {
        self.side.is_some()
    }
}

/// Transmit side: the level to drive at absolute time `t` for a burst that starts at `start`.
#[derive(Clone, Debug)]
pub struct Tx {
    pub start: u64,
    runs: Vec<(bool, u64)>,
    pub end: u64,
}

impl Tx {
    pub fn new(start: u64, body: &[u8], zeros: usize, ui: u64) -> Tx {
        let runs = runs_of(&encode_halves(body, zeros), ui / 2);
        let end = start + runs.iter().map(|r| r.1).sum::<u64>();
        Tx { start, runs, end }
    }

    /// `Some(level)` while the burst is on the line (up to but excluding `end`), `None` before and after.
    pub fn at(&self, t: u64) -> Option<bool> {
        if t < self.start || t >= self.end {
            return None;
        }
        let mut e = self.start;
        for &(lv, d) in &self.runs {
            e += d;
            if t < e {
                return Some(lv);
            }
        }
        None
    }
}
