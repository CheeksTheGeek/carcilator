// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal HBM controller at the pins, in Rust: drives `PinsIn` waveforms (CK at tCK, row/column buses centred on the CK edges on both edges, write
//! WDQS/DQ at WL) and records the outputs after every CK edge. Used by the scenario, KAT and CHK tests.
#![allow(dead_code)]

use hbm2::command::{self, ColCmd, RowCmd, Target};
use hbm2::{Addr, Bits, Channel, Config, Mode, Options, PinsIn, PinsOut, Rule, Variant, Violation};
use std::collections::{BTreeMap, BTreeSet};

pub mod lbh;

type PinFn = Box<dyn FnOnce(&mut PinsIn)>;

/// Write data of one burst: per beat the data bytes of the active lanes (16 legacy, 8 per pseudo channel).
#[derive(Clone, Debug, Default)]
pub struct WData {
    pub beats: Vec<Vec<u8>>,
    /// DM bit per lane per beat (true = mask); None = all low.
    pub dm: Option<Vec<Vec<bool>>>,
    /// DBI bit per lane per beat (pin level); None = all low.
    pub dbi: Option<Vec<Vec<bool>>>,
    /// PAR per DWORD per beat; None = computed even parity (`par_good`).
    pub par: Option<Vec<[bool; 2]>>,
    pub par_bad: bool,
    pub ecc: Option<Vec<Vec<bool>>>,
}

/// Write-strobe knobs for CHK tests (ps).
#[derive(Clone, Debug, Default)]
pub struct WOpts {
    /// Shift every strobe edge (the data eye with it).
    pub shift_all: i64,
    /// Shift only the WDQS (data stays centred on the nominal edge).
    pub shift_dqs: i64,
    /// Shift of the data beats only.
    pub shift_dq: i64,
    pub no_preamble: bool,
    pub no_strobe: bool,
    /// Falling edge shift (DQSH / DSS / DSH tests).
    pub fall_shift: i64,
    /// DQ change comes this many ps late (positive) after the nominal change point.
    pub dq_late: i64,
    pub x_beat: Option<usize>,
    /// Only beat `i` is this many ps late.
    pub dq_late_beat: Option<(usize, i64)>,
}

/// The IEEE 1500 control inputs of one WRCK cycle.
#[derive(Clone, Copy, Default)]
pub struct WspCtl {
    pub sel: bool,
    pub cap: bool,
    pub shift: bool,
    pub upd: bool,
    pub wsi: bool,
}

pub struct Harness {
    pub ch: Channel,
    pub cfg: Config,
    pub t: u64,
    pub tck: u64,
    /// Index of the next rising edge (cycle).
    pub cyc: u64,
    pub pins: PinsIn,
    events: BTreeMap<(u64, u32), PinFn>,
    seq: u32,
    pub viols: Vec<Violation>,
    pub outs: Vec<(u64, PinsOut)>,
    pub last_out: PinsOut,
    pub bad_row_par: bool,
    pub bad_col_par: bool,
    pub setup_ps: Option<u64>,
    /// The next cycle lasts this many ps longer (negative: shorter) than tCK: lets a ps-limit be hit exactly (reset to 0 by the cycle).
    pub extra_ps: i64,
    /// A glitch on R3 in every cycle: (offset after the rising edge, pulse width), both in ps.
    pub glitch: Option<(u64, u64)>,
    /// Hold of the command bits after the sampling edge (default tCK / 4).
    pub hold_ps: Option<u64>,
    pub clock_on: bool,
    /// Time of the next rising edge.
    pub rise_ps: u64,
    /// CK high time in ps (default tCK / 2).
    pub high_ps: Option<u64>,
    pub pl: u32,
    pub dbi_w: bool,
    pub dm_en: bool,
    pub ecc: bool,
    /// Cycle at the end of the initialization (`init`): relative positions in the CHK cases count from here.
    pub base: u64,
    pub wsp_t: u64,
}

pub fn lanes(cfg: &Config) -> usize {
    if cfg.mode == Mode::Legacy { 16 } else { 8 }
}

