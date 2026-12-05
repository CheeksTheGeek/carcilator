// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PAM4 link training of IEEE Std 802.3-2022 Clause 136.8.11 (50GBASE-CR / KR, 100GBASE-CR2 / KR2, 200GBASE-CR4 / KR4) and its variant of IEEE Std 802.3ck-2022 Clause 162.8.11
//! (100GBASE-CR1 / KR1, 200GBASE-CR2 / KR2, 400GBASE-CR4 / KR4; Clause 163.8.11 is "identical to that of 162.8.11"): the training frame of 16 672 PAM4 symbols (Figure 136-3: the marker of
//! 16 "3" and 16 "0" symbols, a control and a status field of 16 DME cells of 8 UI, the PRBS13 training pattern of 16 382 symbols in PAM2, PAM4 or precoded PAM4 form and two zero symbols),
//! the field structures (Tables 136-9 / 136-10, 162-9 / 162-10), the coefficient update state diagram (Figure 136-9) with UPDATE_IC / UPDATE_C, the training frame lock diagram
//! (Figure 136-8) and the PMD control state diagram (Figure 136-7) with its timers.
//!
//! `TrainChecker136` judges the frames of one direction (rules ETH-K1 .. K8), `Handshake136` the requests of one end against the status of the other (K10, K11, K13),
//! `ResponseModel` the status of a responder (K12), `FrameLock136` the lock diagram (K14), `PmdJudge` the state diagram and its timers (K15 .. K19, K22, K23), `RemoteRuns` (K20),
//! `LockDeadline` (K21) and `lock_bit` (K9).
//!
//! Symbols are 0 .. 3 (the PAM4 levels), the first transmitted first. The coefficient values are in units of 1/80 (Clause 162 / 163) or 1/40 (Clause 136) of the full swing: the units,
//! the ranges and the equalization limit of the model are **defined here** (the standard leaves them to the transmitter; the presets follow Tables 136-12 / 162-12 nominally).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy, clippy::manual_is_multiple_of)]

use crate::mutation::lim;
use crate::rules::{Log, Train136Rule as R};
use periph::{MS, Ps, US};

pub const MARKER_SYM: usize = 32;
pub const CELL_SYM: usize = 8;
pub const FIELD_SYM: usize = 128;
pub const PATTERN_SYM: usize = 16382;
/// 32 + 128 + 128 + 16 382 + 2 (136.8.11.7.1: "one full training frame (16 672 symbols)").
pub const FRAME_SYM: usize = 16672;
const SEC: Ps = 1000 * MS;

/// Clause 136 or the Clause 162 / 163 variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Cl136,
    Cl162,
}

/// Coefficient status codes (Table 136-10 bits 2:0).
pub const CS_NOT_UPD: u8 = 0;
pub const CS_UPDATED: u8 = 1;
pub const CS_AT_LIMIT: u8 = 2;
pub const CS_NOT_SUPPORTED: u8 = 3;
pub const CS_EQ_LIMIT: u8 = 4;
pub const CS_AT_LIMIT_EQ: u8 = 6;

impl Variant {
    /// The lowest coefficient index of k_list (162.8.11 b): {-3 .. +1}; 136.8.11.4.4: {-2 .. +1}).
    pub fn k_min(self) -> i8 {
        match self {
            Variant::Cl136 => -2,
            Variant::Cl162 => -3,
        }
    }
    pub fn presets(self) -> u8 {
        match self {
            Variant::Cl136 => 3,
            Variant::Cl162 => 5,
        }
    }
    /// max_wait_timer terminal count: 3 s (136.8.11.7.3), 12 s (162.8.11 e).
    pub fn max_wait(self) -> Ps {
        match self {
            Variant::Cl136 => 3 * SEC,
            Variant::Cl162 => 12 * SEC,
        }
    }
    /// The reserved bits of the control field (Tables 136-9 and 162-9).
    pub fn ctl_reserved(self) -> u16 {
        match self {
            Variant::Cl136 => 0xC000 | 0x0C00 | 0x00E0,
            Variant::Cl162 => 0xC000 | 0x0400 | 0x00E0,
        }
    }
    /// The initial condition request: 0 individual control, n the preset n; None for a reserved code.
    pub fn ic(self, ctl: u16) -> Option<u8> {
        match self {
            Variant::Cl136 => Some((ctl >> 12 & 3) as u8),
            Variant::Cl162 => match ctl >> 11 & 7 {
                0 => Some(0),
                2 => Some(1),
                4 => Some(2),
                6 => Some(3),
                1 => Some(4),
                3 => Some(5),
                _ => None,
            },
        }
    }
    pub fn ic_bits(self, ic: u8) -> u16 {
        match self {
            Variant::Cl136 => u16::from(ic & 3) << 12,
            Variant::Cl162 => {
                let code = [0u16, 2, 4, 6, 1, 3][ic as usize % 6];
                code << 11
            }
        }
    }
    /// The full swing in coefficient units (defined here).
    pub fn one(self) -> i32 {
        match self {
            Variant::Cl136 => 40,
            Variant::Cl162 => 80,
        }
    }
    /// The coefficients c(-3) .. c(1) of preset `n` (n >= 1) in units (defined here, nominal Tables 136-12 / 162-12).
    pub fn preset(self, n: u8) -> [i32; 5] {
        match (self, n) {
            (Variant::Cl136, 2) => [0, 0, -6, 30, -4],
            (Variant::Cl136, 3) => [0, 0, -10, 30, 0],
            (Variant::Cl136, _) => [0, 0, 0, 40, 0],
            (Variant::Cl162, 2) => [0, 0, 0, 40, 0],
            (Variant::Cl162, 3) => [0, 0, -6, 60, 0],
            (Variant::Cl162, 4) => [0, 4, -16, 60, 0],
            (Variant::Cl162, 5) => [-2, 6, -20, 52, 0],
            (Variant::Cl162, _) => [0, 0, 0, 80, 0],
        }
    }
    /// (min, max) of c(k) in units (defined here).
    pub fn range(self, k: i8) -> (i32, i32) {
        let f = if self == Variant::Cl136 { 2 } else { 1 };
        match k {
            -3 => (-8 / f, 8 / f),
            -2 => (-12 / f, 12 / f),
            -1 => (-24 / f, 8 / f),
            0 => (24 / f, self.one()),
            _ => (-16 / f, 16 / f),
        }
    }
}

