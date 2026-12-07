// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path: read bursts the device drives, write bursts it captures (DQS edges, DQ sampling, DBI, data mask, strobe checks),
//! memory access and the output pin computation.
//!
//! Conventions (docs/ref/lpddr4/features.md, "defined here"): the device drives DQ/DQS/DMI exactly on the CK_t edge (tDQSCK = 0, DQS
//! is edge aligned with DQ); beat `i` of a read starts at CK_t edge `half(command) + 2 x RL + i`. A write DQ bit is sampled
//! at its DQS edge (`Options::tdqs2dq_ps` = 0: the DQ eye is centre aligned on the edge), and DQ must not change within +-TdIVW/2 of it.

use crate::config::Uninit;
use crate::device::{Chan, Device, LaneCap, NEVER, RdBurst, Sample, WrBurst};
use crate::pins::{Bits, ChanIn, ChanOut, OdtState, PinsOut};
use crate::rules::Rule;
use crate::spec::{ODT_LAT, band_of_tck};

pub(crate) type Beat = (u16, u16, u8, u8);

/// MR11 ODT code -> ohms (0 = off).
pub(crate) fn odt_ohm(code: u8) -> u16 {
    match code {
        1 => 240,
        2 => 120,
        3 => 80,
        4 => 60,
        5 => 48,
        6 => 40,
        _ => 0,
    }
}

impl Device {
    pub(crate) fn lanes(&self) -> usize {
        if self.cfg.byte_mode { 1 } else { 2 }
    }

    /// Row `ps` value if the row exists for this configuration (None for rates the table has no cell for).
    pub(crate) fn row_ps(&self, c: usize, name: &str, max: bool) -> Option<i64> {
        self.tm.row(name, max)?;
        Some(self.tm.ps(name, max, self.ch[c].tck))
    }

    pub(crate) fn row_mut(&mut self, ch: usize, bank: u8, row: u32) -> &mut Vec<u32> {
        let init = match self.cfg.opts.uninit {
            Uninit::X => 0xFFFF_0000,
            Uninit::Zero => 0,
            Uninit::Pattern(p) => p as u32,
        };
        self.mem[ch].entry((bank, row)).or_insert_with(|| vec![init; 1024])
    }

    fn mem_word(&self, c: usize, bank: u8, row: u32, widx: u32) -> (u16, u16) {
        match self.mem[c].get(&(bank, row)) {
            Some(r) => {
                let w = r[(widx & 1023) as usize];
                (w as u16, (w >> 16) as u16)
            }
            None => match self.cfg.opts.uninit {
                Uninit::X => (0, 0xFFFF),
                Uninit::Zero => (0, 0),
                Uninit::Pattern(p) => (p, 0),
            },
        }
    }

    /// Word index of beat `i` of a burst starting at column `col`: sequential with wrap inside the burst length (defined here).
    fn burst_word(col: u32, bl: u32, i: u32) -> u32 {
        (col & !(bl - 1)) | ((col + i) & (bl - 1))
    }

    /// ODTLon (clocks) for the running clock band and WL set (Table 167); None when the band has no ODT latency.
    pub(crate) fn odtl_on(&self, c: usize, _wl: u32) -> Option<i64> {
        let band = band_of_tck(self.ch[c].tck)?;
        let e = ODT_LAT[band];
        let v = if self.ch[c].mr.wl_set_b() { e.3 } else { e.2 };
        if v < 0 { None } else { Some(v as i64) }
    }

    /// ODTLoff (clocks) for the running clock band and WL set (Table 167, BL16).
    pub(crate) fn odtl_off(&self, c: usize) -> Option<i64> {
        let band = band_of_tck(self.ch[c].tck)?;
        let e = ODT_LAT[band];
        let v = if self.ch[c].mr.wl_set_b() { e.5 } else { e.4 };
        if v < 0 { None } else { Some(v as i64) }
    }

    /// A WRITE / MASK WRITE whose CAS-2 command was sampled at `t`: the ODT of the die turns on ODTLon and off ODTLoff clocks after it (Figure
    /// 147; BL32 adds 8 tCK to ODTLoff, Table 167 note 2).
    pub(crate) fn odt_schedule(&mut self, c: usize, t: i64, bl: u32) {
        let (Some(on), Some(off)) = (self.odtl_on(c, 0), self.odtl_off(c)) else { return };
        let tck = self.ch[c].tck;
        let off = off + if bl == 32 { 8 } else { 0 };
        let ch = &mut self.ch[c];
        ch.odt_wr.push_back((t + on * tck, t + off * tck));
        while ch.odt_wr.len() > 64 {
            ch.odt_wr.pop_front();
        }
    }

