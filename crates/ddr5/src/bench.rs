// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level bench: drives a [`Device`] with a free-running clock, command frames (1N / 2N), write data and strobes, and logs
//! the device outputs. Used by the tests; it is the Rust twin of the SV reference controller's BFM.

use crate::command::{self as c, BankAddr};
use crate::config::Config;
use crate::device::{Device, Options};
use crate::pins::{Bits, PinsIn, PinsOut};

#[derive(Clone, Copy, Debug)]
enum Ev {
    Reset(bool),
    Cs(bool),
    Ca(u16),
    CaX,
    Dq(Bits),
    Dm(Bits),
    Dqs(Option<bool>),
}

pub struct Bench {
    pub dev: Device,
    pub tck: i64,
    pub pins: PinsIn,
    pub log: Vec<(i64, PinsOut)>,
    /// Next unfilled cycle (cycle n rises at (n + 1) * tck).
    pub cyc: i64,
    t: i64,
    ev: Vec<(i64, u64, Ev)>,
    seq: u64,
    ck_hi: bool,
    pub keep_log: bool,
    last_ca: u16,
    rise_k: i64,
    opt_div: i64,
    /// Test hooks: drive this write preamble length (tCK) instead of MR8's; make this write UI's DQ unknown.
    pub wpre_override: Option<i64>,
    pub x_ui: Option<usize>,
    /// Off-grid clock (picosecond-exact tests): all clock edges from now on are `skew` ps later than the nominal grid (see [`Bench::shift_clock`]).
    skew: i64,
    last_rise_t: i64,
    /// End of the last driven write burst and the sequence numbers of its static tail events (postamble low, DQS Z, DQ and DM unknown), kept so
    /// that a following burst can take them over (JESD79-5 4.5.2 write interamble).
    wr_tail: Option<(i64, [u64; 4])>,
}

impl Bench {
    pub fn new(cfg: Config) -> Bench {
        Bench::with_options(cfg, Options::default())
    }

    pub fn with_options(cfg: Config, opt: Options) -> Bench {
        // CS_n is low before RESET_n rises (tINIT2)
        let pins = PinsIn { cs_n: Bits::known(0), ..PinsIn::default() };
        let tck = cfg.tck_ps;
        Bench { dev: Device::with_options(cfg, opt), tck, pins, log: vec![], cyc: 0, t: -1, ev: vec![], seq: 0, ck_hi: false, keep_log: true, last_ca: 0x3ff, rise_k: 0, opt_div: opt.init_div, wpre_override: None, x_ui: None, skew: 0, last_rise_t: 0, wr_tail: None }
    }

    pub fn rise(&self, cyc: i64) -> i64 {
        (cyc + 1) * self.tck + self.skew
    }

    /// Move every clock edge from the next one on by `dps` picoseconds (negative = earlier): the period before the next edge changes by `dps`.
    /// Call it between two `cycle`s; the picosecond-exact tests use it to place two command edges exactly `L` or `L - 1` ps apart
    /// (the average period must stay inside tCK(avg): use a configured tCK a little above the grade minimum).
    pub fn shift_clock(&mut self, dps: i64) {
        self.skew += dps;
    }

    fn sched(&mut self, t: i64, e: Ev) {
        self.seq += 1;
        self.ev.push((t, self.seq, e));
    }

    /// Run the simulation up to and including time `tend`.
    pub fn run_until(&mut self, tend: i64) {
        loop {
            let next_clk = if self.ck_hi { self.last_rise_t + self.tck / 2 } else { self.t_next_rise() };
            let next_ev = self.ev.iter().map(|e| e.0).min().unwrap_or(i64::MAX);
            let tn = next_clk.min(next_ev);
            if tn > tend {
                break;
            }
            // events at tn in scheduling order
            let mut now: Vec<(u64, Ev)> = self.ev.iter().filter(|e| e.0 == tn).map(|e| (e.1, e.2)).collect();
            now.sort_by_key(|e| e.0);
            self.ev.retain(|e| e.0 != tn);
            for (_, e) in now {
                self.apply(e);
            }
            if next_clk == tn {
                self.ck_hi = !self.ck_hi;
                if self.ck_hi {
                    self.rise_k += 1;
                    self.last_rise_t = tn;
                }
                self.pins.ck_t = Bits::bit(self.ck_hi);
                self.pins.ck_c = Bits::bit(!self.ck_hi);
            }
            self.t = tn;
            let o = self.dev.eval(tn, &self.pins);
            if self.keep_log {
                self.log.push((tn, o));
            }
        }
    }

