// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level host driver for the model (SD4): toggles WCK, serialises FEC-coded command frames and write data onto the lanes at
//! the instants the model samples them (choice M5), reads the read lanes back, and runs IEEE 1500 operations. It is the Rust-side
//! counterpart of the SystemVerilog reference controller; the unit tests, the catalogue gate and the mutation gate drive every rule
//! through it, so a rule is exercised from pin stimulus and not from the channel core.
//!
//! Commands are scheduled by *tick* (one tick = one internal CK edge slot = one 8-UI frame; even ticks are rising edges) per local channel.

use crate::cmd::*;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::quad::Quad;
use crate::rs;
use crate::timing::Config;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// R[3:0] = PDE with the other row bits low: the idle row pattern of a channel in power-down.
pub const R_PDE: u16 = 0b00_0000_1010;

#[derive(Clone, Debug)]
struct WrData {
    start_ui: u64,
    ch: usize,
    words: [u128; 8],
}

#[derive(Clone, Copy, Debug)]
struct P1500 {
    t: u64,
    wrck: bool,
    sel: bool,
    cap: bool,
    shift: bool,
    upd: bool,
    wsi: bool,
    /// sample WSO after this event into the read log
    sample: bool,
}

/// Programmed latencies of a bring-up (defined here per speed bin: Table 90 prints no values).
#[derive(Clone, Copy, Debug)]
pub struct Lat {
    pub pl: u32,
    pub wl: u32,
    pub rl: u32,
    pub wr: u32,
    pub ras: u32,
    pub rtp: u32,
}

#[derive(Clone)]
pub struct Host {
    pub cfg: Config,
    pub ui_fs: u64,
    pub t: u64,
    pub pins: PinsIn,
    /// UI index of the next WCK edge to generate (UI 0 = the first rising edge after RESET_n HIGH).
    pub ui: u64,
    next_edge_t: Option<u64>,
    data_done: bool,
    dq_done: bool,
    pub wck_on: bool,
    pub tick0: u64,
    slots: BTreeMap<(u64, usize), (u16, u8)>,
    idle: [Vec<(u64, u16)>; 4],
    pub ca_flip: HashMap<(u64, usize), u8>,
    pub ca_x: HashSet<(u64, usize)>,
    wr: Vec<WrData>,
    pub wr_x: HashSet<(u64, usize)>,
    pub dq_force: HashMap<(u64, usize), (u32, u32)>,
    pub out_log: VecDeque<(u64, PinsOut)>,
    pub last_out: PinsOut,
    p1500: VecDeque<P1500>,
    pub p1500_t: u64,
    pub wso_samples: Vec<(u64, u8)>,
    pub data_skew_fs: i64,
    pub ca_skew_fs: i64,
    /// frames below this tick are driven all-zero (before the device is armed)
    pub zero_until: u64,
    pub first_edge_t: u64,
    pub t1500_half: u64,
    pub t1500_hi: Option<u64>,
    pub t1500_lo: Option<u64>,
    /// WCK edge spacing override from UI `from`: (from, high fs, low fs)
    pub wck_pattern: Option<(u64, u64, u64)>,
    /// training: lanes carry this byte (LSB first) instead of frames / data while set
    pub train_byte: Option<u8>,
}

