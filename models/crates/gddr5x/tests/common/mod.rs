// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal GDDR5X controller at the pins, in Rust: an event queue of pin changes (CK, WCK, command, address, DQ) evaluated in time
//! order against the device, with the nominal waveform of docs/design/gddr5x.md GD3 (command / address change a quarter clock before
//! the edge they are sampled at, DQ eyes centred on the WCK crossings). Used by the scenario and CHK tests.
#![allow(dead_code)]

use gddr5x::command::{P_A10, P_A11, P_A12, P_A13, P_A14, P_A15, P_A7, P_A8, P_A9, P_BA0, P_BA1, P_BA2, P_BA3};
use gddr5x::{Bits, CheckMode, Config, Density, Device, Mask, PinsIn, PinsOut, Rule, Width};
use std::collections::BTreeMap;

/// A controller command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C {
    Des,
    Nop,
    Act { bank: u32, row: u32 },
    Rd { bank: u32, col: u32, ap: bool },
    Wr { bank: u32, col: u32, ap: bool, mask: Mask },
    /// WOML / WOMU: only the lower (bytes 0, 1) / upper (bytes 2, 3) half.
    Woml { bank: u32, col: u32, ap: bool },
    Womu { bank: u32, col: u32, ap: bool },
    Pre { bank: u32 },
    PreAll,
    Ref,
    RefPb { bank: u32 },
    Mrs { mr: u32, op: u32 },
    Ldff { pos: u32, dq: u32, dbi: bool, edc: bool },
    Rdtr,
    Wrtr,
    /// CKE_n high with NOP (power-down entry).
    Pde,
    /// CKE_n high with REFRESH encoding (self refresh entry).
    Sre,
    /// CKE_n low (exit) with NOP.
    Pdx,
}

#[derive(Clone, Copy, Debug)]
pub enum Ev {
    CkT(bool),
    Wck(bool),
    /// The quarter-phase WCK of both pairs (QDR mode).
    WckQ(bool),
    Cmd(bool, bool, bool, bool),
    CkeN(bool),
    Ad(u16, bool),
    /// The listed address pins (bit mask of the ten) become X (undriven).
    AdX(u32),
    AbiN(bool),
    Dq(u32, u32, u32),
    Dbi(u32, u32, u32),
    ResetN(bool),
    Strap(bool),
    Mf(bool),
    /// RAS_n becomes X (undriven).
    XRas,
}

pub struct Ctl {
    pub dev: Device,
    pub pins: PinsIn,
    pub t: u64,
    pub tck: u64,
    pub ui: u64,
    /// Time of the next CK_t rising edge slot.
    pub slot: u64,
    heap: BTreeMap<u64, Vec<Ev>>,
    log: Vec<(u64, PinsOut)>,
    /// WCK generator: offset (ps) of the WCK_t rising edges against the CK_t rising edges, running flag, next edge.
    pub wck_off: i64,
    pub wck_on: bool,
    wck_next: u64,
    wck_level: bool,
    wck_pending: i64,
    pub abi: bool,
    /// QDR operating mode of the harness: the controller drives the quarter-phase WCK (`WCK_t` delayed by `q_delay`) and data at tCK / 8.
    pub qdr: bool,
    pub q_on: bool,
    /// Delay of the quarter-phase WCK after each WCK_t / WCK_c edge: tCK / 8 nominally.
    pub q_delay: i64,
    pub cfg: Config,
    pub fast: bool,
    pub last_ref: u64,
}

pub fn cfg(width: Width, density: Density, grade: usize) -> Config {
    let mut c = Config::new(width, false, density, grade);
    c.opts.fast_init_ps = Some(2_000_000);
    c
}

impl Ctl {
    pub fn new(cfg: Config) -> Ctl {
        let tck = cfg.tck_ps as u64;
        let dev = Device::new(cfg.clone());
        let pins = PinsIn { edc_strap: Bits::known((cfg.width == Width::X32) as u32), mf: Bits::known(cfg.mf as u32), cke_n: Bits::known(0), ..PinsIn::default() };
        let mut c = Ctl {
            dev,
            pins,
            t: 0,
            tck,
            ui: tck / 4,
            slot: 0,
            heap: BTreeMap::new(),
            log: Vec::new(),
            wck_off: 0,
            wck_on: false,
            wck_next: 0,
            wck_level: false,
            wck_pending: 0,
            abi: true,
            qdr: false,
            q_on: false,
            q_delay: (tck / 8) as i64,
            cfg,
            fast: true,
            last_ref: 0,
        };
        let o = c.dev.eval(0, &c.pins);
        c.log.push((0, o));
        c
    }