    fn t_next_rise(&self) -> i64 {
        (self.rise_k + 1) * self.tck + self.skew
    }

    fn apply(&mut self, e: Ev) {
        match e {
            Ev::Reset(v) => self.pins.reset_n = Bits::bit(v),
            Ev::Cs(v) => self.pins.cs_n = Bits::bit(!v),
            Ev::Ca(f) => self.pins.ca = Bits::known(f as u32),
            Ev::CaX => self.pins.ca = Bits::x(14),
            Ev::Dq(b) => self.pins.dq = b,
            Ev::Dm(b) => self.pins.dm_n = b,
            Ev::Dqs(Some(l)) => {
                self.pins.dqs_t = Bits::known(if l { 3 } else { 0 });
                self.pins.dqs_c = Bits::known(if l { 0 } else { 3 });
            }
            Ev::Dqs(None) => {
                self.pins.dqs_t = Bits::x(2);
                self.pins.dqs_c = Bits::x(2);
            }
        }
    }

    /// Schedule RESET_n at an absolute time (ps) for the initialization tests.
    pub fn reset_at(&mut self, t: i64, level: bool) {
        self.sched(t, Ev::Reset(level));
    }

    /// Schedule the DQS pair at an absolute time (ps): Some(level) drives DQS_t = level, None = unknown.
    pub fn dqs_at(&mut self, t: i64, level: Option<bool>) {
        self.sched(t, Ev::Dqs(level));
    }

    /// Schedule CS_n at an absolute time (ps): `low` = asserted.
    pub fn cs_at(&mut self, t: i64, low: bool) {
        self.sched(t, Ev::Cs(low));
    }

    // ------------------------------------------------------------------ frames
    /// Drive one cycle: CS_n low/high and the CA frame (`None` holds the previous CA value).
    pub fn cycle(&mut self, cs_low: bool, ca: Option<u16>) {
        let r = self.rise(self.cyc);
        self.run_until(r - self.tck / 2 - 1);
        let t = r - self.tck / 4;
        self.sched(t, Ev::Cs(cs_low));
        let f = ca.unwrap_or(self.last_ca);
        self.last_ca = f;
        self.sched(t, Ev::Ca(f));
        self.cyc += 1;
    }

    /// One cycle with CS_n low and unknown CA.
    pub fn cycle_ca_x(&mut self) {
        let r = self.rise(self.cyc);
        self.run_until(r - self.tck / 2 - 1);
        let t = r - self.tck / 4;
        self.sched(t, Ev::Cs(true));
        self.sched(t, Ev::CaX);
        self.cyc += 1;
    }

    /// A write with write CRC: `uis` (16 words) followed by the two CRC UIs computed per nibble (4.37.1); `corrupt` flips CRC bit 0.
    pub fn wr_crc(&mut self, bank: BankAddr, col: u32, uis: &[u16], corrupt: bool) -> i64 {
        let w = self.dev.config().width.bits();
        let (mut c0, mut c1) = (0u16, 0u16);
        for n in 0..w / 4 {
            let c = crate::crc::crc8(crate::crc::nibble_data(uis, n, false)) as u16;
            c0 |= (c & 0xf) << (4 * n);
            c1 |= (c >> 4) << (4 * n);
        }
        if corrupt {
            c0 ^= 1;
        }
        let mut all = uis.to_vec();
        all.push(c0);
        all.push(c1);
        self.wr(bank, col, false, false, false, &all, None)
    }

    pub fn idle(&mut self, n: i64) {
        for _ in 0..n {
            self.cycle(false, None);
        }
    }

