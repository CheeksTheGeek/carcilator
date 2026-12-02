// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Helpers of the HBM2 loopback tests (JESD235D §6.9): the reference engine written from the stage equations of Figure 84, a DWORD loopback session
//! in power-down, the AWORD session and the port helpers.
#![allow(dead_code)]
use super::*;
use hbm2::command::{ColCmd, RowCmd};
use hbm2::loopback::{AW30, Func, aword_input, dword_input};
use hbm2::port1500::op;
use hbm2::{Bits, Mode, Options, Variant};

// ------------------------------------------------------------------------------------------------ the reference engine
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
pub const DW_TERMS: [usize; 1] = [17];
pub const AW30_TERMS: [usize; 3] = [6, 4, 1];
pub const AW34_TERMS: [usize; 3] = [27, 2, 1];

// ------------------------------------------------------------------------------------------------ a DWORD loopback session
pub fn make() -> Harness {
    make_with(|_| {})
}

pub fn make_with(tweak: impl Fn(&mut MrSetup)) -> Harness {
    let cfg = hbm2::Config::new(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", 0, Options::fast_init(2_000_000, 2_000_000)).unwrap();
    let mut h = Harness::new(cfg);
    let mut s = MrSetup::for_bin(&h.cfg);
    s.bl4 = true;
    tweak(&mut s);
    h.init(&s);
    h.assert_clean();
    h
}

/// MR7: loopback enable, control code, read mux (01 = MISR registers).
pub fn mr7(ctl: u8, mux: u8) -> u8 {
    1 | mux << 1 | ctl << 3
}

pub struct S {
    pub h: Harness,
    pub reads: Vec<(usize, u64)>,
}

impl S {
    /// MRS MR7 = `first` in normal operation, tMOD, then PDE and the tCPDED window.
    pub fn new(first: u8) -> S {
        S::with(first, |_| {})
    }
    /// As `new` with the mode register setup changed by `tweak` (parity, PL, ...).
    pub fn with(first: u8, tweak: impl Fn(&mut MrSetup)) -> S {
        let mut h = make_with(tweak);
        h.mrs(7, first);
        let c = h.ch.cks().clone();
        h.nops(c.tmod as u64 + 2);
        h.pde();
        h.nops_low(c.tcpded as u64 + 4);
        S { h, reads: vec![] }
    }
    pub fn gap(&mut self) {
        self.h.nops_low(24);
    }
    pub fn wr(&mut self, pc: usize, d: &WData) {
        let t = self.h.tgt(pc, 0);
        let rise = self.h.rise_ps;
        self.h.tick_with(RowCmd::Rnop, ColCmd::Wr { t, col: 0, ap: false }, false);
        let wl = self.h.ch.mode_registers().wl(self.h.cfg.variant) as u64;
        self.h.drive_write(pc, rise, wl, d, &WOpts::default());
        self.gap();
    }
    pub fn rd(&mut self, pc: usize) {
        let t = self.h.tgt(pc, 0);
        let c = self.h.cyc;
        self.h.tick_with(RowCmd::Rnop, ColCmd::Rd { t, col: 0, ap: false }, false);
        self.reads.push((pc, c));
        self.gap();
    }
    pub fn mrs7(&mut self, op: u8) {
        self.h.tick_with(RowCmd::Rnop, ColCmd::Mrs { mr: 7, op }, false);
        self.gap();
    }
    /// Leave power-down; returns the read data per read: [beat] -> (dq bytes of the lanes, dm bits, dbi bits, par bits).
    pub fn finish(&mut self) -> Vec<Vec<RBeat>> {
        self.h.nops_low(8);
        self.h.exit();
        let c = self.h.ch.cks().clone();
        self.h.nops(c.txp as u64 + 8);
        let rl = self.h.ch.mode_registers().rl(self.h.cfg.variant).unwrap() as u64;
        self.reads.iter().map(|&(pc, n)| (0..4).map(|i| rbeat(&self.h, pc, 2 * (n + rl - 1) + 2 + i)).collect()).collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RBeat {
    pub dq: [u8; 8],
    pub dm: u8,
    pub dbi: u8,
    pub par: u8,
    pub oe: bool,
}

pub fn rbeat(h: &Harness, pc: usize, hidx: u64) -> RBeat {
    let o = h.out_at(hidx).copied().unwrap_or_default();
    let mut b = RBeat { dq: [0; 8], dm: 0, dbi: 0, par: 0, oe: true };
    for l in 0..8usize {
        let g = 8 * pc + l;
        b.dq[l] = (o.dq.val >> (8 * g)) as u8;
        b.dm |= ((o.dm.val >> g & 1) as u8) << l;
        b.dbi |= ((o.dbi.val >> g & 1) as u8) << l;
        b.oe &= (o.dq_oe >> (8 * g)) & 0xff == 0xff && (o.dm_oe >> g & 1) == 1;
    }
    b.par = (o.par.val >> (2 * pc) & 3) as u8;
    b
}

/// A write burst of four beats with DQ, DM and DBI levels (raw: the loopback does not decode them).
pub fn wdata(seed: u32) -> WData {
    let mut beats = Vec::new();
    let (mut dm, mut dbi) = (Vec::new(), Vec::new());
    for i in 0..4u32 {
        let x = seed.wrapping_mul(0x9e37_79b9).rotate_left(i * 7 + 3);
        beats.push((0..8u32).map(|l| (x >> (l * 3) ^ x.rotate_left(l)) as u8).collect());
        dm.push((0..8u32).map(|l| (x >> (l + 8)) & 1 == 1).collect());
        dbi.push((0..8u32).map(|l| (x >> (l + 16)) & 1 == 1).collect());
    }
    WData { beats, dm: Some(dm), dbi: Some(dbi), ..Default::default() }
}

/// The ten signals (DBI, DQ7 .. DQ0, DM) of lane `l` for DDR cycle `c` (UI 0 Rise, UI 1 Fall).
pub fn lane_signals(d: &WData, l: usize, c: usize) -> [u8; 10] {
    let mut s = [0u8; 10];
    for u in 0..2 {
        let i = 2 * c + u;
        s[0] |= (d.dbi.as_ref().unwrap()[i][l] as u8) << u;
        for dq in 0..8 {
            s[8 - dq] |= (d.beats[i][l] >> dq & 1) << u;
        }
        s[9] |= (d.dm.as_ref().unwrap()[i][l] as u8) << u;
    }
    s
}

pub fn ref_reg(ws: &[&WData], l: usize, f: Func, seed: u64, mask: Option<usize>) -> u64 {
    let mut s = to_bits(seed, 20);
    for w in ws {
        for c in 0..2 {
            let mut sig = lane_signals(w, l, c);
            if let Some(j) = mask {
                sig[j] = 0;
            }
            s = ref_step(&s, &DW_TERMS, f, &to_bits(dword_input(&sig), 20));
        }
    }
    from_bits(&s)
}

/// The signals a read shows per DDR cycle of lane `l`.
pub fn read_sig(r: &[RBeat], l: usize, c: usize) -> [u8; 10] {
    let mut s = [0u8; 10];
    for u in 0..2 {
        let b = &r[2 * c + u];
        s[0] |= (b.dbi >> l & 1) << u;
        for dq in 0..8 {
            s[8 - dq] |= (b.dq[l] >> dq & 1) << u;
        }
        s[9] |= (b.dm >> l & 1) << u;
    }
    s
}

/// WRST_n pulse and the start of the port 1.5 us later.
pub fn release_wrst(h: &mut Harness) {
    let t0 = h.next_rise().max(h.wsp_t) + 2_000_000;
    h.at_time(t0, |p| p.wrst_n = Bits::known(0));
    h.at_time(t0 + 500_000, |p| p.wrst_n = Bits::known(1));
    h.wsp_t = t0 + 1_500_000;
}

pub fn clean(h: &Harness) {
    assert!(h.viols.is_empty(), "{}", h.fmt_viol());
}

pub const ALL: u16 = 0xf00;

// ------------------------------------------------------------------------------------------------ the AWORD modes
pub struct Aw {
    pub h: Harness,
}

pub type Cyc = ((u64, u64), (u64, u64), bool);

impl Aw {
    /// PDE, the clock stops, the port writes AWORD_MISR_CONFIG (ENABLE = bit 3, MODE[2:0]).
    pub fn new(cfg: u8) -> Aw {
        Aw::new_with(cfg, None)
    }
    /// As `new`, with an MR7 write (DWORD loopback) before the power-down entry.
    pub fn new_with(cfg: u8, m7: Option<u8>) -> Aw {
        let mut h = make();
        if let Some(v) = m7 {
            h.mrs(7, v);
            let tmod = h.ch.cks().tmod as u64;
            h.nops(tmod + 2);
        }
        h.pde();
        let c = h.ch.cks().clone();
        h.nops_low(c.tcpded as u64 + 12);
        h.clock_on = false;
        h.at_time(h.rise_ps, |_| {});
        h.wsp_t = h.rise_ps + 2_000_000;
        h.pins.wrst_n = Bits::known(0);
        let t = h.wsp_t;
        h.at_time(t, |p| p.wrst_n = Bits::known(1));
        h.wsp_t = t + 500_000;
        h.wsp_wir(40_000, ALL | op::AWORD_MISR_CONFIG as u16);
        h.wsp_dr_bits(40_000, false, &(0..8).map(|i| cfg >> i & 1 == 1).collect::<Vec<_>>(), true);
        Aw { h }
    }
    pub fn config(&mut self, cfg: u8) {
        self.h.wsp_wir(40_000, ALL | op::AWORD_MISR_CONFIG as u16);
        self.h.wsp_dr_bits(40_000, false, &(0..8).map(|i| cfg >> i & 1 == 1).collect::<Vec<_>>(), true);
    }
    /// Disable the modes, restart CK (CKE LOW) and leave power-down.
    pub fn finish(&mut self) {
        self.config(0);
        self.h.rise_ps = self.h.wsp_t + 500_000;
        self.h.clock_on = true;
        let c = self.h.ch.cks().clone();
        self.h.nops_low(c.tcpded as u64 + 12);
        self.h.exit();
        self.h.nops(c.txp as u64 + 8);
    }
    /// The first CK rising edge comes at `t` ps (after the config update).
    pub fn cycles_at(&mut self, t: u64, cs: &[Cyc]) {
        self.h.wsp_t = t.saturating_sub(500_000);
        self.cycles(cs);
    }
    /// Restart CK and run the cycles (R[5:0] / C[7:0] rise and fall, CKE).
    pub fn cycles(&mut self, cs: &[Cyc]) {
        self.h.rise_ps = self.h.wsp_t + 500_000;
        self.h.clock_on = true;
        for c in cs {
            self.h.cycle_raw((Bits::known(c.0.0 as u128), Bits::known(c.0.1 as u128)), (Bits::known(c.1.0 as u128), Bits::known(c.1.1 as u128)), c.2);
        }
        self.h.clock_on = false;
        self.h.wsp_t = self.h.rise_ps + 500_000;
    }
}

/// The signals of one AWORD cycle in register order (R5..R0, C7..C4, CKE, C3..C0) with the Rise and Fall samples.
pub fn aw_samples(c: &Cyc) -> (Vec<bool>, Vec<bool>) {
    let sel = |v: u64, bits: &[u32]| -> Vec<bool> { bits.iter().map(|b| v >> b & 1 == 1).collect() };
    let rise: Vec<bool> = [sel(c.0.0, &[5, 4, 3, 2, 1, 0]), sel(c.1.0, &[7, 6, 5, 4]), vec![c.2], sel(c.1.0, &[3, 2, 1, 0])].concat();
    let mut fall: Vec<bool> = [sel(c.0.1, &[5, 4, 3, 2, 1, 0]), sel(c.1.1, &[7, 6, 5, 4]), vec![c.2], sel(c.1.1, &[3, 2, 1, 0])].concat();
    fall[10] = c.2; // CKE is SDR: the rising sample feeds both bits
    (rise, fall)
}

pub fn ref_aword(cs: &[Cyc], f: Func, mask_ra: u8, mask_ca: u8) -> u64 {
    let mut s = to_bits(AW30.2, 30);
    for (k, c) in cs.iter().enumerate() {
        if k == 0 {
            continue; // the first cycle is the filtered preamble
        }
        let (mut r, mut fl) = aw_samples(c);
        // MISR_MASK: AWORD_RA_MASK 0 - 5 = R0 - R5 (signal 5 - n), 6 = CKE; AWORD_CA_MASK 0 - 7 = C0 - C7
        let ra_idx = |code: u8| -> Option<usize> { match code { 0..=5 => Some(5 - code as usize), 6 => Some(10), _ => None } };
        let ca_idx = |code: u8| -> Option<usize> { match code { 0..=3 => Some(14 - code as usize), 4..=7 => Some(10 - code as usize), _ => None } };
        for j in [ra_idx(mask_ra), ca_idx(mask_ca)].into_iter().flatten() {
            r[j] = false;
            fl[j] = false;
        }
        s = ref_step(&s, &AW30_TERMS, f, &to_bits(aword_input(30, &r, &fl), 30));
    }
    from_bits(&s)
}

pub fn pat(n: usize, seed: u64) -> Vec<Cyc> {
    (0..n as u64)
        .map(|i| {
            let x = (seed + i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            (((x >> 7) & 0x3f, (x >> 13) & 0x3f), ((x >> 21) & 0xff, (x >> 29) & 0xff), x >> 37 & 1 == 1)
        })
        .collect()
}

pub fn aword_read(a: &mut Aw, instr: u8, len: usize) -> Vec<bool> {
    a.h.wsp_wir(40_000, ALL | instr as u16);
    a.h.wsp_dr_bits(40_000, true, &vec![false; len], false)
}