impl Harness {
    pub fn new(cfg: Config) -> Harness {
        let tck = cfg.tck_ps as u64;
        let ch = Channel::new(cfg.clone());
        let mut h = Harness {
            ch,
            cfg,
            t: 0,
            tck,
            cyc: 0,
            pins: PinsIn::default(),
            events: BTreeMap::new(),
            seq: 0,
            viols: Vec::new(),
            outs: Vec::new(),
            last_out: PinsOut::default(),
            bad_row_par: false,
            bad_col_par: false,
            setup_ps: None,
            extra_ps: 0,
            glitch: None,
            hold_ps: None,
            clock_on: true,
            rise_ps: tck,
            high_ps: None,
            pl: 0,
            dbi_w: true,
            dm_en: true,
            ecc: false,
            base: 0,
            wsp_t: 0,
        };
        h.pins.wrst_n = Bits::known(0);
        h.pins.wdqs_t = Bits::known(0);
        h.pins.wdqs_c = Bits::known(0xf);
        h.eval_now();
        h
    }

    pub fn std(variant: Variant, mode: Mode, org: &str, grade: &str) -> Harness {
        let cfg = Config::new(variant, mode, org, grade, 0, Options::fast_init(2_000_000, 2_000_000)).unwrap();
        Harness::new(cfg)
    }

    fn eval_now(&mut self) {
        let o = self.ch.eval(self.t, &self.pins);
        self.last_out = o;
        self.viols.extend(self.ch.take_violations());
    }

    pub fn schedule(&mut self, t: u64, f: impl FnOnce(&mut PinsIn) + 'static) {
        self.seq += 1;
        self.events.insert((t, self.seq), Box::new(f));
    }

    /// Run the scheduled events up to and including `t_end`.
    pub fn run_to(&mut self, t_end: u64) {
        while let Some(((t, _), _)) = self.events.iter().next().map(|(k, _)| (*k, ())) {
            if t > t_end {
                break;
            }
            let key = *self.events.keys().next().unwrap();
            let f = self.events.remove(&key).unwrap();
            self.t = t;
            f(&mut self.pins);
            self.eval_now();
        }
    }

    fn rowbits(&self, c: &RowCmd, good: bool) -> (Bits, Bits) {
        let b = command::enc_row(&self.cfg, c);
        let n = self.ch_bus().0;
        command::with_parity(b.rise, b.fall, n, good)
    }

    fn ch_bus(&self) -> (u32, u32) {
        if self.cfg.variant == Variant::Hbm1 || !self.cfg.org.has_r6() { (6, 8) } else { (7, 9) }
    }

    /// Issue one clock cycle with the given row and column cycle (each `(rise, fall)` bits already carrying parity). `cke` is the CKE level of
    /// this cycle's rising edge.
    pub fn cycle_raw(&mut self, row: (Bits, Bits), col: (Bits, Bits), cke: bool) {
        let t0 = self.t.max(self.cyc * self.tck + self.tck / 2);
        let _ = t0;
        let rise = self.rise_ps;
        let per = (self.tck as i64 + self.extra_ps) as u64;
        self.extra_ps = 0;
        let q = self.setup_ps.unwrap_or(self.tck / 4);
        let hold = self.hold_ps.unwrap_or(self.tck / 4);
        // rising sample bits and CKE at rise - setup
        let (rr, rc) = (row.0, col.0);
        self.schedule(rise - q, move |p| {
            p.r = rr;
            p.c = rc;
            p.cke = Bits::bit(cke);
        });
        let (fr, fc) = (row.1, col.1);
        let glitch = self.glitch;
        if let Some((off, w)) = glitch {
            let (r3, f3) = ((rr.val >> 3) & 1, (fr.val >> 3) & 1);
            assert_eq!(r3, f3, "the glitch pin must have equal rising and falling samples");
            self.schedule(rise + off, move |p| p.r.val = (p.r.val & !8) | (!r3 & 1) << 3);
            self.schedule(rise + off + w, move |p| p.r.val = (p.r.val & !8) | f3 << 3);
        }
        self.schedule(rise + hold, move |p| {
            let keep = if glitch.is_some() { p.r.val & 8 } else { fr.val & 8 };
            p.r = Bits { val: (fr.val & !8) | keep, unk: fr.unk };
            p.c = fc;
        });
        if self.clock_on {
            self.schedule(rise, |p| {
                p.ck_t = Bits::known(1);
                p.ck_c = Bits::known(0);
            });
            let half = self.high_ps.unwrap_or(per / 2);
            self.schedule(rise + half, |p| {
                p.ck_t = Bits::known(0);
                p.ck_c = Bits::known(1);
            });
        }
        // record the outputs after both edges
        self.run_to(rise);
        self.outs.push((2 * self.cyc, self.last_out));
        let half = self.high_ps.unwrap_or(per / 2);
        self.run_to(rise + half);
        self.outs.push((2 * self.cyc + 1, self.last_out));
        self.run_to(rise + per - 1);
        self.cyc += 1;
        self.rise_ps = rise + per;
    }

