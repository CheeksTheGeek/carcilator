// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR2 / NV-DDR3 phases of the pin-level host: data input burst (host drives DQS) and data output burst (host toggles RE_n).
//!
//! Defined here: bursts have an even number of data edges (D0..Dn-1 with n even for input; for output n bytes take n edges
//! after the preamble fall); the input burst ends with DQS low, the confirm command's CLE rise follows tWPST later.

use crate::Ps;
use crate::checker::Rule;
use crate::host::Host;
use crate::spec::Iface;

impl Host {
    /// Drive DQS high and keep it driven (idle level of the DDR interfaces, Section 4.20.3 note).
    pub fn dqs_idle(&mut self) {
        let t = self.sim.now;
        self.put(t, Box::new(|p| {
            p.host_dqs_oe = true;
            p.dqs = true;
        }));
    }

    fn lim(&self, n: &str) -> i128 {
        self.tim.min(n) as i128
    }

    /// Data input burst of `data` (even length): preamble, DQS edges with the DQ data between, no confirm.
    pub fn din_burst(&mut self, data: &[u8]) {
        assert!(data.len() % 2 == 0, "even bursts only");
        if self.iface == Iface::NvDdr {
            return self.din_burst_nvddr(data);
        }
        let tim = self.tim.clone();
        let period = tim.min("tDSC(avg) or tDSC") as i128;
        let has = |r: Rule| self.k.has(r);
        let k = |r: Rule| self.k.get(r) as i128;
        // clock geometry: period / high width (the knob rules move exactly one of them)
        let mut per = period;
        if has(Rule::Tdsc) {
            per = tim.tdsc_abs_min_fs() as i128 / 1000 + k(Rule::Tdsc);
            if (tim.tdsc_abs_min_fs() % 1000) != 0 {
                per += 1;
            }
        }
        if (has(Rule::Tdqsh) || has(Rule::Tdqsl)) && !self.nv_clk_max && tim.has_max("tDQSH (abs)") {
            // the two abs limits of modes 20..22 add up to exactly tDSC(avg): the other pulse stays inside its maximum only when the
            // period is the absolute minimum (tDSC(avg) + tJITper(DQS) min)
            per = (tim.tdsc_abs_min_fs() as i128 + 999) / 1000;
        }
        let l_h = tim.min("tDQSH (abs)") as i128;
        let l_l = tim.min("tDQSL (abs)") as i128;
        let mut hi = per / 2;
        if has(Rule::Tdqsh) {
            hi = l_h + k(Rule::Tdqsh);
        }
        if has(Rule::Tdqsl) {
            hi = per - (l_l + k(Rule::Tdqsl));
        }
        if self.nv_clk_max && tim.has_max("tDQSH (abs)") {
            // maximum side (NV-DDR3 modes 20..22): the knob moves one pulse around its maximum, the other stays at its minimum
            // and the period grows to fit (tDSC has no maximum)
            let m_h = tim.max("tDQSH (abs)") as i128;
            let m_l = tim.max("tDQSL (abs)") as i128;
            let c_h = (tim.min_fs("tDQSH (abs)").unwrap() as i128 + 999) / 1000;
            let c_l = (tim.min_fs("tDQSL (abs)").unwrap() as i128 + 999) / 1000;
            if has(Rule::Tdqsh) {
                hi = m_h + k(Rule::Tdqsh);
                per = per.max(hi + c_l);
            } else if has(Rule::Tdqsl) {
                per = per.max(c_h + m_l + k(Rule::Tdqsl));
                hi = per - (m_l + k(Rule::Tdqsl));
            }
        }
        // first data-latching rising edge R0: tADL after the last address cycle, tWPRE after the preamble fall
        let after_addr = self.addr_rise.map(|a| a as i128 + self.lim("tADL") + k(Rule::Tadl)).unwrap_or(0);
        let mut r0 = after_addr.max(self.t as i128 + self.lim("tWPRE")).max(self.sim.now as i128 + self.lim("tWPRE"));
        if has(Rule::Twpre) {
            // the preamble is the gap under test: R0 stays, the fall moves
            r0 = r0.max(self.t as i128 + self.lim("tWPRE") + 1000);
        }
        let f0 = r0 - (self.lim("tWPRE") + k(Rule::Twpre));
        // modes 13..22 have no tDS / tDH: DQ changes a quarter period before / after its DQS edge (mid-eye), and ONFI-D10 judges the window
        let win = tim.dq_window_fs().map(|w| (w as i128 + 999) / 1000);
        let ds = tim.ds_name().map(|n| tim.min(n) as i128).unwrap_or(if win.is_some() { per / 4 } else { 0 });
        let dh = tim.dh_name().map(|n| tim.min(n) as i128).unwrap_or(if win.is_some() { per / 4 } else { 0 });
        let kds = k(Rule::TdsDq);
        let kdh = k(Rule::TdhDq);
        // edges
        let mut edges: Vec<(i128, bool)> = vec![(f0, false)];
        let mut e = r0;
        for _ in 0..data.len() / 2 {
            edges.push((e, true));
            edges.push((e + hi, false));
            e += per;
        }
        let ts = |x: i128| x.max(0) as Ps;
        let mut dq_changes: Vec<(i128, u8)> = Vec::new();
        for (j, &b) in data.iter().enumerate() {
            let edge = edges[j + 1].0;
            let prev_edge = if j == 0 { None } else { Some(edges[j].0) };
            let mut c = edge - ds - kds;
            if has(Rule::TdhDq) {
                if let Some(pe) = prev_edge {
                    c = pe + dh + kdh;
                }
            }
            if has(Rule::DqWin) {
                // the window around the first DQS edge: DQ changes w / 2 before it and w + knob ps after the previous change
                if let Some(w) = win {
                    match j {
                        0 => c = edge - w / 2,
                        1 => c = edges[1].0 - w / 2 + w + k(Rule::DqWin),
                        _ => {}
                    }
                }
            }
            if let Some(pe) = prev_edge {
                c = c.max(pe + 1);
            }
            dq_changes.push((c, b));
        }
        for (c, b) in dq_changes {
            self.put(ts(c), Box::new(move |p| {
                p.dq = b;
                p.dq_x = 0;
                p.host_dq_oe = true;
            }));
        }
        for &(t, lvl) in &edges {
            self.put(ts(t), Box::new(move |p| p.dqs = lvl));
        }
        let last = edges.last().unwrap().0;
        // DQ released tDH after the last edge
        self.put(ts(last + dh + kdh), Box::new(|p| p.dq_x = 0xFF));
        self.last_in_edge = Some(ts(last));
        self.dqs_low = true;
        self.t = ts(last);
        self.last_kind = None;
    }

