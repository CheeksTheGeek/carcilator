// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eARC Differential Mode Audio Channel (HDMI 2.1 section 9.5.2): the IEC 60958-1 sub-frame / frame / block layer with biphase-mark coding in time slots 4 to 31,
//! the falling-edge modulation of Figures 9-12 and 9-13, the channel status of Tables 9-23 to 9-28, the IEC 61937 error correction of Figure 9-19, the U-bit messages of
//! Table 9-29 and the checker [`DmacChecker`] of [`DmacRule`].
//!
//! Signal abstraction (defined here): the single-ended sign of (eARC+)-(eARC-) as a digital level. Each biphase-mark cell of period T starts with a rising edge; the falling
//! edge follows 0.4 T later for a 0 cell and 0.6 T later for a 1 cell (Figure 9-13 puts the data sampling point at T/2, `TeARC_BIT_DM` = 0.2 T apart). The IEC 60958
//! preambles B, M, W are those of the standard (11101000, 11100010, 11100100 as cells after a low level; the text shows only M).

use crate::earc_rules::DmacRule;
use crate::mutation::{enabled, lim};
use crate::rev::Rev;
use crate::{MS, Ps, Violation};

pub const FRAMES_PER_BLOCK: usize = 192;
/// Sub-frames per IEC 60958 block.
pub const SUBFRAMES: u32 = 384;
/// Cells in a sub-frame: 32 time slots of 2 cells.
pub const CELLS: usize = 64;
/// Cell period limits from 4.096 .. 98.304 Mbps, rounded outward (ps).
pub const T_MIN: Ps = 10_172;
pub const T_MAX: Ps = 244_141;
/// A gap without edges longer than this ends a stream (defined here).
pub const SILENCE: Ps = MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pre {
    B,
    M,
    W,
}

impl Pre {
    /// The 8 cells after a low level (most significant = first).
    pub fn cells(self) -> u8 {
        match self {
            Pre::B => 0b1110_1000,
            Pre::M => 0b1110_0010,
            Pre::W => 0b1110_0100,
        }
    }
    fn from_cells(c: u8) -> Option<(Pre, bool)> {
        for p in [Pre::B, Pre::M, Pre::W] {
            if p.cells() == c {
                return Some((p, false));
            }
            if !p.cells() == c {
                return Some((p, true));
            }
        }
        None
    }
}

/// One sub-frame: preamble, 24 audio bits, V, U, C and the parity bit (computed unless overridden).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubFrame {
    pub pre: Pre,
    pub data: u32,
    pub v: bool,
    pub u: bool,
    pub c: bool,
    pub parity: Option<bool>,
}

impl SubFrame {
    pub fn new(pre: Pre, data: u32, u: bool, c: bool) -> SubFrame {
        SubFrame { pre, data: data & 0xFF_FFFF, v: false, u, c, parity: None }
    }
    /// Slots 4 .. 31 (28 bits, LSB of the audio word first).
    pub fn slots(&self) -> [bool; 28] {
        let mut s = [false; 28];
        for (i, b) in s.iter_mut().take(24).enumerate() {
            *b = self.data >> i & 1 != 0;
        }
        s[24] = self.v;
        s[25] = self.u;
        s[26] = self.c;
        let ones = s[..27].iter().filter(|b| **b).count();
        s[27] = self.parity.unwrap_or(ones % 2 == 1);
        s
    }
}

/// The cells of sub-frames; `level` is the level of the cell before the first one (a stream starts low). Optional faults: `bmc_break` = (sub-frame, slot) whose first
/// cell repeats the previous level.
pub fn cells(sfs: &[SubFrame], level: bool, bmc_break: Option<(usize, usize)>) -> Vec<bool> {
    let mut out = Vec::new();
    let mut lv = level;
    for (n, sf) in sfs.iter().enumerate() {
        let pre = if lv { !sf.pre.cells() } else { sf.pre.cells() };
        for i in (0..8).rev() {
            out.push(pre >> i & 1 != 0);
        }
        lv = *out.last().unwrap();
        for (i, b) in sf.slots().iter().enumerate() {
            let first = if bmc_break == Some((n, i + 4)) { lv } else { !lv };
            let second = if *b { !first } else { first };
            out.push(first);
            out.push(second);
            lv = second;
        }
    }
    out
}