    pub fn tick_with(&mut self, row: RowCmd, col: ColCmd, cke: bool) {
        let rp = !self.bad_row_par;
        let cp = !self.bad_col_par;
        let (r, c) = (self.rowbits(&row, rp), self.colbits(&col, cp));
        self.bad_row_par = false;
        self.bad_col_par = false;
        self.cycle_raw(r, c, cke);
    }

    fn colbits(&self, c: &ColCmd, good: bool) -> (Bits, Bits) {
        let b = command::enc_col(&self.cfg, c);
        command::with_parity(b.rise, b.fall, self.ch_bus().1, good)
    }

    /// One idle cycle.
    pub fn nop(&mut self) {
        self.tick_with(RowCmd::Rnop, ColCmd::Cnop, true);
    }

    pub fn nops(&mut self, n: u64) {
        for _ in 0..n {
            self.nop();
        }
    }

    /// Advance until the next issued cycle is cycle `c` (an absolute index as returned by `cmd`).
    pub fn until(&mut self, c: u64) {
        while self.cyc < c {
            self.nop();
        }
    }

    /// Issue a row command (and CNOP): returns its cycle index.
    pub fn row(&mut self, r: RowCmd) -> u64 {
        let c = self.cyc;
        self.tick_with(r, ColCmd::Cnop, true);
        c
    }

    pub fn col(&mut self, c: ColCmd) -> u64 {
        let n = self.cyc;
        self.tick_with(RowCmd::Rnop, c, true);
        n
    }

    pub fn both(&mut self, r: RowCmd, c: ColCmd) -> u64 {
        let n = self.cyc;
        self.tick_with(r, c, true);
        n
    }

    pub fn tgt(&self, pc: usize, bank: u32) -> Target {
        Target { pc: if self.cfg.mode == Mode::PseudoChannel { pc } else { 0 }, bank }
    }

    /// ACT: both cycles; returns the index of the second cycle (the one the timings refer to).
    pub fn act(&mut self, pc: usize, bank: u32, row: u32) -> u64 {
        let t = self.tgt(pc, bank);
        let [a, b] = command::enc_act(&self.cfg, t, row);
        let n = self.ch_bus().0;
        let ra = command::with_parity(a.rise, a.fall, n, !self.bad_row_par);
        let rb = command::with_parity(b.rise, b.fall, n, true);
        self.bad_row_par = false;
        let c = command::with_parity(command::enc_col(&self.cfg, &ColCmd::Cnop).rise, 0, self.ch_bus().1, true);
        self.cycle_raw(ra, c, true);
        let n2 = self.cyc;
        self.cycle_raw(rb, c, true);
        n2
    }

    pub fn pre(&mut self, pc: usize, bank: u32) -> u64 {
        let t = self.tgt(pc, bank);
        self.row(RowCmd::Pre { t })
    }
    pub fn prea(&mut self, pc: usize) -> u64 {
        self.row(RowCmd::Prea { pc })
    }
    pub fn refsb(&mut self, pc: usize, bank: u32) -> u64 {
        let t = self.tgt(pc, bank);
        self.row(RowCmd::Refsb { t })
    }
    pub fn rf(&mut self, pc: usize) -> u64 {
        self.row(RowCmd::Ref { pc })
    }
    pub fn mrs(&mut self, mr: usize, op: u8) -> u64 {
        self.col(ColCmd::Mrs { mr, op })
    }