    /// Idle until the cycle with index `cyc`.
    pub fn idle_to(&mut self, cyc: i64) {
        while self.cyc < cyc {
            self.cycle(false, None);
        }
    }

    pub fn is_2n(&self) -> bool {
        self.dev.is_2n()
    }

    /// Issue a one-cycle command; returns the device time of the command edge.
    pub fn cmd1(&mut self, f: u16) -> i64 {
        if self.is_2n() && self.dev.state() != crate::device::RankState::InitWait {
            self.cycle(false, Some(f));
            let r = self.rise(self.cyc);
            self.cycle(true, Some(f));
            r
        } else {
            let r = self.rise(self.cyc);
            self.cycle(true, Some(f));
            r
        }
    }

    /// Issue a two-cycle command; returns the device time of the first-cycle edge.
    pub fn cmd2(&mut self, f: (u16, u16)) -> i64 {
        if self.is_2n() {
            self.cycle(false, Some(f.0));
            let r = self.rise(self.cyc);
            self.cycle(true, Some(f.0));
            self.cycle(false, Some(f.1));
            self.cycle(false, Some(f.1));
            r
        } else {
            let r = self.rise(self.cyc);
            self.cycle(true, Some(f.0));
            self.cycle(false, Some(f.1));
            r
        }
    }

    /// A single-cycle-CS or multi-cycle-CS MPC/VrefCA/VrefCS frame: CA held 3 cycles before, CS_n low `len` cycles, CA held 3 after.
    pub fn multi(&mut self, f: u16, len: i64) -> i64 {
        for _ in 0..3 {
            self.cycle(false, Some(f));
        }
        let r = self.rise(self.cyc);
        for _ in 0..len {
            self.cycle(true, Some(f));
        }
        for _ in 0..3 {
            self.cycle(false, Some(f));
        }
        r
    }

    pub fn mpc(&mut self, op: u8) -> i64 {
        let f = c::enc_mpc(op);
        if self.dev.mr.cs_single() { self.cmd1(f) } else { self.multi(f, 4) }
    }

    pub fn mrw(&mut self, ma: u8, op: u8) -> i64 {
        self.cmd2(c::enc_mrw(ma, op, false))
    }

    pub fn mrr(&mut self, ma: u8) -> i64 {
        self.cmd2(c::enc_mrr(ma))
    }

    pub fn act(&mut self, bank: BankAddr, row: u32) -> i64 {
        self.cmd2(c::enc_act(bank, row))
    }

    pub fn pre(&mut self, bank: BankAddr) -> i64 {
        self.cmd1(c::enc_prepb(bank))
    }

    pub fn rd(&mut self, bank: BankAddr, col: u32, ap: bool, alt: bool) -> i64 {
        self.cmd2(c::enc_rd(bank, col, ap, alt))
    }

    /// Issue a write and drive its data: `uis` are the DQ words (UI0..), `dm` the DM_n words (None = all high), with the
    /// preamble of MR8 and `dqs_off_ps` added to the strobe/data timing.
    #[allow(clippy::too_many_arguments)]
    pub fn wr(&mut self, bank: BankAddr, col: u32, ap: bool, alt: bool, partial: bool, uis: &[u16], dm: Option<&[u8]>) -> i64 {
        let f = c::enc_wr(bank, col, ap, alt, partial);
        let t = self.cmd2(f);
        self.drive_write(t, uis, dm, 0);
        t
    }