    pub fn x16(&self) -> bool {
        self.cfg.width == Width::X16
    }

    // ------------------------------------------------------------------------------------------ queue
    pub fn push(&mut self, t: u64, e: Ev) {
        self.heap.entry(t).or_default().push(e);
    }

    fn apply(p: &mut PinsIn, e: Ev) {
        match e {
            Ev::CkT(h) => {
                p.ck_t = Bits::bit(h);
                p.ck_c = Bits::bit(!h);
            }
            Ev::WckQ(h) => {
                p.wck01_q = Bits::bit(h);
                p.wck23_q = Bits::bit(h);
            }
            Ev::Wck(h) => {
                p.wck01_t = Bits::bit(h);
                p.wck01_c = Bits::bit(!h);
                p.wck23_t = Bits::bit(h);
                p.wck23_c = Bits::bit(!h);
            }
            Ev::Cmd(cs, ras, cas, we) => {
                let _ = cs;
                p.ras_n = Bits::bit(ras);
                p.cas_n = Bits::bit(cas);
                p.we_n = Bits::bit(we);
            }
            Ev::CkeN(h) => p.cke_n = Bits::bit(h),
            Ev::Ad(v, _) => p.ad = Bits::known(v as u32),
            Ev::AdX(m) => {
                p.ad.unk |= m;
                p.ad.val &= !m;
            }
            Ev::AbiN(h) => p.abi_n = Bits::bit(h),
            Ev::Dq(v, u, m) => {
                p.dq.val = (p.dq.val & !m) | (v & m);
                p.dq.unk = (p.dq.unk & !m) | (u & m);
            }
            Ev::Dbi(v, u, m) => {
                p.dbi_n.val = (p.dbi_n.val & !m) | (v & m);
                p.dbi_n.unk = (p.dbi_n.unk & !m) | (u & m);
            }
            Ev::ResetN(h) => p.reset_n = Bits::bit(h),
            Ev::Strap(h) => p.edc_strap = Bits::bit(h),
            Ev::Mf(h) => p.mf = Bits::bit(h),
            Ev::XRas => p.ras_n = Bits::x(1),
        }
    }

    /// The next WCK edge time at or after `from` on the grid `wck_off + n * UI` with the parity that makes a rising edge.
    fn wck_grid_rise(&self, from: u64) -> u64 {
        let period = 2 * self.ui as i64;
        let base = self.wck_off.rem_euclid(period);
        let mut n = (from as i64 - base).div_euclid(period);
        while base + n * period < from as i64 {
            n += 1;
        }
        (base + n * period) as u64
    }

    pub fn wck_start(&mut self) {
        if self.wck_on {
            return;
        }
        self.wck_on = true;
        self.wck_level = true;
        self.wck_next = self.wck_grid_rise(self.t.max(self.slot_floor()));
    }

    /// Start WCK at the first rising edge of the grid at or after `t`.
    pub fn wck_start_at(&mut self, t: u64) {
        self.wck_on = true;
        self.wck_level = true;
        self.wck_next = self.wck_grid_rise(t);
    }

    fn slot_floor(&self) -> u64 {
        self.t
    }

    /// Stop WCK in the stopped state (WCK_t low, WCK_c high) after the next falling edge; returns the time of that last crossing.
    pub fn wck_stop(&mut self) -> u64 {
        if !self.wck_on {
            return self.t;
        }
        if self.wck_level {
            // the last applied level was low: stop now, the last crossing was the previous edge
            self.wck_on = false;
            return self.wck_next.saturating_sub(self.ui);
        }
        let t = self.wck_next;
        self.wck_on = false;
        self.push(t, Ev::Wck(false));
        t
    }

    /// Move the WCK phase by `d` ps (positive = later): the next edge is delayed (or advanced) by `d`.
    pub fn wck_shift(&mut self, d: i64) {
        self.wck_off += d;
        if self.wck_on {
            // applied to the spacing after the next edge (an edge already due cannot move into the past)
            self.wck_pending += d;
        }
    }

