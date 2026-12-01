// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Helpers of the loopback tests: the reference engine written from the stage equations of Figure 68, a pin-level loopback session (DWORD modes in
//! power-down), the IEEE 1500 port driver and the AWORD session.
use super::*;
use hbm3::loopback::{Func, aword_input, dword_input, dword_signals};
use hbm3::port1500::op;
use hbm3::{Bits, Rule};

// ------------------------------------------------------------------------------------------------ the reference engine (Figure 68)
/// One clock of the n-stage Galois register of Figure 68 written as stage equations: stage i takes stage i-1 (stage 0 takes the MSB) and, where the
/// polynomial has the term X^i, the XOR with the MSB; In_i joins in the MISR function and replaces the stage in the Register function.
pub fn ref_step(s: &[bool], terms: &[usize], f: Func, input: &[bool]) -> Vec<bool> {
    let n = s.len();
    let msb = s[n - 1];
    (0..n)
        .map(|i| {
            let shifted = if i == 0 { msb } else { s[i - 1] ^ (terms.contains(&i) && msb) };
            match f {
                Func::Lfsr => shifted,
                Func::Misr => shifted ^ input[i],
                Func::Register => input[i],
            }
        })
        .collect()
}
pub fn to_bits(v: u64, n: usize) -> Vec<bool> {
    (0..n).map(|i| v >> i & 1 == 1).collect()
}
pub fn from_bits(b: &[bool]) -> u64 {
    b.iter().enumerate().fold(0, |a, (i, x)| a | (*x as u64) << i)
}
pub const DW_TERMS: [usize; 3] = [38, 21, 19];
pub const AW_TERMS: [usize; 3] = [6, 5, 1];

// ------------------------------------------------------------------------------------------------ a loopback session at the pins
pub const GAP: u64 = 96;
pub const ALL: u16 = 0x1f00;

/// MR7 value: loopback enable, control code, read mux.
pub fn mr7(ctl: u8, mux: bool) -> u8 {
    1 | (mux as u8) << 1 | ctl << 3
}

pub struct S {
    pub b: Bench,
    pub p: u64,
    pub h: u64,
    pub reads: Vec<(usize, u64)>,
}

impl S {
    /// MRS MR7 with the loopback enabled in normal operation, then PDE; commands follow after tCPDED.
    pub fn new(first: u8, dbi: bool) -> S {
        let mut b = Bench::new(cfg_default());
        b.mr.mr0 = if dbi { 0b0000_0111 } else { 0b0000_0100 };
        let mut b = b.ready();
        let h = b.cur;
        b.mrs(h, 7, first);
        let p = h + pick(lim(&b, Rule::tMRSPDE).max(lim(&b, Rule::tMOD)) + 2, false, 0);
        b.pde(p);
        let h = p + pick(lim(&b, Rule::tCPDED) + 2, false, 0);
        S { b, p, h, reads: vec![] }
    }
    pub fn wr(&mut self, pc: usize, w: &WData) {
        self.b.wr(self.h, bank(pc as u8, 0, 0), 0, false);
        self.b.write_data(pc, self.h, w);
        self.h += GAP;
    }
    pub fn rd(&mut self, pc: usize) {
        self.b.rd(self.h, bank(pc as u8, 0, 0), 0, false);
        let a = self.b.read_strobe(pc, self.h, 0, false);
        self.reads.push((pc, a));
        self.h += GAP;
    }
    pub fn mrs(&mut self, op: u8) {
        self.b.mrs(self.h, 7, op);
        self.h += GAP;
    }
    /// Leave power-down and run everything; returns the read data per read.
    pub fn finish(&mut self) -> Vec<[ReadUi; 8]> {
        let e = self.h + 8;
        pd_hold(&mut self.b, self.p, e);
        fin(&mut self.b, e + 80);
        self.reads.iter().map(|&(pc, a)| std::array::from_fn(|k| self.b.read_ui(pc, a, k))).collect()
    }
}

pub fn wdata(seed: u32) -> WData {
    let mut w = WData::pattern(seed);
    for k in 0..8 {
        w.ecc[k] = (seed.rotate_left(k as u32) & 3) as u8;
    }
    w.sev = Some(std::array::from_fn(|k| (seed.rotate_right(k as u32 + 3) & 3) as u8));
    w
}

/// The ten signals of byte `byte` for UIs 4g..4g+3 of a write (DBI = 0: WDBI is off).
pub fn group_signals(w: &WData, g: usize, byte: usize) -> [u8; 10] {
    let mut s = [0u8; 10];
    for q in 0..4 {
        let k = 4 * g + q;
        for dq in 0..8 {
            s[8 - dq] |= ((w.dq[k] >> (8 * byte + dq) & 1) as u8) << q;
        }
        let e = if byte < 2 { w.ecc[k] >> byte & 1 } else { w.sev.unwrap()[k] >> (byte - 2) & 1 };
        s[9] |= e << q;
    }
    s
}