    /// READ: returns the command cycle.
    pub fn rd(&mut self, pc: usize, bank: u32, col: u32, ap: bool) -> u64 {
        let t = self.tgt(pc, bank);
        self.col(ColCmd::Rd { t, col, ap })
    }

    /// WRITE with data: returns the command cycle. The data is driven at WL with the strobe.
    pub fn wr(&mut self, pc: usize, bank: u32, col: u32, ap: bool, d: &WData) -> u64 {
        self.wr_opts(pc, bank, col, ap, d, &WOpts::default())
    }

    pub fn wr_opts(&mut self, pc: usize, bank: u32, col: u32, ap: bool, d: &WData, o: &WOpts) -> u64 {
        let t = self.tgt(pc, bank);
        let c = self.cyc;
        let rise_cmd = self.rise_ps;
        self.col(ColCmd::Wr { t, col, ap });
        let wl = self.ch.mode_registers().wl(self.cfg.variant) as u64;
        self.drive_write(pc, rise_cmd, wl, d, o);
        c
    }

    /// Schedule the WDQS and data of a write whose command rising edge is at `rise_cmd`.
    pub fn drive_write(&mut self, pc: usize, rise_cmd: u64, wl: u64, d: &WData, o: &WOpts) {
        let tck = self.tck;
        let half = tck / 2;
        let q = tck / 4;
        let pl = self.pl as u64;
        let bl = d.beats.len() as u64;
        let lanes = lanes(&self.cfg);
        let fb = if self.cfg.mode == Mode::Legacy { 0 } else { pc * 8 };
        let dws: Vec<usize> = if self.cfg.mode == Mode::Legacy { vec![0, 1, 2, 3] } else { vec![2 * pc, 2 * pc + 1] };
        // data edges: i = -2 .. bl + 2pl - 1; edge time
        let edge = |i: i64| -> u64 { (rise_cmd as i64 + (wl as i64) * tck as i64 + i * half as i64) as u64 };
        let total = bl + 2 * pl;
        let dws2 = dws.clone();
        if !o.no_strobe {
            let first = if o.no_preamble { 0 } else { -2 };
            for i in first..total as i64 {
                let rising = i.rem_euclid(2) == 0;
                let mut te = edge(i) as i64 + o.shift_all + o.shift_dqs;
                if !rising {
                    te += o.fall_shift;
                }
                let dws3 = dws2.clone();
                self.schedule(te as u64, move |p| {
                    for &w in &dws3 {
                        p.wdqs_t = Bits { val: (p.wdqs_t.val & !(1 << w)) | (rising as u128) << w, unk: p.wdqs_t.unk & !(1 << w) };
                        p.wdqs_c = Bits { val: (p.wdqs_c.val & !(1 << w)) | (!rising as u128) << w, unk: p.wdqs_c.unk & !(1 << w) };
                    }
                });
            }
            // idle levels before the preamble (static LOW / HIGH)
            let dws4 = dws2.clone();
            let idle = (edge(first) as i64 - q as i64 - o.shift_all.max(0)).max(0) as u64;
            let _ = idle;
            let _ = dws4;
        }
        // data: beat i valid from edge(i) - q to edge(i) + q
        for i in 0..bl as usize {
            let late_beat = o.dq_late_beat.filter(|(b, _)| *b == i).map_or(0, |(_, l)| l);
            let mut te = (edge(i as i64) as i64 - q as i64 + o.shift_all + o.shift_dq + o.dq_late + late_beat) as u64;
            if o.fall_shift != 0 {
                // the strobe's falling edges are displaced: the data changes midway between the strobe edges around it so that setup and hold
                // are equal on both sides
                let strobe = |k: i64| edge(k) as i64 + o.shift_all + o.shift_dqs + if k.rem_euclid(2) == 1 { o.fall_shift } else { 0 };
                te = ((strobe(i as i64 - 1) + strobe(i as i64)) / 2) as u64;
            }
            let (bytes, dm, dbi, ecc) = (d.beats[i].clone(), d.dm.as_ref().map(|v| v[i].clone()), d.dbi.as_ref().map(|v| v[i].clone()), d.ecc.as_ref().map(|v| v[i].clone()));
            let xb = o.x_beat == Some(i);
            let par_bits: Vec<bool> = if self.pl == 0 {
                // parity per DWORD of this beat
                dws.iter().map(|&w| beat_parity(&bytes, &dm, &dbi, &ecc, w - dws[0], self.dm_en, self.dbi_w, d.par_bad)).collect()
            } else {
                vec![]
            };
            let dwsb = dws.clone();
            let ln = lanes;
            self.schedule(te, move |p| {
                for l in 0..ln {
                    let g = fb + l;
                    let (v, u) = if xb { (0u128, 0xffu128) } else { (bytes[l] as u128, 0) };
                    p.dq.val = (p.dq.val & !(0xffu128 << (8 * g))) | v << (8 * g);
                    p.dq.unk = (p.dq.unk & !(0xffu128 << (8 * g))) | u << (8 * g);
                    let dmv = dm.as_ref().is_some_and(|m| m[l]) as u128;
                    p.dm.val = (p.dm.val & !(1 << g)) | dmv << g;
                    p.dm.unk &= !(1 << g);
                    if let Some(e) = ecc.as_ref() {
                        p.dm.val = (p.dm.val & !(1 << g)) | (e[l] as u128) << g;
                    }
                    let dbv = dbi.as_ref().is_some_and(|m| m[l]) as u128;
                    p.dbi.val = (p.dbi.val & !(1 << g)) | dbv << g;
                    p.dbi.unk &= !(1 << g);
                }
                for (k, &w) in dwsb.iter().enumerate() {
                    if let Some(b) = par_bits.get(k) {
                        p.par.val = (p.par.val & !(1 << w)) | (*b as u128) << w;
                        p.par.unk &= !(1 << w);
                    }
                }
            });
        }
        // PAR beats arrive PL cycles late
        if self.pl > 0 {
            for i in 0..bl as usize {
                let te = (edge((i as u64 + 2 * pl) as i64) as i64 - q as i64 + o.shift_all + o.shift_dq) as u64;
                let (bytes, dm, dbi, ecc) = (d.beats[i].clone(), d.dm.as_ref().map(|v| v[i].clone()), d.dbi.as_ref().map(|v| v[i].clone()), d.ecc.as_ref().map(|v| v[i].clone()));
                let pb: Vec<bool> = dws.iter().map(|&w| beat_parity(&bytes, &dm, &dbi, &ecc, w - dws[0], self.dm_en, self.dbi_w, d.par_bad)).collect();
                let dwsb = dws.clone();
                self.schedule(te, move |p| {
                    for (k, &w) in dwsb.iter().enumerate() {
                        p.par.val = (p.par.val & !(1 << w)) | (pb[k] as u128) << w;
                        p.par.unk &= !(1 << w);
                    }
                });
            }
        }
        // release the data pins after the last data / parity beat
        let end = (edge(total as i64 - 1) as i64 + q as i64 + o.shift_all + o.shift_dq) as u64;
        let dwsr = dws.clone();
        self.schedule(end, move |p| {
            for l in 0..lanes {
                let g = fb + l;
                p.dq.val &= !(0xffu128 << (8 * g));
                p.dq.unk |= 0xffu128 << (8 * g);
                p.dm.unk |= 1 << g;
                p.dbi.unk |= 1 << g;
            }
            for &w in &dwsr {
                p.par.unk |= 1 << w;
            }
        });
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.viols.iter().map(|v| v.rule).collect()
    }