/// The modulation and precoding mode (bits 9:8 of the control field, 11:10 of the status field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pam2 = 0,
    Pam4 = 2,
    Pam4Pre = 3,
}

impl Mode {
    pub fn from_bits(b: u16) -> Option<Mode> {
        match b & 3 {
            0 => Some(Mode::Pam2),
            2 => Some(Mode::Pam4),
            3 => Some(Mode::Pam4Pre),
            _ => None,
        }
    }
    pub fn bits(self) -> u16 {
        self as u16
    }
}

// ---------------------------------------------------------------- the training pattern (136.8.11.1.3)

/// The generator polynomials of Table 136-8 (exponents 1 .. 13 of G(x) = 1 + ...) and the default seeds (leftmost bit = S0).
const TAPS: [[usize; 4]; 4] = [[1, 2, 12, 13], [2, 3, 7, 13], [2, 4, 8, 13], [2, 5, 9, 13]];
const SEEDS: [&str; 4] = ["0000010101011", "0011101000001", "1001000101100", "0100010000010"];

/// The default seed of polynomial `p` as a number with bit i = S_i.
pub fn default_seed(p: usize) -> u16 {
    SEEDS[p].bytes().enumerate().fold(0u16, |v, (i, c)| v | u16::from(c - b'0') << i)
}

/// `n` bits of the PRBS13 generator `p` from `seed` (bit i = S_i): the new bit is the XOR of S_(e-1) over the exponents e of G(x) above 0, shifted into S0 and output (the first bit is A
/// of the first symbol, the second B).
pub fn prbs13(p: usize, seed: u16, n: usize) -> Vec<u8> {
    let mut s: Vec<u8> = (0..13).map(|i| (seed >> i & 1) as u8).collect();
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut fb = 0;
        for &e in &TAPS[p] {
            fb ^= s[e - 1];
        }
        s.insert(0, fb);
        s.pop();
        out.push(fb);
    }
    out
}

/// The 16 382 symbols of the training pattern: PAM2 maps A (0 -> 0, 1 -> 3), PAM4 Gray codes {A, B} (120.5.7.1: 00 -> 0, 01 -> 1, 11 -> 2, 10 -> 3), precoded PAM4 applies
/// P(j) = (G(j) - P(j-1)) mod 4 with P(-1) = 0 (135.5.7.2, Equation 135-1).
pub fn pattern(p: usize, seed: u16, mode: Mode) -> Vec<u8> {
    let b = prbs13(p, seed, 2 * PATTERN_SYM);
    let mut prev = 0u8;
    (0..PATTERN_SYM)
        .map(|j| {
            let (a, bb) = (b[2 * j], b[2 * j + 1]);
            let g = match (a, bb) {
                (0, 0) => 0,
                (0, 1) => 1,
                (1, 1) => 2,
                _ => 3,
            };
            match mode {
                Mode::Pam2 => 3 * a,
                Mode::Pam4 => g,
                Mode::Pam4Pre => {
                    let pr = (g + 4 - prev) % 4;
                    prev = pr;
                    pr
                }
            }
        })
        .collect()
}

// ---------------------------------------------------------------- the fields (Tables 136-9, 136-10, 162-9, 162-10)

/// The control field word.
pub fn ctl(v: Variant, ic: u8, mod_bits: u16, k: i8, req: u8) -> u16 {
    v.ic_bits(ic) | (mod_bits & 3) << 8 | ((k as u16) & 7) << 2 | u16::from(req & 3)
}

/// The status field word before the parity bit (see `with_parity`).
pub fn sts(rx_ready: bool, mod_bits: u16, lock: bool, ic_upd: bool, echo: i8, coef_sts: u8) -> u16 {
    u16::from(rx_ready) << 15 | (mod_bits & 3) << 10 | u16::from(lock) << 9 | u16::from(ic_upd) << 8 | ((echo as u16) & 7) << 3 | u16::from(coef_sts & 7)
}