/// The ten signals of byte `byte` seen on the pins of a read, per UI group (UI 0-3, UI 4-7).
pub fn read_signals(r: &[ReadUi; 8], byte: usize) -> [[u8; 10]; 2] {
    let mut s = [[0u8; 10]; 2];
    for (k, u) in r.iter().enumerate() {
        let (g, q) = (k / 4, k % 4);
        s[g][0] |= (u.dbi >> byte & 1) << q;
        for dq in 0..8 {
            s[g][8 - dq] |= ((u.dq >> (8 * byte + dq) & 1) as u8) << q;
        }
        let e = if byte < 2 { u.ecc >> byte & 1 } else { u.sev >> (byte - 2) & 1 };
        s[g][9] |= e << q;
    }
    s
}

/// The reference register of a byte after the writes `ws` in `f` mode, from the preset or `seed`.
pub fn ref_reg(ws: &[&WData], byte: usize, f: Func, seed: u64) -> u64 {
    let mut s = to_bits(seed, 40);
    for w in ws {
        for g in 0..2 {
            let input = to_bits(dword_input(&group_signals(w, g, byte)), 40);
            s = ref_step(&s, &DW_TERMS, f, &input);
        }
    }
    from_bits(&s)
}

/// The signals a register shows on four UI.
pub fn show(reg: u64) -> [u8; 10] {
    dword_signals(reg)
}

// ------------------------------------------------------------------------------------------------ IEEE 1500
/// Port driver on a bench: 40 ns WRCK cycles from `t`.
pub struct Port {
    pub t: u64,
    /// Only schedule the pin events (no evaluation, WSO reads false): for ports run next to a bench that has not generated its commands yet.
    pub quiet: bool,
}

impl Port {
    pub fn cyc(&mut self, b: &mut Bench, sel: bool, cap: bool, sh: bool, upd: bool, wsi: bool) -> bool {
        let r = self.t;
        self.t += 40_000;
        b.at(r - 1000, move |p| {
            p.select_wir = Bits::bit(sel);
            p.capture_wr = Bits::bit(cap);
            p.shift_wr = Bits::bit(sh);
            p.wsi = Bits::bit(wsi);
        });
        b.at(r, |p| p.wrck = Bits::bit(true));
        b.at(r + 19_000, move |p| p.update_wr = Bits::bit(upd));
        b.at(r + 20_000, |p| p.wrck = Bits::bit(false));
        b.at(r + 21_000, |p| p.update_wr = Bits::bit(false));
        if self.quiet {
            return false;
        }
        b.eval_at(r + 21_500);
        b.out_at(r + 21_500).wso.val & 1 == 1
    }
    pub fn wir(&mut self, b: &mut Bench, v: u16) {
        for i in 0..13 {
            self.cyc(b, true, false, true, false, v >> i & 1 == 1);
        }
        self.cyc(b, true, false, false, true, false);
    }
    pub fn wdr(&mut self, b: &mut Bench, len: usize, wv: &[bool], cap: bool, upd: bool) -> Vec<bool> {
        let mut rv = vec![false; len];
        if cap {
            rv[0] = self.cyc(b, false, true, false, false, false);
        }
        #[allow(clippy::needless_range_loop)]
        for k in 1..=len {
            let o = self.cyc(b, false, false, true, false, wv.get(k - 1).copied().unwrap_or(false));
            if cap && k < len {
                rv[k] = o;
            }
        }
        if upd {
            self.cyc(b, false, false, false, true, false);
        }
        rv
    }
}

pub fn port_start(b: &mut Bench) -> Port {
    b.at(0, |p| p.wrst_n = Bits::known(0));
    let t = b.now + 2_000_000;
    b.at(t, |p| p.wrst_n = Bits::known(1));
    Port { t: t + 1_000_000, quiet: false }
}

// ------------------------------------------------------------------------------------------------ the AWORD modes
/// One CK edge of AWORD data: R[9:0], C[7:0], ARFU.
pub type Beat = (u16, u16, bool);

/// The signals in register order (Table 117): R1 R2 R3 R0 R4..R9, ARFU, C7..C0.
pub fn aw_sig(b: Beat) -> [bool; 19] {
    let r = |i: usize| b.0 >> i & 1 == 1;
    let c = |i: usize| b.1 >> i & 1 == 1;
    [r(1), r(2), r(3), r(0), r(4), r(5), r(6), r(7), r(8), r(9), b.2, c(7), c(6), c(5), c(4), c(3), c(2), c(1), c(0)]
}

/// The beats whose rise / fall samples carry a 38-bit register state (the host side LFSR sequence generator).
pub fn beats_of(state: u64) -> (Beat, Beat) {
    let bit = |p: usize| state >> p & 1 == 1;
    let mk = |fall: usize| -> Beat {
        let s: [bool; 19] = std::array::from_fn(|j| bit(37 - 2 * j - fall));
        let rr = |i: usize, j: usize| (s[j] as u16) << i;
        let r = rr(1, 0) | rr(2, 1) | rr(3, 2) | rr(0, 3) | rr(4, 4) | rr(5, 5) | rr(6, 6) | rr(7, 7) | rr(8, 8) | rr(9, 9);
        let c = (0..8).map(|i| (s[11 + i] as u16) << (7 - i)).sum::<u16>();
        (r, c, s[10])
    };
    (mk(0), mk(1))
}

