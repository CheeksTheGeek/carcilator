// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal LPDDR4X-NVM host at the pins, in Rust: CK at tCK, two-cycle commands centred on CK rising edges, a SPI master at bit level,
//! and read sampling at the device's output edges. Used by the scenario, KAT and CHK tests. CK_t and CK_c change in separate evaluations
//! (the contract of `Device::eval` under a simulator).
#![allow(dead_code)]

use lpddr4x_nvm::command::{in_set, Cycle, Fields};
use lpddr4x_nvm::generated::CMD_ROWS;
use lpddr4x_nvm::spec::{CmdRow, Proto, Tok};
use lpddr4x_nvm::{BlSupport, Bits, Config, Device, PinsIn, PinsOut, ReadProto, Rule, Violation};

pub mod spi;

/// Slow and fast clocks used by the CHK suite: the slow clock is the 533 grade's minimum (the nCK arm of every max() binds), the fast one
/// is the 4266 grade's (the ns arm binds).
pub const SLOW: (u32, u32) = (533, 3750);
pub const FAST: (u32, u32) = (4266, 468);

pub fn rl_code_for(tck: u32) -> u8 {
    lpddr4x_nvm::generated::GRADES.iter().position(|g| tck >= g.tck_min_ps).unwrap_or(7) as u8
}

pub struct Bench {
    pub dev: Device,
    pub p: PinsIn,
    pub t: u64,
    pub tck: u64,
    pub next_rise: u64,
    pub viol: Vec<Violation>,
    /// Outputs after every clock crossing: (time, outputs).
    pub log: Vec<(u64, PinsOut)>,
    pub proto: ReadProto,
    pub bl: u32,
    pub cfg: Config,
    pub spi_t_last_cs_rise: u64,
    pub spi_reading: bool,
    pub out: PinsOut,
    /// Time of a falling CK edge not yet driven (the rise of a half cycle run by `advance_to`).
    pub half: Option<u64>,
}

pub fn cfg_for(proto: ReadProto, bl: BlSupport, mbit: u64, rate: u32, tck: u32) -> Config {
    Config::new(proto, bl, mbit, rate, tck).expect("config")
}

impl Bench {
    pub fn new(cfg: Config) -> Bench {
        let tck = cfg.tck_ps as u64;
        let proto = cfg.proto;
        Bench {
            dev: Device::new(cfg),
            p: PinsIn::default(),
            t: 0,
            tck,
            next_rise: 1000,
            viol: Vec::new(),
            log: Vec::new(),
            proto,
            bl: 16,
            cfg,
            spi_t_last_cs_rise: 0,
            spi_reading: false,
            out: PinsOut::default(),
            half: None,
        }
    }

    /// A powered-up, trained-enough device ready for commands: the full reset / initialization sequence of §3.3.1 with the minimum waits
    /// (the power ramp is not simulated), RL programmed for the clock.
    pub fn up(cfg: Config) -> Bench {
        let mut b = Bench::new(cfg);
        b.power_up();
        b.mrw(2, rl_code_for(cfg.tck_ps));
        b.idle(100_000.max(12 * cfg.tck_ps as u64));
        b.clear_violations();
        b
    }

    pub fn ev(&mut self) -> PinsOut {
        let o = self.dev.eval(self.t, &self.p);
        self.viol.extend(self.dev.take_violations());
        self.out = o;
        o
    }