    fn next_time(&self) -> Option<u64> {
        let h = self.heap.keys().next().copied();
        let w = if self.wck_on { Some(self.wck_next) } else { None };
        match (h, w) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Process every event with time <= `end`, evaluating the device once per distinct time.
    pub fn run_until(&mut self, end: u64) {
        while let Some(t) = self.next_time() {
            if t > end {
                break;
            }
            let mut evs = self.heap.remove(&t).unwrap_or_default();
            if self.wck_on && self.wck_next == t {
                evs.push(Ev::Wck(self.wck_level));
                self.wck_level = !self.wck_level;
                self.wck_next = (t as i64 + self.ui as i64 + std::mem::take(&mut self.wck_pending)) as u64;
            }
            for e in evs {
                if let Ev::Wck(h) = e
                    && self.q_on
                {
                    let tq = (t as i64 + self.q_delay).max(t as i64) as u64;
                    self.push(tq, Ev::WckQ(h));
                }
                Self::apply(&mut self.pins, e);
            }
            self.t = t;
            let o = self.dev.eval(t, &self.pins);
            self.log.push((t, o));
        }
        if end > self.t {
            self.t = end;
        }
    }

    /// The device outputs in effect at time `t`.
    pub fn out_at(&self, t: u64) -> PinsOut {
        match self.log.partition_point(|(x, _)| *x <= t) {
            0 => PinsOut::default(),
            i => self.log[i - 1].1,
        }
    }

    // ------------------------------------------------------------------------------------------ commands
    fn abi_half(&self, bits: u16) -> (u16, bool) {
        let zeros = 10 - (bits & 0x3FF).count_ones();
        if self.abi && zeros > 5 { (!bits & 0x3FF, true) } else { (bits & 0x3FF, false) }
    }

    /// (cs, ras, cas, we) pin levels (true = high), first half and second half address pin values.
    pub fn encode(c: C) -> (bool, bool, bool, bool, u16, u16) {
        let pin = |v: &mut u16, p: u32, b: bool| {
            if b {
                *v |= 1 << p
            }
        };
        let mut f = 0u16;
        let mut s = 0u16;
        let bank_pins = |f: &mut u16, bank: u32| {
            pin(f, P_BA0, bank & 1 != 0);
            pin(f, P_BA1, bank & 2 != 0);
            pin(f, P_BA2, bank & 4 != 0);
            pin(f, P_BA3, bank & 8 != 0);
        };
        let a = |f: &mut u16, a11: bool, a10: bool, a8: bool| {
            pin(f, P_A11, a11);
            pin(f, P_A10, a10);
            pin(f, P_A8, a8);
        };
        // second half A0..A7 (A7 on pin 9)
        let a0_7 = |s: &mut u16, x: u32| {
            *s |= (x & 0x7F) as u16;
            pin(s, P_A7, x & 0x80 != 0);
        };
        // the two column addresses: CAL = A0..A6 (second half), CAU = A7, A9, A12, A13, A14, A15
        let column = |f: &mut u16, s: &mut u16, col: u32| {
            *s |= (col & 0x7F) as u16;
            let cau = col >> 7;
            pin(s, P_A7, cau & 1 != 0);
            pin(f, P_A9, cau & 2 != 0);
            pin(f, P_A12, cau & 4 != 0);
            pin(s, P_A13, cau & 8 != 0);
            pin(f, P_A14, cau & 16 != 0);
            pin(s, P_A15, cau & 32 != 0);
        };
        match c {
            C::Des | C::Pdx => (false, true, true, true, 0x3FF, 0x3FF),
            C::Nop | C::Pde => (false, true, true, true, 0x3FF, 0x3FF),
            C::Sre => (false, false, false, true, 0x3FF, 0x3FF),
            C::Act { bank, row } => {
                bank_pins(&mut f, bank);
                pin(&mut f, P_A8, row & 0x100 != 0);
                pin(&mut f, P_A9, row & 0x200 != 0);
                pin(&mut f, P_A10, row & 0x400 != 0);
                pin(&mut f, P_A11, row & 0x800 != 0);
                pin(&mut f, P_A12, row & 0x1000 != 0);
                pin(&mut f, P_A14, row & 0x4000 != 0);
                a0_7(&mut s, row & 0xFF);
                pin(&mut s, P_A13, row & 0x2000 != 0);
                pin(&mut s, P_A15, row & 0x8000 != 0);
                (false, false, true, true, f, s)
            }
            C::Rd { bank, col, ap } => {
                bank_pins(&mut f, bank);
                a(&mut f, false, false, ap);
                column(&mut f, &mut s, col);
                (false, true, false, true, f, s)
            }
            C::Wr { bank, col, ap, mask } => {
                bank_pins(&mut f, bank);
                let (a11, a10) = match mask {
                    Mask::None => (false, false),
                    Mask::Single => (false, true),
                    Mask::Double => (true, false),
                };
                a(&mut f, a11, a10, ap);
                column(&mut f, &mut s, col);
                (false, true, false, false, f, s)
            }
            C::Woml { bank, col, ap } | C::Womu { bank, col, ap } => {
                bank_pins(&mut f, bank);
                a(&mut f, false, matches!(c, C::Womu { .. }), ap);
                column(&mut f, &mut s, col);
                (false, true, true, false, f, s)
            }
            C::Pre { bank } => {
                bank_pins(&mut f, bank);
                a(&mut f, false, false, false);
                (false, false, true, false, f, s)
            }
            C::PreAll => {
                a(&mut f, false, false, true);
                (false, false, true, false, f, s)
            }
            C::Ref => {
                a(&mut f, false, false, true);
                (false, false, false, true, f, s)
            }
            C::RefPb { bank } => {
                bank_pins(&mut f, bank);
                a(&mut f, false, false, false);
                (false, false, false, true, f, s)
            }
            C::Mrs { mr, op } => {
                bank_pins(&mut f, mr);
                pin(&mut f, P_A8, op & 0x100 != 0);
                pin(&mut f, P_A9, op & 0x200 != 0);
                pin(&mut f, P_A10, op & 0x400 != 0);
                pin(&mut f, P_A11, op & 0x800 != 0);
                a0_7(&mut s, op & 0xFF);
                (false, false, false, false, f, s)
            }
            C::Ldff { pos, dq, dbi, edc } => {
                // BA2-BA0 = position, BA3 = EDC, A9 = DBI, A11 = H, A10 = A8 = L, A0-A7 = DQ0-7
                pin(&mut f, P_BA0, pos & 1 != 0);
                pin(&mut f, P_BA1, pos & 2 != 0);
                pin(&mut f, P_BA2, pos & 4 != 0);
                pin(&mut f, P_A12, pos & 8 != 0);
                pin(&mut f, P_BA3, edc);
                pin(&mut f, P_A9, dbi);
                a(&mut f, true, false, false);
                a0_7(&mut s, dq);
                (false, true, false, true, f, s)
            }
            C::Rdtr => {
                a(&mut f, true, true, false);
                (false, true, false, true, f, 0x3FF)
            }
            C::Wrtr => {
                a(&mut f, true, true, false);
                (false, true, false, false, f, 0x3FF)
            }
        }
    }

    /// Issue one command in the current slot (one CK cycle) and advance. Returns the time of its CK_t rising edge.
    pub fn cmd(&mut self, c: C) -> u64 {
        let t0 = self.slot;
        self.cmd_at(t0, c);
        self.slot += self.tck;
        self.run_until(self.slot - self.tck / 4 - 1);
        t0
    }

    /// Schedule the pins of one CK cycle starting at `t0` (CK_t rising edge).
    pub fn cmd_at(&mut self, t0: u64, c: C) {
        let (cs, ras, cas, we, f, s) = Self::encode(c);
        self.cycle_at(t0, cs, ras, cas, we, f, s);
        match c {
            C::Pde | C::Sre => self.push(t0 - self.tck / 4, Ev::CkeN(true)),
            C::Pdx => self.push(t0 - self.tck / 4, Ev::CkeN(false)),
            _ => {}
        }
        if let C::Mrs { mr: 1, op } = c {
            self.abi = op & 0x400 == 0;
        }
    }

    /// One CK cycle with explicit pin levels: command pins (true = high), first and second half of the nine address pins
    /// (logical values: address bus inversion is applied here).
    #[allow(clippy::too_many_arguments)]
    pub fn cycle_at(&mut self, t0: u64, cs: bool, ras: bool, cas: bool, we: bool, f: u16, s: u16) {
        let (f2, f_low) = self.abi_half(f);
        let (s2, s_low) = self.abi_half(s);
        let tck = self.tck;
        let pre = t0 - tck / 4;
        self.push(pre, Ev::Cmd(cs, ras, cas, we));
        self.push(pre, Ev::Ad(f2, f_low));
        self.push(pre, Ev::AbiN(!f_low));
        self.push(t0, Ev::CkT(true));
        self.push(t0 + tck / 4, Ev::Ad(s2, s_low));
        self.push(t0 + tck / 4, Ev::AbiN(!s_low));
        self.push(t0 + tck / 2, Ev::CkT(false));
    }

    /// A data mask cycle (NOP command pins, mask bits on the address pins).
    pub fn dm_cycle(&mut self, first: u16, second: u16) -> u64 {
        let t0 = self.slot;
        self.cycle_at(t0, false, true, true, true, first, second);
        self.slot += self.tck;
        self.run_until(self.slot - self.tck / 4 - 1);
        t0
    }

    /// The special READ of address training mode with the given logical address pins.
    pub fn adt_read(&mut self, first: u16, second: u16) -> u64 {
        let t0 = self.slot;
        self.cycle_at(t0, false, true, false, true, first, second);
        self.slot += self.tck;
        self.run_until(self.slot - self.tck / 4 - 1);
        t0
    }

    /// Let `n` clock cycles pass with no CK edges at all (a stopped clock).
    pub fn stop_clock(&mut self, n: u64) {
        self.slot += n * self.tck;
        self.run_until(self.slot - self.tck / 4 - 1);
    }

    /// `n` NOP cycles.
    pub fn nop(&mut self, n: u64) {
        for _ in 0..n {
            self.cmd(C::Nop);
        }
    }

    /// Idle until `ps` after the CK edge of `since`, rounded up to a slot: NOPs.
    pub fn nop_until(&mut self, t: u64) {
        while self.slot < t {
            self.cmd(C::Nop);
        }
    }

    /// Run the clock for a gap of `n` cycles with CKE_n low and the command pins on NOP.
    pub fn idle(&mut self, n: u64) {
        self.nop(n);
    }

    /// The first CK slot at or after `since + ps`.
    pub fn slot_at_least(&self, since: u64, ps: i64) -> u64 {
        let want = (since as i64 + ps).max(0) as u64;
        let mut s = self.slot;
        while s < want {
            s += self.tck;
        }
        s
    }

    /// Issue NOPs until the slot is exactly `since + ps` (clock multiples) then return it.
    pub fn wait_after(&mut self, since: u64, ps: i64) -> u64 {
        let s = self.slot_at_least(since, ps);
        self.nop_until(s);
        s
    }

    // ------------------------------------------------------------------------------------------ data
    /// The data unit interval of the harness: tCK / 8 in QDR mode, tCK / 4 in DDR mode.
    pub fn dui(&self) -> u64 {
        if self.qdr { self.tck / 8 } else { self.ui }
    }

    /// Number of unit intervals of a burst (16 in QDR mode, 8 in DDR mode).
    pub fn nui(&self) -> usize {
        if self.qdr { 16 } else { 8 }
    }

    /// In QDR mode a burst of 8 words (the DDR scenarios) is sent twice (16 UI).
    fn widen(&self, words: &[u32], dbi_n: &[u8]) -> (Vec<u32>, Vec<u8>) {
        let (mut w, mut d) = (words.to_vec(), dbi_n.to_vec());
        if self.qdr && w.len() == 8 {
            w.extend_from_slice(words);
            d.extend_from_slice(dbi_n);
        }
        (w, d)
    }

    /// Drive write data: UI k (0..8 in DDR, 0..16 in QDR mode) of `words[k]` (32 bits) with the eye centred on the WCK crossing of `start + k UI`.
    pub fn write_data(&mut self, start: u64, words: &[u32], dbi_n: &[u8]) {
        let (words, dbi_n) = self.widen(words, dbi_n);
        let (words, dbi_n) = (&words[..], &dbi_n[..]);
        let ui = self.dui();
        let n = words.len() as u64;
        for k in 0..n {
            let t = start + k * ui - ui / 2;
            self.push(t, Ev::Dq(words[k as usize], 0, u32::MAX));
            self.push(t, Ev::Dbi(dbi_n[k as usize] as u32, 0, 0xF));
        }
        let t_end = start + (n - 1) * ui + ui / 2;
        self.push(t_end, Ev::Dq(0, u32::MAX, u32::MAX));
        self.push(t_end, Ev::Dbi(0, 0xF, 0xF));
    }

    /// Like [`Ctl::write_data`] with the whole eye moved by `skew` ps (positive = later).
    pub fn write_data_skew(&mut self, start: u64, words: &[u32], skew: i64) {
        let (words, _) = self.widen(words, &[]);
        let words = &words[..];
        let ui = self.dui() as i64;
        let n = words.len() as i64;
        for k in 0..n {
            let t = (start as i64 + k * ui - ui / 2 + skew) as u64;
            self.push(t, Ev::Dq(words[k as usize], 0, u32::MAX));
            self.push(t, Ev::Dbi(0xF, 0, 0xF));
        }
        let t_end = (start as i64 + (n - 1) * ui + ui / 2 + skew + ui) as u64;
        self.push(t_end, Ev::Dq(0, u32::MAX, u32::MAX));
        self.push(t_end, Ev::Dbi(0, 0xF, 0xF));
    }

    /// Issue a WRITE and its data; returns the command time.
    pub fn wr(&mut self, bank: u32, col: u32, ap: bool, words: &[u32]) -> u64 {
        let t0 = self.slot;
        let wl = self.dev.mode_registers().wlmrs() as u64;
        self.write_data(t0 + wl * self.tck, words, &vec![0xF; words.len()]);
        self.cmd(C::Wr { bank, col, ap, mask: Mask::None });
        t0
    }

    /// Issue a READ and sample its data at the centre of each UI; returns (command time, words).
    pub fn rd(&mut self, bank: u32, col: u32, ap: bool) -> (u64, Vec<(u32, u32)>) {
        let t0 = self.cmd(C::Rd { bank, col, ap });
        let cl = self.dev.mode_registers().clmrs() as u64;
        let end = t0 + (cl + 6) * self.tck;
        self.nop_until(end);
        (t0, self.sample_read(t0))
    }

    /// Sample the read burst of the command at `t0`: (value, unknown) of the 32 DQ per UI.
    pub fn sample_read(&self, t0: u64) -> Vec<(u32, u32)> {
        let cl = self.dev.mode_registers().clmrs() as u64;
        let start = t0 + cl * self.tck;
        let ui = self.dui();
        (0..self.nui() as u64)
            .map(|k| {
                let o = self.out_at(start + k * ui + ui / 2);
                let m = o.dq_oe;
                (o.dq.val & m, o.dq.unk & m | !m)
            })
            .collect()
    }

    /// The violations collected so far.
    pub fn violations(&self) -> Vec<(Rule, String)> {
        self.dev.violations().iter().map(|v| (v.rule, v.detail.clone())).collect()
    }
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.dev.violations().iter().map(|v| v.rule).collect();
        v.dedup();
        v
    }