    /// The write ODT state at time `t` (Table 168): Hi-Z before ODTLon + tODTon(min), turning on until + tODTon(max), on until ODTLoff +
    /// tODToff(min), turning off until + tODToff(max). Overlapping writes keep it on. A boundary instant belongs to the later state.
    fn odt_write_state(&self, c: usize, t: i64) -> OdtState {
        let (on_min, on_max) = (self.lim(c, "tODTon_min", self.tm.min_ps("tODTon", 0)), self.lim(c, "tODTon_max", self.tm.max_ps("tODTon", 0)));
        let (off_min, off_max) = (self.lim(c, "tODToff_min", self.tm.min_ps("tODToff", 0)), self.lim(c, "tODToff_max", self.tm.max_ps("tODToff", 0)));
        let mut st = OdtState::HiZ;
        for &(a, b) in self.ch[c].odt_wr.iter() {
            let s = if t < a + on_min {
                OdtState::HiZ
            } else if t < a + on_max {
                OdtState::TurningOn
            } else if t < b + off_min {
                OdtState::On
            } else if t < b + off_max {
                OdtState::TurningOff
            } else {
                OdtState::HiZ
            };
            let rank = |x: OdtState| match x {
                OdtState::HiZ => 0,
                OdtState::TurningOff => 1,
                OdtState::TurningOn => 2,
                OdtState::On => 3,
            };
            if rank(s) > rank(st) {
                st = s;
            }
        }
        st
    }

    /// DQ and DQS termination states of channel `c` at time `t` (ohms of the programmed RTT are reported by the caller while not Hi-Z).
    fn odt_states(&self, c: usize, t: i64) -> (OdtState, OdtState) {
        let ch = &self.ch[c];
        if !self.powered_up {
            return (OdtState::HiZ, OdtState::HiZ);
        }
        // the die in CBT mode 2 (Figures 113-117, Table 138): the DQS ODT is always on during training, the DQ[6:0] ODT is off while the die drives
        // the CA it captured; every transition is at its worst case (the maximum of Table 138)
        if ch.cbt2 && (ch.cbt_active || ch.cbt2_exit_t > NEVER / 2) {
            let ohm = if ch.cbt_active { odt_ohm(ch.mr.dq_odt()) } else { ch.cbt2_ohm };
            if ohm == 0 {
                return (OdtState::HiZ, OdtState::HiZ);
            }
            let lo = ch.cbt_enter_t;
            let on_lat = self.lim(c, "tCKELODTon_m2", self.tm.max_ps("tCKELODTon_m2", ch.tck));
            let off_lat = self.lim(c, "tCKEHODToff", self.tm.max_ps("tCKEHODToff", ch.tck));
            let ramp_on = |from: i64| if t < from + on_lat { OdtState::TurningOn } else { OdtState::On };
            let ramp_off = |from: i64| if t < from + off_lat { OdtState::TurningOff } else { OdtState::HiZ };
            if ch.cbt2_exit_t > NEVER / 2 && t >= ch.cbt2_exit_t {
                let st = ramp_off(ch.cbt2_exit_t);
                return (st, st);
            }
            let dqs = if t < lo { OdtState::HiZ } else { ramp_on(lo) };
            let mut dq = dqs;
            let (cs, w) = (ch.cbt_cs_t, ch.cbt2_win);
            if cs > NEVER / 2 && t >= cs && w[3] > NEVER / 2 {
                let off = self.lim(c, "tODToffCBT", self.tm.max_ps("tODToffCBT", ch.tck));
                let on = self.lim(c, "tODTonCBT", self.tm.max_ps("tODTonCBT", ch.tck));
                dq = if t < cs + off {
                    OdtState::TurningOff
                } else if t < w[3] {
                    OdtState::HiZ
                } else if t < w[3] + on {
                    OdtState::TurningOn
                } else {
                    OdtState::On
                };
            }
            return (dq, dqs);
        }
        if ch.cbt_active || ch.sr || !ch.cke || ch.mr.dq_odt() == 0 {
            return (OdtState::HiZ, OdtState::HiZ);
        }
        // write leveling: the DQS termination is always on, the DQ termination off (Table 169)
        if ch.mr.write_leveling() {
            return (OdtState::HiZ, OdtState::On);
        }
        let s = self.odt_write_state(c, t);
        (s, s)
    }