/// Sets the parity bit (status bit 7) so that the 32 bits of both fields have even parity (136.8.11.3.5).
pub fn with_parity(c: u16, s: u16) -> u16 {
    let p = (c.count_ones() + (s & !0x80).count_ones()) & 1;
    (s & !0x80) | (p as u16) << 7
}

pub fn sel_k(c: u16) -> i8 {
    let v = (c >> 2 & 7) as i8;
    if v >= 4 { v - 8 } else { v }
}

pub fn sts_echo(s: u16) -> i8 {
    let v = (s >> 3 & 7) as i8;
    if v >= 4 { v - 8 } else { v }
}

/// The differential Manchester code of a field (136.8.11.1.2): from the level before the field, a transition (0 <-> 3) at the start of every cell, bit 15 first, and a mid-cell
/// transition for a one.
pub fn dme(field: u16, mut level: u8) -> (Vec<u8>, u8) {
    let mut v = Vec::with_capacity(FIELD_SYM);
    for i in (0..16).rev() {
        level = 3 - level;
        v.extend([level; CELL_SYM / 2]);
        if field >> i & 1 == 1 {
            level = 3 - level;
        }
        v.extend([level; CELL_SYM / 2]);
    }
    (v, level)
}

/// A training frame: marker, control field, status field, the 16 382 symbols of the pattern, two zeros.
pub fn frame(c: u16, s: u16, pat: &[u8]) -> Vec<u8> {
    assert_eq!(pat.len(), PATTERN_SYM);
    let mut v: Vec<u8> = (0..MARKER_SYM).map(|i| if i < 16 { 3 } else { 0 }).collect();
    let (a, l) = dme(c, 0);
    v.extend(a);
    let (b, _) = dme(s, l);
    v.extend(b);
    v.extend_from_slice(pat);
    v.extend([0, 0]);
    debug_assert_eq!(v.len(), FRAME_SYM);
    v
}

// ---------------------------------------------------------------- the frame checker (K1 .. K8)

#[derive(Clone, Debug)]
pub struct Parsed {
    pub ctl: u16,
    pub sts: u16,
    pub coding_ok: bool,
    /// the mode of the training pattern, None when it matches none
    pub pattern: Option<Mode>,
}

/// Judges the training frames of one direction. `frame` takes the 16 672 symbols of one frame (aligned at the marker).
pub struct TrainChecker136 {
    pub log: Log<R>,
    pub v: Variant,
    pats: [Vec<u8>; 3],
    pub frames: u64,
    pub parsed: Vec<Parsed>,
}

impl TrainChecker136 {
    /// `lane`: the polynomial identifier p (default: the lane number) and `seed` its seed (default: `default_seed(p)`).
    pub fn new(v: Variant, p: usize, seed: u16) -> TrainChecker136 {
        TrainChecker136 { log: Log::default(), v, pats: [pattern(p, seed, Mode::Pam2), pattern(p, seed, Mode::Pam4), pattern(p, seed, Mode::Pam4Pre)], frames: 0, parsed: Vec::new() }
    }

    pub fn frame(&mut self, t: Ps, syms: &[u8]) -> Parsed {
        assert_eq!(syms.len(), FRAME_SYM);
        let n = self.frames;
        self.frames += 1;
        if !(syms[..16].iter().all(|&s| s == 3) && syms[16..32].iter().all(|&s| s == 0)) {
            self.log.report(R::Marker, t, "the frame does not start with 16 symbols 3 followed by 16 symbols 0".into());
        }
        let mut cells = [0u16; 2];
        let mut coding_ok = true;
        let mut prev = syms[31];
        for ch in 0..2 {
            for i in 0..16 {
                let o = MARKER_SYM + ch * FIELD_SYM + i * CELL_SYM;
                let (a, b) = (syms[o], syms[o + CELL_SYM / 2]);
                let halves = syms[o..o + 4].iter().all(|&x| x == a) && syms[o + 4..o + 8].iter().all(|&x| x == b);
                if !(halves && (a == 0 || a == 3) && (b == 0 || b == 3) && a != prev) {
                    coding_ok = false;
                }
                cells[ch] |= u16::from(a != b) << (15 - i);
                prev = b;
            }
        }
        if !coding_ok {
            self.log.report(R::Dme, t, "the control or status field breaks the rules of differential Manchester encoding".into());
        }
        let (c, s) = (cells[0], cells[1]);
        if coding_ok {
            self.fields(t, c, s);
        }
        let pat = &syms[MARKER_SYM + 2 * FIELD_SYM..MARKER_SYM + 2 * FIELD_SYM + PATTERN_SYM];
        let found = (0..3).find(|&m| self.pats[m][..] == *pat);
        let pm = found.map(|m| [Mode::Pam2, Mode::Pam4, Mode::Pam4Pre][m]);
        if pm.is_none() {
            self.log.report(R::Pattern, t, "the training pattern is not the PRBS13 pattern of the polynomial and seed in PAM2, PAM4 or precoded PAM4 form".into());
        }
        if syms[FRAME_SYM - 2..] != [0, 0] {
            self.log.report(R::ZeroPad, t, "the two symbols after the training pattern are not zero".into());
        }
        let sm = if coding_ok { Mode::from_bits(s >> 10) } else { None };
        if let Some(m) = pm {
            if n == 0 && m != Mode::Pam2 {
                self.log.report(R::PatternMode, t, "the first training pattern is not PAM2".into());
            }
        }
        if let Some(prev) = self.parsed.last() {
            if let (Some(pp), true) = (prev.pattern, prev.coding_ok && coding_ok) {
                let psm = Mode::from_bits(prev.sts >> 10);
                if sm.is_some() && psm.is_some() && Some(pp) != psm && Some(pp) != sm {
                    self.log.report(R::PatternMode, t, format!("the pattern of the previous frame is {pp:?}, its status says {psm:?} and this frame's status {sm:?}"));
                }
            }
        }
        let r = Parsed { ctl: c, sts: s, coding_ok, pattern: pm };
        self.parsed.push(r.clone());
        r
    }