    /// Drive write data for a write whose command edge was at `tcmd`.
    pub fn drive_write(&mut self, tcmd: i64, uis: &[u16], dm: Option<&[u8]>, dqs_off: i64) {
        let wl = self.dev.wl();
        let start = tcmd + wl * self.tck + dqs_off;
        let ui = self.tck / 2;
        let pre = self.wpre_override.unwrap_or(self.dev.mr.wpre_tck().unwrap_or(2));
        let pat: Vec<bool> = match pre {
            2 => vec![false, false, true, false],
            3 => vec![false, false, false, false, true, false],
            _ => vec![false, false, false, false, true, false, true, false],
        };
        // DQS low before the preamble, then the pattern, then toggling UIs, then low postamble and Z
        let t0 = start - pat.len() as i64 * ui;
        let n = uis.len() as i64;
        // Write interamble (4.5.2): with tCCD = BL/2 the postamble of the first burst and the preamble of the second disappear (seamless DQS
        // latching edges); with a larger command interval a postamble and a preamble that overlap leave the toggles, which take precedence over
        // the static levels. The static tail events of the previous burst that fall inside the new burst are therefore dropped, and so are the
        // static preamble events that fall inside the previous burst's toggling. Bursts that start before the previous one has ended (a command
        // interval below tCCD) are driven as they always were.
        let mut keep_from = i64::MIN;
        if let Some((e, seqs)) = self.wr_tail.take() {
            if start >= e && t0 - ui <= e + 2 * ui {
                keep_from = e;
                let first_dqs = std::iter::once(t0 - ui).chain((0..pat.len() as i64).map(|j| t0 + j * ui)).filter(|&t| t >= e).chain(std::iter::once(start)).min().unwrap();
                let first_dq = start - ui / 2;
                let drop: Vec<u64> = seqs.iter().enumerate().filter(|&(i, _)| if i < 2 { e + 2 * ui * i as i64 >= first_dqs } else { e >= first_dq }).map(|(_, &q)| q).collect();
                self.ev.retain(|x| !drop.contains(&x.1));
            }
        }
        if t0 - ui >= keep_from {
            self.sched(t0 - ui, Ev::Dqs(Some(false)));
        }
        for (j, &b) in pat.iter().enumerate() {
            if t0 + j as i64 * ui >= keep_from {
                self.sched(t0 + j as i64 * ui, Ev::Dqs(Some(b)));
            }
        }
        for k in 0..n {
            self.sched(start + k * ui, Ev::Dqs(Some(k % 2 == 0)));
            let dq = if self.x_ui == Some(k as usize) { Bits::x(16) } else { Bits::known(uis[k as usize] as u32) };
            self.sched(start + k * ui - ui / 2, Ev::Dq(dq));
            let d = dm.map_or(0xf_u8, |d| d[k as usize]);
            self.sched(start + k * ui - ui / 2, Ev::Dm(Bits::known((d & 3) as u32)));
        }
        let mut seqs = [0u64; 4];
        self.sched(start + n * ui, Ev::Dqs(Some(false)));
        seqs[0] = self.seq;
        self.sched(start + n * ui + 2 * ui, Ev::Dqs(None));
        seqs[1] = self.seq;
        self.sched(start + n * ui, Ev::Dq(Bits::x(16)));
        seqs[2] = self.seq;
        self.sched(start + n * ui, Ev::Dm(Bits::x(2)));
        seqs[3] = self.seq;
        self.wr_tail = Some((start + n * ui, seqs));
    }

    // ------------------------------------------------------------------ reset / power up
    /// RESET_n sequence with CS_n low (tINIT1, tINIT2, tINIT3) followed by CS_n exit; leaves the device ready for the first command.
    pub fn power_up(&mut self) {
        let div = 1.max(self.dev_init_div());
        let n1 = (200_000_000 / div) / self.tck + 8;
        let n3 = (4_000_000_000 / div) / self.tck + 8;
        let n4 = (2_000_000 / div) / self.tck + 8;
        self.sched(self.tck / 4, Ev::Reset(false));
        for _ in 0..n1 {
            self.cycle(true, None);
        }
        let r = self.rise(self.cyc) - self.tck / 4;
        self.sched(r, Ev::Reset(true));
        for _ in 0..n3 {
            self.cycle(true, None);
        }
        // CS_n high = exit
        self.idle(n4);
        let nx = self.dev.nck("tXPR") + self.dev.nck("tINIT5");
        self.idle(nx + 2);
        self.run_until(self.rise(self.cyc) - self.tck);
    }

    fn dev_init_div(&self) -> i64 {
        self.opt_div
    }
}