    // ------------------------------------------------------------------ read side
    fn push_rd(&mut self, c: usize, half: u64, rl: u32, beats: Vec<Beat>, dq_oe: u16) {
        let toggle = self.ch[c].mr.rd_pre_toggle();
        let post = if self.ch[c].mr.rpst_ext() { 3 } else { 1 };
        self.ch[c].rd_q.push_back(RdBurst {
            start: half + 2 * rl as u64,
            beats,
            dq_oe,
            toggle_pre: toggle,
            post_half: post,
        });
    }

    fn dq_mask(&self) -> u16 {
        if self.cfg.byte_mode { 0x00FF } else { 0xFFFF }
    }

    /// READ: the burst from the open row of `b`.
    pub(crate) fn sched_read(&mut self, c: usize, half: u64, b: usize, col: u32, bl: u32) {
        let row = self.ch[c].banks[b].row;
        let dbi = self.ch[c].mr.dbi_rd();
        let rl = crate::mr::latencies(&self.ch[c].mr, self.cfg.byte_mode, band_of_tck(self.ch[c].tck)).rl;
        let lanes = self.lanes();
        let mut beats = Vec::with_capacity(bl as usize);
        for i in 0..bl {
            let (mut v, mut u) = match row {
                Some(r) => self.mem_word(c, b as u8, r, Self::burst_word(col, bl, i)),
                None => (0, 0xFFFF),
            };
            let (mut dm, mut dmu) = (0u8, 0u8);
            if dbi {
                for l in 0..lanes {
                    let sh = 8 * l;
                    if (u >> sh) & 0xFF != 0 {
                        dmu |= 1 << l;
                        continue;
                    }
                    let byte = (v >> sh) & 0xFF;
                    if byte.count_ones() > 4 {
                        v ^= 0xFF << sh;
                        dm |= 1 << l;
                    }
                }
            }
            u &= self.dq_mask();
            beats.push((v & self.dq_mask(), u, dm, dmu));
        }
        let oe = self.dq_mask();
        self.push_rd(c, half, rl, beats, oe);
    }

    /// MRR: OP[7:0] on DQ[7:0] for the whole burst (UI0-3 are specified, the rest repeats them), DQ[15:8] and DMI low (Table 122).
    pub(crate) fn sched_mrr(&mut self, c: usize, half: u64, rl: u32, v: Option<u8>) {
        let beats: Vec<Beat> = (0..16)
            .map(|_| match v {
                Some(x) => (x as u16, 0, 0, 0),
                None => (0, 0x00FF, 0, 0),
            })
            .collect();
        let oe = self.dq_mask();
        self.push_rd(c, half, rl, beats, oe);
    }

    pub(crate) fn sched_rd_fifo(&mut self, c: usize, half: u64, rl: u32) {
        let n = self.ch[c].fifo_r % 5;
        let beats: Vec<Beat> = self.ch[c].fifo[n].to_vec();
        self.ch[c].fifo_r += 1;
        let oe = self.dq_mask();
        self.push_rd(c, half, rl, beats, oe);
    }

    /// RD DQ calibration (§4.31): per DQ the 16-bit pattern MR32 (UI0-7) + MR40 (UI8-15), inverted per pin by MR15/MR20; DMI carries the
    /// un-inverted pattern and no DBI is applied.
    pub(crate) fn sched_rd_cal(&mut self, c: usize, half: u64, rl: u32) {
        let m = &self.ch[c].mr;
        let (p0, p1) = (m.shared[32], m.shared[40]);
        let (inv_lo, inv_hi) = (m.shared[15], m.shared[20]);
        let beats: Vec<Beat> = (0..16u32)
            .map(|k| {
                let bit = if k < 8 { (p0 >> k) & 1 } else { (p1 >> (k - 8)) & 1 };
                let mut v = 0u16;
                for pin in 0..16 {
                    let inv = if pin < 8 { (inv_lo >> pin) & 1 } else { (inv_hi >> (pin - 8)) & 1 };
                    v |= ((bit ^ inv) as u16) << pin;
                }
                (v, 0, bit * 3, 0)
            })
            .collect();
        let oe = self.dq_mask();
        self.push_rd(c, half, rl, beats, oe);
    }

