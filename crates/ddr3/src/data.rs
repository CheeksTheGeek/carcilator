// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path (JESD79-3F §4.11-§4.14): RD/WR command handling, the read output schedule, write DQS capture, the DQ data eye (DD9) and the
//! commit of a write burst to the memory.

use crate::burst::{read_order, write_order};
use crate::command::BurstSel;
use crate::config::Width;
use crate::datapath::{Beat, WriteBurst};
use crate::device::{Device, RdRec, Slot, WrRec, lit};
use crate::eye::EyeCfg;
use crate::memory::Addr;
use crate::pins::{Bits, PinsIn};
use crate::rules::Rule;
use crate::spec::Level;

impl Device {
    // ------------------------------------------------------------------ RD

    pub(crate) fn do_rd(&mut self, ba: u32, col: u32, ap: bool, burst: BurstSel, x_addr: bool) {
        let i = ba as usize;
        let mpr = self.mr.mpr();
        let open = mpr || self.rw_checks(ba, false);
        if mpr {
            self.cas_checks_only(ba, false);
        }
        let ap = ap && !mpr;
        self.dll_check();
        let bc4 = self.burst_is_bc4(burst);
        let nbeats: u32 = if bc4 { 4 } else { 8 };
        let now = self.cyc;
        let rl = self.lat.rl();
        if mpr {
            // §4.10: A1:A0 must be 00 (A2 selects the BC4 half), regular BL8 order is fixed.
            if col & 3 != 0 || (!bc4 && col & 4 != 0) {
                self.report(
                    Rule::mpr_usage,
                    None,
                    "MPR read with A[1:0] != 00 (or A2 = 1 on BL8)".into(),
                );
            }
            if self.mr.mpr_loc() != 0 {
                // RFU location: reads X (reported by the MRS check)
            }
        }
        let bad = x_addr || !self.cmd_viol.is_empty() || self.banks[i].poisoned || !open;
        let row = self.banks[i].row.unwrap_or(0);
        let mask = self.dq_mask();
        let mut dq: Vec<Bits> = Vec::with_capacity(nbeats as usize);
        if mpr {
            let loc = self.mr.mpr_loc();
            for k in 0..nbeats as usize {
                dq.push(if self.cmd_viol.is_empty() {
                    self.mpr_word(loc, k)
                } else {
                    Bits::x(16).masked(mask)
                });
            }
            self.mpr.last_read = Some(now + rl as u64 + nbeats as u64 / 2);
            self.mpr.reads += 1;
        } else {
            let order = read_order(col & 7, self.mr.interleave(), bc4);
            let base = col & !7 & ((1u32 << self.geo.col_bits) - 1);
            for off in order.iter().take(nbeats as usize) {
                let off = off.expect("read beats within the burst");
                let d = if bad {
                    Bits::x(16).masked(mask)
                } else {
                    self.mem.read(Addr {
                        ba,
                        row,
                        col: base | off,
                    })
                };
                dq.push(d.masked(mask));
            }
        }
        if self.trace.is_some() {
            let d: Vec<String> = dq
                .iter()
                .map(|b| format!("{:04x}/{:04x}", b.val & 0xffff, b.unk & 0xffff))
                .collect();
            self.trace_line(|| {
                format!(
                    "READ ba={ba} row={row} col={col} bad={bad} beats(val/unk)={}",
                    d.join(" ")
                )
            });
        }
        self.odt_on_read(rl, nbeats);
        let h0 = 2 * (now + rl as u64);
        // Preamble: DQS driven low one clock before the first rising edge; postamble: low for half a clock after the last edge.
        for k in 1..=2u64 {
            self.slots.entry(h0 - k).or_insert(Slot::Pre);
        }
        for (k, d) in dq.iter().enumerate() {
            self.slots.insert(h0 + k as u64, Slot::Data { dq: *d });
        }
        self.slots.entry(h0 + dq.len() as u64).or_insert(Slot::Pre);
        self.banks[i].last_read_h = Some((h0, dq.len() as u32));
        self.banks[i].rd_busy_until = now + rl as u64 + (dq.len() as u64).div_ceil(2);
        self.bus_busy_until = self
            .bus_busy_until
            .max(now + rl as u64 + nbeats as u64 / 2 + 1);
        self.last_rd = Some(RdRec { cycle: now, bc4 });
        if mpr {
            return;
        }
        self.banks[i].last_rd = Some(now);
        if ap && open {
            let act = self.banks[i].act.unwrap_or(now);
            let rtp = self.tm.t("tRTP").nck;
            let begin =
                (now as i64 + self.lat.al + rtp).max(act as i64 + self.tm.t("tRAS").nck) as u64;
            let b = &mut self.banks[i];
            b.row = None;
            b.pre = Some(begin);
            b.pre_from_wra = false;
            b.poisoned = false;
        }
    }

