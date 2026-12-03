// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 data buffer DDR5DB01 (JESD82-521): the BCOM control bus (command sequences, control words, training mode, power down) and the
//! data-path enable windows with their latencies. Data bits are not modelled (the buffer is a pass-through; "defined here"): the model
//! reports WHEN each nibble drives the DRAM side (write) and the host side (read), which is what the BCOM commands and the latency
//! equations of 5.3.1 determine. `Db::eval` is called on every input change; outputs change on BCK edges and carry the fractional
//! delay (`frac_ps`, the tCK/64 steps of the training words) and the propagation delay for the shell to apply (`<= #(dly)`).

use crate::mutation::lim;
use crate::rule::Finding;
use crate::rules;
use ddr5::Bits;
use std::collections::BTreeMap;

rules! { DbRule;
    I1 => ("DB-I1", "a BCOM command (BCS_n low) inside the data cycles of the previous command sequence (MRW 7, MRR 4, MPC 3, WR / RD / PDE 1 data cycles)", "JESD82-521 5.3, Tables 17~25"),
    I2 => ("DB-I2", "the reserved command encoding BCOM[2:0] = 100 used", "JESD82-521 5.2.1 Table 12"),
    I3 => ("DB-I3", "a reserved (RFU) BCOM bit driven HIGH in a data cycle (MRW DAT0[2:1], DAT1[2], DAT4[2]; WR / RD / PDE DAT0[2]; MPC DAT0[2])", "JESD82-521 5.3.4~5.3.9 Tables 17, 22~25"),
    I4 => ("DB-I4", "an unknown (X / Z) BCS_n or BCOM value at a BCK rising edge", "defined here: four-state pin model"),
    I5 => ("DB-I5", "a command other than NOP / PDX while the buffer is in power down", "JESD82-521 4.1, 5.3.10"),
    O1 => ("DB-O1", "write: the DRAM-side driver window opens DB_WL = CWL + DWL(R) - BCOML after the second cycle of the WR command (per nibble, training words PG[R]RWE1 / E8 / E9)", "JESD82-521 5.3.1 (DB_WL equation), 5.3.6"),
    O2 => ("DB-O2", "read: the host-side driver window opens DB_RL = CL + MRE(R) - BCOML after the second cycle of the RD command (per nibble, PG[R]RWE0 / E2 / E3), plus tPDM_RD", "JESD82-521 5.3.1 (DB_RL equation), 5.3.7"),
    O3 => ("DB-O3", "the window length follows the burst length: BL16 fixed 16, BC8 / BL16 on-the-fly from WR / RD DAT0[0], BL32 fixed 32 (UI), one nCK = two UI, plus the postamble", "JESD82-521 5.3.2 Table 14"),
    O4 => ("DB-O4", "BCS_n low in two consecutive cycles after a WR: non-target termination (RTT_NOM_WR), no data transfer", "JESD82-521 5.3.6"),
    O5 => ("DB-O5", "after PDE the drivers are off until NOP / PDX; PDX ends the power-down state", "JESD82-521 4.1, 5.3.8, 5.3.10"),
    O6 => ("DB-O6", "BCOM training mode (entered by BCOM = 001 at the BRST_n rising edge, left by 010): DQ = (x0 | !x1) | (x2 | !x3) of each group of four XOR(BCOM[2:0], BCS_n) samples; functional commands blocked", "JESD82-521 6.1, 6.3, 6.4 Tables 28~30"),
    O7 => ("DB-O7", "tPDM_RD / tPDM_WR: the delayed outputs follow the core window edge within 1.1 + tCK/4 ... 1.62 + tCK/4 ns (read, host side)", "JESD82-521 output timing table (tPDM_RD, tPDM_WR: 1.1 + tCK/4 ... 1.62 + tCK/4 ns)"),
    O8 => ("DB-O8", "a snooped DRAM MR0 write (MRW with CW = 0) updates CL and the burst-length type used by the latency equations", "JESD82-521 5.3.1, 5.3.2 (MR0 snooping)"),
}