    pub fn set_strict(&mut self) {
        let _ = CheckMode::Strict;
    }
}

/// Wrap the pin-level scenario of a power-up sequence.
impl Ctl {
    /// Reset (low from t = 0), release with CKE_n high (120 ohm ADD/CMD ODT), then CKE_n low and the standard sequence up to
    /// PRECHARGE ALL and tRP.
    pub fn power_up(&mut self) {
        let tck = self.tck;
        let ats = 10_000u64;
        let low = self.dev.config().opts.fast_init_ps.unwrap_or(200_000_000);
        self.slot = 8 * tck;
        let rise = (low / tck + 8) * tck + tck / 2;
        self.push(rise - ats - 3 * tck, Ev::CkeN(true));
        self.push(rise, Ev::ResetN(true));
        self.push((rise + ats) / tck * tck + 3 * tck - tck / 4, Ev::CkeN(false));
        self.nop_until(rise + ats + 6 * tck);
        let ready = (rise - ats + low).div_ceil(tck) * tck;
        self.nop_until(ready);
        self.nop(2);
        self.cmd(C::PreAll);
        self.nop(self.nck("tRP"));
    }

    /// MRS with the tMRD gap after it.
    pub fn mrs(&mut self, mr: u32, op: u32) -> u64 {
        let t = self.cmd(C::Mrs { mr, op });
        self.nop(self.nck("tMRD"));
        t
    }

