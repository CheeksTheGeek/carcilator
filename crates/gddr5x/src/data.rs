// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The WCK-synchronous data engine (JESD232A.01 clauses 5, 7.7 - 7.12, 7.21, 7.24): write capture at the WCK crossings, read
//! drive, EDC CRC and hold pattern, WCK2CK training phase detector, the READ FIFO of read / write training, address training,
//! Vendor ID / temperature readout, DBI, data masks.
//!
//! Timing model (docs/design/gddr5x.md GD3, GX2, GX4): in DDR mode the data unit interval is UI = tCK / 4 and every UI boundary is a
//! WCK_t or WCK_c rising crossing (clause 3.3); in QDR mode it is UI = tCK / 8 and the boundaries are the four crossings of one WCK cycle
//! (WCK_t rising, quarter phase rising, WCK_c rising = WCK_t falling, quarter phase falling), the quarter phase being the simulation pin
//! `wck01_q` / `wck23_q`. A burst starts at `t_cmd + L * tCK` (WL / CL, ideal WCK2CK alignment, tWCK2DQI = tWCK2DQO = 0); UI k is
//! sampled / driven at the crossing in `[start + k UI - UI/2, start + k UI + UI/2)`. A burst lasts two tCK in both modes (BL16 in QDR,
//! BL8 in DDR); the EDC pin always runs at the DDR rate (8 UI of tCK / 4 per burst), so it is evaluated on WCK_t / WCK_c crossings only.

use crate::command::{Half, Mask, WHalf};
use crate::config::{Config, Width};
use crate::crc;
use crate::device::Device;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

/// WCK clock-pair state (two pairs: WCK01 and WCK23).
/// The most data unit intervals of a burst (BL16 of the QDR mode).
pub const MAX_UI: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct WckState {
    pub lvl: [Option<bool>; 2],
    /// Level of the quarter-phase pins (QDR mode, simulation devices).
    pub qlvl: [Option<bool>; 2],
    /// Time of the last quarter-phase crossing of each pair.
    pub q_cross: [Option<u64>; 2],
    /// Times of the last WCK_t rising / falling crossing of each pair (the reference of the quarter phase).
    pub t_rise_x: [Option<u64>; 2],
    pub t_fall_x: [Option<u64>; 2],
    pub raw: [bool; 2],
    pub seeded: [bool; 2],
    pub t_cross: [Option<u64>; 2],
    pub div_rise_t: [Option<u64>; 2],
    /// Phase detector result sampled at the last CK_t rising edge in WCK2CK training: None = not sampled, Some(None) = aligned.
    pub sense: [Option<Option<bool>>; 2],
    pub restart_guard: [Option<u64>; 2],
    pub last_sample_t: Option<u64>,
}