    // ------------------------------------------------------------------ write side
    #[allow(clippy::too_many_arguments)] // the burst parameters of one WRITE/MWR/WR-FIFO command, all distinct
    pub(crate) fn sched_write(&mut self, c: usize, t: i64, b: usize, col: u32, bl: u32, mask: bool, fifo: bool) {
        let tck = self.ch[c].tck;
        let wl = crate::mr::latencies(&self.ch[c].mr, self.cfg.byte_mode, band_of_tck(tck)).wl;
        let base = t + wl as i64 * tck;
        let lo = base + self.row_ps(c, "tDQSS", false).unwrap_or(tck * 3 / 4);
        let hi = base + self.row_ps(c, "tDQSS", true).unwrap_or(tck * 5 / 4);
        let row = self.ch[c].banks[b].row.unwrap_or(u32::MAX);
        let dbi = self.ch[c].mr.dbi_wr();
        self.ch[c].wr_q.push_back(WrBurst {
            t_cmd: t,
            bank: b as u8,
            col,
            bl,
            mask,
            fifo,
            lo,
            hi,
            dbi,
            lane: [LaneCap::default(), LaneCap::default()],
            row,
        });
    }

    /// Is the device driving the strobes (a read window, with one half period of margin for the net feeding them back)?
    fn drives_strobe(&self, c: usize) -> bool {
        let ch = &self.ch[c];
        ch.rd_q.iter().any(|b| ch.half + 2 >= b.start.saturating_sub(4) && ch.half <= b.start + b.beats.len() as u64 + b.post_half + 1)
    }

    /// Everything that depends on the DQS/DQ/DMI pins (called on every pin change).
    pub(crate) fn pins_data(&mut self, c: usize, t: i64, prev: &ChanIn, now: &ChanIn) {
        self.resolve_samples(c, t);
        if prev.dq != now.dq || prev.dmi != now.dmi || self.ch[c].dq_hist.is_empty() {
            let ch = &mut self.ch[c];
            if ch.cbt_hold_until > t && ch.cbt_active && prev.dq.masked(0x7F) != now.dq.masked(0x7F) {
                let w = ch.cbt_hold_until - t;
                ch.cbt_hold_until = NEVER;
                self.v(c, Rule::tDTRAIN, t, None, None, format!("DQ[6:0] changed {w} ps inside tDHtrain after the DQS_t capture edge"));
            }
            let ch = &mut self.ch[c];
            ch.dq_hist.push_back((t, now.dq, now.dmi));
            while ch.dq_hist.len() > 2048 {
                ch.dq_hist.pop_front();
            }
        }
        if !self.powered_up_pub() {
            return;
        }
        // DQS_c must be the complement of DQS_t at a write strobe edge. The pins of one instant may be applied one at a time, so the level DQS_c has when
        // the instant ends (the last evaluation at that time) is the one that counts.
        for l in 0..self.lanes() {
            if let Some((te, exp, seen)) = self.ch[c].dqs_c_pend[l] {
                if t == te {
                    self.ch[c].dqs_c_pend[l] = Some((te, exp, now.dqs_c.get(l as u32)));
                } else if t > te {
                    self.ch[c].dqs_c_pend[l] = None;
                    if seen != Some(exp) {
                        self.v(c, Rule::dqs_diff, te, Some("WR"), None, format!("DQS_t[{l}] {} at {te} ps but DQS_c[{l}] was not {} at the end of that instant", if exp { "fell" } else { "rose" }, if exp { "high" } else { "low" }));
                    }
                }
            }
        }
        if prev.dqs_t != now.dqs_t || prev.dqs_c != now.dqs_c {
            self.ch[c].dqs_chg_t = t;
        }
        for l in 0..self.lanes() {
            let (p, n) = (prev.dqs_t.get(l as u32), now.dqs_t.get(l as u32));
            if n == Some(false) && p != Some(false) {
                self.ch[c].dqs_fall_t[l] = t;
            }
            if n == Some(true) && p != Some(true) {
                self.ch[c].dqs_rise_t[l] = t;
            }
            match (p, n) {
                (Some(false), Some(true)) => self.dqs_edge(c, t, l, true),
                (Some(true), Some(false)) => self.dqs_edge(c, t, l, false),
                _ => {}
            }
        }
    }