    fn cas_checks_only(&mut self, ba: u32, write: bool) {
        // MPR reads have no open row; the RD-to-RD spacing still applies.
        let _ = write;
        let tccd = self.tm.t("tCCD").nck;
        if let Some(r) = self.last_rd {
            self.need(Rule::tCCD, Some(r.cycle), tccd, Some(ba), "RD to RD");
        }
    }

    /// Drive the outputs for half-cycle `h` (2 x cycle at a rising crossing, +1 at the falling one).
    pub(crate) fn slot_edge(&mut self, h: u64) {
        while let Some((&k, _)) = self.slots.first_key_value() {
            if k < h {
                self.slots.remove(&k);
            } else {
                break;
            }
        }
        let pairs = (1u32 << self.cfg.width.lanes()) - 1;
        match self.slots.remove(&h) {
            Some(Slot::Data { dq }) => {
                let high = h.is_multiple_of(2);
                self.out.dq = dq;
                self.out.dq_oe = self.dq_mask();
                self.out.dqs_t = Bits::known(if high { pairs } else { 0 });
                self.out.dqs_c = Bits::known(if high { 0 } else { pairs });
                self.out.dqs_oe = pairs;
                self.driving = true;
            }
            Some(Slot::Pre) => {
                self.out.dq_oe = 0;
                self.out.dqs_t = Bits::known(0);
                self.out.dqs_c = Bits::known(pairs);
                self.out.dqs_oe = pairs;
                self.driving = true;
            }
            None => {
                if self.driving {
                    self.out.dq_oe = 0;
                    self.out.dqs_oe = 0;
                    self.driving = false;
                }
            }
        }
    }

    // ------------------------------------------------------------------ WR

    pub(crate) fn do_wr(&mut self, ba: u32, col: u32, ap: bool, burst: BurstSel, x_addr: bool) {
        let i = ba as usize;
        let open = self.rw_checks(ba, true);
        let bc4 = self.burst_is_bc4(burst);
        let bc4_fixed = burst == BurstSel::Fixed && bc4;
        let nbeats: u32 = if bc4 { 4 } else { 8 };
        let now = self.cyc;
        let wl = self.lat.wl() as u64;
        let poisoned = x_addr || !self.cmd_viol.is_empty() || self.banks[i].poisoned || !open;
        let row = self.banks[i].row.unwrap_or(0);
        if x_addr && open {
            self.mem.poison_row(ba, row);
        }
        self.odt_on_write(bc4);
        let w = WriteBurst {
            cmd_cycle: now,
            ba,
            row,
            col,
            nbeats,
            bc4_fixed,
            first_cycle: now + wl,
            beats: vec![vec![None; nbeats as usize]; self.lanes.len()],
            poisoned,
            strobe_bad: false,
            duplicate: false,
        };
        let end = w.internal_end_cycle();
        self.bus_busy_until = self.bus_busy_until.max(w.finalize_cycle());
        self.writes.push(w);
        self.last_wr = Some(WrRec {
            cycle: now,
            end,
            bc4_fixed,
            ap,
        });
        let b = &mut self.banks[i];
        b.last_wr_end = Some(end);
        b.wr_busy_until = end;
        b.last_wr = Some((row, col, bc4));
        if ap && open {
            let act = b.act.unwrap_or(now);
            let begin = (end as i64 + self.lat.wr).max(act as i64 + self.tm.t("tRAS").nck) as u64;
            b.row = None;
            b.pre = Some(begin);
            b.pre_from_wra = true;
            b.poisoned = false;
        }
    }