impl WckState {
    pub fn init(&mut self, p: &PinsIn, _div_init: u8) {
        self.lvl = [crate::device::clk(p.wck01_t, p.wck01_c), crate::device::clk(p.wck23_t, p.wck23_c)];
        self.qlvl = [p.wck01_q.level(), p.wck23_q.level()];
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RdBurst {
    pub start: i64,
    /// Number of DQ / DBI_n unit intervals: 16 (QDR) or 8 (DDR).
    pub n: usize,
    pub dq: [(u32, u32); MAX_UI],
    pub dbi: [(u8, u8); MAX_UI],
    pub dbi_en: bool,
    pub preamble: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EdcBurst {
    pub start: i64,
    pub crc: [u8; 4],
    pub unk: [bool; 4],
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum WKind {
    Array { bank: usize, row: u32, col: u32, mask: Mask, half: WHalf },
    Train,
}

#[derive(Clone, Debug)]
pub(crate) struct WrBurst {
    pub start: i64,
    pub n: usize,
    pub ui: i64,
    pub qdr: bool,
    pub kind: WKind,
    pub got: [u8; 2],
    pub dq: [(u32, u32); MAX_UI],
    pub dbi: [(u8, u8); MAX_UI],
    pub inhibit: [u32; MAX_UI],
    pub dm_left: u8,
    pub x_reported: bool,
    pub wdbi: bool,
    pub wrcrc: bool,
    pub crc_start: i64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FifoLane {
    /// Per DQ pin the up to 16 unit intervals of one FIFO stage (bit u = UI u).
    pub dq: [u16; 8],
    pub dq_unk: [u16; 8],
    pub dbi: u16,
    pub dbi_unk: u16,
    /// The EDC pin: 8 unit intervals per stage in both modes (clause 6.4.1).
    pub edc: u8,
    pub edc_unk: u8,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Drive {
    pub dq: u32,
    pub dq_unk: u32,
    pub dq_oe: u32,
    pub dbi: u8,
    pub dbi_unk: u8,
    pub dbi_oe: u8,
    /// EDC per lane: 0 = Hi-Z, else value: bit 1 = driven, bit 0 = level, bit 2 = unknown.
    pub edc: [u8; 4],
}

pub struct Engine {
    pub(crate) reads: Vec<RdBurst>,
    pub(crate) edcs: Vec<EdcBurst>,
    pub(crate) writes: Vec<WrBurst>,
    pub(crate) fifo: Vec<[FifoLane; 4]>,
    pub(crate) fifo_set: Vec<bool>,
    pub(crate) wp: usize,
    pub(crate) rp: usize,
    /// The LDFF scratch memory: per burst position the DQ byte, the DBI_n bit and the EDC bit (clause 6.4.1).
    pub(crate) scratch_dq: [u8; MAX_UI],
    pub(crate) scratch_dbi: [bool; MAX_UI],
    pub(crate) scratch_edc: [bool; MAX_UI],
    pub(crate) drv: Drive,
    pub(crate) last_read_end: i64,
    pub last_read_cmd_t: Option<u64>,
    pub(crate) dm_target: Option<usize>,
    /// LDM / UDM of the WDM / WSM being received (QDR mode, first mask cycle).
    pub(crate) dm_ldm_udm: (bool, bool),
    pub(crate) wck_seen: bool,
}

impl Engine {
    pub fn new(cfg: &Config) -> Engine {
        let n = cfg.opts.fifo_depth as usize;
        Engine {
            reads: Vec::new(),
            edcs: Vec::new(),
            writes: Vec::new(),
            fifo: vec![[FifoLane::default(); 4]; n],
            fifo_set: vec![false; n],
            wp: 0,
            rp: 0,
            scratch_dq: [0; MAX_UI],
            scratch_dbi: [false; MAX_UI],
            scratch_edc: [false; MAX_UI],
            drv: Drive::default(),
            last_read_end: i64::MIN / 2,
            last_read_cmd_t: None,
            dm_target: None,
            dm_ldm_udm: (false, false),
            wck_seen: false,
        }
    }
    pub fn reset(&mut self, cfg: &Config) {
        *self = Engine::new(cfg);
    }
}

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

impl Device {
    fn pair_lanes(&self, pair: usize) -> [usize; 2] {
        [2 * pair, 2 * pair + 1]
    }
    fn lane_active(&self, lane: usize) -> bool {
        (self.cfg.byte_mask() >> lane) & 1 == 1
    }
    fn byte_bits(lane: usize) -> u32 {
        0xFFu32 << (8 * lane)
    }
    fn active_dq_mask(&self) -> u32 {
        (0..4).filter(|l| self.lane_active(*l)).fold(0, |a, l| a | Self::byte_bits(l))
    }
    /// QDR operating mode (MR8 A9, clause 3.3).
    pub(crate) fn qdr(&self) -> bool {
        self.mr.qdr()
    }
    /// Number of DQ / DBI_n unit intervals of a burst: BL16 (QDR) or BL8 (DDR).
    pub(crate) fn nui(&self) -> usize {
        if self.qdr() { 16 } else { 8 }
    }
    /// The DQ / DBI_n unit interval in ps: tCK / 8 (QDR) or tCK / 4 (DDR).
    pub(crate) fn ui_dq(&self) -> i64 {
        if self.qdr() { self.cfg.ui_q_ps() } else { self.cfg.ui_ps() }
    }

    /// Any burst (read data, CRC, write capture) still in progress.
    pub(crate) fn busy(&self, now: u64) -> bool {
        // a burst lasts two tCK in both modes; `ui` here is the EDC unit interval tCK / 4 (9 UI = 2.25 tCK)
        let ui = self.cfg.ui_ps();
        let n = now as i64;
        self.eng.reads.iter().any(|r| n < r.start + 9 * ui)
            || self.eng.edcs.iter().any(|e| n < e.start + 9 * ui)
            || self.eng.writes.iter().any(|w| !w.done_all())
    }

    // ---------------------------------------------------------------------------------------------- WCK crossings
    pub(crate) fn wck_eval(&mut self, p: &PinsIn, prev: &PinsIn) {
        if self.phase != crate::device::Phase::Run {
            return;
        }
        let lv = [crate::device::clk(p.wck01_t, p.wck01_c), crate::device::clk(p.wck23_t, p.wck23_c)];
        let _ = prev;
        for (pair, &now) in lv.iter().enumerate() {
            let old = self.wck.lvl[pair];
            if now.is_some() {
                self.wck.lvl[pair] = now;
            }
            if let (Some(a), Some(b)) = (old, now)
                && a != b
            {
                self.crossing(pair, b, p);
            }
        }
        // the quarter-phase pins (QDR mode): the two additional unit interval boundaries of a WCK cycle
        let qv = [p.wck01_q.level(), p.wck23_q.level()];
        for (pair, &now) in qv.iter().enumerate() {
            let old = self.wck.qlvl[pair];
            if now.is_some() {
                self.wck.qlvl[pair] = now;
            }
            if let (Some(a), Some(b)) = (old, now)
                && a != b
            {
                self.crossing_q(pair, b, p);
            }
        }
        self.finish_dm_wait();
    }

    /// The quarter-phase WCK of `pair` has not crossed during the last tCK (it is not toggling).
    pub(crate) fn q_idle(&self, pair: usize, now: u64) -> bool {
        !matches!(self.wck.q_cross[pair], Some(c) if now as i64 - c as i64 <= self.tck())
    }

    /// A crossing of the quarter-phase WCK (QDR mode only; ignored in DDR mode): the UI boundaries WCK_t + 1/4 and WCK_c + 1/4 of the cycle.
    fn crossing_q(&mut self, pair: usize, q_rising: bool, p: &PinsIn) {
        let c = self.t;
        self.wck.q_cross[pair] = Some(c);
        if !self.qdr() {
            return;
        }
        self.eng.wck_seen = true;
        // the quarter phase sits tCK / 8 (a quarter of the WCK period) after the same-direction WCK_t edge: clause 3.3, tolerance tWCKQ (defined here)
        if let Some(t0) = if q_rising { self.wck.t_rise_x[pair] } else { self.wck.t_fall_x[pair] } {
            let d = c as i64 - t0 as i64;
            let err = d - self.cfg.ui_q_ps();
            let lim = self.tim.max_ps("tWCKQ") + self.mut_ps(Rule::tWCKQ);
            if err.abs() > lim && d < self.tck() {
                self.report(Rule::tWCKQ, format!("quarter-phase WCK edge {d} ps after the WCK_t edge, expected {} ps with a tolerance of {lim} ps", self.cfg.ui_q_ps()));
            }
        }
        self.sample_writes(pair, c, p);
        self.drive_pair(pair, c, false);
        self.expire(c);
    }

    fn crossing(&mut self, pair: usize, t_rising: bool, p: &PinsIn) {
        let c = self.t;
        self.eng.wck_seen = true;
        if let Some(g) = self.wck.restart_guard[pair].take() {
            let lim = self.tp("tMRSTWCK");
            let _ = g;
            self.chk(Rule::tMRSTWCK, Some(g), lim, "WCK restarted after the MRS entering WCK2CK training");
        }
        self.wck.t_cross[pair] = Some(c);
        if t_rising {
            self.wck.t_rise_x[pair] = Some(c);
        } else {
            self.wck.t_fall_x[pair] = Some(c);
        }
        if t_rising {
            if !self.wck.seeded[pair] {
                self.wck.seeded[pair] = true;
                self.wck.raw[pair] = (self.cfg.opts.div_init >> pair) & 1 == 1;
            }
            self.wck.raw[pair] = !self.wck.raw[pair];
            let inv = if pair == 0 { self.mr.wck01_inv() } else { self.mr.wck23_inv() };
            if self.wck.raw[pair] ^ inv {
                self.wck.div_rise_t[pair] = Some(c);
            }
        }
        self.sample_writes(pair, c, p);
        self.drive_pair(pair, c, true);
        self.expire(c);
    }

    fn expire(&mut self, c: u64) {
        let ui = self.cfg.ui_ps();
        let n = c as i64;
        self.eng.reads.retain(|r| n < r.start + 12 * ui);
        self.eng.edcs.retain(|e| n < e.start + 12 * ui);
    }

    // ---------------------------------------------------------------------------------------------- write capture
    pub(crate) fn start_write(&mut self, bank: usize, col: u32, mask: Mask, half: WHalf) {
        let t = self.t;
        let tck = self.tck();
        let wl = self.mr.wlmrs() as i64;
        let row = self.banks[bank].row.unwrap_or(0);
        let kind = WKind::Array { bank, row, col, mask, half };
        let dm_left = match mask {
            Mask::None => 0,
            Mask::Double => 1,
            Mask::Single => 2,
        };
        self.push_write(t, wl * tck, kind, dm_left);
    }

    fn push_write(&mut self, t: u64, wl_ps: i64, kind: WKind, dm_left: u8) {
        let tck = self.tck();
        let wr_crc = self.mr.wrcrc() && !self.mr.rdqs();
        let crc_lat = self.mr.crcwl() as i64 * tck;
        let inhibit = [0u32; MAX_UI];
        let w = WrBurst {
            start: t as i64 + wl_ps,
            n: self.nui(),
            ui: self.ui_dq(),
            qdr: self.qdr(),
            kind,
            got: [0; 2],
            dq: [(0, u32::MAX); MAX_UI],
            dbi: [(0, 0xF); MAX_UI],
            inhibit,
            dm_left,
            x_reported: false,
            wdbi: self.mr.wdbi(),
            wrcrc: wr_crc,
            crc_start: t as i64 + wl_ps + crc_lat,
        };
        self.eng.writes.push(w);
        if dm_left > 0 {
            self.eng.dm_target = Some(self.eng.writes.len() - 1);
        }
    }

    fn sample_writes(&mut self, pair: usize, c: u64, p: &PinsIn) {
        let setup = self.tim.min_ps("tDIVW") / 2;
        let mut x_rep = false;
        for wi in 0..self.eng.writes.len() {
            let (start, got, n, ui) = {
                let w = &self.eng.writes[wi];
                (w.start, w.got[pair], w.n, w.ui)
            };
            if got as usize >= n {
                continue;
            }
            let k = floor_div(c as i64 - start + ui / 2, ui);
            if k < got as i64 || k >= n as i64 {
                continue;
            }
            // UIs skipped (no WCK crossing) are unknown
            let lanes = self.pair_lanes(pair);
            // setup of the data against this crossing
            let lim = setup + self.mut_ps(Rule::tDIVW);
            let dt = c as i64 - self.t_dq_chg as i64;
            if dt < lim && self.cyc > 2 {
                self.report(Rule::tDIVW, format!("DQ / DBI_n changed {dt} ps before the WCK crossing, half the valid window is {lim} ps"));
            }
            self.wck.last_sample_t = Some(c);
            let mut missed = false;
            for u in got as i64..=k {
                let uu = u as usize;
                let w = &mut self.eng.writes[wi];
                if u < k {
                    missed = true;
                    for lane in lanes {
                        w.dq[uu].1 |= 0xFF << (8 * lane);
                    }
                    continue;
                }
                for lane in lanes {
                    if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                        continue;
                    }
                    let m = 0xFFu32 << (8 * lane);
                    let v = p.dq.val & m;
                    let unk = p.dq.unk & m;
                    w.dq[uu].0 = (w.dq[uu].0 & !m) | v;
                    w.dq[uu].1 = (w.dq[uu].1 & !m) | unk;
                    let bit = 1u8 << lane;
                    let dv = p.dbi_n.val as u8 & bit;
                    w.dbi[uu].0 = (w.dbi[uu].0 & !bit) | dv;
                    w.dbi[uu].1 = (w.dbi[uu].1 & !bit) | (p.dbi_n.unk as u8 & bit);
                    if (unk != 0 || (p.dbi_n.unk as u8 & bit != 0 && w.wdbi)) && !w.x_reported {
                        w.x_reported = true;
                        x_rep = true;
                    }
                }
            }
            // a missing crossing in QDR mode with the quarter-phase WCK idle is `wck_q_missing` (reported at the command), not an X on the pins
            if missed && !(self.qdr() && self.q_idle(pair, c)) {
                x_rep = true;
            }
            self.eng.writes[wi].got[pair] = (k + 1) as u8;
        }
        if x_rep {
            self.report(Rule::x_pin, "X/Z on DQ / DBI_n (or a missing WCK crossing) inside a write burst".into());
        }
        self.finish_writes();
    }

    pub(crate) fn data_hold_check(&mut self) {
        let Some(s) = self.wck.last_sample_t else { return };
        let hold = self.tim.min_ps("tDIVW") / 2 + self.mut_ps(Rule::tDIVW);
        let dt = self.t as i64 - s as i64;
        if dt >= 0 && dt < hold && self.t != s {
            self.report(Rule::tDIVW, format!("DQ / DBI_n changed {dt} ps after the WCK crossing, half the valid window is {hold} ps"));
        }
    }

    // ---- data mask cycles
    pub(crate) fn dm_cycle(&mut self, cycle: usize, first: Half, second: Half) {
        let Some(wi) = self.eng.dm_target else { return };
        let kind = match self.eng.writes.get(wi).map(|w| w.kind) {
            Some(WKind::Array { mask, .. }) => mask,
            _ => return,
        };
        let active = self.cfg.byte_mask();
        if self.eng.writes[wi].qdr {
            self.dm_cycle_qdr(wi, kind, cycle, first, second, active);
            return;
        }
        let g0: u8 = active & 0b0011;
        let g1: u8 = active & 0b1100;
        for (half, h) in [(0usize, first), (1usize, second)] {
            // Tables 27 / 28: A10, A9, BA0, BA3 mask the lower bytes at burst positions 0..3 (CK_t) and A0..A3 at 4..7 (CK_c);
            // BA2, BA1, A11, A8 / A4, A5, A6, A7 the upper bytes
            for pin in [0u32, 1, 2, 3, 4, 5, 6, 9] {
                if !h.pin(pin) {
                    continue;
                }
                let (grp, ui) = (u32::from(pin >= 4), (if pin == 9 { 3 } else { pin % 4 }) as usize + 4 * half);
                let bytes: u8 = match kind {
                    Mask::Double => {
                        if grp == 0 { g0 } else { g1 }
                    }
                    Mask::Single => {
                        // cycle 0 covers bytes 0 and 2, cycle 1 bytes 1 and 3 (Tables 22 - 24)
                        let sel: u8 = if cycle == 0 { 0b0101 } else { 0b1010 };
                        let b = if grp == 0 { 0b0011 } else { 0b1100 };
                        sel & b & active
                    }
                    Mask::None => 0,
                };
                for lane in 0..4 {
                    if (bytes >> lane) & 1 == 1 {
                        self.eng.writes[wi].inhibit[ui] |= 0xFFu32 << (8 * lane);
                    }
                }
            }
        }
    }

    /// QDR mask cycle (clause 7.8 Tables 24 - 26): eight mask bits per address half, one per burst position of the 16 UI burst; the lanes they
    /// apply to are selected by LDM (A12, CK_t half) and UDM (A13, CK_c half) of the FIRST mask cycle: the other half of the bus is inhibited
    /// for the whole burst.
    fn dm_cycle_qdr(&mut self, wi: usize, kind: Mask, cycle: usize, first: Half, second: Half, active: u8) {
        if cycle == 0 {
            let ldm = first.pin(crate::command::P_A12);
            let udm = second.pin(crate::command::P_A13);
            self.eng.dm_ldm_udm = (ldm, udm);
            if ldm && udm {
                self.report(Rule::dm_reserved, "LDM = UDM = 1 in the first data mask cycle (reserved, Table 24)".into());
            }
            // the half of the bus the mask is not applied to is write inhibit for the whole burst
            let inh: u8 = match (ldm, udm) {
                (false, true) => 0b1100,
                (true, false) => 0b0011,
                _ => 0,
            };
            for u in 0..16 {
                for lane in 0..4 {
                    if (inh >> lane) & 1 == 1 {
                        self.eng.writes[wi].inhibit[u] |= 0xFFu32 << (8 * lane);
                    }
                }
            }
        }
        let (ldm, udm) = self.eng.dm_ldm_udm;
        // the bytes the DM bits of this cycle apply to (Table 25 for WDM, Table 26 for WSM)
        let sel: u8 = match (kind, cycle, ldm, udm) {
            (_, _, true, true) | (Mask::None, ..) => 0,
            (Mask::Double, _, false, false) => 0b1111,
            (Mask::Double, _, false, true) => 0b0011,
            (Mask::Double, _, true, false) => 0b1100,
            (Mask::Single, 0, false, false) => 0b1001,
            (Mask::Single, 0, false, true) => 0b0001,
            (Mask::Single, 0, true, false) => 0b1000,
            (Mask::Single, _, false, false) => 0b0110,
            (Mask::Single, _, false, true) => 0b0010,
            (Mask::Single, _, true, false) => 0b0100,
        } & active;
        for (half, h) in [(0usize, first), (1usize, second)] {
            // pins A10, A9, BA0, BA3 / A0 - A3 are the burst positions 0 - 3 / 4 - 7, pins BA2, BA1, A11, A8 / A4 - A7 the positions 8 - 11 / 12 - 15
            for (i, pin) in [0u32, 1, 2, 3, 4, 5, 6, 9].into_iter().enumerate() {
                if !h.pin(pin) {
                    continue;
                }
                let ui = if i < 4 { 4 * half + i } else { 8 + 4 * half + i - 4 };
                for lane in 0..4 {
                    if (sel >> lane) & 1 == 1 {
                        self.eng.writes[wi].inhibit[ui] |= 0xFFu32 << (8 * lane);
                    }
                }
            }
        }
    }

    pub(crate) fn dm_done(&mut self) {
        if let Some(wi) = self.eng.dm_target.take() {
            self.eng.writes[wi].dm_left = 0;
        }
        self.finish_writes();
    }

    fn finish_dm_wait(&mut self) {}

    fn finish_writes(&mut self) {
        let mut i = 0;
        while i < self.eng.writes.len() {
            if self.eng.writes[i].done_all() {
                let w = self.eng.writes.remove(i);
                if let Some(t) = self.eng.dm_target.as_mut()
                    && *t > i
                {
                    *t -= 1;
                }
                self.commit_write(w);
            } else {
                i += 1;
            }
        }
    }

    fn commit_write(&mut self, w: WrBurst) {
        let active = self.active_dq_mask();
        let n = w.n;
        let mut data = [(0u32, 0u32); MAX_UI];
        let mut mask = [0u32; MAX_UI];
        for u in 0..n {
            let (mut v, mut unk) = w.dq[u];
            for lane in 0..4 {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                let bm = 0xFFu32 << (8 * lane);
                if w.wdbi {
                    let bit = 1u8 << lane;
                    if w.dbi[u].1 & bit != 0 {
                        unk |= bm;
                    } else if w.dbi[u].0 & bit == 0 {
                        v = (v & !bm) | (!v & bm);
                    }
                }
            }
            data[u] = (v & active, unk & active);
            let hm = match w.kind {
                WKind::Array { half: WHalf::Lower, .. } => 0x0000_FFFF,
                WKind::Array { half: WHalf::Upper, .. } => 0xFFFF_0000,
                _ => u32::MAX,
            };
            mask[u] = active & !w.inhibit[u] & hm;
        }
        // EDC CRC of the raw lanes (clause 7.12: before DBI decoding)
        let mut crcv = [0u8; 4];
        let mut crcu = [false; 4];
        for lane in 0..4 {
            if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                continue;
            }
            let (c, u) = lane_crc_of(&w.dq, &w.dbi, lane, w.wdbi, w.qdr);
            crcv[lane] = c;
            crcu[lane] = u;
        }
        match w.kind {
            WKind::Array { bank, row, col, .. } => {
                // the two 16-bit halves are addressed separately (CAL for DQ[15:0], CAU for DQ[31:16]; Table 3 note 3). A BL16 access is the two
                // BL8 granules of the same address with A6 = 0 (UI 0..7) and A6 = 1 (UI 8..15); A6 is not evaluated in QDR mode (clause 3.4)
                for chunk in 0..n / 8 {
                    let c = if w.qdr { (col & !0x40) | (chunk as u32) << 6 } else { col };
                    let (kl, ku) = half_keys(c);
                    let mut d8 = [(0u32, 0u32); 8];
                    let (mut ml, mut mu) = ([0u32; 8], [0u32; 8]);
                    for u in 0..8 {
                        d8[u] = data[8 * chunk + u];
                        ml[u] = mask[8 * chunk + u] & 0x0000_FFFF;
                        mu[u] = mask[8 * chunk + u] & 0xFFFF_0000;
                    }
                    if ml.iter().any(|m| *m != 0) {
                        self.mem.write((bank as u8, row, kl), &d8, &ml, self.cfg.opts.uninit);
                    }
                    if mu.iter().any(|m| *m != 0) {
                        self.mem.write((bank as u8, row, ku), &d8, &mu, self.cfg.opts.uninit);
                    }
                }
                if w.wrcrc {
                    self.eng.edcs.push(EdcBurst { start: w.crc_start, crc: crcv, unk: crcu });
                }
            }
            WKind::Train => {
                // WRTR: write the READ FIFO (no CRC returned; the CRC goes into the EDC FIFO when WRCRC is on)
                let nf = self.eng.fifo.len();
                let wp = self.eng.wp;
                let mut ent = [FifoLane::default(); 4];
                for lane in 0..4 {
                    for pin in 0..8 {
                        for u in 0..n {
                            let b = (w.dq[u].0 >> (8 * lane + pin)) & 1;
                            let x = (w.dq[u].1 >> (8 * lane + pin)) & 1;
                            ent[lane].dq[pin] |= (b as u16) << u;
                            ent[lane].dq_unk[pin] |= (x as u16) << u;
                        }
                    }
                    for u in 0..n {
                        let dbi = if w.wdbi { (w.dbi[u].0 >> lane) & 1 } else { 1 };
                        let dbiu = if w.wdbi { (w.dbi[u].1 >> lane) & 1 } else { 0 };
                        ent[lane].dbi |= (dbi as u16) << u;
                        ent[lane].dbi_unk |= (dbiu as u16) << u;
                    }
                    if w.wrcrc {
                        ent[lane].edc = crcv[lane];
                        ent[lane].edc_unk = if crcu[lane] { 0xFF } else { 0 };
                    } else {
                        ent[lane].edc = 0xFF;
                    }
                }
                self.eng.fifo[wp] = ent;
                self.eng.fifo_set[wp] = true;
                self.eng.wp = (wp + 1) % nf;
            }
        }
    }

    // ---------------------------------------------------------------------------------------------- reads
    pub(crate) fn start_read(&mut self, bank: usize, col: u32) {
        let t = self.t;
        let tck = self.tck();
        let cl = self.mr.clmrs() as i64;
        let row = self.banks[bank].row.unwrap_or(0);
        let n = self.nui();
        let qdr = self.qdr();
        let mut burst = [(0u32, 0u32); MAX_UI];
        for chunk in 0..n / 8 {
            // a BL16 access reads the two BL8 granules with A6 = 0 and A6 = 1 (clause 3.4)
            let c = if qdr { (col & !0x40) | (chunk as u32) << 6 } else { col };
            let (kl, ku) = half_keys(c);
            let (bl, bu) = (self.mem.read((bank as u8, row, kl), self.cfg.opts.uninit), self.mem.read((bank as u8, row, ku), self.cfg.opts.uninit));
            for u in 0..8 {
                burst[8 * chunk + u] = ((bl[u].0 & 0xFFFF) | (bu[u].0 & 0xFFFF_0000), (bl[u].1 & 0xFFFF) | (bu[u].1 & 0xFFFF_0000));
            }
        }
        let active = self.active_dq_mask();
        let mut dq = [(0u32, 0u32); MAX_UI];
        let mut dbi = [(0u8, 0u8); MAX_UI];
        let rdbi = self.mr.rdbi();
        for u in 0..n {
            let (mut v, mut unk) = burst[u];
            v &= active;
            unk &= active;
            let mut dv = 0u8;
            let mut du = 0u8;
            for lane in 0..4 {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                let bm = 0xFFu32 << (8 * lane);
                if unk & bm != 0 {
                    du |= 1 << lane;
                    continue;
                }
                let zeros = 8 - ((v & bm).count_ones());
                if rdbi && zeros > 4 {
                    v = (v & !bm) | (!v & bm);
                    // DBI_n low
                } else {
                    dv |= 1 << lane;
                }
            }
            dq[u] = (v, unk);
            dbi[u] = (dv, du);
        }
        self.push_read(RdBurst { start: t as i64 + cl * tck, n, dq, dbi, dbi_en: rdbi, preamble: false });
    }

    fn push_read(&mut self, mut r: RdBurst) {
        let tck = self.tck();
        let t = self.t;
        self.eng.last_read_cmd_t = Some(t);
        // DQ preamble (MR7 A5, QDR mode only): one tCK, only when the burst does not abut the previous one (clauses 7.9.1)
        if self.mr.dq_preamble() && self.qdr() && r.start - self.eng.last_read_end >= tck {
            r.preamble = true;
        }
        self.eng.last_read_end = r.start + 2 * tck;
        if self.mr.rdcrc() && !self.mr.rdqs() {
            let crcrl = self.mr.crcrl(&self.cfg.opts) as i64;
            let mut crcv = [0u8; 4];
            let mut crcu = [false; 4];
            for lane in 0..4 {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                let (c, u) = lane_crc_of(&r.dq, &r.dbi, lane, r.dbi_en, self.qdr());
                crcv[lane] = c;
                crcu[lane] = u;
            }
            self.eng.edcs.push(EdcBurst { start: r.start + crcrl * tck, crc: crcv, unk: crcu });
        }
        self.eng.reads.push(r);
    }

    // ---------------------------------------------------------------------------------------------- training FIFO
    /// LDFF (clause 6.4.1): burst position `pos` (0..15 in QDR mode, 0..7 in DDR mode: A12 is a don't care there) of the scratch memory; the
    /// last position moves the whole burst into the READ FIFO. The EDC data of burst positions 8..15 are ignored.
    pub(crate) fn ldff(&mut self, pos: u8, dq: u8, dbi: bool, edc: bool) {
        let n = self.nui();
        let p = pos as usize & (n - 1);
        self.eng.scratch_dq[p] = dq;
        self.eng.scratch_dbi[p] = dbi;
        self.eng.scratch_edc[p] = edc;
        if p == n - 1 {
            let nf = self.eng.fifo.len();
            let wp = self.eng.wp;
            // one burst position carries the same value on all four bytes (Figure 48)
            let mut e = FifoLane::default();
            for u in 0..n {
                for pin in 0..8 {
                    e.dq[pin] |= (((self.eng.scratch_dq[u] >> pin) & 1) as u16) << u;
                }
                e.dbi |= (self.eng.scratch_dbi[u] as u16) << u;
                if u < 8 {
                    e.edc |= (self.eng.scratch_edc[u] as u8) << u;
                }
            }
            self.eng.fifo[wp] = [e; 4];
            self.eng.fifo_set[wp] = true;
            self.eng.wp = (wp + 1) % nf;
        }
    }

    pub(crate) fn start_rdtr(&mut self) {
        let t = self.t;
        let tck = self.tck();
        let cl = self.mr.clmrs() as i64;
        let n = self.nui();
        let nf = self.eng.fifo.len();
        let rp = self.eng.rp;
        let ent = self.eng.fifo[rp];
        let set = self.eng.fifo_set[rp];
        self.eng.rp = (rp + 1) % nf;
        let mut dq = [(0u32, 0u32); MAX_UI];
        let mut dbi = [(0u8, 0u8); MAX_UI];
        for u in 0..n {
            for (lane, e) in ent.iter().enumerate() {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                for pin in 0..8 {
                    let b = (e.dq[pin] >> u) & 1;
                    let x = ((e.dq_unk[pin] >> u) & 1) | !set as u16;
                    dq[u].0 |= (b as u32) << (8 * lane + pin);
                    dq[u].1 |= (x as u32) << (8 * lane + pin);
                }
                dbi[u].0 |= (((e.dbi >> u) & 1) as u8) << lane;
                dbi[u].1 |= ((((e.dbi_unk >> u) & 1) as u8) | !set as u8) << lane;
            }
        }
        let rdbi = self.mr.rdbi();
        let r = RdBurst { start: t as i64 + cl * tck, n, dq, dbi, dbi_en: rdbi, preamble: false };
        let mut r = r;
        if self.mr.dq_preamble() && self.qdr() && r.start - self.eng.last_read_end >= tck {
            r.preamble = true;
        }
        self.eng.last_read_end = r.start + 2 * tck;
        self.eng.last_read_cmd_t = Some(t);
        if self.mr.rdcrc() && !self.mr.rdqs() {
            let crcrl = self.mr.crcrl(&self.cfg.opts) as i64;
            let mut crcv = [0u8; 4];
            let mut crcu = [false; 4];
            for lane in 0..4 {
                crcv[lane] = ent[lane].edc;
                crcu[lane] = ent[lane].edc_unk != 0 || !set;
            }
            self.eng.edcs.push(EdcBurst { start: r.start + crcrl * tck, crc: crcv, unk: crcu });
        }
        self.eng.reads.push(r);
    }

    pub(crate) fn start_wrtr(&mut self) {
        let t = self.t;
        let wl = self.mr.wlmrs() as i64 * self.tck();
        self.push_write(t, wl, WKind::Train, 0);
    }

    // ---------------------------------------------------------------------------------------------- WCK2CK training
    pub(crate) fn enter_wck_training(&mut self) {
        let t = self.t;
        let tmin = self.tp("tWCK2MRS");
        let tck = self.tck();
        for pair in 0..2 {
            // WCK stopped (WCK_t low, WCK_c high; no crossing for more than a CK cycle): the MRS must follow the stop by tWCK2MRS,
            // then the divide-by-2 circuits are reset (clause 5.3 Example 2)
            if self.wck.lvl[pair] == Some(false)
                && let Some(x) = self.wck.t_cross[pair]
            {
                let idle = t as i64 - x as i64;
                if idle > tck {
                    let lim = tmin + self.mut_ps(Rule::tWCK2MRS);
                    if idle < lim {
                        self.report(Rule::tWCK2MRS, format!("MRS {idle} ps after WCK stopped, tWCK2MRS = {lim} ps"));
                    } else {
                        self.wck.raw[pair] = false;
                        self.wck.seeded[pair] = true;
                        self.wck.restart_guard[pair] = Some(t);
                    }
                }
            }
            self.wck.sense[pair] = None;
        }
        self.trained = false;
        self.t_train_mrs = Some(t);
    }

    pub(crate) fn exit_wck_training(&mut self) {
        let t = self.t;
        if self.mr.pll_on() {
            let lk = if self.mr.fast_lock() { self.tp("tFLK") } else { self.tp("tLK") };
            match self.pll_reset_t {
                Some(r) => self.chk(Rule::tLK, Some(r), lk, "WCK2CK training exit after the PLL/DLL reset"),
                None => self.report(Rule::tLK, "WCK2CK training exit with the PLL/DLL never reset".into()),
            }
        }
        let sync = self.tim.min_ps("tWCK2CKSYNC");
        for pair in 0..2 {
            match self.align_error(pair) {
                Some(e) if e.abs() <= sync + self.mut_ps(Rule::tWCK2CKSYNC) => {}
                Some(e) => self.report(Rule::tWCK2CKSYNC, format!("WCK{pair}/CK offset {e} ps at WCK2CK training exit, tWCK2CKSYNC = {sync} ps")),
                None => self.report(Rule::tWCK2CKSYNC, format!("no WCK pair {pair} phase at WCK2CK training exit")),
            }
        }
        self.trained = true;
        self.eng.wp = 0;
        self.eng.rp = 0;
        self.fifo_loads = 0;
        self.fifo_reads = 0;
        self.ldff_seen = 0;
        let _ = t;
    }

    pub(crate) fn wck_inversion_changed(&mut self) {
        for pair in 0..2 {
            // Inverting the internal phase moves the divided clock by one WCK cycle (2 UI).
            if let Some(r) = self.wck.div_rise_t[pair] {
                let tck = self.tck();
                self.wck.div_rise_t[pair] = Some((r as i64 + tck / 2).max(0) as u64);
            }
        }
    }

    /// Signed phase error (ps) of the divided WCK rising edge against the nearest CK_t rising edge; negative = early.
    pub(crate) fn align_error(&self, pair: usize) -> Option<i64> {
        let d = self.wck.div_rise_t[pair]? as i64;
        let ck = self.t_rise? as i64;
        let tck = self.tck();
        let m = (d - ck).rem_euclid(tck);
        let e = if m > tck / 2 { m - tck } else { m };
        Some(e)
    }

    pub(crate) fn wck_drift_check(&mut self) {
        let lim = self.tim.min_ps("tWCK2CK") + self.mut_ps(Rule::tWCK2CK);
        for pair in 0..2 {
            if let Some(e) = self.align_error(pair)
                && e.abs() > lim
            {
                self.report(Rule::tWCK2CK, format!("WCK{pair}/CK offset {e} ps, tWCK2CK = {lim} ps: WCK2CK training must be repeated"));
            }
        }
    }

    /// Phase detector sampling at each CK_t rising edge (clause 5.3 Table 12).
    pub(crate) fn wck_ck_rise(&mut self) {
        if !self.mr.wck2ck_training() {
            return;
        }
        let t = self.t;
        for pair in 0..2 {
            let inv = if pair == 0 { self.mr.wck01_inv() } else { self.mr.wck23_inv() };
            self.wck.sense[pair] = if !self.wck.seeded[pair] || self.wck.t_cross[pair] == Some(t) {
                Some(None)
            } else {
                Some(Some(self.wck.raw[pair] ^ inv))
            };
        }
    }

    // ---------------------------------------------------------------------------------------------- address training
    pub(crate) fn enter_adt(&mut self) {
        self.adt_ad = None;
    }
    pub(crate) fn exit_adt(&mut self) {
        self.adt_ad = None;
    }
    pub(crate) fn adt_read(&mut self) {
        self.adt_ad = self.pending_adt;
    }
    pub(crate) fn info_changed(&mut self) {}

    // ---------------------------------------------------------------------------------------------- output drive
    /// Drive DQ / DBI_n (every WCK crossing of the data unit interval grid) and, when `with_edc`, the EDC pins (WCK_t / WCK_c crossings only: the
    /// EDC runs at the DDR rate in both modes).
    fn drive_pair(&mut self, pair: usize, c: u64, with_edc: bool) {
        let ui = self.ui_dq();
        let tck = self.tck();
        let lanes = self.pair_lanes(pair);
        let n = c as i64;
        for lane in lanes {
            if !self.lane_active(lane) {
                continue;
            }
            let bm = 0xFFu32 << (8 * lane);
            let bit8 = 1u8 << lane;
            // ---- DQ / DBI
            let mut sel: Option<(usize, i64)> = None;
            let mut post = false;
            // the preamble lasts one tCK (8 UI in QDR mode, Figure 91)
            let npre = tck / ui;
            for (i, r) in self.eng.reads.iter().enumerate() {
                let k = floor_div(n - r.start + ui / 2, ui);
                if (0..r.n as i64).contains(&k) {
                    sel = Some((i, k));
                } else if k == r.n as i64 {
                    post = true;
                } else if (-npre..0).contains(&k) && r.preamble && sel.is_none() {
                    sel = Some((i, k));
                }
            }
            let d = &mut self.eng.drv;
            d.dq_oe &= !bm;
            d.dbi_oe &= !bit8;
            if let Some((i, k)) = sel {
                let r = self.eng.reads[i];
                if k >= 0 {
                    let (v, unk) = r.dq[k as usize];
                    let d = &mut self.eng.drv;
                    d.dq = (d.dq & !bm) | (v & bm);
                    d.dq_unk = (d.dq_unk & !bm) | (unk & bm);
                    d.dq_oe |= bm;
                    if r.dbi_en {
                        let (dv, du) = r.dbi[k as usize];
                        d.dbi = (d.dbi & !bit8) | (dv & bit8);
                        d.dbi_unk = (d.dbi_unk & !bit8) | (du & bit8);
                        d.dbi_oe |= bit8;
                    }
                } else {
                    // preamble: DQ7, DQ5, DQ3, DQ1 and DBI_n carry 0 1 0 1 0 1 0 1, the others 1 0 1 0 1 0 1 0 (Figure 91)
                    let odd = (k + npre) % 2 == 1;
                    let mut v = 0u32;
                    for pin in 0..8u32 {
                        let hi_pin = pin % 2 == 1;
                        let bitv = if hi_pin { odd } else { !odd };
                        v |= (bitv as u32) << pin;
                    }
                    let d = &mut self.eng.drv;
                    d.dq = (d.dq & !bm) | ((v << (8 * lane)) & bm);
                    d.dq_unk &= !bm;
                    d.dq_oe |= bm;
                    // the DBI_n pin is a DQ during the preamble when RDBI is enabled; otherwise it does not toggle (ODT, clause 7.9.1)
                    if r.dbi_en {
                        d.dbi = (d.dbi & !bit8) | if odd { bit8 } else { 0 };
                        d.dbi_unk &= !bit8;
                        d.dbi_oe |= bit8;
                    }
                }
            } else if post {
                let d = &mut self.eng.drv;
                d.dq |= bm;
                d.dq_unk &= !bm;
                d.dq_oe |= bm;
                if self.mr.rdbi() {
                    d.dbi |= bit8;
                    d.dbi_unk &= !bit8;
                    d.dbi_oe |= bit8;
                }
            }
            // ---- EDC
            if with_edc {
                self.drive_edc(lane, n, self.cfg.ui_ps());
            }
        }
    }

    fn drive_edc(&mut self, lane: usize, n: i64, ui: i64) {
        let tck = self.tck();
        // phase of the UI within the CK cycle
        let base = self.t_rise.map(|t| t as i64).unwrap_or(0);
        let ph = floor_div(n - base + ui / 2, ui).rem_euclid(4) as u32;
        let hold = self.mr.edc_hold();
        let mut bit = (hold >> ph) & 1 == 1;
        if self.mr.edc13inv() && lane % 2 == 1 {
            bit = !bit;
        }
        let mut v: u8 = 0b010 | bit as u8; // driven, known
        let pd_lane = |pair: usize| 2 * pair + (self.cfg.width == Width::X16 && self.cfg.mf) as usize;
        if self.mr.wck2ck_training() && lane == pd_lane(lane / 2) {
            let pair = lane / 2;
            v = match self.wck.sense[pair] {
                Some(Some(early)) => {
                    let h = (hold >> ph) & 1 == 1;
                    0b010 | (if early { h } else { !h }) as u8
                }
                Some(None) => 0b110,
                None => 0b010 | 1,
            };
        } else if self.mr.rdqs() {
            // RDQS mode (clause 7.21): fixed 1010 strobe with a 4 UI preamble around read data; High otherwise
            let mut b = true;
            for r in &self.eng.reads {
                let k = floor_div(n - r.start + ui / 2, ui);
                if (-4..8).contains(&k) {
                    b = (k + 4) % 2 == 0;
                    if self.mr.edc13inv() && lane % 2 == 1 {
                        b = !b;
                    }
                }
            }
            v = 0b010 | b as u8;
        } else {
            for e in &self.eng.edcs {
                let k = floor_div(n - e.start + ui / 2, ui);
                if (0..8).contains(&k) {
                    v = if e.unk[lane] { 0b110 } else { 0b010 | ((e.crc[lane] >> k) & 1) };
                }
            }
        }
        let _ = tck;
        self.eng.drv.edc[lane] = v;
    }

    pub(crate) fn out_pins(&mut self) -> PinsOut {
        let mut o = PinsOut::default();
        if self.phase != crate::device::Phase::Run {
            return o;
        }
        let active = self.active_dq_mask();
        let d = self.eng.drv;
        let mut dq = Bits::new(d.dq, d.dq_unk);
        let mut dq_oe = d.dq_oe & active;
        let mut dbi = Bits::new(d.dbi as u32, d.dbi_unk as u32);
        let mut dbi_oe = d.dbi_oe as u32;
        let mut adt_edc: Option<u8> = None;
        // ---- address training: the bridge from the address inputs to DQ / DBI_n
        if self.mr.adt() {
            dq_oe = active;
            dbi_oe = (0..4).filter(|l| self.lane_active(*l)).fold(0, |a, l| a | 1 << l);
            let (v, unk, dv, du) = match self.adt_ad {
                Some((f, s)) => {
                    let (v, dv, ed) = adt_map(f, s);
                    adt_edc = Some(ed);
                    (v, 0, dv, 0)
                }
                None => (0, u32::MAX, 0, 0xF),
            };
            dq = Bits::new(v, unk);
            dbi = Bits::new(dv as u32, du as u32);
        } else if self.mr.info() == 1 || self.mr.info() == 2 {
            let (code, mask) = self.info_code();
            dq = Bits::known(code);
            dq_oe = mask & active;
            dbi_oe = 0;
        }
        o.dq = dq;
        o.dq_oe = dq_oe;
        o.dbi_n = dbi;
        o.dbi_oe = dbi_oe & 0xF;
        // ---- EDC
        let mut ev = 0u32;
        let mut eu = 0u32;
        let mut eo = 0u32;
        let hiz = self.mr.edc_hiz();
        for lane in 0..4 {
            if !self.lane_active(lane) || hiz {
                continue;
            }
            let (drive, level, unk) = match self.power {
                _ if self.mr.adt() => (true, adt_edc.is_some_and(|e| (e >> lane) & 1 == 1), adt_edc.is_none()),
                crate::device::Power::SelfRefresh => (true, true, false),
                crate::device::Power::PowerDown { .. } if self.mr.lp2() => (true, true, false),
                _ => {
                    let e = self.eng.drv.edc[lane];
                    if !self.eng.wck_seen || e == 0 {
                        (true, true, false) // High until a stable WCK is present (Table 27)
                    } else {
                        (true, e & 1 == 1, e & 0b100 != 0)
                    }
                }
            };
            if drive {
                eo |= 1 << lane;
                ev |= (level as u32) << lane;
                eu |= (unk as u32) << lane;
            }
        }
        o.edc = Bits::new(ev, eu);
        o.edc_oe = eo;
        // ---- termination (informational)
        for lane in 0..4 {
            let driving = (dq_oe >> (8 * lane)) & 0xFF != 0;
            o.rtt_dq[lane] = if driving || !self.lane_active(lane) { 0 } else { self.mr.data_term() };
        }
        o
    }

    /// Vendor ID (MR3 A7:A6 = 01) or temperature readout (10) on the DQ pins (clause 3.3 Tables 2-5, 7.24 Table 38).
    fn info_code(&self) -> (u32, u32) {
        let mf = self.cfg.mf;
        let o = &self.cfg.opts;
        if self.mr.info() == 1 {
            // Table 13: vendor code [3:0], revision [7:4], density [10:8] (Table 15), RFU [15:11] = 11111; the FIFO depth is fixed to 6
            let d = self.cfg.density.idx() as u32;
            let word = (o.vendor_code as u32 & 0xF) | (o.revision as u32 & 0xF) << 4 | d << 8 | 0x1F << 11;
            let (lo_byte, hi_byte) = if !mf { (0usize, 2usize) } else { (3, 1) };
            let mut v = 0u32;
            let mut m = 0u32;
            v |= (word & 0xFF) << (8 * lo_byte);
            v |= ((word >> 8) & 0xFF) << (8 * hi_byte);
            m |= 0xFF << (8 * lo_byte) | 0xFF << (8 * hi_byte);
            if o.vendor_replicate && self.cfg.width == Width::X32 {
                let (rl, rh) = if !mf { (1usize, 3usize) } else { (0, 2) };
                v |= (word & 0xFF) << (8 * rl);
                v |= ((word >> 8) & 0xFF) << (8 * rh);
                m |= 0xFF << (8 * rl) | 0xFF << (8 * rh);
            }
            (v, m)
        } else {
            let code = ((o.temp_c + 40) / 2).clamp(0, 80) as u32;
            let byte = if !mf { 0 } else { 3 };
            (code << (8 * byte), 0xFF << (8 * byte))
        }
    }
}

/// Memory keys of the two 16-bit halves of a column address `col` (CAL | CAU << 7): the lower half is keyed by CAL (A0..A6), the upper by CAU with A6.
pub(crate) fn half_keys(col: u32) -> (u32, u32) {
    let cal = col & 0x7F;
    let cau = (col >> 7) & 0x3F;
    (cal, 1 << 31 | cau | (cal >> 6) << 6)
}

/// Address training map (clause 6.2 Table 17): returns the 32 DQ bits, the four DBI_n bits and the four EDC bits for the raw first / second halves
/// (pin order of `command::FIRST` / `SECOND`).
pub fn adt_map(first: u16, second: u16) -> (u32, u8, u8) {
    // pin -> (DQ a, DQ b); pins 7 and 8 -> DBI (A12 / A13) and EDC (A14 / A15)
    const F: [(u32, u32); 10] = [(0, 8), (2, 10), (4, 12), (6, 14), (16, 24), (18, 26), (20, 28), (99, 99), (99, 99), (22, 30)];
    const S: [(u32, u32); 10] = [(1, 9), (3, 11), (5, 13), (7, 15), (17, 25), (19, 27), (21, 29), (99, 99), (99, 99), (23, 31)];
    let mut dq = 0u32;
    let (mut dbi, mut edc) = (0u8, 0u8);
    for pin in 0..10 {
        for (h, tab, lanes) in [(first, &F, 0b0011u8), (second, &S, 0b1100u8)] {
            if (h >> pin) & 1 == 0 {
                continue;
            }
            match pin {
                7 => dbi |= lanes,
                8 => edc |= lanes,
                _ => dq |= 1 << tab[pin].0 | 1 << tab[pin].1,
            }
        }
    }
    (dq, dbi, edc)
}

impl WrBurst {
    fn done_all(&self) -> bool {
        self.got[0] as usize >= self.n && self.got[1] as usize >= self.n && self.dm_left == 0
    }
}

/// CRC of one lane from per-UI words (`dq[u]` = the 32 pin values at UI u; 16 UI in QDR mode, 8 in DDR mode). With `dbi_on` false the DBI_n input
/// is assumed 1 on every UI (clause 3.8, applied to the 144 / 72 input bits before step 1). Returns (crc, unknown).
pub(crate) fn lane_crc_of(dq: &[(u32, u32); MAX_UI], dbi: &[(u8, u8); MAX_UI], lane: usize, dbi_on: bool, qdr: bool) -> (u8, bool) {
    let n = if qdr { 16 } else { 8 };
    // pin 0..7 = DQ0..DQ7, pin 8 = DBI_n; bit u = UI u
    let mut x = [0u16; 9];
    let mut unk = false;
    for u in 0..n {
        let w = dq[u].0 >> (8 * lane);
        if (dq[u].1 >> (8 * lane)) & 0xFF != 0 {
            unk = true;
        }
        for (pin, p) in x.iter_mut().take(8).enumerate() {
            *p |= (((w >> pin) & 1) as u16) << u;
        }
        let (dv, du) = dbi[u];
        if dbi_on {
            if (du >> lane) & 1 == 1 {
                unk = true;
            }
            x[8] |= (((dv >> lane) & 1) as u16) << u;
        } else {
            x[8] |= 1 << u;
        }
    }
    (crc::lane_crc_burst(&x, qdr), unk)
}