/// Rising / falling edge times of `cells` starting at `t0` with the (possibly varying) period `period(k)`; `fall(k, cell, period)` is the falling edge offset from the rising one.
pub fn edges(cells: &[bool], t0: Ps, mut period: impl FnMut(usize) -> Ps, mut fall: impl FnMut(usize, bool, Ps) -> Ps) -> Vec<(Ps, Ps)> {
    let mut t = t0;
    let mut v = Vec::new();
    for (k, c) in cells.iter().enumerate() {
        let p = period(k);
        v.push((t, t + fall(k, *c, p)));
        t += p;
    }
    v
}

/// Falling edge at 0.4 T for a 0 cell and 0.6 T for a 1 cell.
pub fn nominal_fall(_k: usize, c: bool, p: Ps) -> Ps {
    p * if c { 60 } else { 40 } / 100
}

// ---- channel status (Tables 9-23 .. 9-28)

pub const CS_MUTE: usize = 146;

/// Channel status of a block with the given audio type bits (0, 1, 3, 4, 5), layout bits (44..47) and MUTE.
pub fn channel_status(b0: bool, b1: bool, b3: bool, b4: bool, b5: bool, layout: [bool; 4], mute: bool) -> [bool; FRAMES_PER_BLOCK] {
    let mut c = [false; FRAMES_PER_BLOCK];
    c[0] = b0;
    c[1] = b1;
    c[3] = b3;
    c[4] = b4;
    c[5] = b5;
    c[44..48].copy_from_slice(&layout);
    c[CS_MUTE] = mute;
    c
}

/// Standard channel status: unencrypted 2-channel L-PCM, multi-channel L-PCM (`layout`), 61937 compressed layout A.
pub fn cs_lpcm2(mute: bool) -> [bool; FRAMES_PER_BLOCK] {
    channel_status(false, false, false, false, false, [false; 4], mute)
}
pub fn cs_lpcm_multi(layout: [bool; 4], mute: bool) -> [bool; FRAMES_PER_BLOCK] {
    channel_status(false, false, false, false, true, layout, mute)
}
pub fn cs_compressed(layout_b: bool, mute: bool) -> [bool; FRAMES_PER_BLOCK] {
    channel_status(false, true, false, false, false, if layout_b { [true, true, true, false] } else { [false; 4] }, mute)
}

/// The rules the channel status of one block breaks (A44, A45).
pub fn cs_check(cs: &[bool; FRAMES_PER_BLOCK]) -> Vec<DmacRule> {
    let key = [cs[0], cs[1], cs[3], cs[4], cs[5]];
    let l = [cs[44], cs[45], cs[46], cs[47]];
    let b = |v: [u8; 5]| v.map(|x| x != 0);
    let mut r = Vec::new();
    let known = [b([0, 0, 0, 0, 0]), b([0, 0, 0, 0, 1]), b([0, 0, 0, 1, 1]), b([0, 1, 0, 0, 0]), b([0, 1, 1, 0, 0]), b([0, 1, 1, 0, 1]), b([0, 1, 1, 1, 1])];
    if !known.contains(&key) {
        r.push(DmacRule::CsCombo);
        return r;
    }
    let lay = |x: [u8; 4]| x.map(|v| v != 0);
    let ok = if key == known[0] {
        l == [false; 4]
    } else if key == known[1] || key == known[5] {
        [lay([0, 0, 0, 0]), lay([1, 1, 1, 0]), lay([1, 1, 0, 1]), lay([1, 1, 0, 0])].contains(&l)
    } else if key == known[2] || key == known[6] {
        [lay([1, 0, 1, 0]), lay([1, 0, 0, 1])].contains(&l) && !cs[32] && !cs[33] && !cs[34] && !cs[35]
    } else {
        [lay([0, 0, 0, 0]), lay([1, 1, 1, 0])].contains(&l)
    };
    if !ok {
        r.push(DmacRule::CsLayout);
    }
    r
}

// ---- IEC 61937 error correction (Figure 9-19)

fn syndrome(word16: u16, v: bool, u: bool, c: bool) -> u8 {
    let b2 = u8::from(v) << 5 | u8::from(u) << 6 | u8::from(c) << 7;
    crate::bch::parity(&[word16 as u8, (word16 >> 8) as u8, b2])
}

