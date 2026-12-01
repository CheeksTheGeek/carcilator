// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Helpers of the loopback tests (JESD270-4A §6.8): the reference engine written from the stage equations of Figure 72, a pin-level DWORD loopback session
//! (MR7 in power-down), the IEEE 1500 port driver and the AWORD session. Times are femtoseconds, command positions half clocks.
#![allow(dead_code)]
use super::ctx::*;
use super::*;
use hbm4::loopback::{Func, aword_input, dword_input};
use hbm4::port1500::op;
use hbm4::Stack;

// ------------------------------------------------------------------------------------------------ the reference engine (Figure 72)
/// One clock of the n-stage Galois register written as stage equations: stage i takes stage i-1 (stage 0 takes the MSB) and, where the polynomial has the
/// term X^i, the XOR with the MSB; In_i joins in the MISR function and replaces the stage in the Register function.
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

pub const GAP: u64 = 128;
pub const ALL: u16 = 0x3f00;

/// MR7 value: loopback enable, control code, read mux.
pub fn mr7(ctl: u8, mux: bool) -> u8 {
    1 | (mux as u8) << 1 | ctl << 3
}

/// The data of a write burst of one DWORD: 32 DQ, 4 DBI, 2 ECC and 2 SEV per UI.
#[derive(Clone, Debug)]
pub struct W {
    pub dq: [u32; 8],
    pub dbi: [u8; 8],
    pub ecc: [u8; 8],
    pub sev: [u8; 8],
}

pub fn wdata(seed: u32) -> W {
    let mut w = W { dq: [0; 8], dbi: [0; 8], ecc: [0; 8], sev: [0; 8] };
    for k in 0..8 {
        w.dq[k] = seed.wrapping_mul(0x9e37_79b9).rotate_left(k as u32 * 5) ^ (k as u32 * 0x0101_0101);
        w.dbi[k] = (seed.rotate_left(k as u32 + 1) & 0xf) as u8;
        w.ecc[k] = (seed.rotate_left(k as u32) & 3) as u8;
        w.sev[k] = (seed.rotate_right(k as u32 + 3) & 3) as u8;
    }
    w
}

/// The ten signals of byte `byte` for UIs 4g..4g+3 of a write.
pub fn group_signals(w: &W, g: usize, byte: usize) -> [u8; 10] {
    let mut s = [0u8; 10];
    for q in 0..4 {
        let k = 4 * g + q;
        s[0] |= (w.dbi[k] >> byte & 1) << q;
        for dq in 0..8 {
            s[8 - dq] |= ((w.dq[k] >> (8 * byte + dq) & 1) as u8) << q;
        }
        let e = if byte < 2 { w.ecc[k] >> byte & 1 } else { w.sev[k] >> (byte - 2) & 1 };
        s[9] |= e << q;
    }
    s
}

/// The reference register of a byte after the writes `ws` in `f` mode, from `seed`.
pub fn ref_reg(ws: &[&W], byte: usize, f: Func, seed: u64) -> u64 {
    let mut s = to_bits(seed, 40);
    for w in ws {
        for g in 0..2 {
            let input = to_bits(dword_input(&group_signals(w, g, byte)), 40);
            s = ref_step(&s, &DW_TERMS, f, &input);
        }
    }
    from_bits(&s)
}

/// What a read of one DWORD shows on the pins, per UI.
#[derive(Clone, Copy, Debug, Default)]
pub struct RUi {
    pub dq: u32,
    pub dbi: u8,
    pub ecc: u8,
    pub sev: u8,
    pub dpar: bool,
    pub oe: bool,
    pub dbi_oe: bool,
    pub ecc_oe: bool,
    pub sev_oe: bool,
    pub dpar_oe: bool,
}