    pub fn clear_violations(&mut self) {
        self.viol.clear();
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    #[track_caller]
    pub fn assert_clean(&self) {
        assert!(self.viol.is_empty(), "unexpected violations: {:#?}", self.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }

    #[track_caller]
    pub fn assert_only(&self, r: Rule) {
        let got = self.rules();
        assert_eq!(got, vec![r], "expected exactly {r:?}, got {:#?}", self.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }

    /// Drive the falling edge left pending by `advance_to`.
    pub fn flush_half(&mut self) {
        if let Some(f) = self.half.take() {
            self.t = self.t.max(f);
            self.ck_edge(false);
        }
    }

    /// Run the clock (DES, CS low) up to and including every edge at or before `t_abs`, leaving time at `t_abs`: a following `set` lands
    /// between two clock edges at picosecond resolution.
    pub fn advance_to(&mut self, t_abs: u64) {
        if self.p.cs.val & 1 == 1 && self.half.is_none() {
            // a command's CS is released between the edges
            self.p.cs = Bits::known(0);
            self.ev();
        }
        loop {
            if let Some(f) = self.half {
                if f <= t_abs {
                    self.t = f;
                    self.half = None;
                    self.ck_edge(false);
                    continue;
                }
                break;
            }
            if self.next_rise <= t_abs {
                let tr = self.next_rise;
                self.t = tr;
                self.ck_edge(true);
                self.half = Some(tr + self.tck / 2);
                self.next_rise = tr + self.tck;
                continue;
            }
            break;
        }
        self.t = self.t.max(t_abs);
    }

    /// Run `n` rises (DES) and stop right after the last one with its falling edge pending: time = that rise.
    pub fn quiet(&mut self, n: u64) {
        let t = self.next_rise + (n - 1) * self.tck;
        self.advance_to(t);
    }

    pub fn cke_set(&mut self, v: bool) {
        self.set(|p| p.cke = Bits::known(v as u32));
    }

    /// Advance time (no evaluation).
    pub fn at(&mut self, t: u64) {
        assert!(t >= self.t, "time goes backwards: {t} < {}", self.t);
        self.t = t;
    }

    /// Jump time with the clock stopped (CKE low or before the interface is up).
    pub fn wait_ps(&mut self, ps: u64) {
        self.flush_half();
        self.t += ps;
    }

    /// DES cycles for at least `ps` picoseconds (the clock keeps running).
    pub fn idle(&mut self, ps: u64) {
        let end = self.t.max(self.next_rise.saturating_sub(self.tck)) + ps;
        while self.next_rise < end {
            self.cycle(false, 0);
        }
    }

    pub fn set(&mut self, f: impl FnOnce(&mut PinsIn)) -> PinsOut {
        f(&mut self.p);
        self.ev()
    }

    // ---------------------------------------------------------------------------------------------------------------- clock
    fn ck_edge(&mut self, rise: bool) {
        if rise {
            self.p.ck_t = Bits::known(1);
            self.ev();
            self.p.ck_c = Bits::known(0);
        } else {
            self.p.ck_t = Bits::known(0);
            self.ev();
            self.p.ck_c = Bits::known(1);
        }
        let o = self.ev();
        self.log.push((self.t, o));
    }

    /// One clock period with `cs`/`ca` (CA5..CA0 as a number) sampled at its rising edge.
    pub fn cycle(&mut self, cs: bool, ca: u8) -> PinsOut {
        self.flush_half();
        let need = self.tck / 4;
        if self.next_rise < self.t + 1 {
            self.next_rise = self.t + 1;
        }
        let tr = self.next_rise;
        self.t = (tr - need).max(self.t);
        self.p.cs = Bits::known(cs as u32);
        self.p.ca = Bits::known(ca as u32 & 0x3F);
        self.ev();
        self.t = tr;
        self.ck_edge(true);
        let after_rise = self.log.last().expect("log").1;
        self.t = tr + self.tck / 2;
        self.ck_edge(false);
        self.next_rise = tr + self.tck;
        after_rise
    }

    pub fn cyc7(&mut self, c: Cycle) {
        let ca = (0..6).fold(0u8, |a, i| a | (c[i + 1] as u8) << i);
        self.cycle(c[0], ca);
    }

    pub fn des(&mut self, n: u32) {
        for _ in 0..n {
            self.cycle(false, 0);
        }
    }

    /// DES cycles until `ps` picoseconds have elapsed since `t0`.
    pub fn des_until(&mut self, t_abs: u64) {
        while self.next_rise < t_abs {
            self.cycle(false, 0);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- commands
    fn set_proto(&self) -> Proto {
        self.proto.cmd_set(self.bl)
    }

    pub fn row_of(&self, abbr: &str) -> &'static CmdRow {
        let set = self.set_proto();
        CMD_ROWS.iter().find(|r| r.abbr == abbr && in_set(r.proto, set) && (r.proto == set || r.proto == Proto::Common || (set == Proto::ModifiedPre && r.proto == Proto::Modified))).unwrap_or_else(|| panic!("no row {abbr} in {set:?}"))
    }

    pub fn enc(toks: &[Tok; 7], f: &Fields) -> Cycle {
        let mut c = [false; 7];
        for (i, t) in toks.iter().enumerate() {
            c[i] = match t {
                Tok::H => true,
                Tok::L | Tok::X | Tok::V => false,
                Tok::R(n) => (f.row >> n) & 1 == 1,
                Tok::Ba(n) => (f.bank >> n) & 1 == 1,
                Tok::C(n) => (f.col >> n) & 1 == 1,
                Tok::Op(n) => (f.op >> n) & 1 == 1,
                Tok::Ma(n) => (f.ma >> n) & 1 == 1,
            };
        }
        c
    }

    /// Two cycles of the command `abbr` with fields `f`.
    pub fn cmd(&mut self, abbr: &str, f: Fields) {
        let r = self.row_of(abbr);
        let c1 = Self::enc(&r.c1, &f);
        let c2 = Self::enc(&r.c2, &f);
        self.cyc7(c1);
        self.cyc7(c2);
    }

    /// ACT-1 + ACT-2 without a PRE-ACTIVATE.
    pub fn act_plain(&mut self, bank: u8, row: u32) {
        let f = Fields { bank, row, ..Default::default() };
        self.cmd("ACT1", f);
        self.cmd("ACT2", f);
    }

    /// A cycle with arbitrary (possibly unknown) CS and CA.
    pub fn cycle_raw(&mut self, cs: Bits, ca: Bits) {
        self.flush_half();
        let need = self.tck / 4;
        if self.next_rise < self.t + need + 1 {
            self.next_rise = self.t + need + 1;
        }
        let tr = self.next_rise;
        self.t = tr - need;
        self.p.cs = cs;
        self.p.ca = ca;
        self.ev();
        self.t = tr;
        self.ck_edge(true);
        self.t = tr + self.tck / 2;
        self.ck_edge(false);
        self.next_rise = tr + self.tck;
    }

    /// A cycle with an explicit high and low time of CK (ps).
    pub fn cycle_duty(&mut self, cs: bool, ca: u8, high: u64, low: u64) {
        self.flush_half();
        let need = self.tck / 4;
        if self.next_rise < self.t + need + 1 {
            self.next_rise = self.t + need + 1;
        }
        let tr = self.next_rise;
        self.t = tr - need;
        self.p.cs = Bits::known(cs as u32);
        self.p.ca = Bits::known(ca as u32 & 0x3F);
        self.ev();
        self.t = tr;
        self.ck_edge(true);
        self.t = tr + high;
        self.ck_edge(false);
        self.next_rise = tr + high + low;
    }

    /// Change the clock period used by the following cycles.
    pub fn set_period(&mut self, tck: u64) {
        self.next_rise = self.next_rise + tck - self.tck;
        self.tck = tck;
    }

    pub fn act(&mut self, bank: u8, row: u32) {
        let f = Fields { bank, row, ..Default::default() };
        if self.proto == ReadProto::ModifiedPre {
            self.cmd("PRE", f);
        }
        self.cmd("ACT1", f);
        self.cmd("ACT2", f);
    }

    /// RD-1 + CAS-2 (the Legacy protocol also carries the low row bits here).
    pub fn rd(&mut self, bank: u8, row: u32, col: u32) {
        let f = Fields { bank, row, col, ..Default::default() };
        self.cmd("RD1", f);
        self.cmd("RD2", f);
    }

    pub fn nvr(&mut self, rbits: u32) {
        let f = Fields { row: rbits, ..Default::default() };
        self.cmd("NVR1", f);
        self.cmd("NVR2", f);
    }

    pub fn mrw(&mut self, ma: u8, val: u8) {
        self.cmd("MRW1", Fields { ma, op: val & 0x80, ..Default::default() });
        self.cmd("MRW2", Fields { op: val & 0x7F, ..Default::default() });
        if ma == 1 {
            self.bl = if val & 3 == 1 { 32 } else { 16 };
        }
    }

    pub fn mrr(&mut self, ma: u8) {
        self.cmd("MRR1", Fields { ma, ..Default::default() });
        self.cmd("CAS2", Fields::default());
    }

    pub fn mpc(&mut self, op7: u8) {
        self.cmd("MPC", Fields { op: op7 & 0x7F, ..Default::default() });
    }

    pub fn mpc_dqcal(&mut self) {
        self.mpc(0b100_0011);
        self.cmd("CAS2", Fields::default());
    }

    /// The beats driven on DQ / ECCO after the cycles run so far: (dq, dq_unk, ecco, ecco_unk) in order of the output log entries whose
    /// DQ is driven.
    pub fn beats(&self) -> Vec<(u16, u16, u8, u8)> {
        self.log.iter().filter(|(_, o)| o.dq_oe == 0xFFFF).map(|(_, o)| (o.dq.val as u16, o.dq.unk as u16, o.ecco.val as u8, o.ecco.unk as u8)).collect()
    }

    pub fn clear_log(&mut self) {
        self.log.clear();
    }

    // ---------------------------------------------------------------------------------------------------------------- power up
    /// The sequence of §3.3.1 steps 1-5 (DEVRST_n, LP4RST_n, CKE) with the minimum waits; returns with the interface ready for any command.
    pub fn power_up(&mut self) {
        let tck = self.tck;
        // clock running while the resets are low
        self.p.ca = Bits::known(0);
        self.t = 1_000;
        self.ev();
        self.des(8);
        // DEVRST_n low >= tINIT1 (1 us) from t = 0, then high
        self.at(2_000_000);
        self.t = 2_000_000;
        self.set(|p| p.devrst_n = Bits::known(1));
        // the LP4RST_n process starts tINIT3 (400 us) later and lasts tLP4RP (100 ns); the clock is stopped meanwhile
        self.t += 400_000_000 + 100_000 + 10_000;
        self.next_rise = self.t + 4 * tck;
        self.des(8);
        self.set(|p| p.lp4rst_n = Bits::known(1));
        // tLP4RH 20 ns, CK valid, then CKE
        self.t += 30_000;
        self.des(6);
        self.next_rise = self.next_rise.max(self.t + tck);
        self.t = self.next_rise - tck / 2;
        self.set(|p| p.cke = Bits::known(1));
        // tXP and tINIT5 (2 us), clock running
        self.idle(2_500_000);
        self.clear_violations();
    }
}