    /// Data output burst of `n` bytes: RE_n preamble fall, then one RE_n edge per byte (two for Read ID / Status / Get Features,
    /// which repeat each byte; the returned vector has the bytes once).
    pub fn dout_ddr2(&mut self, n: usize) -> Vec<u8> {
        if self.iface == Iface::NvDdr {
            return self.dout_nvddr(n);
        }
        self.release_dq();
        let tim = self.tim.clone();
        let m = |s: &str| tim.min(s) as i128;
        let k = |r: Rule| self.k.get(r) as i128;
        let dup = matches!(self.last_op, 0x70 | 0x78 | 0x90 | 0xEE);
        let edges_n = if dup { 2 * n } else { n };
        // first fall: tWHR / tCCS / tRR / tCR / tCLR / tAR as in SDR
        let mut fc: Vec<(i128, Rule)> = Vec::new();
        if let Some(w) = self.we_rise {
            match self.last_op {
                0x70 | 0x78 | 0x90 => fc.push((w as i128 + m("tWHR"), Rule::Twhr)),
                0xE0 => fc.push((w as i128 + self.tccs as i128, Rule::Tccs)),
                _ => {}
            }
        }
        if let Some(c) = self.cle_fall {
            fc.push((c as i128 + m("tCLR"), Rule::Tclr));
        }
        if let Some(a) = self.ale_fall {
            fc.push((a as i128 + m("tAR"), Rule::Tar));
        }
        if let Some(rb) = self.sim.chk.s_rb_rise() {
            fc.push((rb as i128 + m("tRR"), Rule::Trr));
        }
        if let Some(c) = self.ce_fall_t {
            let long = self.ce_long;
            let name = if self.last_op == 0x90 && long { "tCR2 (Read ID)" } else if long { "tCR2" } else { "tCR" };
            fc.push((c as i128 + m(name), if long { Rule::Tcr2 } else { Rule::Tcr }));
        }
        let floor = self.t.max(self.sim.now) as i128;
        let (f0, sh) = crate::host::pick(&fc, &self.k, floor);
        self.shadow.extend(sh);
        let f0 = f0.max(floor);
        // geometry of the RE_n clock
        let trc = m("tRC(avg) or tRC");
        let mut per = trc;
        if self.k.has(Rule::Trc) {
            per = tim.trc_abs_min_fs() as i128 / 1000 + k(Rule::Trc);
            if tim.trc_abs_min_fs() % 1000 != 0 {
                per += 1;
            }
        }
        if (self.k.has(Rule::Trp) || self.k.has(Rule::Treh)) && !self.nv_clk_max && tim.has_max("tRP(abs) (with training)") {
            // see din_burst: the period is the absolute minimum so the other pulse stays inside its maximum (modes 20..22)
            per = (tim.trc_abs_min_fs() as i128 + 999) / 1000;
        }
        let n_lo = ["tREH/tRP(abs) (no training)", "tRP(abs) (with training)"].into_iter().find(|s| tim.has_min(s));
        let n_hi = ["tREH/tRP(abs) (no training)", "tREH(abs) (with training)"].into_iter().find(|s| tim.has_min(s));
        let l_lo = n_lo.map(|s| tim.min(s) as i128).unwrap_or(per / 2);
        let l_hi = n_hi.map(|s| tim.min(s) as i128).unwrap_or(per / 2);
        let mut lo = per / 2;
        if self.k.has(Rule::Trp) {
            lo = l_lo + k(Rule::Trp);
        }
        if self.k.has(Rule::Treh) {
            lo = per - (l_hi + k(Rule::Treh));
        }
        if self.nv_clk_max && tim.has_max("tRP(abs) (with training)") {
            // maximum side (NV-DDR3 modes 20..22): one pulse at its maximum + knob, the other at its minimum, the period fits
            if self.k.has(Rule::Trp) {
                lo = tim.max("tRP(abs) (with training)") as i128 + k(Rule::Trp);
                per = per.max(lo + l_hi);
            } else if self.k.has(Rule::Treh) {
                let h = tim.max("tREH(abs) (with training)") as i128 + k(Rule::Treh);
                per = per.max(h + l_lo);
                lo = per - h;
            }
        }
        let hi = per - lo;
        // RE_n edges: fall (preamble) at f0; data edges: rise after tRPRE (here: lo), then alternating
        let mut ev: Vec<(i128, bool)> = vec![(f0, false)];
        let mut t = f0;
        let mut lvl = false;
        let pre = lo.max(tim.max("tDQSD") as i128);
        for j in 0..edges_n {
            t += if lvl { hi } else if j == 0 { pre } else { lo };
            lvl = !lvl;
            ev.push((t, lvl));
        }
        let tail = (m("tRC(avg) or tRC") + tim.max("tDQSRE") as i128) * 2;
        let last_level = ev.last().unwrap().1;
        let ts = |x: i128| x.max(0) as Ps;
        for &(at, l) in &ev {
            self.put(ts(at), Box::new(move |p| p.re_n = l));
        }
        // sample every DQS edge at its centre
        let dqsre = m("tDQSRE");
        let mut out = Vec::new();
        for (i, &(at, _)) in ev.iter().enumerate().skip(1) {
            let sample = at + dqsre + per / 4;
            self.sadv(ts(sample));
            let v = if self.sim.out.dq_x == 0 { self.sim.out.dq } else { 0xEE };
            if !dup || i % 2 == 1 {
                out.push(v);
            }
        }
        let mut last = ev.last().unwrap().0;
        if !last_level {
            // idle return of RE_n, after the target's burst has ended
            last += tail;
            self.put(ts(last), Box::new(|p| p.re_n = true));
        }
        self.re_fall = Some(ts(f0));
        self.re_rise = Some(ts(last));
        self.t = ts(last);
        self.sampled.extend(&out);
        out
    }

    /// Switch the host to a DDR interface after Set Features / CE_n toggle (called by `select_mode`).
    pub(crate) fn enter_ddr(&mut self, iface: Iface) {
        if iface != Iface::Sdr {
            self.dqs_idle();
        }
    }
}