    fn fields(&mut self, t: Ps, c: u16, s: u16) {
        let v = self.v;
        let k = sel_k(c);
        if c & v.ctl_reserved() != 0 || v.ic(c).is_none() || Mode::from_bits(c >> 8).is_none() || k < v.k_min() || k > 1 {
            self.log.report(R::ControlField, t, format!("control field {c:04X}: a reserved bit is set or a reserved code is sent"));
        }
        let e = sts_echo(s);
        let cs = (s & 7) as u8;
        if s & 0x7040 != 0 || Mode::from_bits(s >> 10).is_none() || e < v.k_min() || e > 1 || cs == 5 || cs == 7 {
            self.log.report(R::StatusField, t, format!("status field {s:04X}: a reserved bit is set or a reserved code is sent"));
        }
        if (c.count_ones() + s.count_ones()) & 1 == 1 {
            self.log.report(R::Parity, t, format!("control {c:04X} / status {s:04X} do not have even parity"));
        }
    }
}

/// K9: the receiver frame lock bit of a transmitted status field is 0 until the transmitting node's receiver has local_tf_lock.
pub fn lock_bit(log: &mut Log<R>, t: Ps, status: u16, local_tf_lock: bool) {
    if status >> 9 & 1 == 1 && !local_tf_lock {
        log.report(R::FrameLockBit, t, "the receiver frame lock bit is 1 before local_tf_lock".into());
    }
}

// ---------------------------------------------------------------- the handshake (K10, K11, K13)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ic(bool),
    Mod(u16),
    Sel(i8),
    Req(bool),
}

struct Pend {
    kind: Kind,
    t: Ps,
    locked: bool,
}

/// The requests of one end (`ctl` per frame) against the status of the other end (`sts` of the same frame period).
pub struct Handshake136 {
    pub log: Log<R>,
    v: Variant,
    prev: Option<u16>,
    pend: Vec<Pend>,
    coef_open: Option<(i8, u8)>,
    acked: bool,
    wait_idle: Option<i8>,
    ic_open: bool,
    ic_done: bool,
    ic_wait_idle: bool,
    pub handshakes: u64,
}

impl Handshake136 {
    pub fn new(v: Variant) -> Handshake136 {
        Handshake136 { log: Log::default(), v, prev: None, pend: Vec::new(), coef_open: None, acked: false, wait_idle: None, ic_open: false, ic_done: false, ic_wait_idle: false, handshakes: 0 }
    }