    // ------------------------------------------------------------------ data eye (DD9)

    /// Install the DQ data eye: `tDS(base)` / `tDH(base)` plus the slew-rate derating of Tables 77-80 for the given slews (`crate::eye`).
    pub fn set_eye(&mut self, eye: EyeCfg) -> Result<(), String> {
        let level = eye
            .level
            .or(self.cfg.options.ds_level)
            .unwrap_or(match self.cfg.grade {
                0 | 1 => Level::AC175,
                2 | 3 => Level::AC150,
                _ => Level::AC135,
            });
        let ds = self.tm.t("tDS").ps;
        let dh = self.tm.t("tDH").ps;
        self.eye_total = crate::eye::totals(self.cfg.grade, ds, dh, level, &eye)?;
        self.eye = Some(eye);
        Ok(())
    }

    pub fn eye(&self) -> Option<&EyeCfg> {
        self.eye.as_ref()
    }

    /// (tDS_total, tDH_total) in ps with the installed eye.
    pub fn eye_window(&self) -> Option<(i64, i64)> {
        self.eye.map(|_| self.eye_total)
    }

    fn dm_mask_for(&self, lane: usize) -> u32 {
        if self.cfg.width == Width::X8 && self.mr.tdqs() {
            0
        } else {
            self.dm_lane_mask(lane)
        }
    }