    pub fn fmt_viol(&self) -> String {
        self.viols.iter().map(|v| format!("  {v}\n")).collect()
    }

    pub fn assert_clean(&self) {
        assert!(self.rules().is_empty(), "unexpected violations:\n{}", self.fmt_viol());
    }

    pub fn clear(&mut self) {
        self.viols.clear();
    }

    /// Output of the edge with half-cycle index `h`.
    pub fn out_at(&self, h: u64) -> Option<&PinsOut> {
        self.outs.iter().find(|(k, _)| *k == h).map(|(_, o)| o)
    }

    /// The bytes read by a READ issued at cycle `n` (data beats at half index 2 (n + RL - 1) + 2 + i); `lane0` = first byte.
    pub fn read_bytes(&self, n: u64, pc: usize, rl: u64, bl: usize) -> Vec<Vec<Option<u8>>> {
        let lanes = lanes(&self.cfg);
        let fb = if self.cfg.mode == Mode::Legacy { 0 } else { pc * 8 };
        (0..bl)
            .map(|i| {
                let h = 2 * (n + rl - 1) + 2 + i as u64;
                let o = self.out_at(h).copied().unwrap_or_default();
                (0..lanes)
                    .map(|l| {
                        let g = fb + l;
                        if (o.dq_oe >> (8 * g)) & 0xff != 0xff || (o.dq.unk >> (8 * g)) & 0xff != 0 { None } else { Some((o.dq.val >> (8 * g)) as u8) }
                    })
                    .collect()
            })
            .collect()
    }

