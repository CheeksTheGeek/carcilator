// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level bench for the device model (tests, tools): it owns the WCK / CA / DQ pins of one channel, drives them cycle by cycle with the
//! data eye centred on the WCK edges, and reads the device outputs back per symbol. It has no knowledge of the device internals.
//!
//! One bench WCK cycle: CA and the rising-edge symbol are set a quarter cycle before the rising edge, the falling-edge symbol half a cycle
//! later, so the device samples settled values at both crossings. `hh` numbers half cycles (UIs): the rising edge of bench cycle `n` is
//! `hh = 2n`, the falling edge `2n + 1`; after the CSP of [`Bench::bring_up`] (sent on a multiple of 4 cycles) CK4 cycle `c` covers
//! `hh = 8c .. 8c + 7`.

use crate::ca::*;
use crate::device::*;
use crate::level::Level;
use crate::pam3::*;
use crate::profile::*;
use crate::rules::Violation;
use std::collections::HashMap;

pub struct Bench {
    pub dev: Device,
    pub t: u64,
    /// WCK period in use (ps).
    pub twck: u64,
    /// Number of WCK cycles issued.
    pub n: i64,
    pub pins: PinsIn,
    pub out: PinsOut,
    plan: HashMap<i64, [Level; 11]>,
    pub outlog: HashMap<i64, PinsOut>,
    pub cabi_en: bool,
    pub par_en: bool,
    pub all_violations: Vec<Violation>,
    /// CK4 cycle number of frame 0 after the CSP (frames sent so far = `cyc`).
    pub cyc: i64,
    pub fatal_on: bool,
    /// The time from the start of the next cycle to its rising WCK edge (ps), once (default a quarter of the period): shifts that one edge to make an exact period.
    pub head_ps: Option<u64>,
}

/// MR values programmed by [`Bench::bring_up`].
#[derive(Clone, Debug)]
pub struct Lats {
    pub rl: u32,
    pub dqerl: u32,
    pub wl: u32,
    pub wrcrc2err: u32,
    pub ras: u32,
    pub wr: u32,
    pub rtpsb: u32,
}

impl Bench {
    /// A bench around a device with shortened power-up waits (tINIT1 / tINIT2).
    pub fn new(mut cfg: Config) -> Bench {
        if cfg.options.init.tinit1_ps == 0 {
            cfg.options.init = InitWaits { tinit1_ps: 50_000, tinit2_ps: 50_000 };
        }
        let dev = Device::new(cfg);
        Bench {
            dev,
            t: 0,
            twck: 1000,
            n: 0,
            pins: PinsIn::default(),
            out: PinsOut::default(),
            plan: HashMap::new(),
            outlog: HashMap::new(),
            cabi_en: true,
            par_en: false,
            all_violations: Vec::new(),
            cyc: 0,
            fatal_on: false,
            head_ps: None,
        }
    }

    pub fn eval(&mut self) {
        self.out = self.dev.eval(self.t, &self.pins);
        let v = self.dev.take_violations();
        self.all_violations.extend(v);
    }

    pub fn advance(&mut self, ps: u64) {
        self.t += ps;
    }

    /// One WCK cycle with the CA pins `ca` and the DQ plan; returns nothing, outputs are logged per hh.
    pub fn cycle(&mut self, ca: [Level; 5]) {
        let tw = self.twck;
        self.pins.ca = ca;
        let hr = 2 * self.n;
        if let Some(d) = self.plan.remove(&hr) {
            self.pins.dq = d;
        } else {
            self.pins.dq = [Level::X; 11];
        }
        self.eval();
        let head = self.head_ps.take().unwrap_or(tw / 4);
        self.advance(head);
        self.pins.wck_t = Some(true);
        self.pins.wck_c = Some(false);
        self.eval();
        self.outlog.insert(hr, self.out);
        self.advance(tw / 4);
        if let Some(d) = self.plan.remove(&(hr + 1)) {
            self.pins.dq = d;
        } else {
            self.pins.dq = [Level::X; 11];
        }
        self.eval();
        self.advance(tw / 4);
        self.pins.wck_t = Some(false);
        self.pins.wck_c = Some(true);
        self.eval();
        self.outlog.insert(hr + 1, self.out);
        self.advance(tw - 3 * (tw / 4));
        self.n += 1;
    }