/// The two 27-bit sub-frame payloads (slots 4 .. 30) of a frame carrying the compressed 16-bit words `w1`, `w2`, with ECC and even-bit interleaving. Returns the payloads as bit vectors.
pub fn ecc_encode(w1: u16, w2: u16, vuc: [[bool; 3]; 2]) -> [[bool; 27]; 2] {
    let mk = |w: u16, v: [bool; 3]| {
        let s = syndrome(w, v[0], v[1], v[2]);
        let mut b = [false; 27];
        for (i, x) in b.iter_mut().take(16).enumerate() {
            *x = w >> i & 1 != 0;
        }
        for i in 0..8 {
            b[16 + i] = s >> i & 1 != 0;
        }
        b[24] = v[0];
        b[25] = v[1];
        b[26] = v[2];
        b
    };
    let (mut a, mut b) = (mk(w1, vuc[0]), mk(w2, vuc[1]));
    for i in (0..27).step_by(2) {
        std::mem::swap(&mut a[i], &mut b[i]);
    }
    [a, b]
}

/// Is the ECC syndrome of both words of a received frame right? (`p` = payloads as received.)
pub fn ecc_ok(p: &[[bool; 27]; 2]) -> bool {
    let (mut a, mut b) = (p[0], p[1]);
    for i in (0..27).step_by(2) {
        std::mem::swap(&mut a[i], &mut b[i]);
    }
    [a, b].iter().all(|w| {
        let word = (0..16).fold(0u16, |x, i| x | u16::from(w[i]) << i);
        let s = (0..8).fold(0u8, |x, i| x | u8::from(w[16 + i]) << i);
        syndrome(word, w[24], w[25], w[26]) == s
    })
}

// ---- U-bit messages (Table 9-29, Figure 9-18)

/// The CRC of Figure 9-18: G(x) = 1 + x2 + x3 + x4 + x8, all stages 1, 256 input bits, CRC0 = the first stage.
pub fn ubit_crc(bits: &[bool]) -> u8 {
    let mut r = 0xFFu8;
    for b in bits {
        let fb = (r & 0x80 != 0) ^ *b;
        r <<= 1;
        if fb {
            r ^= 0x1D;
        }
    }
    r
}

/// The U-bit stream of one ACP / ISRC message: 47 information units of 8 bits.
pub fn umsg(hb: [u8; 3], pb: &[u8; 28], ch: u8, count: u8) -> Vec<bool> {
    let mut body = Vec::new();
    let push = |v: &mut Vec<bool>, x: u8, n: usize| v.extend((0..n).rev().map(|i| x >> i & 1 != 0));
    push(&mut body, ch, 8);
    for h in hb {
        push(&mut body, h, 8);
    }
    for p in pb {
        push(&mut body, *p, 8);
    }
    let crc = ubit_crc(&body);
    // data bits of IU 4 .. 47: CRC7..CRC0 then the body
    let mut data: Vec<bool> = (0..8).rev().map(|i| crc >> i & 1 != 0).collect();
    data.extend(body);
    let mut out = vec![true, true, true, false, true, true, false, false];
    out.push(true);
    push(&mut out, count, 7);
    out.push(true);
    out.extend([false; 7]);
    let mut it = data.into_iter();
    for _ in 4..=47 {
        out.push(true);
        out.push(false); // Q
        for _ in 0..6 {
            out.push(it.next().unwrap_or(false));
        }
    }
    out
}

pub const UMSG_BITS: usize = 47 * 8;

/// Judge a U-bit message of 376 bits (`None` for something that is not an ACP / ISRC message: IU 1 differs).
pub fn ucheck(bits: &[bool]) -> Option<Vec<DmacRule>> {
    if bits.len() < UMSG_BITS || bits[..8] != [true, true, true, false, true, true, false, false] {
        return None;
    }
    let mut r = Vec::new();
    let iu = |n: usize| &bits[(n - 1) * 8..n * 8];
    let val = |b: &[bool]| b.iter().fold(0u8, |x, v| x << 1 | u8::from(*v));
    let mut framing = (1..=47).any(|n| !iu(n)[0]) || val(&iu(2)[1..]) != 45 || (4..=47).any(|n| iu(n)[1]);
    let data: Vec<bool> = (4..=47).flat_map(|n| iu(n)[2..].to_vec()).collect();
    let crc = val(&data[..8]);
    let body = &data[8..];
    if val(&body[..8]) != 0 {
        framing = true; // CH must be 0
    }
    if lim("V21.ubit_count", 45) != 45 && val(&iu(2)[1..]) as i64 != lim("V21.ubit_count", 45) {
        framing = true;
    }
    if framing {
        r.push(DmacRule::UbitFraming);
    }
    if ubit_crc(body) != crc {
        r.push(DmacRule::UbitCrc);
    }
    Some(r)
}