    pub fn mem_read(&self, pc: usize, bank: u32, row: u32, col: u32) -> hbm2::memory::Granule {
        self.ch.memory().read(Addr { pc: pc as u8, bank: bank as u16, row, col: col as u16 })
    }
}

#[allow(clippy::too_many_arguments)]
fn beat_parity(bytes: &[u8], dm: &Option<Vec<bool>>, dbi: &Option<Vec<bool>>, _ecc: &Option<Vec<bool>>, dword_in_pc: usize, dm_en: bool, dbi_en: bool, bad: bool) -> bool {
    let mut ones = 0u32;
    for l in 4 * dword_in_pc..4 * dword_in_pc + 4 {
        ones += bytes[l].count_ones();
        if dbi_en && dbi.as_ref().is_some_and(|m| m[l]) {
            ones += 1;
        }
        if dm_en && dm.as_ref().is_some_and(|m| m[l]) {
            ones += 1;
        }
    }
    (ones % 2 == 1) ^ bad
}

/// Mode register setup of a test.
#[derive(Clone, Copy, Debug)]
pub struct MrSetup {
    pub rl: u32,
    pub wl: u32,
    pub wr: u32,
    pub ras: u32,
    pub bl4: bool,
    pub bg: bool,
    pub dbi_r: bool,
    pub dbi_w: bool,
    pub ca_par: bool,
    pub dq_par_w: bool,
    pub dq_par_r: bool,
    pub pl: u32,
    pub dm_ecc: u8,
    pub impre_trp: u32,
}

impl MrSetup {
    pub fn for_bin(cfg: &Config) -> MrSetup {
        let b = cfg.bin_row();
        MrSetup {
            rl: b.rl,
            wl: b.wl,
            wr: b.wr,
            ras: b.ras,
            bl4: true,
            bg: true,
            dbi_r: true,
            dbi_w: true,
            ca_par: false,
            dq_par_w: false,
            dq_par_r: false,
            pl: 0,
            dm_ecc: 0,
            impre_trp: b.imprp,
        }
    }
}

impl Harness {
    /// Power-up sequence of §4.1 (shortened waits) followed by the MRS sequence; leaves all banks idle.
    pub fn init(&mut self, s: &MrSetup) {
        let tck = self.tck;
        // reset LOW, CKE LOW, clock running from the start
        self.pins.wrst_n = Bits::known(0);
        let reset_low_cycles = 3_000_000 / tck + 10;
        for _ in 0..reset_low_cycles {
            self.nop_cke(false);
        }
        // RESET_n HIGH (CKE LOW >= tINIT2 already)
        let t = self.rise_ps - self.tck / 2;
        self.schedule(t, |p| p.reset_n = Bits::known(1));
        self.run_to(t);
        // tINIT3: CKE LOW with a running clock
        let cycles = 2_100_000 / tck + 20;
        for _ in 0..cycles {
            self.nop_cke(false);
        }
        // CKE HIGH with RNOP / CNOP
        self.nop();
        self.nops(self.ch.cks().tinit5 as u64 + 2);
        self.program(s);
        self.base = self.cyc;
    }