impl Host {
    pub fn new(cfg: &Config) -> Host {
        Host {
            cfg: *cfg,
            ui_fs: cfg.ui_fs(),
            t: 0,
            pins: PinsIn::default(),
            ui: 0,
            next_edge_t: None,
            data_done: false,
            dq_done: false,
            wck_on: false,
            tick0: 0,
            slots: BTreeMap::new(),
            idle: [vec![(0, R_PDE)], vec![(0, R_PDE)], vec![(0, R_PDE)], vec![(0, R_PDE)]],
            ca_flip: HashMap::new(),
            ca_x: HashSet::new(),
            wr: Vec::new(),
            wr_x: HashSet::new(),
            dq_force: HashMap::new(),
            out_log: VecDeque::new(),
            last_out: PinsOut::default(),
            p1500: VecDeque::new(),
            p1500_t: 0,
            wso_samples: Vec::new(),
            data_skew_fs: 0,
            ca_skew_fs: 0,
            zero_until: u64::MAX,
            first_edge_t: 0,
            t1500_half: 25_000_000,
            t1500_hi: None,
            t1500_lo: None,
            wck_pattern: None,
            train_byte: None,
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------
    // scheduling

    fn slot(&mut self, ch: usize, tick: u64) -> &mut (u16, u8) {
        let idle = self.idle_row(ch, tick);
        self.slots.entry((tick, ch)).or_insert((idle, 0b111))
    }
    /// Row command at `tick` of channel `ch` (rising for ACT/REF/RFM/PDE/SRE; any edge for PRE).
    pub fn row(&mut self, ch: usize, tick: u64, c: RowCmd) {
        self.slot(ch, tick).0 = encode_row(c);
        if matches!(c, RowCmd::Pde | RowCmd::Sre { .. }) {
            self.slot(ch, tick + 1).0 = encode_row(c);
        }
    }
    #[allow(clippy::too_many_arguments)] // mirrors the 7 ACTIVATE fields of Table 37 plus the channel
    pub fn act(&mut self, ch: usize, tick: u64, pc: u8, sid: u8, ba: u8, row: u32, drfm: bool) {
        let (p2, p3) = encode_act_tail(row, drfm);
        self.slot(ch, tick).0 = encode_row(RowCmd::ActP1 { pc, sid, ba });
        self.slot(ch, tick + 1).0 = p2;
        self.slot(ch, tick + 2).0 = p3;
    }
    pub fn col(&mut self, ch: usize, tick: u64, c: ColCmd) {
        let (e0, e1) = encode_col(c);
        self.slot(ch, tick).1 = e0;
        self.slot(ch, tick + 1).1 = e1;
    }
    pub fn raw(&mut self, ch: usize, tick: u64, row: u16, col: u8) {
        self.slots.insert((tick, ch), (row, col));
    }
    /// From `tick` on the idle row pattern of channel `ch` is `row` (R_RNOP or R_PDE).
    pub fn idle_from(&mut self, ch: usize, tick: u64, row: u16) {
        self.idle[ch].push((tick, row));
        self.idle[ch].sort();
    }
    pub fn idle_from_all(&mut self, tick: u64, row: u16) {
        for ch in 0..4 {
            self.idle_from(ch, tick, row);
        }
    }
    fn idle_row(&self, ch: usize, tick: u64) -> u16 {
        self.idle[ch].iter().rev().find(|(t, _)| *t <= tick).map(|x| x.1).unwrap_or(R_PDE)
    }

    pub fn frame_ui(&self, tick: u64) -> u64 {
        8 * (tick - self.tick0)
    }
    /// First UI of the write data of a WR at rising slot `tick` with write latency `wl` (nCK).
    pub fn wr_ui(&self, tick: u64, wl: u32) -> u64 {
        self.frame_ui(tick + 2 * wl as u64) + 16 * (self.cfg.aw_l as u64 - 1)
    }
    /// First UI of the read data of a RD at rising slot `tick` with read latency `rl` (nCK).
    pub fn rd_ui(&self, tick: u64, rl: u32) -> u64 {
        self.frame_ui(tick + 2 * rl as u64) + 16 * (self.cfg.aw_l as u64 + 1)
    }
    pub fn write_words(&mut self, start_ui: u64, ch: usize, words: [u128; 8]) {
        self.wr.push(WrData { start_ui, ch, words });
    }

    /// Insert the PC fields (choice M4) of a burst into `base` words.
    pub fn pc_words(pc: u8, dq: [u32; 8], ecc: [u8; 8], base: [u128; 8]) -> [u128; 8] {
        let mut w = base;
        for j in 0..8 {
            let m = (0xFFFF_FFFFu128 << (8 + 32 * pc as u32)) | (3u128 << (4 + 2 * pc as u32));
            w[j] = (w[j] & !m) | ((dq[j] as u128) << (8 + 32 * pc as u32)) | (((ecc[j] & 3) as u128) << (4 + 2 * pc as u32));
        }
        w
    }

    /// Read back the burst the device drives from `start_ui` for channel `ch`: (values, unknown, driven masks) per beat word.
    pub fn read_words(&self, ch: usize, start_ui: u64) -> ([u128; 8], [u128; 8], [u128; 8]) {
        let mut val = [0u128; 8];
        let mut unk = [0u128; 8];
        let mut oe = [0u128; 8];
        for (ui, o) in self.out_log.iter() {
            if *ui < start_ui || *ui >= start_ui + 32 {
                continue;
            }
            let rel = ui - start_ui;
            let (j, u) = ((rel / 4) as usize, (rel % 4) as u32);
            for l in 0..18u32 {
                let b = 18 * u + l;
                if (o.dq_oe[ch] >> l) & 1 == 1 {
                    oe[j] |= 1u128 << b;
                    val[j] |= (((o.dq[ch] >> l) & 1) as u128) << b;
                    unk[j] |= (((o.dq_unk[ch] >> l) & 1) as u128) << b;
                }
            }
        }
        (val, unk, oe)
    }

    /// ER[0] over the UIs `[ui, ui + n)`: bit i = UI ui + i.
    pub fn er0_bits(&self, ui: u64, n: u32) -> u64 {
        let mut v = 0u64;
        for (u, o) in self.out_log.iter() {
            if *u >= ui && *u < ui + n as u64 && o.er & 1 == 1 {
                v |= 1 << (u - ui);
            }
        }
        v
    }

    // ---------------------------------------------------------------------------------------------------------------------
    // frames and lanes

    fn frame_word(&self, tick: u64) -> u128 {
        let mut d: u128 = 0;
        for k in 0..4usize {
            let (row, col) = self.slots.get(&(tick, k)).copied().unwrap_or((self.idle_row(k, tick), 0b111));
            let w = (row as u128 & 0x3FF) | ((col as u128) << 10);
            d |= w << (18 * k);
        }
        d
    }

    pub fn frame_bytes(&self, tick: u64) -> [u8; 11] {
        if tick < self.zero_until {
            return [0; 11];
        }
        let mut b = rs::encode_frame(self.frame_word(tick));
        for (l, byte) in b.iter_mut().enumerate() {
            if let Some(m) = self.ca_flip.get(&(tick, l)) {
                *byte ^= m;
            }
        }
        b
    }

    /// CA lane values for UI `ui` (the CA data step before edge `ui`).
    fn drive_ca(&mut self, ui: u64) {
        let f = ui / 8;
        let k = (ui % 8) as u32;
        let tick = self.tick0 + f;
        let mut ca = Bits::known(0);
        if let Some(b) = self.train_byte {
            let bit = (b >> k) & 1;
            ca = Bits::known(if bit == 1 { 0x7FF } else { 0 });
        } else {
            let bytes = self.frame_bytes(tick);
            #[allow(clippy::needless_range_loop)]
            for l in 0..11 {
                ca.val |= (((bytes[l] >> k) & 1) as u32) << l;
                if self.ca_x.contains(&(tick, l)) {
                    ca.unk |= 1 << l;
                }
            }
        }
        ca.val &= !ca.unk;
        self.pins.ca = ca;
    }

    /// DQ lane values for UI `ui`.
    fn drive_dq(&mut self, ui: u64) {
        let k = (ui % 8) as u32;
        for ch in 0..4usize {
            let mut b = Bits::x(18);
            if let Some(tb) = self.train_byte {
                let bit = (tb >> k) & 1;
                b = Bits::known(if bit == 1 { 0x3FFFF } else { 0 });
            }
            for w in self.wr.iter().filter(|w| w.ch == ch && ui >= w.start_ui && ui < w.start_ui + 32) {
                let rel = ui - w.start_ui;
                let (j, u) = ((rel / 4) as usize, (rel % 4) as u32);
                let mut v = 0u32;
                for l in 0..18u32 {
                    v |= (((w.words[j] >> (18 * u + l)) & 1) as u32) << l;
                }
                b = if self.wr_x.contains(&(w.start_ui, ch)) { Bits::x(18) } else { Bits::known(v) };
            }
            if let Some(&(v, u)) = self.dq_force.get(&(ui, ch)) {
                b = Bits::new(v, u);
            }
            self.pins.dq[ch] = b;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------
    // time stepping

    fn eval(&mut self, q: &mut Quad) -> PinsOut {
        let o = q.eval(self.t, &self.pins);
        self.last_out = o;
        o
    }

    /// Start toggling WCK with the first rising edge at `t_first`.
    pub fn start_wck(&mut self, t_first: u64) {
        self.wck_on = true;
        self.next_edge_t = Some(t_first);
        self.first_edge_t = t_first;
        self.data_done = false;
        self.dq_done = false;
        self.ui = 0;
    }
    /// Stop WCK (static t LOW, c HIGH) after the current edge.
    pub fn stop_wck(&mut self, q: &mut Quad) {
        self.wck_on = false;
        self.next_edge_t = None;
        self.pins.wck_t = Bits::known(0);
        self.pins.wck_c = Bits::known(1);
        self.eval(q);
    }

    /// Run all events up to and including `t_end`.
    pub fn run_until(&mut self, q: &mut Quad, t_end: u64) {
        loop {
            let t_edge = self.next_edge_t.filter(|_| self.wck_on);
            // the data steps for UI n sit 0.75 UI before edge n: E_n - ui + ui/4 (plus the lane group's skew)
            let base = t_edge.map(|e| (e + self.ui_fs / 4).saturating_sub(self.ui_fs));
            let t_ca = base.filter(|_| !self.data_done).map(|d| (d as i64 + self.ca_skew_fs).max(0) as u64);
            let t_dq = base.filter(|_| !self.dq_done).map(|d| (d as i64 + self.data_skew_fs).max(0) as u64);
            let t_p = self.p1500.front().map(|e| e.t);
            let mut best: Option<(u64, u8)> = None;
            for (t, kind) in [(t_ca, 0u8), (t_dq, 3), (t_edge, 1), (t_p, 2)] {
                if let Some(t) = t
                    && best.is_none_or(|b| t < b.0)
                {
                    best = Some((t, kind));
                }
            }
            let Some((t, kind)) = best else { break };
            if t > t_end {
                break;
            }
            self.t = self.t.max(t);
            match kind {
                0 => {
                    self.drive_ca(self.ui);
                    self.data_done = true;
                    self.eval(q);
                }
                3 => {
                    self.drive_dq(self.ui);
                    self.dq_done = true;
                    self.eval(q);
                }
                1 => {
                    let rising = self.ui.is_multiple_of(2);
                    self.pins.wck_t = Bits::bit(rising);
                    self.pins.wck_c = Bits::bit(!rising);
                    if !self.data_done {
                        self.drive_ca(self.ui);
                    }
                    if !self.dq_done {
                        self.drive_dq(self.ui);
                    }
                    let o = self.eval(q);
                    self.out_log.push_back((self.ui, o));
                    while self.out_log.len() > 4096 {
                        self.out_log.pop_front();
                    }
                    let gap = match self.wck_pattern {
                        Some((from, hi, lo)) if self.ui >= from => if rising { hi } else { lo },
                        _ => self.ui_fs,
                    };
                    self.ui += 1;
                    self.data_done = false;
                    self.dq_done = false;
                    self.next_edge_t = Some(t + gap);
                    if self.wr.len() > 64 {
                        let u = self.ui;
                        self.wr.retain(|w| w.start_ui + 64 > u);
                    }
                }
                _ => {
                    let e = self.p1500.pop_front().unwrap();
                    self.pins.wrck = Bits::bit(e.wrck);
                    self.pins.select_wir = Bits::bit(e.sel);
                    self.pins.capture_wr = Bits::bit(e.cap);
                    self.pins.shift_wr = Bits::bit(e.shift);
                    self.pins.update_wr = Bits::bit(e.upd);
                    self.pins.wsi = Bits::bit(e.wsi);
                    let o = self.eval(q);
                    if e.sample {
                        self.wso_samples.push((self.t, o.wso));
                    }
                }
            }
        }
        self.t = self.t.max(t_end);
    }

    // ---------------------------------------------------------------------------------------------------------------------
    // reset and bring-up

    /// RESET_n low from t = 0 for `reset_low_fs`, WCK static; RESET_n HIGH; WCK starts 1 ns later. WRST_n is held LOW.
    pub fn power_up(&mut self, q: &mut Quad, reset_low_fs: u64) {
        self.t = 0;
        self.pins = PinsIn::default();
        self.eval(q);
        self.t = reset_low_fs;
        self.pins.reset_n = Bits::known(1);
        self.eval(q);
        self.start_wck(self.t + 1_000_000);
        self.slots.clear();
        self.out_log.clear();
        self.tick0 = 0;
    }

    /// Frame (even) at which the device arms: the first rising-edge frame at least tINIT10 = 100 ns after the first WCK edge.
    pub fn arm_frame(&self) -> u64 {
        let f = (100_000_000u64).div_ceil(8 * self.ui_fs);
        f + (f & 1)
    }

    /// Latencies chosen for a configuration (defined here).
    pub fn default_lat(cfg: &Config) -> Lat {
        let lim = crate::timing::Limits::new(cfg, &crate::timing::Options::default());
        Lat { pl: 0, wl: 6, rl: 20, wr: lim.twr_ck.max(4), ras: lim.tras_ck.clamp(4, 63), rtp: lim.trtp_ck.max(2) }
    }

    /// Bring a powered-up device to idle: PDE frames, PDX after tINIT4, then `mrs` writes spaced by tMOD. Returns the next free tick.
    pub fn bring_up(&mut self, q: &mut Quad, lat: Lat, extra_mrs: &[(u8, u8)]) -> u64 {
        let arm = self.arm_frame();
        self.zero_until = arm;
        let pdx = arm + 20;
        self.idle_from_all(pdx, R_RNOP);
        let tinit5_ticks = (200_000_000u64).div_ceil(self.cfg.tick_fs());
        let mut tick = pdx + tinit5_ticks + 2;
        tick += tick & 1;
        let mut mrs: Vec<(u8, u8)> = vec![
            (1, ((lat.pl as u8) << 5) | lat.wl as u8),
            (2, lat.rl as u8),
            (3, lat.wr as u8),
            (4, lat.ras as u8),
            (5, lat.rtp as u8),
            (9, 0x01),
        ];
        mrs.extend_from_slice(extra_mrs);
        for (ma, op) in mrs {
            for ch in 0..4 {
                self.col(ch, tick, ColCmd::Mrs { ma, op });
            }
            tick += 2 * 16; // tMOD = 16 nCK = 32 ticks
        }
        let end = tick + (tick & 1);
        self.run_to_tick(q, end);
        end
    }

    /// Generate and decode every frame before `tick`: commands may still be scheduled at `tick` and later.
    pub fn run_to_tick(&mut self, q: &mut Quad, tick: u64) {
        let t_end = self.first_edge_t + (8 * (tick - self.tick0) - 1) * self.ui_fs;
        self.run_until(q, t_end);
    }

    // ---------------------------------------------------------------------------------------------------------------------
    // IEEE 1500

    fn p_cycle(&mut self, sel: bool, cap: bool, shift: bool, upd: bool, wsi: bool, sample: bool) {
        let lo = self.t1500_lo.unwrap_or(self.t1500_half);
        let hi = self.t1500_hi.unwrap_or(self.t1500_half);
        let t0 = self.p1500_t.max(self.t);
        let base = P1500 { t: t0, wrck: false, sel, cap, shift, upd: false, wsi, sample: false };
        self.p1500.push_back(base);
        self.p1500.push_back(P1500 { t: t0 + lo, wrck: true, sample, ..base });
        self.p1500.push_back(P1500 { t: t0 + lo + hi, wrck: false, upd, sample: false, ..base });
        self.p1500_t = t0 + lo + hi;
    }
    /// One raw WRCK cycle with the given control levels (test stimulus for the Fig 99 sequencing rule).
    pub fn ctl_cycle(&mut self, sel: bool, cap: bool, shift: bool, upd: bool) {
        self.p_cycle(sel, cap, shift, upd, false, false);
    }
    /// One WRCK cycle with every control low: separates two sequences so that SelectWIR never changes with CaptureWR / ShiftWR (Fig 99).
    fn p_idle(&mut self) {
        self.p_cycle(false, false, false, false, false, false);
    }
    /// Drive WRST_n at the current 1500 time; the next 1500 event is `gap_after` fs later.
    pub fn wrst_set(&mut self, q: &mut Quad, high: bool, gap_after: u64) {
        self.run_until(q, self.p1500_t.max(self.t));
        self.pins.wrst_n = Bits::bit(high);
        self.t = self.t.max(self.p1500_t);
        self.eval(q);
        self.p1500_t = self.t + gap_after;
    }
    /// Release WRST_n (HIGH); the port is usable 4 WRCK cycles later.
    pub fn wrst_high(&mut self, q: &mut Quad) {
        self.wrst_set(q, true, 8 * self.t1500_half);
    }
    pub fn wrst_low(&mut self, q: &mut Quad) {
        self.wrst_set(q, false, 2 * self.t1500_half);
    }
    /// Load the WIR: channel select `chsel` (WIR[13:8]) and instruction code.
    pub fn wir_load(&mut self, chsel: u8, instr: u8) {
        let wir: u16 = ((chsel as u16 & 0x3F) << 8) | instr as u16;
        // SelectWIR rises one cycle before ShiftWR and falls one cycle after it
        self.p_cycle(true, false, false, false, false, false);
        for i in 0..14 {
            let last = i == 13;
            self.p_cycle(true, false, true, last, (wir >> i) & 1 == 1, false);
        }
        self.p_cycle(true, false, false, false, false, false);
        self.p_idle();
    }
    /// Capture the WDR, shift `n` bits out (and `bits` in, padded with 0) and optionally update. Returns the index of the first WSO sample.
    pub fn wdr_op(&mut self, capture: bool, n: usize, bits: Option<&[bool]>, update: bool) -> usize {
        let first = self.wso_samples.len();
        if capture {
            self.p_cycle(false, true, false, false, false, false);
        }
        for i in 0..n {
            let b = bits.and_then(|v| v.get(i).copied()).unwrap_or(false);
            self.p_cycle(false, false, true, update && i == n - 1, b, true);
        }
        if update && n == 0 {
            self.p_cycle(false, false, false, true, false, false);
        }
        self.p_idle();
        first
    }
    /// Run the queued 1500 events to completion.
    pub fn finish_1500(&mut self, q: &mut Quad) {
        let t = self.p1500_t + self.t1500_half;
        self.run_until(q, t);
    }
    /// Capture + shift out a WDR of `n` bits for local channel `k`; returns the bits LSB first.
    pub fn wdr_read(&mut self, q: &mut Quad, n: usize, k: usize) -> Vec<bool> {
        let first = self.wdr_op(true, n, None, false);
        self.finish_1500(q);
        self.wso_samples[first..first + n].iter().map(|(_, w)| (w >> k) & 1 == 1).collect()
    }
}