// ---- the checker

#[derive(Clone, Debug)]
pub struct DmacChecker {
    pub violations: Vec<Violation<DmacRule>>,
    rev: Rev,
    /// Nominal cell period of the stream (None: accuracy not judged).
    pub nominal: Option<Ps>,
    t: Ps,
    level: bool,
    last_rise: Option<Ps>,
    last_t: Ps,
    fall: Option<Ps>,
    win: u8,
    ncells: u32,
    /// Cells since the previous preamble ended (None: not locked).
    n: Option<u32>,
    cur_pre: Option<Pre>,
    prev_cell: bool,
    bits: Vec<bool>,
    sf: Option<u32>,
    sum: u128,
    sum_n: u32,
    block_cs: Vec<bool>,
    prev_cs: Option<[bool; FRAMES_PER_BLOCK]>,
    mute_hist: [bool; 2],
    ubits: Vec<bool>,
    words: [[bool; 27]; 2],
    compressed: bool,
    first: bool,
    gap: Option<i64>,
    /// Counters for the end-to-end runs.
    pub subframes: u32,
    pub blocks: u32,
    pub umsgs: u32,
}

impl DmacChecker {
    pub fn new(rev: Rev) -> DmacChecker {
        DmacChecker {
            violations: Vec::new(),
            rev,
            nominal: None,
            t: 0,
            level: false,
            last_rise: None,
            last_t: 0,
            fall: None,
            win: 0,
            ncells: 0,
            n: None,
            cur_pre: None,
            prev_cell: false,
            bits: Vec::new(),
            sf: None,
            sum: 0,
            sum_n: 0,
            block_cs: Vec::new(),
            prev_cs: None,
            mute_hist: [false; 2],
            ubits: Vec::new(),
            words: [[false; 27]; 2],
            compressed: false,
            first: false,
            gap: None,
            subframes: 0,
            blocks: 0,
            umsgs: 0,
        }
    }