    pub fn nop_cke(&mut self, cke: bool) {
        self.tick_with(RowCmd::Rnop, ColCmd::Cnop, cke);
    }

    /// The §4.1 step 5 MRS sequence for `s`. `pl`, DBI, DM options are remembered for the write helper.
    pub fn program(&mut self, s: &MrSetup) {
        let tmod = self.ch.cks().tmod as u64;
        let var = self.cfg.variant;
        let mut mr = [0u8; 16];
        mr[0] = (s.ca_par as u8) << 6 | (s.dq_par_w as u8) << 5 | (s.dq_par_r as u8) << 4 | 1 << 2 | (s.dbi_w as u8) << 1 | s.dbi_r as u8;
        mr[1] = (s.wr & 31) as u8;
        let rl_code = if var == Variant::Hbm1 { (s.rl - 2) as u8 } else if s.rl > 33 { (s.rl - 34) as u8 } else { (s.rl - 2) as u8 };
        let erl = var == Variant::Hbm2 && s.rl > 33;
        let ewl = var == Variant::Hbm2 && s.wl > 8;
        mr[2] = rl_code << 3 | (((s.wl - 1) & 7) as u8);
        mr[3] = (s.bl4 as u8) << 7 | (s.bg as u8) << 6 | (s.ras & 63) as u8;
        mr[4] = (erl as u8) << 5 | (ewl as u8) << 4 | (s.pl as u8) << 2 | s.dm_ecc;
        if var == Variant::Hbm2 && self.cfg.mode == Mode::PseudoChannel {
            mr[6] = ((s.impre_trp - 2) << 3) as u8;
        }
        for i in [3usize, 6, 2, 1, 4, 0] {
            if i == 6 && !(var == Variant::Hbm2 && self.cfg.mode == Mode::PseudoChannel) {
                continue;
            }
            self.mrs(i, mr[i]);
            self.nops(tmod);
        }
        self.pl = if s.dq_par_w || s.dq_par_r { s.pl } else { 0 };
        self.dbi_w = s.dbi_w;
        self.dm_en = s.dm_ecc == 0;
        self.ecc = s.dm_ecc == 3;
    }

    pub fn cycles_of(&self, ps: i64) -> u64 {
        hbm2::timing::nck_ru(ps, self.tck as i64) as u64
    }
}

impl Harness {
    /// Power-down entry: CKE LOW with RNOP / CNOP (returns the cycle).
    pub fn pde(&mut self) -> u64 {
        let c = self.cyc;
        self.tick_with(RowCmd::Pde, ColCmd::Cnop, false);
        c
    }

    /// Self refresh entry (REF with CKE LOW).
    pub fn sre(&mut self) -> u64 {
        let c = self.cyc;
        self.tick_with(RowCmd::Sre, ColCmd::Cnop, false);
        c
    }

    /// CKE HIGH with RNOP / CNOP (exit): returns the cycle.
    pub fn exit(&mut self) -> u64 {
        let c = self.cyc;
        self.tick_with(RowCmd::Exit, ColCmd::Cnop, true);
        c
    }

    /// `n` cycles with CKE LOW and RNOP / CNOP.
    pub fn nops_low(&mut self, n: u64) {
        for _ in 0..n {
            self.nop_cke(false);
        }
    }

    /// Absolute time (ps) of the next rising edge.
    pub fn next_rise(&self) -> u64 {
        self.rise_ps
    }

    /// Run a free-standing waveform: schedule `f` at `t` and advance to it.
    pub fn at_time(&mut self, t: u64, f: impl FnOnce(&mut PinsIn) + 'static) {
        self.schedule(t, f);
        self.run_to(t);
    }