    /// One frame: `c` the requester's control field, `s` the responder's status field, `t` the time of the frame's marker (the 3 to 0 transition, 136.8.11.6).
    pub fn frame(&mut self, t: Ps, c: u16, s: u16) {
        let v = self.v;
        let (ic, k, req, mb) = (v.ic(c).unwrap_or(0), sel_k(c), (c & 3) as u8, c >> 8 & 3);
        let (ic_upd, echo, cs) = (s >> 8 & 1 == 1, sts_echo(s), (s & 7) as u8);
        if let Some(p) = self.prev {
            let (pic, pk, preq, pmb) = (v.ic(p).unwrap_or(0), sel_k(p), (p & 3) as u8, p >> 8 & 3);
            // K10: the initial condition request process
            if ic != 0 && req != 0 {
                self.log.report(R::InitialCondition, t, "a preset is requested together with a coefficient request: the request bits must be hold".into());
            }
            if ic != pic {
                if ic != 0 {
                    if self.coef_open.is_some() || self.ic_wait_idle {
                        self.log.report(R::InitialCondition, t, "a new initial condition request starts before the prior request completed".into());
                    }
                    if pic != 0 && !self.ic_done {
                        self.log.report(R::InitialCondition, t, "the preset request changes before the initial condition status said updated".into());
                    }
                    self.ic_open = true;
                    self.ic_done = false;
                } else {
                    if !self.ic_done {
                        self.log.report(R::InitialCondition, t, "the preset request is dropped before the initial condition status said updated".into());
                    }
                    self.ic_open = false;
                    self.ic_wait_idle = true;
                }
            }
            // K11: the coefficient update request process (a coefficient request that accompanies a preset is a K10 matter and not tracked)
            let (req, preq) = (if ic != 0 { 0 } else { req }, if pic != 0 { 0 } else { preq });
            if req != 0 {
                if preq == 0 {
                    if self.ic_wait_idle || self.coef_open.is_some() {
                        self.log.report(R::InitialCondition, t, "a coefficient request starts before the prior request completed".into());
                    }
                    if self.wait_idle == Some(k) {
                        self.log.report(R::CoefRequest, t, format!("c({k}) is requested again before the coefficient status returned to not_updated"));
                    }
                    self.coef_open = Some((k, req));
                    self.acked = false;
                } else if self.coef_open != Some((k, req)) {
                    if k == pk {
                        self.log.report(R::CoefRequest, t, "the coefficient request changes without hold in between".into());
                    }
                    self.coef_open = Some((k, req));
                    self.acked = false;
                }
            } else if preq != 0 {
                if !self.acked {
                    self.log.report(R::CoefRequest, t, "the coefficient request ended before a status answered it".into());
                }
                self.wait_idle = self.coef_open.map(|x| x.0);
                self.coef_open = None;
            }
            // K13: new requests
            let add = |kind: Kind, pend: &mut Vec<Pend>| {
                pend.retain(|x| std::mem::discriminant(&x.kind) != std::mem::discriminant(&kind));
                pend.push(Pend { kind, t, locked: true });
            };
            if ic != pic {
                add(Kind::Ic(ic != 0), &mut self.pend);
            }
            if mb != pmb {
                add(Kind::Mod(mb), &mut self.pend);
            }
            if k != pk {
                add(Kind::Sel(k), &mut self.pend);
            }
            if (req != 0) != (preq != 0) || (req != 0 && req != preq) {
                add(Kind::Req(req != 0), &mut self.pend);
            }
        }
        // statuses
        if let Some((ck, _)) = self.coef_open {
            if cs != 0 && echo == ck {
                self.acked = true;
            }
        }
        if self.wait_idle.is_some() && cs == 0 {
            self.wait_idle = None;
        }
        if self.ic_open && ic_upd && cs == 0 {
            self.ic_done = true;
        }
        if self.ic_wait_idle && !ic_upd && cs == 0 {
            self.ic_wait_idle = false;
        }
        let limit = lim("K13.limit", 2 * MS as i64) as u64;
        let lockb = s >> 9 & 1 == 1;
        let (mut keep, mut done) = (Vec::new(), 0u64);
        for mut p in std::mem::take(&mut self.pend) {
            p.locked &= lockb;
            let acked = match p.kind {
                Kind::Ic(up) => ic_upd == up,
                Kind::Mod(m) => s >> 10 & 3 == m,
                Kind::Sel(k) => echo == k,
                Kind::Req(true) => cs != 0 && echo == k,
                Kind::Req(false) => cs == 0,
            };
            let el = t.saturating_sub(p.t);
            if acked && p.t != t {
                done += 1;
                if el >= limit && p.locked {
                    self.log.report(R::HandshakeTime, t, format!("a request was acknowledged after {el} ps, the limit is {limit} ps"));
                }
            } else if el >= limit {
                if p.locked {
                    self.log.report(R::HandshakeTime, t, format!("a request is still unacknowledged after {el} ps, the limit is {limit} ps"));
                }
            } else {
                keep.push(p);
            }
        }
        self.pend = keep;
        self.handshakes += done;
        self.prev = Some(c);
    }
}

// ---------------------------------------------------------------- the coefficient update state diagram (Figure 136-9, K12)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cs {
    OutOfSync,
    NewIndex,
    NewRequest,
    Wait,
    NewIc,
}

/// The coefficient update state diagram with UPDATE_IC / UPDATE_C (136.8.11.4.2, 136.8.11.4.4): `step` is called once per received control field.
#[derive(Clone, Debug)]
pub struct ResponseModel {
    v: Variant,
    cs: Cs,
    /// c(-3) .. c(1)
    pub c: [i32; 5],
    pub k: i8,
    pub coef_sts: u8,
    pub ic_sts: u8,
    n: u64,
    last_ic: [u64; 2],
    last_echo: [u64; 8],
    last_cs: [u64; 8],
}

const NEVER: u64 = u64::MAX;

impl ResponseModel {
    pub fn new(v: Variant) -> ResponseModel {
        let mut m = ResponseModel { v, cs: Cs::OutOfSync, c: v.preset(1), k: 0, coef_sts: 0, ic_sts: 0, n: 0, last_ic: [NEVER; 2], last_echo: [NEVER; 8], last_cs: [NEVER; 8] };
        m.emit();
        m
    }

    fn emit(&mut self) {
        self.last_ic[self.ic_sts as usize] = self.n;
        self.last_echo[(self.k as u8 & 7) as usize] = self.n;
        self.last_cs[self.coef_sts as usize] = self.n;
    }

    fn update_ic(&mut self, ic: u8) {
        if ic == 0 {
            self.ic_sts = 0;
        } else {
            self.c = self.v.preset(ic);
            self.ic_sts = 1;
        }
    }

    fn check_eq(&self, k: i8, ask: i32) -> bool {
        let mut c = self.c;
        c[(k + 3) as usize] = ask;
        c.iter().map(|x| x.abs()).sum::<i32>() > self.v.one()
    }