    /// Sample the phase detector of both WCK pairs: (EDC0, EDC2) as seen between two CK edges (None = X).
    pub fn sense(&mut self) -> (Option<bool>, Option<bool>) {
        self.nop(3);
        let t0 = self.slot - 2 * self.tck;
        let o = self.out_at(t0 + self.tck / 2 + self.ui / 2);
        let (l0, l2) = if self.cfg.width == Width::X16 && self.cfg.mf { (1, 3) } else { (0, 2) };
        let f = |lane: u32| if o.edc.unk >> lane & 1 == 1 || o.edc_oe >> lane & 1 == 0 { None } else { Some(o.edc.val >> lane & 1 == 1) };
        (f(l0), f(l2))
    }

    /// WCK2CK training: MR3 A4, find the early -> late transition by moving the WCK phase, fix the divider parity with the inversion
    /// bits, leave with the WCK edges on the CK edges (the nominal waveform of this harness), exit.
    pub fn train_wck(&mut self) {
        let step = (self.tck / 16) as i64;
        let mr3 = self.dev.mode_registers().reg[3] as u32;
        self.mrs(3, mr3 | 0x10);
        for attempt in 0..3 {
            self.wck_shift(-step);
            let early = self.sense();
            self.wck_shift(2 * step);
            let late = self.sense();
            self.wck_shift(-step);
            let ok0 = early.0 == Some(true) && late.0 == Some(false);
            let ok1 = early.1 == Some(true) && late.1 == Some(false);
            if ok0 && ok1 {
                break;
            }
            assert!(attempt < 2, "WCK2CK training did not converge: {early:?} {late:?}");
            let cur = self.dev.mode_registers().reg[3] as u32;
            let flip = (if ok0 { 0 } else { 4 }) | (if ok1 { 0 } else { 8 });
            self.mrs(3, cur ^ flip);
        }
        self.nop(2);
        let cur = self.dev.mode_registers().reg[3] as u32;
        self.mrs(3, cur & !0x10);
    }