    pub fn hi(&mut self, cycles: i64) {
        for _ in 0..cycles {
            self.cycle([Level::P1; 5]);
        }
    }

    /// Drive one 4-cycle frame (logical bits already composed with CABI / CAPAR).
    pub fn frame(&mut self, f: &Frame) {
        for c in 0..4 {
            self.cycle(f[c]);
        }
        self.cyc += 1;
    }

    pub fn nop_frames(&mut self, n: i64) {
        let f = compose(&[[true; 5]; 4], self.cabi_en, self.par_en);
        for _ in 0..n {
            self.frame(&f);
        }
    }

    /// NOP frames until the next frame to be sent is CK4 cycle `c`.
    pub fn idle_to(&mut self, c: i64) {
        assert!(self.cyc <= c, "bench is already past cycle {c} (at {})", self.cyc);
        self.nop_frames(c - self.cyc);
    }

    /// Send a (row, column) command pair whose LAST frame is CK4 cycle `c_last`.
    pub fn send_at(&mut self, c_last: i64, row: &RowCmd, col: &ColCmd) {
        let fr = compose_pair(row, col, self.cabi_en, self.par_en);
        let start = c_last + 1 - fr.len() as i64;
        self.idle_to(start);
        for f in &fr {
            self.frame(f);
        }
    }

    pub fn send(&mut self, row: &RowCmd, col: &ColCmd) -> i64 {
        let fr = compose_pair(row, col, self.cabi_en, self.par_en);
        for f in &fr {
            self.frame(f);
        }
        self.cyc - 1
    }

    pub fn row(&mut self, c_last: i64, row: RowCmd) {
        self.send_at(c_last, &row, &ColCmd::Cnop { two: true });
    }
    pub fn col(&mut self, c_last: i64, col: ColCmd) {
        self.send_at(c_last, &RowCmd::Nop, &col);
    }

    /// Plan the DQ pins of half cycle `hh`.
    pub fn plan_dq(&mut self, hh: i64, dq: [Level; 11]) {
        self.plan.insert(hh, dq);
    }

    /// Plan a PAM3 write burst whose first symbol is at CK4 cycle `start`.
    pub fn plan_pam3(&mut self, start: i64, w: &Pam3Wire) {
        for u in 0..PAM3_UI {
            let d: [Level; 11] = std::array::from_fn(|p| w[p][u]);
            self.plan_dq(8 * start + u as i64, d);
        }
    }

    pub fn plan_nrz(&mut self, start: i64, w: &NrzWire) {
        for u in 0..NRZ_BEATS {
            let mut d = [Level::P1; 11];
            for p in 0..8 {
                d[p] = w.dq[p][u];
            }
            d[10] = w.dqe[u];
            self.plan_dq(8 * start + u as i64, d);
        }
    }

    /// The UIs driven by the device from CK4 cycle `start` (`n` UIs): None where it did not drive the pin.
    pub fn read_ui(&self, start: i64, n: usize, dqe_delay: i64) -> Vec<[Option<Level>; 11]> {
        (0..n as i64)
            .map(|u| {
                std::array::from_fn(|p| {
                    let hh = if p == 10 { 8 * (start + dqe_delay) + u } else { 8 * start + u };
                    self.outlog.get(&hh).and_then(|o| if o.dq_oe >> p & 1 != 0 { Some(o.dq[p]) } else { None })
                })
            })
            .collect()
    }