    // ---------------------------------------------------------------- IEEE 1500 port
    /// One WRCK cycle starting at `t0`: inputs applied a quarter period before the rising edge, UpdateWR before the falling edge.
    pub fn wsp_cycle(&mut self, t0: u64, per: u64, c: WspCtl) -> bool {
        let WspCtl { sel, cap, shift, upd, wsi } = c;
        let rise = t0 + per / 4;
        self.schedule(t0, move |p| {
            p.select_wir = Bits::bit(sel);
            p.capture_wr = Bits::bit(cap);
            p.shift_wr = Bits::bit(shift);
            p.update_wr = Bits::bit(false);
            p.wsi = Bits::bit(wsi);
        });
        self.schedule(rise, |p| p.wrck = Bits::known(1));
        self.schedule(rise + per / 4, move |p| p.update_wr = Bits::bit(upd));
        self.schedule(rise + per / 2, |p| p.wrck = Bits::known(0));
        self.run_to(rise + per / 2 + per / 4 - 1);
        self.last_out.wso.level() == Some(true)
    }

    /// Shift a 12-bit instruction into the WIR and update it.
    pub fn wsp_wir(&mut self, per: u64, wir: u16) {
        let mut t = self.wsp_t.max(self.next_rise());
        for i in 0..12 {
            self.wsp_cycle(t, per, WspCtl { sel: true, shift: true, wsi: wir >> i & 1 == 1, ..Default::default() });
            t += per;
        }
        self.wsp_cycle(t, per, WspCtl { sel: true, upd: true, ..Default::default() });
        t += per;
        self.wsp_t = t;
    }

    /// Capture (optionally), shift `len` bits (`data` LSB first, zeros when None) and update (optionally) the selected WDR; returns the bits shifted out
    /// (LSB first).
    pub fn wsp_dr(&mut self, per: u64, capture: bool, data: Option<u128>, len: usize, update: bool) -> Vec<bool> {
        let mut t = self.wsp_t.max(self.next_rise());
        if capture {
            self.wsp_cycle(t, per, WspCtl { cap: true, ..Default::default() });
            t += per;
        }
        let mut out = Vec::new();
        for i in 0..len {
            let wsi = data.is_some_and(|d| i < 128 && d >> i & 1 == 1);
            // WSO shows the LSB of the shift stage before this shift
            out.push(self.last_out.wso.level() == Some(true));
            self.wsp_cycle(t, per, WspCtl { shift: true, wsi, ..Default::default() });
            t += per;
        }
        if update {
            self.wsp_cycle(t, per, WspCtl { upd: true, ..Default::default() });
            t += per;
        }
        self.wsp_t = t;
        out
    }

    /// Like `wsp_dr` for registers of any length: `data` (LSB first) is shifted in, the bits shifted out are returned.
    pub fn wsp_dr_bits(&mut self, per: u64, capture: bool, data: &[bool], update: bool) -> Vec<bool> {
        let mut t = self.wsp_t.max(self.next_rise());
        if capture {
            self.wsp_cycle(t, per, WspCtl { cap: true, ..Default::default() });
            t += per;
        }
        let mut out = Vec::new();
        for &wsi in data {
            out.push(self.last_out.wso.level() == Some(true));
            self.wsp_cycle(t, per, WspCtl { shift: true, wsi, ..Default::default() });
            t += per;
        }
        if update {
            self.wsp_cycle(t, per, WspCtl { upd: true, ..Default::default() });
            t += per;
        }
        self.wsp_t = t;
        out
    }

    pub fn wsp_bits_to_u128(bits: &[bool]) -> u128 {
        bits.iter().take(128).enumerate().fold(0u128, |a, (i, b)| a | (*b as u128) << i)
    }
}

impl Harness {
    /// Release WRST_n and wait tWINIT1 + margin (the port is usable afterwards).
    pub fn wsp_enable(&mut self) {
        let t = self.rise_ps + 100;
        self.at_time(t, |p| p.wrst_n = Bits::known(1));
        self.wsp_t = t + 200_000;
    }

    /// A bare WRCK pulse (no control inputs): rising at `t`, high for `high`, returns the falling time.
    pub fn wrck_pulse(&mut self, t: u64, high: u64) -> u64 {
        self.schedule(t, |p| p.wrck = Bits::known(1));
        self.schedule(t + high, |p| p.wrck = Bits::known(0));
        self.run_to(t + high);
        t + high
    }
}