    fn dqs_edge(&mut self, c: usize, t: i64, l: usize, rising: bool) {
        if self.ch[c].cbt_active {
            // a byte mode die in CBT mode 1 has no VREF(CA) training input (§4.28.2: DQ[6:0] are outputs only)
            if l == 0 && rising && (!self.cfg.byte_mode || self.ch[c].cbt2) {
                self.cbt_dqs(c, t);
            }
            return;
        }
        if self.ch[c].mr.write_leveling() {
            if rising {
                self.wl_dqs(c, t, l);
            }
            return;
        }
        if self.drives_strobe(c) || self.ch[c].mr.rpt() {
            return;
        }
        self.wr_edge(c, t, l, rising);
    }

    fn wr_edge(&mut self, c: usize, t: i64, l: usize, rising: bool) {
        let tck = self.ch[c].tck;
        let seen = self.ch[c].cur.dqs_c.get(l as u32);
        self.ch[c].dqs_c_pend[l] = Some((t, !rising, seen));
        let k = self.ch[c].wr_q.iter().position(|b| b.lane[l].n < b.bl);
        let Some(k) = k else {
            self.v(c, Rule::wr_strobe, t, None, None, format!("DQS_t[{l}] edge with no write burst pending"));
            return;
        };
        let (bl, lo, hi, bt) = {
            let b = &self.ch[c].wr_q[k];
            (b.bl, b.lo, b.hi, b.t_cmd)
        };
        let n = self.ch[c].wr_q[k].lane[l].n;
        if n == 0 {
            if !rising {
                self.v(c, Rule::wr_strobe, t, None, None, format!("first DQS_t[{l}] edge of a write burst is falling"));
            }
            let (lo, hi) = (self.lim(c, "tDQSS", lo), self.lim(c, "tDQSS", hi));
            if t < lo || t > hi {
                self.v(c, Rule::tDQSS, t, Some("WR"), None, format!("first DQS_t[{l}] rising edge at {t} ps, window {lo}..{hi} ps from the write command"));
            }
            // preamble / postamble of the previous burst
            let low = t - self.ch[c].dqs_fall_t[l];
            let wend = self.ch[c].wr_end_t[l];
            let wpre = self.row_ps(c, "tWPRE", false).unwrap_or(2 * tck);
            let wpre = self.lim(c, "tWPRE", wpre);
            let chained = wend > NEVER / 2 && t - wend < wpre;
            if chained {
                let nm = if self.ch[c].mr.wr_pst_ext() { "tWPSTE" } else { "tWPST" };
                let wpst = self.row_ps(c, nm, false).or_else(|| self.row_ps(c, "tWPST", false)).unwrap_or(tck * 2 / 5);
                let wpst = self.lim(c, "tWPST", wpst);
                if low < wpst {
                    self.v(c, Rule::tWPST, t, Some("WR"), None, format!("DQS_t[{l}] low {low} ps after the previous burst, postamble minimum {wpst} ps"));
                }
            } else if low < wpre {
                self.v(c, Rule::tWPRE, t, Some("WR"), None, format!("DQS_t[{l}] low {low} ps before the first edge, preamble minimum {wpre} ps"));
            }
        } else {
            let w = t - self.ch[c].wr_q[k].lane[l].t_prev;
            if rising {
                if let Some(m) = self.row_ps(c, "tDQSL", false) {
                    let m = self.lim(c, "tDQSL", m);
                    if w < m {
                        self.v(c, Rule::tDQSL, t, Some("WR"), None, format!("DQS_t[{l}] low pulse {w} ps, minimum {m} ps"));
                    }
                }
            } else {
                if let Some(m) = self.row_ps(c, "tDQSH", false) {
                    let m = self.lim(c, "tDQSH", m);
                    if w < m {
                        self.v(c, Rule::tDQSH, t, Some("WR"), None, format!("DQS_t[{l}] high pulse {w} ps, minimum {m} ps"));
                    }
                }
            }
        }
        if !rising {
            // tDSH: DQS falling edge hold from the CK rising edge
            let lr = self.ch[c].last_rise;
            if lr > NEVER / 2
                && let Some(m) = self.row_ps(c, "tDSH", false) {
                    let m = self.lim(c, "tDSH", m);
                    if t - lr < m {
                        self.v(c, Rule::tDSH, t, Some("WR"), None, format!("DQS_t[{l}] falling edge {} ps after CK_t rising, minimum {m} ps", t - lr));
                    }
                }
        }
        // sample point
        let sd = self.cfg.opts.tdqs2dq_ps;
        let ts = t + sd;
        {
            let cap = &mut self.ch[c].wr_q[k].lane[l];
            if n == 0 {
                cap.t_first = t;
            }
            cap.t_prev = t;
            cap.n += 1;
            if cap.n == bl {
                cap.done = true;
            }
        }
        self.ch[c].samples.push_back(Sample { ts, lane: l, bt });
        self.ch[c].last_dqs_edge[l] = t;
        if self.ch[c].wr_q[k].lane[l].done {
            self.ch[c].wr_end_t[l] = t;
        }
    }