/// The ten signals of byte `byte` of a read, per UI group (UI 0-3, UI 4-7).
pub fn read_signals(r: &[RUi; 8], byte: usize) -> [[u8; 10]; 2] {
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

// ------------------------------------------------------------------------------------------------ the write / read drivers
/// The write data of a burst on `pc`: WDQS and the beats with DBI, ECC and SEV (SEV is an input in the loopback modes).
pub fn lb_write(h: &mut H, cyc: u64, pc: usize, wl: u64, w: &W) {
    let n0 = h.edge(2 * cyc) + wl * h.tck;
    h.wdqs(pc, n0 - 8 * h.ui, 20);
    for k in 0..8u64 {
        let t = n0 + k * h.ui + h.x_fs - h.ui / 2;
        let (dq, dbi, ecc, sev) = (w.dq[k as usize], w.dbi[k as usize], w.ecc[k as usize], w.sev[k as usize]);
        h.at(t, Chg::Dq((dq as u64) << (32 * pc), 0xffff_ffffu64 << (32 * pc)));
        h.at(t, Chg::Dbi((dbi as u64) << (4 * pc), 0xfu64 << (4 * pc)));
        h.at(t, Chg::Ecc((ecc as u64) << (2 * pc), 3u64 << (2 * pc)));
        h.at(t, Chg::Sev((sev as u64) << (2 * pc), 3u64 << (2 * pc)));
    }
    let tl = n0 + 8 * h.ui + h.x_fs - h.ui / 2;
    h.at(tl, Chg::DqX(0xffff_ffffu64 << (32 * pc)));
    h.at(tl, Chg::SevX(3u64 << (2 * pc)));
}

/// Sample points of a read of `pc` whose data start at `t0`: an evaluation is forced in the middle of every UI.
pub fn lb_read_probe(h: &mut H, t0: u64) {
    h.keep_outs = true;
    for k in 0..8u64 {
        h.at(t0 + k * h.ui + h.ui / 2, Chg::Arfu(false));
    }
}

pub fn lb_read_ui(h: &H, pc: usize, t0: u64, k: usize) -> RUi {
    let t = t0 + k as u64 * h.ui + h.ui / 2;
    let o = h.out_at(t).expect("no evaluation at the sample point");
    RUi {
        dq: (o.dq.val >> (32 * pc)) as u32,
        dbi: ((o.dbi.val >> (4 * pc)) & 0xf) as u8,
        ecc: ((o.ecc.val >> (2 * pc)) & 3) as u8,
        sev: ((o.sev.val >> (2 * pc)) & 3) as u8,
        dpar: o.dpar.val >> pc & 1 == 1,
        oe: (o.dq_oe >> (32 * pc)) as u32 == u32::MAX,
        dbi_oe: (o.dbi_oe >> (4 * pc)) & 0xf == 0xf,
        ecc_oe: (o.ecc_oe >> (2 * pc)) & 3 == 3,
        sev_oe: (o.sev_oe >> (2 * pc)) & 3 == 3,
        dpar_oe: (o.dpar_oe >> pc) & 1 == 1,
    }
}

// ------------------------------------------------------------------------------------------------ a DWORD loopback session
pub struct S {
    pub c: Ctx,
    /// Offset (half clocks, even) of the power-down entry, of the next free command slot.
    pub p: u64,
    pub o: u64,
    pub reads: Vec<(usize, u64)>,
}

impl S {
    /// MRS MR7 (loopback enabled) in normal operation, then PDE; commands follow after tCPDED.
    pub fn new(first: u8, dbi: bool) -> S {
        S::build(first, if dbi { 0x07 } else { 0x04 }, None)
    }
    /// As `new` with MR0 and (optionally) MR9 written first.
    pub fn build(first: u8, mr0: u64, mr9: Option<u64>) -> S {
        let mut c = ctx_full(Stack::G24H8, rate(), WL, RL, 0, mr0);
        let mut o = 2;
        if let Some(v) = mr9 {
            c.mrs(o, 9, v);
            o += even(c.t.tmod + 6);
        }
        c.mrs(o, 7, first as u64);
        let p = o + even(c.t.tmod + 6);
        c.pde(p);
        let o = p + even(c.t.tcpded + 6);
        S { c, p, o, reads: vec![] }
    }
    pub fn cyc(&self) -> u64 {
        (self.c.b + self.o) / 2
    }
    pub fn wr(&mut self, pc: usize, w: &W) {
        let cyc = self.cyc();
        self.c.h.wr(cyc, pc as u64, 0, 0, false);
        lb_write(&mut self.c.h, cyc, pc, self.c.wl, w);
        self.o += GAP;
    }
    pub fn rd(&mut self, pc: usize) {
        let cyc = self.cyc();
        self.c.h.rd(cyc, pc as u64, 0, 0, false);
        let t0 = self.c.h.read_strobe(cyc, pc, self.c.rl);
        lb_read_probe(&mut self.c.h, t0);
        self.reads.push((pc, t0));
        self.o += GAP;
    }
    pub fn mrs(&mut self, op: u8) {
        let o = self.o;
        self.c.mrs(o, 7, op as u64);
        self.o += GAP;
    }
    /// Leave power-down and run everything; returns the read data per read.
    pub fn finish(&mut self) -> Vec<[RUi; 8]> {
        let e = self.o + 8;
        self.c.hold(self.p + 2, e);
        self.c.row_at(e, 0b1111);
        self.c.finish(e + 80);
        self.reads.iter().map(|&(pc, t0)| std::array::from_fn(|k| lb_read_ui(&self.c.h, pc, t0, k))).collect()
    }
    pub fn clean(&self) {
        assert!(self.c.h.viol.is_empty(), "{:#?}", self.c.violations());
    }
}

// ------------------------------------------------------------------------------------------------ IEEE 1500 port
/// Port driver on a harness: 40 ns WRCK cycles from `t` (fs).
pub struct Port {
    pub t: u64,
    /// Only schedule the pin events (no evaluation, WSO reads false).
    pub quiet: bool,
}

impl Port {
    pub fn cyc(&mut self, h: &mut H, sel: bool, cap: bool, sh: bool, upd: bool, wsi: bool) -> bool {
        let r = self.t;
        self.t += 40_000_000;
        h.at(r - 1_000_000, Chg::SelWir(sel));
        h.at(r - 1_000_000, Chg::CapWr(cap));
        h.at(r - 1_000_000, Chg::ShfWr(sh));
        h.at(r - 1_000_000, Chg::Wsi(wsi));
        h.at(r, Chg::Wrck(true));
        h.at(r + 19_000_000, Chg::UpdWr(upd));
        h.at(r + 20_000_000, Chg::Wrck(false));
        h.at(r + 21_000_000, Chg::UpdWr(false));
        if self.quiet {
            return false;
        }
        h.keep_outs = true;
        h.at(r + 21_500_000, Chg::Arfu(false));
        h.advance_to(r + 21_500_000);
        h.out_at(r + 21_500_000).is_some_and(|o| o.wso.val & 1 == 1)
    }
    pub fn wir(&mut self, h: &mut H, v: u16) {
        for i in 0..14 {
            self.cyc(h, true, false, true, false, v >> i & 1 == 1);
        }
        self.cyc(h, true, false, false, true, false);
    }
    pub fn wdr(&mut self, h: &mut H, len: usize, wv: &[bool], cap: bool, upd: bool) -> Vec<bool> {
        let mut rv = vec![false; len];
        if cap {
            rv[0] = self.cyc(h, false, true, false, false, false);
        }
        #[allow(clippy::needless_range_loop)]
        for k in 1..=len {
            let o = self.cyc(h, false, false, true, false, wv.get(k - 1).copied().unwrap_or(false));
            if cap && k < len {
                rv[k] = o;
            }
        }
        if upd {
            self.cyc(h, false, false, false, true, false);
        }
        rv
    }
}

/// WRST_n low / high pulse ending at `t`, the port starts 1.5 us later.
pub fn port_start_at(h: &mut H, t: u64) -> Port {
    h.at(t - 900_000_000, Chg::WrstN(false));
    h.at(t - 500_000_000, Chg::WrstN(true));
    Port { t: t + 500_000_000, quiet: false }
}

// ------------------------------------------------------------------------------------------------ the AWORD modes
/// One CK edge of AWORD data: R[9:0], C[7:0], ARFU.
pub type Beat = (u16, u16, bool);

/// The signals in register order (Table 129): R1 R2 R3 R0 R4..R9, ARFU, C7..C0.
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

pub struct Aw {
    pub c: Ctx,
    pub port: Port,
    /// The next half clock (absolute, even) at which AWORD data may be placed.
    pub hs: u64,
}

impl Aw {
    /// Power-down entry, the clock stops, the port writes AWORD_MISR_CONFIG with the 3 bits `cfg` (ENABLE, MODE).
    pub fn new(cfg: u32) -> Aw {
        Aw::new_with(cfg, None)
    }
    /// As `new`, with an MR7 write (DWORD loopback) before the power-down entry.
    pub fn new_with(cfg: u32, m7: Option<u8>) -> Aw {
        let mut c = ctx();
        let mut p = 2;
        if let Some(v) = m7 {
            c.mrs(2, 7, v as u64);
            p = 2 + even(c.t.tmod + 6);
        }
        c.pde(p);
        // hold R0 low from the entry on; CK keeps running for tCKPDE and stops afterwards (low)
        let stop = p + even(c.t.tckpde + 8) + 2;
        c.hold(p + 2, stop + 2);
        c.h.run_to_hc(c.b + stop);
        let hs = c.b + stop;
        // the clock is off from `hs` on: the beats of the next restart come later
        c.h.ck_off.push((hs, u64::MAX));
        let t = c.h.edge(hs);
        let mut port = port_start_at(&mut c.h, t + 1_000_000_000);
        port.wir(&mut c.h, ALL | op::AWORD_MISR_CONFIG as u16);
        let w: Vec<bool> = (0..8).map(|i| cfg >> i & 1 == 1).collect();
        port.wdr(&mut c.h, 8, &w, false, true);
        Aw { c, port, hs }
    }
    pub fn config(&mut self, cfg: u32) {
        self.port.wir(&mut self.c.h, ALL | op::AWORD_MISR_CONFIG as u16);
        let w: Vec<bool> = (0..8).map(|i| cfg >> i & 1 == 1).collect();
        self.port.wdr(&mut self.c.h, 8, &w, false, true);
    }
    /// Restart the clock: edge `hs` (even, rising) comes at `t_fs`.
    pub fn restart_at(&mut self, t_fs: u64) {
        let hs = self.hs;
        self.c.h.ck_off.pop();
        self.c.h.phase_from(hs, t_fs);
    }
    /// Run the beats (an even number: rising + falling per cycle) starting at the restart edge.
    pub fn cycles(&mut self, beats: &[Beat]) {
        for (i, bt) in beats.iter().enumerate() {
            let hc = self.hs + i as u64;
            self.c.h.row.insert(hc, bt.0 as u64);
            self.c.h.col.insert(hc, (bt.1 as u64, bt.1 as u64));
            if bt.2 {
                self.c.h.arfu_hi.insert(hc);
            }
        }
        self.hs += beats.len() as u64;
        // the clock stops again after the last beat (low)
        self.c.h.ck_off.push((self.hs, u64::MAX));
        let h = self.hs;
        self.c.h.run_to_hc(h);
    }
    /// CK has stopped low after the last cycle: the port may work again.
    pub fn stop(&mut self) {
        let t = self.c.h.edge(self.hs - 1);
        self.port.t = t + 400_000_000;
    }
    /// Disable the modes, restart CK and leave power-down.
    pub fn finish(&mut self) {
        self.config(0);
        let t = self.port.t + 500_000_000;
        self.restart_at(t);
        let hs = self.hs;
        let e = hs + 2 * even(self.c.t.tckpdx + 12) + 2;
        for hc in hs..e {
            self.c.h.row.insert(hc, 0b1010);
        }
        self.c.h.row.insert(e, 0b1111);
        self.c.h.run_to_hc(e + 80);
    }
    pub fn clean(&self) {
        assert!(self.c.h.viol.is_empty(), "{:#?}", self.c.violations());
    }
}