    pub fn rules(&self) -> Vec<DmacRule> {
        let mut v: Vec<DmacRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: DmacRule, msg: String) {
        if self.rev.applies(Rev::V21) && enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// The differential sign at `t` (call at every level change).
    pub fn eval(&mut self, t: Ps, level: bool) {
        self.t = t;
        if level == self.level {
            return;
        }
        self.level = level;
        if level {
            self.rise(t);
        } else {
            self.fall = Some(t);
        }
    }

    fn cell_of(&self, rise: Ps, period: Ps) -> bool {
        self.fall.is_some_and(|f| f > rise && (f - rise) * 2 > period)
    }

    fn duty_ok(&self, rise: Ps, period: Ps) -> bool {
        let Some(f) = self.fall else {
            return false;
        };
        let off = f.saturating_sub(rise) as i64;
        off * 100 >= lim("V21.dm_duty.min", 35) * period as i64 && off * 100 <= lim("V21.dm_duty.max", 65) * period as i64
    }

    fn rise(&mut self, t: Ps) {
        let Some(lr) = self.last_rise else {
            self.last_rise = Some(t);
            self.fall = None;
            return;
        };
        let period = t - lr;
        if period > SILENCE {
            // end of a stream: the previous cell is judged with the previous period, a new stream follows after the gap
            let prev_t = if self.last_t == 0 { period } else { self.last_t };
            let c = self.cell_of(lr, prev_t);
            self.push_cell(c);
            let gap = t as i64 - (lr as i64 + prev_t as i64);
            self.restart(gap);
            self.last_rise = Some(t);
            self.fall = None;
            return;
        }
        if (period as i64) < lim("V21.dm_cell.min", T_MIN as i64) || period as i64 > lim("V21.dm_cell.max", T_MAX as i64) {
            self.flag(DmacRule::DmRate, format!("cell period {period} ps"));
        }
        if !self.duty_ok(lr, period) {
            self.flag(DmacRule::DmDuty, format!("falling edge at {:?} of a {period} ps cell", self.fall.map(|f| f.saturating_sub(lr))));
        }
        let c = self.cell_of(lr, period);
        self.sum += period as u128;
        self.sum_n += 1;
        if self.sum_n as usize == CELLS {
            if let Some(tn) = self.nominal {
                let dev = (self.sum as i128 - CELLS as i128 * tn as i128).abs();
                if dev * lim("V21.dm_ppm_div", 1000) as i128 > CELLS as i128 * tn as i128 {
                    self.flag(DmacRule::DmAccuracy, format!("{CELLS} cells took {} ps, nominal {}", self.sum, CELLS as u64 * tn));
                }
            }
            self.sum = 0;
            self.sum_n = 0;
        }
        self.last_t = period;
        self.last_rise = Some(t);
        self.fall = None;
        self.push_cell(c);
    }

    /// A new stream starts after `gap` ps without edges.
    fn restart(&mut self, gap: i64) {
        self.n = None;
        self.sf = None;
        self.win = 0;
        self.ncells = 0;
        self.sum = 0;
        self.sum_n = 0;
        self.block_cs.clear();
        self.ubits.clear();
        self.last_t = 0;
        self.gap = Some(gap);
    }

    fn expected(k: u32) -> Pre {
        if k == 0 {
            Pre::B
        } else if k % 2 == 1 {
            Pre::W
        } else {
            Pre::M
        }
    }

    fn start_subframe(&mut self, p: Pre) {
        let k = match self.sf {
            None => (p == Pre::B).then_some(0),
            Some(k) => {
                let nk = (k + 1) % SUBFRAMES;
                if Self::expected(nk) != p {
                    self.flag(DmacRule::DmPreamble, format!("preamble {p:?} at sub-frame {nk}, expected {:?}", Self::expected(nk)));
                    (p == Pre::B).then_some(0).or(Some(nk))
                } else {
                    Some(nk)
                }
            }
        };
        self.sf = k;
        self.cur_pre = Some(p);
        self.bits.clear();
        self.n = Some(0);
        self.prev_cell = self.win & 1 != 0;
    }

    fn data_cell(&mut self, i: u32, c: bool) {
        if i.is_multiple_of(2) {
            if c == self.prev_cell {
                self.flag(DmacRule::DmBmc, format!("no level change at the start of slot {}", 4 + i / 2));
            }
            self.first = c;
        } else {
            self.bits.push(c != self.first);
        }
        self.prev_cell = c;
    }

    fn push_cell(&mut self, c: bool) {
        self.win = self.win << 1 | u8::from(c);
        self.ncells += 1;
        match self.n {
            None => {
                if self.ncells >= 8
                    && let Some((p, _)) = Pre::from_cells(self.win)
                {
                    self.start_subframe(p);
                }
            }
            Some(n) => {
                let n2 = n + 1;
                self.n = Some(n2);
                if n2 <= 56 {
                    self.data_cell(n2 - 1, c);
                }
                if n2 == 56 {
                    self.finish_subframe();
                } else if n2 as usize == CELLS {
                    if let Some((p, _)) = Pre::from_cells(self.win) {
                        self.start_subframe(p);
                    } else {
                        self.flag(DmacRule::DmPreamble, "no preamble where a sub-frame starts".into());
                        self.n = None;
                    }
                }
            }
        }
    }

    fn finish_subframe(&mut self) {
        let Some(k) = self.sf else {
            return;
        };
        if self.bits.len() != 28 {
            return;
        }
        if self.bits.iter().filter(|b| **b).count() % 2 != 0 {
            self.flag(DmacRule::DmParity, format!("sub-frame {k}: odd number of ones in slots 4 .. 31"));
        }
        self.subframes += 1;
        let mut w = [false; 27];
        w.copy_from_slice(&self.bits[..27]);
        if k % 2 == 0 {
            self.block_cs.push(self.bits[26]);
            self.ubits.push(self.bits[25]);
            self.words[0] = w;
        } else {
            self.words[1] = w;
            if self.compressed && !ecc_ok(&self.words) {
                self.flag(DmacRule::EccSyndrome, format!("frame {}: ECC syndrome", k / 2));
            }
        }
        if self.block_cs.len() >= 6 {
            let b = &self.block_cs;
            let key = [b[0], b[1], b[3], b[4], b[5]];
            self.compressed = key == [false, true, false, false, false] || key == [false, true, true, false, false];
        }
        if k == SUBFRAMES - 1 {
            self.block_done();
        }
    }

    fn block_done(&mut self) {
        self.blocks += 1;
        if self.block_cs.len() != FRAMES_PER_BLOCK {
            // a sub-frame was lost inside the block (no preamble, DmPreamble has been reported, the sub-frame count is out of step): the channel status of this block is incomplete and
            // is not judged; the block before it is no reference for the next one. (This used to panic in `copy_from_slice`: found by the source mutation of `DmPreamble`.)
            self.block_cs.clear();
            self.prev_cs = None;
            return;
        }
        let mut cs = [false; FRAMES_PER_BLOCK];
        cs.copy_from_slice(&self.block_cs);
        self.block_cs.clear();
        for r in cs_check(&cs) {
            self.flag(r, "channel status".into());
        }
        if let Some(prev) = self.prev_cs {
            let changed = (0..FRAMES_PER_BLOCK).any(|i| i != CS_MUTE && prev[i] != cs[i]);
            if changed {
                let gap = self.gap.unwrap_or(0);
                if !(self.mute_hist[0] && self.mute_hist[1]) {
                    self.flag(DmacRule::MuteLead, "the audio format changes without MUTE set for two blocks".into());
                }
                if gap < lim("V21.format_gap.min", 100 * MS as i64) {
                    self.flag(DmacRule::FormatGap, format!("new audio format after a gap of {gap} ps"));
                }
            }
        }
        self.gap = None;
        self.mute_hist = [self.mute_hist[1], cs[CS_MUTE]];
        self.prev_cs = Some(cs);
        // U-bit messages
        let pat = [true, true, true, false, true, true, false, false];
        let mut i = 0;
        let mut found = Vec::new();
        while i + UMSG_BITS <= self.ubits.len() {
            if self.ubits[i..i + 8] == pat {
                found.push(self.ubits[i..i + UMSG_BITS].to_vec());
                i += UMSG_BITS;
            } else {
                i += 1;
            }
        }
        self.ubits.drain(..i);
        for m in found {
            self.umsgs += 1;
            for r in ucheck(&m).unwrap_or_default() {
                self.flag(r, "U-bit message".into());
            }
        }
    }
}

/// The sub-frames of one block: frame `f` carries `data(f, channel)` (24 bit words), U bits `u[f]` in sub-frame 1 and `cs[f]` as C bit of both sub-frames.
pub fn block(cs: &[bool; FRAMES_PER_BLOCK], mut data: impl FnMut(usize, usize) -> u32, u: &[bool]) -> Vec<SubFrame> {
    let mut v = Vec::new();
    for (f, cf) in cs.iter().enumerate() {
        let uf = u.get(f).copied().unwrap_or(false);
        v.push(SubFrame::new(if f == 0 { Pre::B } else { Pre::M }, data(f, 0), uf, *cf));
        v.push(SubFrame::new(Pre::W, data(f, 1), false, *cf));
    }
    v
}

/// A block of IEC 61937 audio (compressed layout A): words are ECC coded and interleaved (Figure 9-19).
pub fn block_61937(cs: &[bool; FRAMES_PER_BLOCK], mut word: impl FnMut(usize, usize) -> u16, ecc_fault: Option<usize>) -> Vec<SubFrame> {
    let mut v = Vec::new();
    for (f, cf) in cs.iter().enumerate() {
        let mut p = ecc_encode(word(f, 0), word(f, 1), [[false, false, *cf], [false, false, *cf]]);
        if ecc_fault == Some(f) {
            p[0][17] = !p[0][17];
        }
        for (ch, w) in p.iter().enumerate() {
            let data = (0..24).fold(0u32, |x, i| x | u32::from(w[i]) << i);
            let mut sf = SubFrame::new(if ch == 1 { Pre::W } else if f == 0 { Pre::B } else { Pre::M }, data, w[25], w[26]);
            sf.v = w[24];
            v.push(sf);
        }
    }
    v
}