    /// Resolve the DQ samples that are old enough for their eye window to be known.
    fn resolve_samples(&mut self, c: usize, t: i64) {
        let w = self.row_ps(c, "TdIVW_total", true).map(|w| self.lim(c, "TdIVW_total", w) / 2).unwrap_or(0);
        while let Some(&s) = self.ch[c].samples.front() {
            if t <= s.ts + w {
                break;
            }
            self.ch[c].samples.pop_front();
            self.take_sample(c, s, w);
        }
    }

    fn take_sample(&mut self, c: usize, s: Sample, w: i64) {
        let l = s.lane;
        let (mut dq, mut dmi) = (Bits::x(16), Bits::x(2));
        let mut viol_at: Option<i64> = None;
        {
            let ch = &self.ch[c];
            for &(et, d, m) in ch.dq_hist.iter() {
                if et < s.ts {
                    dq = d;
                    dmi = m;
                }
            }
            // window scan: compare each entry inside (ts - w, ts + w) with its predecessor
            let mut pred: Option<(Bits, Bits)> = None;
            for &(et, d, m) in ch.dq_hist.iter() {
                if et > s.ts - w && et < s.ts + w
                    && let Some((pd, pm)) = pred {
                        let sh = 8 * l as u32;
                        if pd.masked(0xFF << sh) != d.masked(0xFF << sh) || pm.masked(1 << l) != m.masked(1 << l) {
                            viol_at = Some(et);
                        }
                    }
                pred = Some((d, m));
            }
        }
        if let Some(et) = viol_at {
            let w2 = 2 * w;
            self.v(c, Rule::TdIVW, et, Some("WR"), None, format!("DQ/DMI byte {l} changed at {et} ps inside the +-{w} ps data valid window of the sample at {} ps (TdIVW {w2} ps)", s.ts));
        }
        let sh = 8 * l as u32;
        let byte = (((dq.val >> sh) & 0xFF) as u8, ((dq.unk >> sh) & 0xFF) as u8);
        let dm = (((dmi.val >> l) & 1) as u8, ((dmi.unk >> l) & 1) as u8);
        let lanes = self.lanes();
        let Some(k) = self.ch[c].wr_q.iter().position(|b| b.t_cmd == s.bt) else { return };
        {
            let cap = &mut self.ch[c].wr_q[k].lane[l];
            cap.dq.push(byte);
            cap.dmi.push(dm);
        }
        let b = &self.ch[c].wr_q[k];
        if (0..lanes).all(|i| b.lane[i].dq.len() as u32 == b.bl) {
            let b = self.ch[c].wr_q.remove(k).unwrap();
            self.commit_write(c, &b);
        }
    }