pub struct Aw {
    pub b: Bench,
    pub port: Port,
    pub hs: u64,
}

pub fn rnop_rows(b: &mut Bench, p: u64, lo: u64, hi: u64) {
    for hc in lo..hi {
        b.row_beat(hc, if hc - p < 24 { 0b1010 } else { 0b1110 });
    }
}

pub fn port_start_at(b: &mut Bench, t: u64) -> Port {
    b.at(t - 900_000, |p| p.wrst_n = Bits::known(0));
    b.at(t - 500_000, |p| p.wrst_n = Bits::known(1));
    Port { t: t + 500_000, quiet: false }
}

impl Aw {
    /// Power-down entry, the clock stops, the port writes AWORD_MISR_CONFIG with the 3 bits `cfg` (ENABLE, MODE).
    pub fn new(cfg: u32) -> Aw {
        Aw::new_with(cfg, None)
    }
    /// As `new`, with an MR7 write (DWORD loopback) before the power-down entry.
    pub fn new_with(cfg: u32, mr7: Option<u8>) -> Aw {
        let mut b = rdy();
        let mut p = b.cur;
        if let Some(v) = mr7 {
            b.mrs(p, 7, v);
            p += pick(lim(&b, Rule::tMRSPDE).max(lim(&b, Rule::tMOD)) + 2, false, 0);
        }
        b.pde(p);
        let hs = p + 41;
        rnop_rows(&mut b, p, p + 2, hs + 1);
        b.run_to(hs);
        let t = b.edge(hs);
        b.flush();
        let mut port = port_start_at(&mut b, t + 1_000_000);
        port.wir(&mut b, ALL | op::AWORD_MISR_CONFIG as u16);
        let w: Vec<bool> = (0..8).map(|i| cfg >> i & 1 == 1).collect();
        port.wdr(&mut b, 8, &w, false, true);
        Aw { b, port, hs }
    }
    pub fn config(&mut self, cfg: u32) {
        let w: Vec<bool> = (0..8).map(|i| cfg >> i & 1 == 1).collect();
        self.port.wdr(&mut self.b, 8, &w, false, true);
    }
    /// Restart CK `lead` ps after the port finished.
    pub fn restart(&mut self, lead: u64) {
        let last = self.b.edge(self.hs);
        let nat = last + self.b.half;
        let want = self.port.t + lead;
        self.b.skip(want.saturating_sub(nat));
    }
    pub fn cycles(&mut self, beats: &[Beat]) {
        for (i, bt) in beats.iter().enumerate() {
            let hc = self.hs + 1 + i as u64;
            self.b.row_beat(hc, bt.0);
            self.b.col_beat(hc, bt.1);
            if bt.2 {
                self.b.arfu_hi.insert(hc);
            }
        }
        self.hs += beats.len() as u64;
        let h = self.hs;
        self.b.run_to(h);
        self.b.flush();
    }
    /// CK has stopped low after the last cycle: the port may work again.
    pub fn stop(&mut self) {
        let t = self.b.edge(self.hs);
        self.port.t = t + 400_000;
    }
    /// Disable the modes, restart CK and leave power-down.
    pub fn finish(&mut self) {
        self.config(0);
        self.restart(500_000);
        let hs = self.hs;
        // a few CK cycles of RNOP with R0 LOW, then R0 HIGH exits (rows between hs and the exit are RNOP)
        let e = hs + 41;
        for hc in hs + 1..e {
            self.b.row_beat(hc, 0b1110);
        }
        self.b.row_beat(e, 0b1111);
        fin(&mut self.b, e + 40);
    }
    pub fn clean(&self) {
        assert!(self.b.viol.is_empty(), "{:#?}", self.b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

pub fn ref_aword(beats: &[Beat], f: Func, filter: bool, seed: u64) -> u64 {
    let mut s = to_bits(seed, 38);
    for (i, pair) in beats.chunks(2).enumerate() {
        if i == 0 && filter {
            continue;
        }
        let (r, fl) = (aw_sig(pair[0]), aw_sig(pair[1]));
        let input = to_bits(aword_input(&r, &fl), 38);
        s = ref_step(&s, &AW_TERMS, f, &input);
    }
    from_bits(&s)
}

pub fn pattern_beats(n: usize, seed: u32) -> Vec<Beat> {
    (0..n as u32)
        .map(|i| {
            let x = (seed.wrapping_add(i)).wrapping_mul(0x9e37_79b9);
            ((x >> 7 & 0x3ff) as u16, (x >> 19 & 0xff) as u16, x >> 3 & 1 == 1)
        })
        .collect()
}