    /// UPDATE_C(k) (136.8.11.4.4).
    fn update_c(&mut self, req: u8) {
        let k = self.k;
        if k < self.v.k_min() || k > 1 {
            self.coef_sts = CS_NOT_SUPPORTED;
            return;
        }
        let i = (k + 3) as usize;
        let (min, max) = self.v.range(k);
        let ask = match req {
            1 => self.c[i] + 1,
            2 => self.c[i] - 1,
            3 => {
                if k == 0 {
                    self.v.one()
                } else {
                    0
                }
            }
            _ => self.c[i],
        };
        if ask > max {
            self.c[i] = max;
            self.coef_sts = if self.check_eq(k, ask) { CS_AT_LIMIT_EQ } else { CS_AT_LIMIT };
        } else if ask < min {
            self.c[i] = min;
            self.coef_sts = if self.check_eq(k, ask) { CS_AT_LIMIT_EQ } else { CS_AT_LIMIT };
        } else if self.check_eq(k, ask) {
            self.coef_sts = CS_EQ_LIMIT;
        } else {
            self.c[i] = ask;
            self.coef_sts = CS_UPDATED;
        }
    }

    /// One received control field with the receiver's local_tf_lock.
    pub fn step(&mut self, ctl_word: u16, local_tf_lock: bool) {
        self.n += 1;
        let Some(ic) = self.v.ic(ctl_word) else {
            self.emit();
            return;
        };
        let (sel, req) = (sel_k(ctl_word), (ctl_word & 3) as u8);
        for _ in 0..8 {
            match self.cs {
                Cs::OutOfSync => {
                    if local_tf_lock {
                        self.cs = Cs::NewIndex;
                        self.k = sel;
                        self.coef_sts = 0;
                        self.ic_sts = 0;
                        continue;
                    }
                    break;
                }
                Cs::NewIndex => {
                    if ic != 0 {
                        self.cs = Cs::NewIc;
                        self.update_ic(ic);
                    } else if sel != self.k {
                        self.k = sel;
                        self.coef_sts = 0;
                        self.ic_sts = 0;
                        continue;
                    } else if req != 0 {
                        self.cs = Cs::NewRequest;
                        self.update_c(req);
                    }
                    break;
                }
                Cs::NewRequest => {
                    if req == 0 || sel != self.k {
                        self.cs = Cs::Wait;
                        self.coef_sts = 0;
                        continue;
                    }
                    break;
                }
                Cs::Wait => {
                    if ic != 0 {
                        self.cs = Cs::NewIc;
                        self.update_ic(ic);
                    } else if sel != self.k {
                        self.cs = Cs::NewIndex;
                        self.k = sel;
                        self.coef_sts = 0;
                        self.ic_sts = 0;
                        continue;
                    } else if req != 0 {
                        self.cs = Cs::NewRequest;
                        self.update_c(req);
                    }
                    break;
                }
                Cs::NewIc => {
                    if ic == 0 {
                        self.cs = Cs::NewIndex;
                        self.k = sel;
                        self.coef_sts = 0;
                        self.ic_sts = 0;
                        continue;
                    }
                    break;
                }
            }
        }
        self.emit();
    }

    /// K12: the status of a frame must be one the diagram produced within the last `window` frames.
    pub fn check(&self, log: &mut Log<R>, t: Ps, status: u16, window: u64) {
        let w = lim("K12.window", window as i64) as u64;
        let fresh = |last: u64| last != NEVER && last + w >= self.n;
        let (ic, e, c) = ((status >> 8 & 1) as usize, (status >> 3 & 7) as usize, (status & 7) as usize);
        if !fresh(self.last_ic[ic]) || !fresh(self.last_echo[e]) || !fresh(self.last_cs[c]) {
            log.report(R::Response, t, format!("status {status:04X}: initial condition status {ic}, select echo {e}, coefficient status {c} are not what the coefficient update diagram produced for the requests"));
        }
    }
}

// ---------------------------------------------------------------- the training frame lock diagram (Figure 136-8, K14)

#[derive(Clone, Debug, Default)]
pub struct FrameLock136 {
    pub frame_lock: bool,
    good: u32,
    bad: u32,
}

impl FrameLock136 {
    /// One marker test; returns true when the diagram enters SLIP. `good_markers = 2` is read as at least 2 (the diagram has no exit for 3).
    pub fn marker(&mut self, valid: bool) -> bool {
        if valid {
            self.good += 1;
            self.bad = 0;
            if self.good >= lim("K14.good", 2) as u32 {
                self.frame_lock = true;
            }
            false
        } else {
            self.bad += 1;
            self.good = 0;
            if self.bad >= lim("K14.bad", 5) as u32 || !self.frame_lock {
                self.frame_lock = false;
                self.bad = 0;
                true
            } else {
                false
            }
        }
    }
    pub fn reset(&mut self) {
        *self = FrameLock136::default();
    }
}

/// Compares the local_tf_lock a PMD reports with the lock diagram (ETH-K14).
#[derive(Default)]
pub struct LockJudge {
    pub log: Log<R>,
    pub lock: FrameLock136,
}

impl LockJudge {
    pub fn marker(&mut self, t: Ps, valid: bool, dut_lock: bool) {
        self.lock.marker(valid);
        if self.lock.frame_lock != dut_lock {
            self.log.report(R::FrameLockFsm, t, format!("local_tf_lock {dut_lock} reported, the diagram says {}", self.lock.frame_lock));
        }
    }
}