    fn commit_write(&mut self, c: usize, b: &WrBurst) {
        let lanes = self.lanes();
        let dm_on = !self.ch[c].mr.dm_disabled() && b.mask;
        let mut words: Vec<(u16, u16, u16)> = Vec::with_capacity(b.bl as usize);
        let mut bad_x = false;
        for i in 0..b.bl as usize {
            let (mut v, mut u, mut keep) = (0u16, 0u16, 0u16);
            for l in 0..lanes {
                let (mut d, mut du) = b.lane[l].dq[i];
                let (m, mu) = b.lane[l].dmi[i];
                let sh = 8 * l;
                let dmi_used = b.dbi || dm_on;
                if dmi_used && mu != 0 {
                    bad_x = true;
                    du = 0xFF;
                }
                if du != 0 {
                    bad_x = true;
                }
                let mut masked = false;
                if mu == 0 && m == 1 {
                    if b.dbi && dm_on {
                        if d.count_ones() >= 5 {
                            masked = true;
                        } else {
                            d ^= 0xFF;
                        }
                    } else if b.dbi {
                        d ^= 0xFF;
                    } else if dm_on {
                        masked = true;
                    }
                }
                v |= (d as u16) << sh;
                u |= (du as u16) << sh;
                if masked {
                    keep |= 0xFF << sh;
                }
            }
            words.push((v, u, keep));
        }
        if bad_x {
            self.v(c, Rule::x_data, b.t_cmd, Some(if b.mask { "MWR" } else { "WR" }), Some(b.bank as u32), "a DQ/DMI bit of the write burst is unknown (X/Z) at its sampling point".into());
        }
        if b.fifo {
            let n = self.ch[c].fifo_w % 5;
            self.ch[c].fifo_w += 1;
            for (i, &(v, u, _)) in words.iter().enumerate() {
                self.ch[c].fifo[n][i] = (v, u, 0, 0);
            }
            return;
        }
        if b.row == u32::MAX {
            return;
        }
        for (i, &(v, u, keep)) in words.iter().enumerate() {
            let widx = Self::burst_word(b.col, b.bl, i as u32) & 1023;
            let row = self.row_mut(c, b.bank, b.row);
            let old = row[widx as usize];
            let (ov, ou) = (old as u16, (old >> 16) as u16);
            let nv = (v & !keep) | (ov & keep);
            let nu = (u & !keep) | (ou & keep);
            row[widx as usize] = nv as u32 | (nu as u32) << 16;
        }
    }

    /// Per CK edge: deadlines of write bursts, tDSS, the DQS oscillator, retired read bursts.
    pub(crate) fn data_edge(&mut self, c: usize, t: i64) {
        self.resolve_samples(c, t);
        let tck = self.ch[c].tck;
        // missing strobe edges
        let mut drop_idx = None;
        for (k, b) in self.ch[c].wr_q.iter().enumerate() {
            let deadline = b.hi + (b.bl as i64 / 2 + 3) * tck;
            if t > deadline && (0..self.lanes()).any(|l| b.lane[l].n < b.bl) {
                drop_idx = Some(k);
                break;
            }
        }
        if let Some(k) = drop_idx {
            let b = self.ch[c].wr_q.remove(k).unwrap();
            let n: Vec<u32> = (0..self.lanes()).map(|l| b.lane[l].n).collect();
            self.ch[c].samples.retain(|s| s.bt != b.t_cmd);
            self.v(c, Rule::wr_strobe, t, Some("WR"), Some(b.bank as u32), format!("write burst received {n:?} of {} DQS edges", b.bl));
        }
        // CK rising: tDSS against the last write DQS falling edge, write leveling setup
        if t == self.ch[c].last_rise {
            for l in 0..self.lanes() {
                let f = self.ch[c].dqs_fall_t[l];
                if self.ch[c].last_dqs_edge[l] == f && f > NEVER / 2 && t > f && t - f < tck
                    && let Some(m) = self.row_ps(c, "tDSS", false) {
                        let m = self.lim(c, "tDSS", m);
                        if t - f < m {
                            self.ch[c].last_dqs_edge[l] = NEVER;
                            self.v(c, Rule::tDSS, t, Some("WR"), None, format!("DQS_t[{l}] falling edge {} ps before CK_t rising, minimum {m} ps", t - f));
                        }
                    }
            }
            self.wl_ck_rise(c, t);
        }
        // DQS interval oscillator with a programmed run time
        if let (Some(st), Some(n)) = (self.ch[c].osc_start, self.ch[c].osc_run_clk)
            && t - st >= n * tck {
                self.osc_finish(c, st + n * tck);
            }
        let half = self.ch[c].half;
        while let Some(b) = self.ch[c].rd_q.front() {
            if half > b.start + b.beats.len() as u64 + b.post_half + 2 {
                self.ch[c].rd_q.pop_front();
            } else {
                break;
            }
        }
    }

    pub(crate) fn powered_up_pub(&self) -> bool {
        self.powered_up
    }

    // ------------------------------------------------------------------ outputs
    pub(crate) fn outputs(&mut self, t: i64) -> PinsOut {
        let mut out = PinsOut::default();
        for c in 0..self.cfg.channels {
            self.cbt2_step(c, t);
            out.ch[c] = self.chan_out(c, t);
        }
        out
    }