    /// The register file the scenarios use: WL 3, CL 12, WR 14, CRC on (CRCWL 8, CRCRL 1), DBI off, ABI on, PLL off.
    /// The (MR8, MR0) op-codes of WL 3, CL 12 and the smallest legal WR.
    pub fn mr0_ops(&self) -> (u32, u32) {
        let wr = (self.dev.timings().min_ps("tWR") as u64).div_ceil(self.tck).max(4) as u32;
        let (mr8, code) = if wr >= 20 { (2, wr - 20) } else { (0, wr - 4) };
        (mr8, code << 8 | (7 << 3) | 3)
    }

    pub fn program_basic(&mut self) {
        let (mr8, mr0) = self.mr0_ops();
        self.mrs(1, 0x300);
        self.mrs(8, mr8);
        self.mrs(0, mr0);
        self.mrs(3, 0);
        self.mrs(4, 0x9F);
        self.mrs(5, 0);
        self.mrs(7, 0);
    }

    /// Power-up, program, WCK2CK training and the two initial refreshes: ready for traffic.
    pub fn bring_up(&mut self) {
        self.power_up();
        self.program_basic();
        self.wck_start();
        self.nop(8);
        self.train_wck();
        for _ in 0..2 {
            self.last_ref = self.cmd(C::Ref);
            self.nop(self.nck("tRFC"));
        }
    }

    /// Like [`Ctl::bring_up`] in QDR mode: MR1 with the PLL/DLL on (mandatory in QDR mode), MR8 A9 = 1, the quarter-phase WCK running, tLK, WCK2CK training.
    pub fn bring_up_qdr(&mut self) {
        self.power_up();
        let (mr8, mr0) = self.mr0_ops();
        self.mrs(1, 0x380);
        self.mrs(8, mr8 | 0x200);
        self.mrs(0, mr0);
        self.mrs(3, 0);
        self.mrs(4, 0x9F);
        self.mrs(5, 0);
        self.mrs(7, 0);
        self.qdr = true;
        self.q_on = true;
        self.wck_start();
        self.nop(8 + self.nck("tLK"));
        self.train_wck();
        for _ in 0..2 {
            self.last_ref = self.cmd(C::Ref);
            self.nop(self.nck("tRFC"));
        }
    }

    pub fn nck(&self, name: &str) -> u64 {
        let name = if name == "tCCDL" { "tCCDL4" } else { name };
        self.dev.timings().min_nck(name) as u64
    }
}