    pub(crate) fn track_dq(&mut self, t: u64, p: &PinsIn) {
        if self.out.dq_oe != 0 {
            return;
        }
        for l in 0..self.lanes.len() {
            let dqm = self.lane_dq_mask(l);
            let dmm = self.dm_mask_for(l);
            let dq_ch = p.dq.diff(&self.pins.dq, dqm);
            let dm_ch = p.dm.diff(&self.pins.dm, dmm);
            if dq_ch | dm_ch == 0 {
                continue;
            }
            if self.eye.is_none() {
                self.lanes[l].last_dq_change = Some(t);
                if self.lanes[l].last_edge_t == Some(t)
                    && let Some((id, i)) = self.lanes[l].last_capture
                    && let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id)
                    && let Some(Some(b)) = w.beats[l].get_mut(i)
                {
                    b.setup_hold = true;
                    self.report(
                        Rule::dq_setup_hold,
                        None,
                        format!("DQ/DM lane {l} changed at the DQS edge of beat {i} (hold)"),
                    );
                }
                continue;
            }
            self.lanes[l].last_dq_change = Some(t);
            let (_, tdh) = self.eye_total;
            let dipw = self.tm.t("tDIPW").ps;
            // bits 0..7 of the lane: DQ; bit 8: DM
            let mut changed: Vec<usize> = Vec::new();
            let shift = if self.cfg.width == Width::X16 {
                8 * l as u32
            } else {
                0
            };
            for b in 0..8u32 {
                if (dq_ch >> (b + shift)) & 1 == 1 && (dqm >> (b + shift)) & 1 == 1 {
                    changed.push(b as usize);
                }
            }
            if dm_ch != 0 {
                changed.push(8);
            }
            for b in changed {
                // A bit going unknown (the driver turned off) is no data transition.
                let (new_known, old_known) = if b < 8 {
                    let bit = b as u32 + shift;
                    (p.dq.get(bit).is_some(), self.pins.dq.get(bit).is_some())
                } else {
                    let bit = dmm.trailing_zeros();
                    (p.dm.get(bit).is_some(), self.pins.dm.get(bit).is_some())
                };
                if !new_known {
                    if b < 8 {
                        self.lanes[l].bit_change[b] = None;
                    } else {
                        self.lanes[l].dm_change = None;
                    }
                    continue;
                }
                let prev = if old_known {
                    if b < 8 {
                        self.lanes[l].bit_change[b]
                    } else {
                        self.lanes[l].dm_change
                    }
                } else {
                    None
                };

                if let Some(pv) = prev
                    && ((t - pv) as i64) < dipw
                    && (t - pv) as i64 > 0
                {
                    self.report(
                        Rule::tDIPW,
                        None,
                        format!("lane {l} bit {b} pulse {} ps < tDIPW {dipw} ps", t - pv),
                    );
                }
                if b < 8 {
                    self.lanes[l].bit_prev[b] = prev;
                    self.lanes[l].bit_change[b] = Some(t);
                } else {
                    self.lanes[l].dm_prev = prev;
                    self.lanes[l].dm_change = Some(t);
                }
                // The beats captured earlier: a change within tDH after their DQS edge violates hold.
                let edges: Vec<(u64, usize, u64)> = self.lanes[l].edges.iter().copied().collect();
                for (id, i, te) in edges {
                    let d = t as i64 - te as i64;
                    if d >= 0 && d < tdh {
                        if let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id)
                            && let Some(Some(beat)) = w.beats[l].get_mut(i)
                        {
                            if b < 8 {
                                beat.x_dq |= 1 << (b as u32 + shift);
                            } else {
                                beat.x_dm = true;
                            }
                        }
                        self.report(Rule::tDH, None, format!("lane {l} bit {b} changed {d} ps after the DQS edge of beat {i} (tDH {tdh} ps)"));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ write data capture

    pub(crate) fn track_dqs(&mut self, p: &PinsIn, prev: &PinsIn) {
        self.wl_input(prev);
        if self.out.dqs_oe != 0 {
            return;
        }
        let t = self.t;
        for l in 0..self.lanes.len() {
            let st = match (p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)) {
                (Some(a), Some(b)) if a != b => Some(a),
                _ => None,
            };
            let old = self.lanes[l].state;
            if st == old {
                continue;
            }
            if let Some((id, fall_t)) = self.lanes[l].post_watch.take() {
                let gap = (t - fall_t) as i64;
                if let (Some(m), _) = self.tm.frac("tWPST")
                    && !self.frac_ge(gap, m)
                {
                    if let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id) {
                        w.strobe_bad = true;
                    }
                    self.report(
                        Rule::tWPST,
                        None,
                        format!("write postamble {gap} ps < tWPST (lane {l})"),
                    );
                }
            }
            if old.is_none() {
                self.lanes[l].driven_since = t;
            }
            self.lanes[l].state = st;
            if st.is_none() {
                let mid = self.writes.iter().any(|w| {
                    let first = w.beats[l].iter().position(|b| b.is_some());
                    let last_missing = w.beats[l].iter().rposition(|b| b.is_none());
                    first.is_some() && last_missing.is_some_and(|m| m > first.unwrap())
                });
                if mid && !self.lanes[l].x_reported {
                    self.lanes[l].x_reported = true;
                    self.report(
                        Rule::x_data,
                        None,
                        format!("DQS lane {l} undriven/X inside a write burst"),
                    );
                }
                continue;
            }
            if let (Some(o), Some(n)) = (old, st)
                && o != n
            {
                self.wl_dqs_edge(l, n);
                if self.wl.entry.is_none() {
                    self.capture_dqs(l, n);
                }
            }
        }
    }

    fn capture_dqs(&mut self, l: usize, rising: bool) {
        let t = self.t;
        let tck = self.tck();
        self.lanes[l].last_edge_t = Some(t);
        self.lanes[l].last_capture = None;
        for wi in 0..self.writes.len() {
            let t0 = self.ck_time(self.writes[wi].first_cycle);
            let d = t as i64 - t0;
            let i = if rising {
                2 * (d + tck / 2).div_euclid(tck)
            } else {
                2 * d.div_euclid(tck) + 1
            };
            let n = self.writes[wi].nbeats as i64;
            if i < 0 || i >= n {
                continue;
            }
            let i = i as usize;
            if self.writes[wi].beats[l][i].is_some() {
                self.writes[wi].duplicate = true;
                self.report(
                    Rule::wr_strobe,
                    None,
                    format!("extra DQS edge for beat {i} (lane {l})"),
                );
                return;
            }
            let setup_hold = self.eye.is_none() && self.lanes[l].last_dq_change == Some(t);
            if setup_hold {
                self.report(
                    Rule::dq_setup_hold,
                    None,
                    format!("DQ/DM lane {l} changed at the DQS edge of beat {i} (setup)"),
                );
            }
            let dq = self.pins.dq.masked(self.lane_dq_mask(l));
            let dm = self.pins.dm.masked(self.dm_mask_for(l));
            let id = self.writes[wi].cmd_cycle;
            let mut beat = Beat {
                dq,
                dm,
                t_ps: t,
                setup_hold,
                x_dq: 0,
                x_dm: false,
            };
            if self.eye.is_some() {
                let (tds, tdh) = self.eye_total;
                let shift = if self.cfg.width == Width::X16 {
                    8 * l as u32
                } else {
                    0
                };
                for b in 0..9usize {
                    let ch = if b < 8 {
                        self.lanes[l].bit_change[b]
                    } else {
                        self.lanes[l].dm_change
                    };
                    if b < 8 && (self.lane_dq_mask(l) >> (b as u32 + shift)) & 1 == 0 {
                        continue;
                    }
                    if b == 8 && self.dm_mask_for(l) == 0 {
                        continue;
                    }
                    if let Some(tc) = ch
                        && tc <= t
                        && ((t - tc) as i64) < tds
                    {
                        if b < 8 {
                            beat.x_dq |= 1 << (b as u32 + shift);
                        } else {
                            beat.x_dm = true;
                        }
                        self.report(Rule::tDS, None, format!("lane {l} bit {b} changed {} ps before the DQS edge of beat {i} (tDS {tds} ps)", t - tc));
                    }
                }
                let e = &mut self.lanes[l].edges;
                e.push_back((id, i, t));
                while e
                    .front()
                    .is_some_and(|&(_, _, te)| (t - te) as i64 > tdh.max(0) + 2 * tck)
                {
                    e.pop_front();
                }
            }
            self.writes[wi].beats[l][i] = Some(beat);
            if i == 0 {
                let fresh = self.lanes[l]
                    .last_burst_edge_t
                    .is_none_or(|e| self.lanes[l].driven_since > e);
                if fresh {
                    let pre = (t - self.lanes[l].driven_since) as i64;
                    if let (Some(m), _) = self.tm.frac("tWPRE")
                        && !self.frac_ge(pre, m)
                    {
                        self.writes[wi].strobe_bad = true;
                        self.report(
                            Rule::tWPRE,
                            None,
                            format!("write preamble {pre} ps < tWPRE (lane {l})"),
                        );
                    }
                }
            }
            if i + 1 == n as usize {
                self.lanes[l].post_watch = Some((id, t));
            }
            self.lanes[l].last_capture = Some((id, i));
            self.lanes[l].last_burst_edge_t = Some(t);
            return;
        }
    }

    pub(crate) fn finalize_write(&mut self, mut w: WriteBurst) {
        let bank = Some(w.ba);
        let n = w.nbeats as usize;
        let (dqss_min, dqss_max) = self.tm.frac("tDQSS");
        let (dss, _) = self.tm.frac("tDSS");
        let (dsh, _) = self.tm.frac("tDSH");
        let (qsh_min, qsh_max) = self.tm.frac("tDQSH");
        let (qsl_min, qsl_max) = self.tm.frac("tDQSL");
        let mut errs: Vec<(Rule, String)> = Vec::new();
        for l in 0..w.beats.len() {
            let missing: Vec<usize> = (0..n).filter(|&i| w.beats[l][i].is_none()).collect();
            if !missing.is_empty() {
                errs.push((
                    Rule::wr_strobe,
                    format!("lane {l}: no DQS edge for beats {missing:?}"),
                ));
            }
            for i in 0..n {
                let Some(b) = w.beats[l][i] else { continue };
                let te = b.t_ps as i64;
                if i % 2 == 0 {
                    let ck = self.ck_time(w.first_cycle + i as u64 / 2);
                    let d = te - ck;
                    if let Some(m) = dqss_min
                        && !self.frac_ge(d, m)
                    {
                        errs.push((
                            Rule::tDQSS,
                            format!("lane {l} beat {i}: DQS {d} ps from CK < tDQSS min"),
                        ));
                    }
                    if let Some(m) = dqss_max
                        && !self.frac_le(d, m)
                    {
                        errs.push((
                            Rule::tDQSS,
                            format!("lane {l} beat {i}: DQS {d} ps from CK > tDQSS max"),
                        ));
                    }
                    if i > 0
                        && let Some(p) = w.beats[l][i - 1]
                    {
                        let low = te - p.t_ps as i64;
                        if qsl_min.is_some_and(|m| !self.frac_ge(low, m))
                            || qsl_max.is_some_and(|m| !self.frac_le(low, m))
                        {
                            errs.push((
                                Rule::tDQSL,
                                format!("lane {l}: DQS low {low} ps before beat {i}"),
                            ));
                        }
                    }
                } else {
                    let prev_ck = self.ck_time(w.first_cycle + (i as u64 - 1) / 2);
                    let next_ck = self.ck_time(w.first_cycle + (i as u64).div_ceil(2));
                    if let Some(m) = dsh
                        && !self.frac_ge(te - prev_ck, m)
                    {
                        errs.push((
                            Rule::tDSH,
                            format!(
                                "lane {l} beat {i}: DQS falling {} ps after CK < tDSH",
                                te - prev_ck
                            ),
                        ));
                    }
                    if let Some(m) = dss
                        && !self.frac_ge(next_ck - te, m)
                    {
                        errs.push((
                            Rule::tDSS,
                            format!(
                                "lane {l} beat {i}: DQS falling {} ps before CK < tDSS",
                                next_ck - te
                            ),
                        ));
                    }
                    if let Some(p) = w.beats[l][i - 1] {
                        let high = te - p.t_ps as i64;
                        if qsh_min.is_some_and(|m| !self.frac_ge(high, m))
                            || qsh_max.is_some_and(|m| !self.frac_le(high, m))
                        {
                            errs.push((
                                Rule::tDQSH,
                                format!("lane {l}: DQS high {high} ps at beat {i}"),
                            ));
                        }
                    }
                }
            }
        }
        if !errs.is_empty() {
            w.strobe_bad = true;
        }
        for (r, d) in errs {
            self.report(r, bank, d);
        }
        let dm_used = !(self.cfg.width == Width::X8 && self.mr.tdqs());
        let mut xs = false;
        for lane in &w.beats {
            for b in lane.iter().flatten() {
                if b.dq.unk != 0 || (dm_used && b.dm.unk != 0) {
                    xs = true;
                }
            }
        }
        if xs {
            self.report(
                Rule::x_data,
                bank,
                "X/Z on DQ or DM in a write burst".into(),
            );
        }
        self.commit_write(&w);
    }

    fn commit_write(&mut self, w: &WriteBurst) {
        let bc4 = w.nbeats == 4;
        let order = write_order(w.col & 7, bc4);
        let base = w.col & !7 & ((1u32 << self.geo.col_bits) - 1);
        let whole_x = w.poisoned || w.strobe_bad || w.duplicate;
        let tdqs = self.cfg.width == Width::X8 && self.mr.tdqs();
        for (i, off) in order.iter().enumerate().take((w.nbeats as usize).min(8)) {
            let Some(off) = off else { continue };
            let mut word = Bits::default();
            let mut mask: u32 = 0;
            for l in 0..w.beats.len() {
                let dqm = self.lane_dq_mask(l);
                let dmm = self.dm_lane_mask(l);
                match w.beats[l][i] {
                    None => {
                        word.unk |= dqm;
                        mask |= dqm;
                    }
                    Some(mut b) => {
                        let mut d = b.dq.masked(dqm);
                        if b.setup_hold || whole_x {
                            d = Bits { val: 0, unk: dqm };
                        }
                        d.unk |= b.x_dq & dqm;
                        d.val &= !d.unk;
                        if b.x_dm {
                            b.dm = Bits { val: 0, unk: dmm };
                        }
                        let mut write_lane = true;
                        if !tdqs {
                            match b.dm.get(dmm.trailing_zeros()) {
                                None => d = Bits { val: 0, unk: dqm },
                                Some(true) => write_lane = false,
                                Some(false) => {}
                            }
                        }
                        if write_lane {
                            word.val |= d.val & dqm;
                            word.unk |= d.unk & dqm;
                            mask |= dqm;
                        }
                    }
                }
            }
            self.mem.write(
                Addr {
                    ba: w.ba,
                    row: w.row,
                    col: base | off,
                },
                word,
                mask as u16,
            );
        }
    }
}

#[allow(dead_code)]
fn _unused() -> i64 {
    lit("x", 0)
}