// ---------------------------------------------------------------- the PMD control state diagram (Figure 136-7, K15 .. K19, K22, K23)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmdState {
    Initialize,
    SendTf,
    TrainLocal,
    TrainRemote,
    LinkReady,
    SendData,
    Timeout,
    Quiet,
    TrainingFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxMode {
    Training,
    Quiet,
    Data,
}

/// What the PMD sees in one frame period.
#[derive(Clone, Copy, Debug, Default)]
pub struct PmdIn {
    pub enable: bool,
    pub restart: bool,
    pub local_tf_lock: bool,
    pub remote_tf_lock: bool,
    pub local_trained: bool,
    pub remote_not_pam2: bool,
    pub remote_rx_ready: bool,
    pub use_quiet: bool,
    pub local_pre: bool,
    pub remote_pre: bool,
}

/// What the PMD reports in one frame period.
#[derive(Clone, Copy, Debug)]
pub struct PmdObs {
    pub state: PmdState,
    pub tx: TxMode,
    pub tx_precode: bool,
    pub rx_precode: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Cond {
    No,
    Maybe,
    Yes,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tm {
    MaxWait,
    Holdoff,
    Wait,
    Lost,
}

/// Judges the PMD control state diagram frame by frame: `tick` takes the inputs of the frame period and what the PMD reports one period later.
pub struct PmdJudge {
    pub log: Log<R>,
    v: Variant,
    cur: PmdState,
    prev_in: Option<PmdIn>,
    t_entry: Ps,
    t_train: Ps,
    nolock: Option<Ps>,
    t_last: Ps,
    pub transitions: u64,
}

fn timer(e: Ps, lo: Ps, hi: Ps) -> Cond {
    if e < lo {
        Cond::No
    } else if e < hi {
        Cond::Maybe
    } else {
        Cond::Yes
    }
}

impl PmdJudge {
    pub fn new(v: Variant) -> PmdJudge {
        PmdJudge { log: Log::default(), v, cur: PmdState::Initialize, prev_in: None, t_entry: 0, t_train: 0, nolock: None, t_last: 0, transitions: 0 }
    }

    fn rule(t: Tm) -> R {
        match t {
            Tm::MaxWait => R::MaxWait,
            Tm::Holdoff => R::Holdoff,
            Tm::Wait => R::WaitTimer,
            Tm::Lost => R::LostLock,
        }
    }

    /// The transitions out of `cur` at time `t` given the inputs `i`: (target, condition, timer).
    fn out(&self, t: Ps, i: &PmdIn) -> Vec<(PmdState, Cond, Option<Tm>)> {
        use PmdState::*;
        let mw = self.v.max_wait();
        let tol = |x: Ps, pct: Ps| (x * (100 - pct) / 100, x * (100 + pct) / 100);
        let (mw_lo, mw_hi) = tol(mw, 2);
        let (mw_lo, mw_hi) = (lim("K16.lo", mw_lo as i64) as u64, lim("K16.hi", mw_hi as i64) as u64);
        let (h_lo, h_hi) = tol(80 * MS, 2);
        let (h_lo, h_hi) = (lim("K17.lo", h_lo as i64) as u64, lim("K17.hi", h_hi as i64) as u64);
        let (w_lo, w_hi) = (lim("K18.lo", 25 * US as i64) as u64, lim("K18.hi", 125 * US as i64) as u64);
        let lost_t = lim("K19.t", 20 * MS as i64) as u64;
        let e = t.saturating_sub(self.t_entry);
        let ew = t.saturating_sub(self.t_train);
        let mwc = timer(ew, mw_lo, mw_hi);
        let not_done = match mwc {
            Cond::No => Cond::Yes,
            Cond::Maybe => Cond::Maybe,
            Cond::Yes => Cond::No,
        };
        let lost = match self.nolock {
            Some(s) if !i.local_tf_lock && t.saturating_sub(s) >= lost_t => i.use_quiet,
            _ => false,
        };
        let b = |x: bool| if x { Cond::Yes } else { Cond::No };
        let hold = timer(e, h_lo, h_hi);
        match self.cur {
            Initialize => vec![(if i.enable { SendTf } else { SendData }, Cond::Yes, None)],
            SendTf => vec![(TrainLocal, b(i.local_tf_lock && i.remote_tf_lock), None)],
            TrainLocal => vec![
                (TrainRemote, if i.local_trained && i.remote_not_pam2 { not_done } else { Cond::No }, Some(Tm::MaxWait)),
                (Timeout, mwc, Some(Tm::MaxWait)),
                (Quiet, b(lost), Some(Tm::Lost)),
            ],
            TrainRemote => vec![(LinkReady, if i.remote_rx_ready { not_done } else { Cond::No }, Some(Tm::MaxWait)), (Timeout, mwc, Some(Tm::MaxWait)), (Quiet, b(lost), Some(Tm::Lost))],
            LinkReady => vec![(SendData, timer(e, w_lo, w_hi), Some(Tm::Wait))],
            Timeout => vec![(Quiet, if i.use_quiet { hold } else { Cond::No }, Some(Tm::Holdoff)), (TrainingFailed, if i.use_quiet { Cond::No } else { hold }, Some(Tm::Holdoff))],
            Quiet => vec![(TrainingFailed, hold, Some(Tm::Holdoff))],
            SendData | TrainingFailed => vec![],
        }
    }

    /// One frame period at time `t`: `i` the PMD's inputs now, `o` what it reports now (the effect of the previous period's inputs).
    pub fn tick(&mut self, t: Ps, i: &PmdIn, o: &PmdObs) {
        use PmdState::*;
        let dut = o.state;
        if let Some(p) = self.prev_in {
            // the decision of the previous period: inputs `p` at time `self.t_last`
            let ts = self.out(self.t_last, &p);
            if p.restart {
                if dut != Initialize {
                    self.log.report(R::PmdState, t, format!("reset / mr_restart_training: the PMD is in {dut:?}, INITIALIZE required"));
                }
            } else {
                let yes = ts.iter().find(|x| x.1 == Cond::Yes);
                if dut == self.cur {
                    if let Some(y) = yes {
                        let rule = y.2.map_or(R::PmdState, Self::rule);
                        self.log.report(rule, t, format!("the PMD stays in {:?}, the diagram leaves it for {:?}", self.cur, y.0));
                    }
                } else if !ts.iter().any(|x| x.0 == dut && x.1 >= Cond::Maybe) {
                    let rule = ts.iter().find(|x| x.0 == dut).and_then(|x| x.2).map_or(R::PmdState, Self::rule);
                    self.log.report(rule, t, format!("the PMD goes from {:?} to {dut:?}, which the diagram does not allow now", self.cur));
                }
            }
        }
        if dut != self.cur {
            self.transitions += 1;
            self.t_entry = t;
            if dut == TrainLocal {
                self.t_train = t;
            }
            self.cur = dut;
        }
        if i.local_tf_lock {
            self.nolock = None;
        } else if self.nolock.is_none() {
            self.nolock = Some(t);
        }
        let want_tx = match dut {
            SendTf | TrainLocal | TrainRemote | LinkReady | Timeout => Some(TxMode::Training),
            Quiet => Some(TxMode::Quiet),
            SendData => Some(TxMode::Data),
            _ => None,
        };
        if want_tx.is_some_and(|m| m != o.tx) {
            self.log.report(R::Quiet, t, format!("the PMD transmits {:?} in {dut:?}", o.tx));
        }
        if dut == SendData && (o.tx_precode != i.local_pre || o.rx_precode != i.remote_pre) {
            self.log.report(R::Precoding, t, format!("SEND_DATA with tx precoding {} / rx precoding {}, the modes say {} / {}", o.tx_precode, o.rx_precode, i.local_pre, i.remote_pre));
        }
        self.prev_in = Some(*i);
        self.t_last = t;
    }
}

/// K20: remote_tf_lock and remote_rx_ready are not TRUE until at least three consecutive received frames have the bit asserted.
#[derive(Default)]
pub struct RemoteRuns {
    pub log: Log<R>,
    lock_run: u32,
    ready_run: u32,
}

impl RemoteRuns {
    /// One received status field and the two variables the PMD reports for that period.
    pub fn frame(&mut self, t: Ps, rx_status: u16, dut_remote_tf_lock: bool, dut_remote_rx_ready: bool) {
        self.lock_run = if rx_status >> 9 & 1 == 1 { self.lock_run + 1 } else { 0 };
        self.ready_run = if rx_status >> 15 & 1 == 1 { self.ready_run + 1 } else { 0 };
        let n = lim("K20.n", 3) as u32;
        if dut_remote_tf_lock && self.lock_run < n {
            self.log.report(R::RemoteRuns, t, format!("remote_tf_lock is TRUE after {} consecutive frames with the lock bit", self.lock_run));
        }
        if dut_remote_rx_ready && self.ready_run < n {
            self.log.report(R::RemoteRuns, t, format!("remote_rx_ready is TRUE after {} consecutive frames with the ready bit", self.ready_run));
        }
    }
}

/// K21: Clause 162 / 163: local_tf_lock within 275 ms of the start of a compliant signal.
#[derive(Default)]
pub struct LockDeadline {
    pub log: Log<R>,
    t0: Option<Ps>,
    locked: bool,
    pub lock_time: Option<Ps>,
}

impl LockDeadline {
    pub fn frame(&mut self, t: Ps, signal: bool, local_tf_lock: bool) {
        if signal && self.t0.is_none() {
            self.t0 = Some(t);
        }
        let Some(t0) = self.t0 else { return };
        if self.locked {
            return;
        }
        let limit = lim("K21.limit", 275 * MS as i64) as u64;
        if local_tf_lock {
            self.locked = true;
            self.lock_time = Some(t - t0);
            if t - t0 > limit {
                self.log.report(R::LockDeadline, t, format!("local_tf_lock after {} ps, expected within {limit} ps", t - t0));
            }
        } else if t - t0 > limit {
            self.locked = true;
            self.log.report(R::LockDeadline, t, format!("no local_tf_lock {} ps after the signal started, expected within {limit} ps", t - t0));
        }
    }
}