    fn chan_out(&self, c: usize, t: i64) -> ChanOut {
        let ch: &Chan = &self.ch[c];
        let mut o = ChanOut::default();
        let h = ch.half;
        let lanes = self.lanes();
        // read bursts
        let mut dqs_high = false;
        let mut dqs_oe = false;
        for b in ch.rd_q.iter() {
            let n = b.beats.len() as u64;
            if h >= b.start && h < b.start + n {
                let i = (h - b.start) as usize;
                let (v, u, dm, du) = b.beats[i];
                o.dq = Bits::new(v as u32, u as u32);
                o.dq_oe = b.dq_oe as u32;
                o.dmi = Bits::new(dm as u32, du as u32);
                o.dmi_oe = if lanes == 2 { 3 } else { 1 };
                dqs_oe = true;
                dqs_high = i.is_multiple_of(2);
                break;
            }
        }
        if !dqs_oe {
            for b in ch.rd_q.iter() {
                let n = b.beats.len() as u64;
                let pre = b.start.saturating_sub(4);
                if h >= pre && h < b.start {
                    dqs_oe = true;
                    dqs_high = b.toggle_pre && (b.start - h == 3);
                    break;
                }
                if h >= b.start + n && h < b.start + n + b.post_half {
                    dqs_oe = true;
                    dqs_high = false;
                    break;
                }
            }
        }
        // read preamble training: DQS_t low, DQS_c high once tSDO has elapsed
        if !dqs_oe && ch.mr.rpt() && ch.rpt_t > NEVER / 2 {
            let sdo = self.row_ps(c, "tSDO", true).or_else(|| self.row_ps(c, "tSDO", false)).unwrap_or(0);
            if ch.last_rise > NEVER / 2 && ch.last_rise - ch.rpt_t >= sdo {
                dqs_oe = true;
                dqs_high = false;
            }
        }
        if dqs_oe {
            let m = if lanes == 2 { 3 } else { 1 };
            o.dqs_oe = m;
            o.dqs_t = Bits::known(if dqs_high { m } else { 0 });
            o.dqs_c = Bits::known(if dqs_high { 0 } else { m });
        }
        // write leveling feedback
        if ch.mr.write_leveling() && !ch.cbt_active {
            for l in 0..lanes {
                if let Some(b) = ch.wl_lane_cap[l] {
                    o.dq.val |= if b { 0xFF << (8 * l) } else { 0 };
                    o.dq_oe |= 0xFF << (8 * l);
                }
            }
        }
        // command bus training feedback: a x16 die returns CA[5:0] on DQ[13:8] at once; a byte mode die (§4.28.2, Table 134 / 137) on DQ[5:0]
        // - mode 1 at once, mode 2 only during the asynchronous read window of the last CS sample, DQ6 meaningless (unknown), DQ7 the strobe
        if ch.cbt_active && ch.cbt_cap_valid {
            if !self.cfg.byte_mode {
                o.dq = Bits::known((ch.cbt_ca_cap as u32 & 0x3F) << 8);
                o.dq_oe = 0x3F00;
            } else if !ch.cbt2 {
                o.dq = Bits::known(ch.cbt_ca_cap as u32 & 0x3F);
                o.dq_oe = 0x3F;
            } else if (1..=3).contains(&ch.cbt2_phase) {
                let dq7 = (ch.cbt2_phase == 2) as u32;
                o.dq = Bits::new((ch.cbt_ca_cap as u32 & 0x3F) | dq7 << 7, 0x40);
                o.dq_oe = 0xFF;
            }
        }
        // terminations: the programmed resistance while the state is not Hi-Z (JESD209-4E §4.41), CA ODT as recorded
        let (dq_s, dqs_s) = self.odt_states(c, t);
        let ohm = if ch.cbt2 && !ch.cbt_active { ch.cbt2_ohm } else { odt_ohm(ch.mr.dq_odt()) };
        o.odt_dq = dq_s;
        o.odt_dqs = dqs_s;
        o.rtt_dq = [if dq_s == OdtState::HiZ { 0 } else { ohm }; 2];
        let off = ch.sr || !ch.cke;
        o.rtt_ca = if off && !ch.cbt_active { 0 } else { odt_ohm(ch.mr.ca_odt()) };
        o
    }
}
