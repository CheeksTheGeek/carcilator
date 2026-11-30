// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The WCK-synchronous data engine (JESD232A.01 clauses 5, 7.7 - 7.12, 7.21, 7.24): write capture at the WCK crossings, read
//! drive, EDC CRC and hold pattern, WCK2CK training phase detector, the READ FIFO of read / write training, address training,
//! Vendor ID / temperature readout, DBI, data masks.
//!
//! Timing model (docs/design/gddr5x.md GD3): the data unit interval is UI = tCK / 4 and every UI boundary is a WCK_t or WCK_c
//! rising crossing (clause 2.4). A burst starts at `t_cmd + L * tCK` (WL / CL, ideal WCK2CK alignment, tWCK2DQI = tWCK2DQO = 0);
//! UI k is sampled / driven at the WCK crossing in `[start + k UI - UI/2, start + k UI + UI/2)`.

use crate::command::{Half, Mask, WHalf};
use crate::config::{Config, Width};
use crate::crc;
use crate::device::Device;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

/// WCK clock-pair state (two pairs: WCK01 and WCK23).
#[derive(Clone, Debug, Default)]
pub struct WckState {
    pub lvl: [Option<bool>; 2],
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
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RdBurst {
    pub start: i64,
    pub dq: [(u32, u32); 8],
    pub dbi: [(u8, u8); 8],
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
    pub kind: WKind,
    pub got: [u8; 2],
    pub dq: [(u32, u32); 8],
    pub dbi: [(u8, u8); 8],
    pub inhibit: [u32; 8],
    pub dm_left: u8,
    pub x_reported: bool,
    pub wdbi: bool,
    pub wrcrc: bool,
    pub crc_start: i64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FifoLane {
    pub dq: [u8; 8],
    pub dq_unk: [u8; 8],
    pub dbi: u8,
    pub dbi_unk: u8,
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
    pub(crate) scratch: [FifoLane; 8],
    pub(crate) drv: Drive,
    pub(crate) last_read_end: i64,
    pub last_read_cmd_t: Option<u64>,
    pub(crate) dm_target: Option<usize>,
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
            scratch: [FifoLane::default(); 8],
            drv: Drive::default(),
            last_read_end: i64::MIN / 2,
            last_read_cmd_t: None,
            dm_target: None,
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

    /// Any burst (read data, CRC, write capture) still in progress.
    pub(crate) fn busy(&self, now: u64) -> bool {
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
        self.finish_dm_wait();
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
        self.drive_pair(pair, c);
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
        let mut inhibit = [0u32; 8];
        if dm_left > 0 {
            inhibit = [0; 8];
        }
        let w = WrBurst {
            start: t as i64 + wl_ps,
            kind,
            got: [0; 2],
            dq: [(0, u32::MAX); 8],
            dbi: [(0, 0xF); 8],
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
        let ui = self.cfg.ui_ps();
        let setup = self.tim.min_ps("tDIVW") / 2;
        let mut x_rep = false;
        for wi in 0..self.eng.writes.len() {
            let (start, got) = {
                let w = &self.eng.writes[wi];
                (w.start, w.got[pair])
            };
            if got >= 8 {
                continue;
            }
            let k = floor_div(c as i64 - start + ui / 2, ui);
            if k < got as i64 || k >= 8 {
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
            if missed {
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
        let mut data = [(0u32, 0u32); 8];
        let mut mask = [0u32; 8];
        for u in 0..8 {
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
            let (c, u) = lane_crc_of(&w.dq, &w.dbi, lane, w.wdbi);
            crcv[lane] = c;
            crcu[lane] = u;
        }
        match w.kind {
            WKind::Array { bank, row, col, .. } => {
                // the two 16-bit halves are addressed separately (CAL for DQ[15:0], CAU for DQ[31:16]; Table 3 note 3)
                let (kl, ku) = half_keys(col);
                let (ml, mu) = (mask.map(|m| m & 0x0000_FFFF), mask.map(|m| m & 0xFFFF_0000));
                if ml.iter().any(|m| *m != 0) {
                    self.mem.write((bank as u8, row, kl), &data, &ml, self.cfg.opts.uninit);
                }
                if mu.iter().any(|m| *m != 0) {
                    self.mem.write((bank as u8, row, ku), &data, &mu, self.cfg.opts.uninit);
                }
                if w.wrcrc {
                    self.eng.edcs.push(EdcBurst { start: w.crc_start, crc: crcv, unk: crcu });
                }
            }
            WKind::Train => {
                // WRTR: write the READ FIFO (no CRC returned; the CRC goes into the EDC FIFO when WRCRC is on)
                let n = self.eng.fifo.len();
                let wp = self.eng.wp;
                let mut ent = [FifoLane::default(); 4];
                for lane in 0..4 {
                    for pin in 0..8 {
                        for u in 0..8 {
                            let b = (w.dq[u].0 >> (8 * lane + pin)) & 1;
                            let x = (w.dq[u].1 >> (8 * lane + pin)) & 1;
                            ent[lane].dq[pin] |= (b as u8) << u;
                            ent[lane].dq_unk[pin] |= (x as u8) << u;
                        }
                    }
                    for u in 0..8 {
                        let dbi = if w.wdbi { (w.dbi[u].0 >> lane) & 1 } else { 1 };
                        let dbiu = if w.wdbi { (w.dbi[u].1 >> lane) & 1 } else { 0 };
                        ent[lane].dbi |= dbi << u;
                        ent[lane].dbi_unk |= dbiu << u;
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
                self.eng.wp = (wp + 1) % n;
            }
        }
    }

    // ---------------------------------------------------------------------------------------------- reads
    pub(crate) fn start_read(&mut self, bank: usize, col: u32) {
        let t = self.t;
        let tck = self.tck();
        let cl = self.mr.clmrs() as i64;
        let row = self.banks[bank].row.unwrap_or(0);
        let (kl, ku) = half_keys(col);
        let (bl, bu) = (self.mem.read((bank as u8, row, kl), self.cfg.opts.uninit), self.mem.read((bank as u8, row, ku), self.cfg.opts.uninit));
        let mut burst = [(0u32, 0u32); 8];
        for u in 0..8 {
            burst[u] = ((bl[u].0 & 0xFFFF) | (bu[u].0 & 0xFFFF_0000), (bl[u].1 & 0xFFFF) | (bu[u].1 & 0xFFFF_0000));
        }
        let active = self.active_dq_mask();
        let mut dq = [(0u32, 0u32); 8];
        let mut dbi = [(0u8, 0u8); 8];
        let rdbi = self.mr.rdbi();
        for u in 0..8 {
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
        self.push_read(RdBurst { start: t as i64 + cl * tck, dq, dbi, dbi_en: rdbi, preamble: false }, cl);
    }

    fn push_read(&mut self, mut r: RdBurst, lat: i64) {
        let tck = self.tck();
        let ui = self.cfg.ui_ps();
        let t = self.t;
        self.eng.last_read_cmd_t = Some(t);
        // DQ preamble (MR7 A5): only when the burst does not abut the previous one (clause 7.10)
        if self.mr.dq_preamble() && r.start - self.eng.last_read_end >= 4 * ui {
            r.preamble = true;
        }
        self.eng.last_read_end = r.start + 8 * ui;
        let _ = lat;
        if self.mr.rdcrc() && !self.mr.rdqs() {
            let crcrl = self.mr.crcrl(&self.cfg.opts) as i64;
            let mut crcv = [0u8; 4];
            let mut crcu = [false; 4];
            let words: [(u32, u32); 8] = r.dq;
            for lane in 0..4 {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                let (c, u) = lane_crc_of(&words, &r.dbi, lane, r.dbi_en);
                crcv[lane] = c;
                crcu[lane] = u;
            }
            self.eng.edcs.push(EdcBurst { start: r.start + crcrl * tck, crc: crcv, unk: crcu });
        }
        self.eng.reads.push(r);
    }

    // ---------------------------------------------------------------------------------------------- training FIFO
    pub(crate) fn ldff(&mut self, pos: u8, dq: u8, dbi: bool, edc: bool) {
        let p = pos as usize & 7;
        // one burst position: the same value on all four bytes (clause 5.4 Figure 20)
        for lane in 0..4 {
            let l = &mut self.eng.scratch[p];
            let _ = lane;
            l.dq = [0; 8];
            for pin in 0..8 {
                l.dq[pin] = (dq >> pin) & 1;
            }
            l.dbi = dbi as u8;
            l.edc = edc as u8;
        }
        if pos == 7 {
            let n = self.eng.fifo.len();
            let wp = self.eng.wp;
            let mut ent = [FifoLane::default(); 4];
            for e in ent.iter_mut() {
                for u in 0..8 {
                    for pin in 0..8 {
                        e.dq[pin] |= (self.eng.scratch[u].dq[pin] & 1) << u;
                    }
                    e.dbi |= (self.eng.scratch[u].dbi & 1) << u;
                    e.edc |= (self.eng.scratch[u].edc & 1) << u;
                }
            }
            self.eng.fifo[wp] = ent;
            self.eng.fifo_set[wp] = true;
            self.eng.wp = (wp + 1) % n;
        }
    }

    pub(crate) fn start_rdtr(&mut self) {
        let t = self.t;
        let tck = self.tck();
        let cl = self.mr.clmrs() as i64;
        let n = self.eng.fifo.len();
        let rp = self.eng.rp;
        let ent = self.eng.fifo[rp];
        let set = self.eng.fifo_set[rp];
        self.eng.rp = (rp + 1) % n;
        let mut dq = [(0u32, 0u32); 8];
        let mut dbi = [(0u8, 0u8); 8];
        for u in 0..8 {
            for (lane, e) in ent.iter().enumerate() {
                if (self.cfg.byte_mask() >> lane) & 1 == 0 {
                    continue;
                }
                for pin in 0..8 {
                    let b = (e.dq[pin] >> u) & 1;
                    let x = ((e.dq_unk[pin] >> u) & 1) | !set as u8;
                    dq[u].0 |= (b as u32) << (8 * lane + pin);
                    dq[u].1 |= (x as u32) << (8 * lane + pin);
                }
                dbi[u].0 |= ((e.dbi >> u) & 1) << lane;
                dbi[u].1 |= (((e.dbi_unk >> u) & 1) | !set as u8) << lane;
            }
        }
        let rdbi = self.mr.rdbi();
        let mut r = RdBurst { start: t as i64 + cl * tck, dq, dbi, dbi_en: rdbi, preamble: false };
        let ui = self.cfg.ui_ps();
        if self.mr.dq_preamble() && r.start - self.eng.last_read_end >= 4 * ui {
            r.preamble = true;
        }
        self.eng.last_read_end = r.start + 8 * ui;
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
    fn drive_pair(&mut self, pair: usize, c: u64) {
        let ui = self.cfg.ui_ps();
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
            for (i, r) in self.eng.reads.iter().enumerate() {
                let k = floor_div(n - r.start + ui / 2, ui);
                if (0..8).contains(&k) {
                    sel = Some((i, k));
                } else if k == 8 {
                    post = true;
                } else if (-4..0).contains(&k) && r.preamble && sel.is_none() {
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
                    // preamble: DQ7, DQ5, DQ3, DQ1 and DBI_n carry 0 1 0 1, the others 1 0 1 0 (Figure 67)
                    let odd = (k + 4) % 2 == 1;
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
                    d.dbi = (d.dbi & !bit8) | if odd { bit8 } else { 0 };
                    d.dbi_unk &= !bit8;
                    d.dbi_oe |= bit8;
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
            self.drive_edc(lane, n, ui);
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
        self.got[0] >= 8 && self.got[1] >= 8 && self.dm_left == 0
    }
}

/// CRC of one lane from per-UI words (`dq[u]` = the 32 pin values at UI u). With `dbi_on` false the DBI_n input is assumed 1.
/// Returns (crc, unknown).
pub(crate) fn lane_crc_of(dq: &[(u32, u32); 8], dbi: &[(u8, u8); 8], lane: usize, dbi_on: bool) -> (u8, bool) {
    let mut pins = [0u8; 8];
    let mut dbits = 0u8;
    let mut unk = false;
    for u in 0..8 {
        let w = dq[u].0 >> (8 * lane);
        let x = (dq[u].1 >> (8 * lane)) & 0xFF;
        if x != 0 {
            unk = true;
        }
        for (pin, p) in pins.iter_mut().enumerate() {
            *p |= (((w >> pin) & 1) as u8) << u;
        }
        let (dv, du) = dbi[u];
        if dbi_on {
            if (du >> lane) & 1 == 1 {
                unk = true;
            }
            dbits |= ((dv >> lane) & 1) << u;
        } else {
            dbits |= 1 << u;
        }
    }
    (crc::lane_crc(&pins, dbits), unk)
}