    /// Decode a PAM3 read burst; None when a pin was not driven.
    pub fn read_pam3(&self, start: i64, dqe_delay: i64) -> Option<Rx> {
        let ui = self.read_ui(start, PAM3_UI, dqe_delay);
        let mut w: Pam3Wire = [[Level::X; PAM3_UI]; 11];
        for u in 0..PAM3_UI {
            for p in 0..11 {
                w[p][u] = ui[u][p]?;
            }
        }
        Some(decode_pam3(&w))
    }

    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.all_violations)
    }

    /// ERR level seen at half cycle `hh`.
    pub fn err_at(&self, hh: i64) -> Option<Level> {
        self.outlog.get(&hh).and_then(|o| if o.err_oe { Some(o.err) } else { None })
    }

    // ------------------------------------------------------------------------------------------------------------------ bring up

    /// Legal latencies for this device configuration (at least the profile minimum of the rate, within the MR ranges).
    pub fn default_lats(tm: &Timings) -> Lats {
        Lats { rl: tm.rl_min, dqerl: 2, wl: tm.wl_min, wrcrc2err: tm.wrcrc2err_min, ras: (tm.tras_min as u32).max(4), wr: (tm.twr as u32).max(4), rtpsb: (tm.trtpsb as u32).max(4) }
    }

    /// Reset, straps, WCK start, CA training exit, CSP and the mode register programming of a normal start (§3.1). `mrs` lists the extra
    /// (mr, opcode) writes after the latency registers. Leaves the bench in normal operation with `cyc` the next frame.
    pub fn bring_up(&mut self, lats: &Lats, extra: &[(u8, u16)]) {
        self.to_csp();
        self.program(lats, extra);
    }

    /// RESET_n low with the straps, then high; returns the time of the rising edge. WCK_t is low and WCK_c high.
    pub fn power_to_rise(&mut self) -> u64 {
        self.pins.reset_n = Some(false);
        self.pins.wck_t = Some(false);
        self.pins.wck_c = Some(true);
        self.pins.ca = [Level::P1; 5];
        self.eval();
        self.advance(self.dev.config().options.init.tinit1_ps + 20_000);
        self.eval();
        self.pins.reset_n = Some(true);
        self.eval();
        self.t
    }

    /// Power-up through the end of CATX: WCK starts after tINIT2 at the slow initialisation rate (<= 2 GHz), 408 cycles, CA activity, CATX.
    pub fn power_to_catx(&mut self) {
        self.power_to_rise();
        self.advance(self.dev.config().options.init.tinit2_ps + 5_000);
        self.twck = 1000;
        for _ in 0..(400 + 8) {
            self.cycle([Level::P1; 5]);
        }
        self.ca_train_and_catx();
    }

    /// In CA training: a few cycles of CA activity (one pin high at least every 12 cycles), then CATX (16 cycles of CA[4:0] low).
    pub fn ca_train_and_catx(&mut self) {
        for i in 0..24 {
            let mut ca = [Level::M1; 5];
            ca[i % 5] = Level::P1;
            ca[(i + 2) % 5] = Level::P1;
            self.cycle(ca);
        }
        for _ in 0..16 {
            self.cycle([Level::M1; 5]);
        }
    }

    /// Power-up, straps, WCK start at the slow initialisation rate, CA training, CATX and the CSP; returns the CK4 cycle of the CSP frame.
    pub fn to_csp(&mut self) -> i64 {
        self.power_to_catx();
        self.nop2_and_csp()
    }

    /// After CATX: NOP2 for tCATX, then the CSP on a multiple of 4 cycles; returns the CK4 cycle of the CSP frame.
    pub fn nop2_and_csp(&mut self) -> i64 {
        let tcatx = self.dev.timings().tcatx;
        // NOP2 for tCATX, then CSP on a multiple of 4 cycles
        let pad = 4 * tcatx + 8;
        for _ in 0..pad {
            self.cycle([Level::P1; 5]);
        }
        while self.n % 4 != 0 {
            self.cycle([Level::P1; 5]);
        }
        let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
        for c in 0..4 {
            self.cycle(csp[c].map(Level::from_bit));
        }
        self.cyc = (self.n) / 4;
        // CK4 cycle c covers hh = 8c .. 8c + 7 (n is a multiple of 4 here)
        self.cyc - 1
    }

    /// The Sleep of the WCK frequency change sequence (§6.17, §3.1 steps 7 and 14): SLE, RNOP2 / CNOP2 for tCPDED, the sleep time, WCK stopped and restarted at `new_twck` (ps),
    /// the CA0 low pulse of tSLX, RNOP2 / CNOP2 for tCSP_PRE (+ tSLXFC when the MR12 frequency code changed) and the CSP; leaves the bench in normal operation (SLX2CAT = 1 is
    /// needed: MR0 OP5 = 1B, no CA training). `cyc` is the CK4 cycle after the CSP.
    pub fn sleep_retune(&mut self, new_twck: u64) {
        let tm = self.dev.timings().clone();
        let c = self.cyc + 3;
        self.row(c, RowCmd::Sle);
        self.nop_frames(24);
        let enter = self.dev.sleep_entered_at();
        self.advance((enter + tm.tsleep as u64 * tm.tck4_ps).saturating_sub(self.t) + 1000);
        self.twck = new_twck;
        self.pins.ca[0] = Level::M1;
        self.eval();
        self.advance(tm.tslx as u64 * tm.tck4_ps);
        self.pins.ca[0] = Level::P1;
        self.eval();
        // WCK runs again (the new rate) with RNOP2 / CNOP2 for tCSP_PRE + tSLXFC, then the CSP on a multiple of 4 cycles
        let wait = tm.tcsp_pre as u64 * tm.tck4_ps + tm.tslxfc_ps as u64 + 8 * tm.tck4_ps;
        for _ in 0..(wait / new_twck + 1) {
            self.cycle([Level::P1; 5]);
        }
        while self.n % 4 != 0 {
            self.cycle([Level::P1; 5]);
        }
        let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
        for c in 0..4 {
            self.cycle(csp[c].map(Level::from_bit));
        }
        self.cyc = self.n / 4;
    }

    /// The mode register programming of a normal start after the CSP: latencies, rate, the extra writes, MR0 (PAM3 on) last. The device starts at the initialisation WCK
    /// rate (1 GHz); the operating rate is reached the way §3.1 step 14 and §6.17 prescribe: the MR12 code is written, the channel sleeps, WCK is restarted at the
    /// operating rate and the exit is followed by a CSP.
    pub fn program(&mut self, lats: &Lats, extra: &[(u8, u16)]) {
        let tpost = self.dev.timings().tcsp_post;
        self.nop_frames(tpost + 2);
        let cfg = self.dev.config().clone();
        let mut mrs: Vec<(u8, u16)> = vec![
            (1, (lats.rl | lats.dqerl << 8) as u16),
            (2, (lats.wl | lats.wrcrc2err << 7) as u16),
            (3, lats.ras as u16),
            (4, (lats.wr | lats.rtpsb << 8) as u16),
            (12, (cfg.mr12_code() as u16) << 4),
        ];
        mrs.extend(extra.iter().copied().filter(|e| e.0 != 0));
        mrs.push((0, 1 << 5));
        let mr0 = extra.iter().find(|e| e.0 == 0).map(|e| e.1).unwrap_or(0) | 1 << 8;
        self.write_mrs(&mrs);
        let t15 = 2 * self.dev.timings().tmod + 2;
        self.nop_frames(t15);
        self.sleep_retune(cfg.twck_ps as u64);
        let tpost = self.dev.timings().tcsp_post;
        self.nop_frames(tpost + 2);
        self.write_mrs(&[(0, mr0)]);
        self.nop_frames(4);
    }

    fn write_mrs(&mut self, mrs: &[(u8, u16)]) {
        for &(mr, op) in mrs {
            let c = self.cyc + 1;
            self.row(c + 1, RowCmd::Mrs { mr, op });
            if mr == 15 {
                self.par_en = op & 1 != 0;
            }
            let t = self.dev.timings().tmod;
            self.nop_frames(t + 2);
        }
    }
}