pub type Fnd = Finding<DbRule>;

/// Command codes (Table 12).
pub mod code {
    pub const MRW: u8 = 0;
    pub const MRR: u8 = 1;
    pub const WR: u8 = 2;
    pub const RD: u8 = 3;
    pub const RFU: u8 = 4;
    pub const PDE: u8 = 5;
    pub const MPC: u8 = 6;
    pub const NOP: u8 = 7;
}

/// Data cycles that follow each command code (Tables 17~25).
pub fn data_cycles(c: u8) -> u8 {
    match c {
        code::MRW => 7,
        code::MRR => 4,
        code::WR | code::RD | code::PDE => 1,
        code::MPC => 3,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbIn {
    pub bck: Bits,
    pub bcs_n: Bits,
    pub bcom: Bits,
    pub brst_n: Bits,
}

impl DbIn {
    pub const IDLE: DbIn = DbIn { bck: Bits { val: 0, unk: 0 }, bcs_n: Bits { val: 1, unk: 0 }, bcom: Bits { val: 7, unk: 0 }, brst_n: Bits { val: 0, unk: 0 } };
}

/// Outputs: per nibble (0 lower, 1 upper) driver enables, termination, power down, training feedback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbOut {
    pub dram_oe: [bool; 2],
    pub host_oe: [bool; 2],
    pub nt_term: bool,
    pub pd: bool,
    /// BCOM training feedback driven on all DQ (None = not driving)
    pub dq_fb: Option<bool>,
    /// fractional delay (ps) the shell adds to the window edges of each nibble (write, read)
    pub frac_wr_ps: [i64; 2],
    pub frac_rd_ps: [i64; 2],
    /// propagation delay (ps) of the host-side (read) edges: tPDM_RD
    pub dly_rd_ps: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbFault {
    /// O1: write window one nCK late
    WrLate,
    /// O2: read window one nCK early
    RdEarly,
    /// O3: window one nCK short
    BurstShort,
    /// O4: the second BCS_n cycle does not terminate
    NoNtTerm,
    /// O5: drivers stay on in power down
    PdDrivers,
    /// O6: training output inverted
    TrainInv,
    /// O7: tPDM_RD above the maximum
    SlowRd,
    /// O8: MR0 snoop ignored
    NoSnoop,
}

impl DbFault {
    pub const ALL: [(DbFault, &'static str, DbRule); 8] = [
        (DbFault::WrLate, "wr_late", DbRule::O1),
        (DbFault::RdEarly, "rd_early", DbRule::O2),
        (DbFault::BurstShort, "burst_short", DbRule::O3),
        (DbFault::NoNtTerm, "no_nt_term", DbRule::O4),
        (DbFault::PdDrivers, "pd_drivers", DbRule::O5),
        (DbFault::TrainInv, "train_inv", DbRule::O6),
        (DbFault::SlowRd, "slow_rd", DbRule::O7),
        (DbFault::NoSnoop, "no_snoop", DbRule::O8),
    ];
    pub fn by_name(n: &str) -> Option<DbFault> {
        DbFault::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DbCfg {
    pub tck_ps: i64,
    pub fault: Option<DbFault>,
    pub dly_ps: Option<i64>,
}

impl DbCfg {
    pub fn new(tck_ps: i64) -> DbCfg {
        DbCfg { tck_ps, fault: None, dly_ps: None }
    }
    /// tPDM_RD / tPDM_WR window (ps): 1.1 ns + tCK/4 ... 1.62 ns + tCK/4 (Table 156).
    pub fn tpdm_ps(&self) -> (i64, i64) {
        (lim("db_tpdm_min", 1100 + self.tck_ps / 4), lim("db_tpdm_max", 1620 + self.tck_ps / 4))
    }
}

/// BCOML = 1 nCK (5.3.1).
pub const BCOML: i64 = 1;
/// Write / read preamble (nCK) and postamble (nCK, 0.5 rounded up) of the enable windows: "defined here".
pub const PRE: i64 = 2;
pub const POST: i64 = 1;

/// CL (nCK) from MR0 OP[6:2]: 22 + 2 x code; CWL = CL - 2 (JESD79-5 3.5.2, 4.7).
pub fn cl_of(mr0: u8) -> i64 {
    lim("db_cl_base", 22) + 2 * i64::from((mr0 >> 2) & 0x1f)
}

/// Burst length in UI (Table 14, CRC disabled): `bl_type` = MR0[1:0], `bit` = DAT0[0] of the WR / RD sequence.
pub fn burst_ui(bl_type: u8, bit: bool) -> i64 {
    match bl_type & 3 {
        0 => 16,
        1 => if bit { 16 } else { 8 },
        2 => 32,
        _ => 16,
    }
}

#[derive(Clone, Copy, Debug)]
struct Seq {
    code: u8,
    left: u8,
    dat: [u8; 7],
    n: usize,
    start: i64,
}

pub struct Db {
    cfg: DbCfg,
    cw: BTreeMap<(u8, u8), u8>,
    page: u8,
    seq: Option<Seq>,
    cyc: i64,
    mr0: u8,
    pd: bool,
    nt_until: i64,
    last_cmd_was_wr: Option<(i64, i64)>,
    dram_win: Vec<(i64, i64, usize)>,
    host_win: Vec<(i64, i64, usize)>,
    frac_wr: [i64; 2],
    frac_rd: [i64; 2],
    train: bool,
    xor: Vec<bool>,
    fb: Option<bool>,
    prev_clk: Option<bool>,
    reset: bool,
    last_in: Option<DbIn>,
    findings: Vec<Fnd>,
    out: DbOut,
    t_last_rise: i64,
}

impl Db {
    pub fn new(cfg: DbCfg) -> Db {
        Db {
            cfg,
            cw: BTreeMap::new(),
            page: 0,
            seq: None,
            cyc: 0,
            mr0: 0x08,
            pd: false,
            nt_until: -1,
            last_cmd_was_wr: None,
            dram_win: Vec::new(),
            host_win: Vec::new(),
            frac_wr: [0; 2],
            frac_rd: [0; 2],
            train: false,
            xor: Vec::new(),
            fb: None,
            prev_clk: None,
            reset: true,
            last_in: None,
            findings: Vec::new(),
            out: DbOut { dram_oe: [false; 2], host_oe: [false; 2], nt_term: false, pd: false, dq_fb: None, frac_wr_ps: [0; 2], frac_rd_ps: [0; 2], dly_rd_ps: 0 },
            t_last_rise: 0,
        }
    }

    pub fn cfg(&self) -> &DbCfg {
        &self.cfg
    }
    pub fn take_findings(&mut self) -> Vec<Fnd> {
        std::mem::take(&mut self.findings)
    }
    fn v(&mut self, rule: DbRule, t: i64, msg: impl Into<String>) {
        self.findings.push(Fnd { rule, t_ps: t, msg: msg.into() });
    }

    /// Control word (direct 0x80..0xDF, paged 0xE0..0xFF through RWDF).
    pub fn rw(&self, mra: u8) -> u8 {
        if mra >= 0xE0 { *self.cw.get(&(self.page, mra)).unwrap_or(&0) } else { *self.cw.get(&(0, mra)).unwrap_or(&0) }
    }
    fn rw_page(&self, page: u8, mra: u8) -> u8 {
        *self.cw.get(&(page, mra)).unwrap_or(&0)
    }

    fn write_cw(&mut self, _t: i64, mra: u8, op: u8) {
        if mra == 0xDF {
            self.page = op;
        }
        if mra >= 0xE0 {
            self.cw.insert((self.page, mra), op);
        } else {
            self.cw.insert((0, mra), op);
        }
    }

    pub fn eval(&mut self, t: i64, p: &DbIn) -> DbOut {
        if self.last_in.as_ref() == Some(p) {
            return self.out;
        }
        self.last_in = Some(*p);
        let rst = p.brst_n.level() != Some(true);
        if rst {
            if !self.reset {
                *self = Db { findings: std::mem::take(&mut self.findings), ..Db::new(self.cfg) };
                self.last_in = Some(*p);
            }
            self.reset = true;
            self.prev_clk = p.bck.level();
            self.drive();
            return self.out;
        }
        if self.reset {
            // BRST_n rising: the BCOM straps select training mode (001 enter, 010 exit)
            self.reset = false;
            let s = p.bcom.val & 7;
            if p.bcom.unk & 7 == 0 {
                self.train = s == 1;
            }
            self.xor.clear();
            self.fb = if self.train { Some(true) } else { None };
        }
        let lvl = p.bck.level();
        if let (Some(a), Some(b)) = (self.prev_clk, lvl)
            && !a
            && b
        {
            self.rise(t, p);
        }
        if lvl.is_some() {
            self.prev_clk = lvl;
        }
        self.drive();
        self.out
    }

    fn rise(&mut self, t: i64, p: &DbIn) {
        self.cyc += 1;
        self.t_last_rise = t;
        let unk = p.bcs_n.unk & 1 != 0 || p.bcom.unk & 7 != 0;
        let bcs = p.bcs_n.val & 1 == 1;
        let bcom = (p.bcom.val & 7) as u8;
        if self.train {
            let x = (bcom.count_ones() % 2 == 1) ^ bcs;
            self.xor.push(x);
            if self.xor.len() == 4 {
                let s = &self.xor;
                let mut r = (s[0] || !s[1]) || (s[2] || !s[3]);
                // Table 29: Output[0] = 0 only for samples (0, 1): out = !( !x0 && x1 )
                if self.cfg.fault == Some(DbFault::TrainInv) {
                    r = !r;
                }
                self.fb = Some(r);
                self.xor.clear();
            }
            return;
        }
        if unk && !bcs {
            self.v(DbRule::I4, t, "unknown BCS_n / BCOM at a rising edge");
            return;
        }
        if let Some(mut s) = self.seq.take() {
            if !bcs {
                if s.code == code::WR && s.n == 0 {
                    // BCS_n low in the cycle after a WR command: non-target write termination, no data transfer (5.3.6)
                    self.nt_until = self.cyc;
                    return;
                }
                let (c, left) = (s.code, s.left);
                self.v(DbRule::I1, t, format!("command inside the data cycles of a {c} sequence ({left} left)"));
            } else {
                s.dat[s.n.min(6)] = bcom;
                s.n += 1;
                s.left -= 1;
                if s.left == 0 {
                    self.finish(t, s.code, s.dat, s.n, s.start);
                } else {
                    self.seq = Some(s);
                }
                return;
            }
        }
        if bcs {
            return;
        }
        if bcom == code::RFU {
            self.v(DbRule::I2, t, "BCOM = 100 (RFU)");
            return;
        }
        if self.pd && bcom != code::NOP {
            self.v(DbRule::I5, t, format!("command {bcom} while in power down"));
        }
        if bcom == code::NOP {
            if self.pd {
                self.pd = false;
            }
            return;
        }
        let n = data_cycles(bcom);
        self.seq = Some(Seq { code: bcom, left: n, dat: [0; 7], n: 0, start: self.cyc });
    }

    fn finish(&mut self, t: i64, c: u8, d: [u8; 7], n: usize, start: i64) {
        let _ = n;
        let rsv = |m: u8, v: u8| v & m != 0;
        let bad = match c {
            code::MRW => rsv(0x06, d[0]) || rsv(0x04, d[1]) || rsv(0x04, d[4]),
            code::WR | code::RD | code::PDE => rsv(0x04, d[0]),
            code::MPC => rsv(0x04, d[0]),
            _ => false,
        };
        if bad {
            self.v(DbRule::I3, t, format!("reserved BCOM bit set in a {c} sequence"));
        }
        let second = start + 1;
        match c {
            code::MRW => {
                let cw = d[0] & 1 == 1;
                let mra = ((d[1] & 3) << 6) | ((d[2] & 7) << 3) | (d[3] & 7);
                let op = ((d[4] & 3) << 6) | ((d[5] & 7) << 3) | (d[6] & 7);
                if cw {
                    self.write_cw(t, mra, op);
                } else if mra == 0 && self.cfg.fault != Some(DbFault::NoSnoop) {
                    self.mr0 = op;
                }
            }
            code::WR | code::RD => {
                let bit = d[0] & 1 == 1;
                let rank = u8::from(d[0] & 2 != 0);
                let ui = burst_ui(self.mr0 & 3, bit);
                let nck = ui / 2 - i64::from(self.cfg.fault == Some(DbFault::BurstShort));
                let cl = cl_of(self.mr0);
                let tck = self.cfg.tck_ps;
                for nib in 0..2usize {
                    if c == code::WR {
                        let dwl = self.rw_page(rank, 0xE1);
                        let ext = i64::from(if nib == 0 { dwl & 0xf } else { dwl >> 4 });
                        let frac = i64::from(self.rw_page(rank, if nib == 0 { 0xE8 } else { 0xE9 }) & 0x3f);
                        let wl = (cl - 2) + ext - lim("db_bcoml", BCOML) + i64::from(self.cfg.fault == Some(DbFault::WrLate));
                        let first = second + wl;
                        self.dram_win.push((first - lim("db_pre", PRE), first + nck + lim("db_post", POST), nib));
                        self.frac_wr[nib] = frac * tck / 64;
                        self.last_cmd_was_wr = Some((first - PRE, second));
                    } else {
                        let mre = self.rw_page(rank, 0xE0);
                        let ext = i64::from(if nib == 0 { mre & 0xf } else { mre >> 4 });
                        let frac = i64::from(self.rw_page(rank, if nib == 0 { 0xE2 } else { 0xE3 }) & 0x3f);
                        let rl = cl + ext - lim("db_bcoml", BCOML) - i64::from(self.cfg.fault == Some(DbFault::RdEarly));
                        let first = second + rl;
                        self.host_win.push((first - lim("db_pre", PRE), first + nck + lim("db_post", POST), nib));
                        self.frac_rd[nib] = frac * tck / 64;
                    }
                }
            }
            code::PDE => {
                self.pd = true;
            }
            _ => {}
        }
    }

    fn drive(&mut self) {
        let cyc = self.cyc;
        let mut o = DbOut { dram_oe: [false; 2], host_oe: [false; 2], nt_term: false, pd: self.pd, dq_fb: None, frac_wr_ps: self.frac_wr, frac_rd_ps: self.frac_rd, dly_rd_ps: 0 };
        if !self.reset && !self.train {
            for &(a, b, n) in &self.dram_win {
                if cyc >= a && cyc < b {
                    o.dram_oe[n] = true;
                }
            }
            for &(a, b, n) in &self.host_win {
                if cyc >= a && cyc < b {
                    o.host_oe[n] = true;
                }
            }
            o.nt_term = cyc == self.nt_until && self.cfg.fault != Some(DbFault::NoNtTerm);
            if self.pd && self.cfg.fault != Some(DbFault::PdDrivers) {
                o.dram_oe = [false; 2];
                o.host_oe = [false; 2];
            }
        }
        if self.train {
            o.dq_fb = self.fb;
        }
        let (_, hi) = self.cfg.tpdm_ps();
        o.dly_rd_ps = if let Some(d) = self.cfg.dly_ps {
            d
        } else if self.cfg.fault == Some(DbFault::SlowRd) {
            hi + 150
        } else {
            (self.cfg.tpdm_ps().0 + hi) / 2
        };
        self.out = o;
        self.dram_win.retain(|w| w.1 + 4 > cyc);
        self.host_win.retain(|w| w.1 + 4 > cyc);
    }
}
