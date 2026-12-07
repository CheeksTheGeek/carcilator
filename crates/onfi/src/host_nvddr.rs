// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR phases of the pin-level host (ONFI 5.2 Section 4.20.2): the CLK generator, command / address cycles, data input bursts
//! (host drives DQS) and data output bursts (target drives DQS). Pins: `we_n` is CLK, `re_n` is W/R_n.
//!
//! The clock runs from CE_n falling (anchored there) until CE_n rises; every latching edge is a rising edge of this clock. A latency
//! (tCAD, tWB, ...) is satisfied to the first clock rising edge at or after it. Knobs move exactly one gap: the control / DQ setup and
//! hold gaps, the DQS gaps of a data input burst, tWRCK, and the geometry of one clock cycle (`nv_clk_max` selects the maximum side of
//! the pulse limits: for a maximum, a negative knob is the violating one, like for a minimum).
//!
//! Defined here: bursts have an even number of bytes; the first DQS rising edge is one tCK after the CLK edge that starts the burst
//! (tDQSS nominal 1.0 tCK); the clock cycle that carries the geometry knobs is the third one after CE_n fell; data output samples DQ in
//! the middle of its valid window.

use crate::Ps;
use crate::checker::Rule;
use crate::host::{Cycle, Host};

impl Host {
    pub fn nv_period(&self) -> Ps {
        self.nv_per.unwrap_or(self.tim.period)
    }

    /// Start the clock: first rising edge at `at` (CE_n falls at or after it).
    pub(crate) fn nv_start(&mut self, at: Ps) {
        self.nv_next = at;
        self.nv_cnt = 0;
        self.nv_run = true;
        self.nv_rises.clear();
    }

    /// Generate one clock cycle (rise, fall) from the next rising edge; returns that rise.
    fn nv_gen(&mut self) -> Ps {
        let p = self.nv_period() as i128;
        let r = self.nv_next;
        let mut hi = p / 2;
        let mut lo = p - hi;
        if let Some(len) = self.nv_lens.pop_front() {
            hi = len as i128 / 2;
            lo = len as i128 - hi;
        } else if self.nv_cnt == 2 {
            let tim = self.tim.clone();
            let k = |x: Rule| self.k.get(x) as i128;
            let fs = |n: &str, mx: bool| -> i128 { (if mx { tim.max_fs(n) } else { tim.min_fs(n) }).unwrap_or(0) as i128 };
            let ceil = |v: i128| (v + 999).div_euclid(1000);
            let max = self.nv_clk_max;
            if self.k.has(Rule::Tckh) {
                if max {
                    hi = fs("tCKH(abs)", true) / 1000 - k(Rule::Tckh);
                    lo = if k(Rule::Tckh) < 0 { ceil(fs("tCKL(abs)", false)) } else { p - hi };
                } else {
                    hi = ceil(fs("tCKH(abs)", false)) + k(Rule::Tckh);
                    lo = if k(Rule::Tckh) < 0 { fs("tCKL(abs)", true) / 1000 } else { p - hi };
                }
            }
            if self.k.has(Rule::Tckl) {
                if max {
                    lo = fs("tCKL(abs)", true) / 1000 - k(Rule::Tckl);
                    hi = if k(Rule::Tckl) < 0 { ceil(fs("tCKH(abs)", false)) } else { p - lo };
                } else {
                    lo = ceil(fs("tCKL(abs)", false)) + k(Rule::Tckl);
                    hi = if k(Rule::Tckl) < 0 { fs("tCKH(abs)", true) / 1000 } else { p - lo };
                }
            }
            if self.k.has(Rule::Tck) {
                let per = if max { fs("tJIT(per)", true) / 1000 + p - k(Rule::Tck) } else { ceil(fs("tJIT(per)", false)) + p + k(Rule::Tck) };
                hi = per / 2;
                lo = per - hi;
            }
        }
        self.nv_cnt += 1;
        let (hi, lo) = (hi.max(1) as Ps, lo.max(1) as Ps);
        self.put(r, Box::new(|p| p.we_n = true));
        self.put(r + hi, Box::new(|p| p.we_n = false));
        self.nv_next = r + hi + lo;
        self.nv_rises.push(r);
        r
    }

    /// Generate the clock up to `until` (rising edges at or before it).
    pub(crate) fn nv_clk_to(&mut self, until: Ps) {
        if !self.nv_run {
            return;
        }
        while self.nv_next <= until {
            self.nv_gen();
        }
    }

    /// The first clock rising edge at or after `x` (generated).
    pub(crate) fn nv_rise_at_or_after(&mut self, x: Ps) -> Ps {
        if let Some(&r) = self.nv_rises.iter().find(|&&r| r >= x && r > self.sim.now) {
            return r;
        }
        if self.nv_exact && self.nv_lens.is_empty() {
            // re-plan the cycles after the last generated rise `a` so that a rising edge lands exactly on x (each cycle within
            // 300 ps of the host period, 1 ps apart from its neighbours)
            if let Some(&a) = self.nv_rises.last() {
                let pp = self.nv_period();
                if x > a + pp / 2 {
                    let g = x - a;
                    let k = ((g + pp / 2) / pp).max(1);
                    let (per, rem) = (g / k, g % k);
                    if per.abs_diff(pp) <= 300 {
                        let len = |j: u64| per + if j < rem { 1 } else { 0 };
                        self.nv_next = a + len(0);
                        for j in 1..k {
                            self.nv_lens.push_back(len(j));
                        }
                    }
                }
            }
        }
        loop {
            let r = self.nv_gen_peek();
            if r >= x {
                return self.nv_gen();
            }
            self.nv_gen();
        }
    }

    fn nv_gen_peek(&self) -> Ps {
        self.nv_next
    }

    fn nv_cad(&self) -> i128 {
        self.tim.min(if self.cad_slow { "tCADs" } else { "tCADf" }) as i128
    }

    /// Latency candidates shared by every cycle that starts a bus state: (time, rule).
    fn nv_start_cands(&self) -> Vec<(i128, Rule)> {
        let tim = &self.tim;
        let mut fc: Vec<(i128, Rule)> = Vec::new();
        if let Some(a) = self.nv_prev {
            fc.push((a as i128 + self.nv_cad(), Rule::Tcad));
        }
        if let Some(c) = self.last_confirm {
            fc.push((c as i128 + tim.max("tWB") as i128, Rule::Twb));
        }
        if let Some(w) = self.wp_chg {
            fc.push((w as i128 + tim.min("tWW") as i128, Rule::Tww));
        }
        if let Some(i) = self.itc {
            fc.push((i as i128 + tim.max("tITC") as i128, Rule::Titc));
        }
        if let Some(r) = self.re_rise {
            fc.push((r as i128 + tim.min("tRHW") as i128, Rule::Trhw));
        }
        fc
    }

    /// One NV-DDR command or address cycle.
    pub(crate) fn cycle_nvddr(&mut self, kind: Cycle, v: u8) {
        let tim = self.tim.clone();
        let m = |n: &str| tim.min(n) as i128;
        let kn = self.k.clone();
        let k = |r: Rule| kn.get(r) as i128;
        let first = self.ce_pending;
        let ce_floor = self.ce_rise.map(|c| c as i128 + m("tCEH") + k(Rule::Tceh)).unwrap_or(0).max(self.t as i128).max(self.sim.now as i128);
        let mut fc = self.nv_start_cands();
        if let (Cycle::Cmd, Some(e)) = (kind, self.last_in_edge) {
            let _ = e;
        }
        let f0 = self.conf(&fc) as i128;
        fc.clear();
        let setup_max = m("tCALS").max(m("tCAS")) + 4;
        let mut x = f0.max(self.t as i128 + setup_max).max(self.sim.now as i128 + setup_max);
        if first {
            x = x.max(ce_floor + m("tCS") + k(Rule::Tcs));
            // anchor the clock so that a rising edge lands exactly on x (CE_n then falls exactly tCEH after it rose)
            let p = self.nv_period() as i128;
            let base = (self.t as i128).max(self.sim.now as i128);
            let j = ((x - base) / p).max(0);
            self.nv_start((x - j * p).max(0) as Ps);
        }
        let r = self.nv_rise_at_or_after(x.max(0) as Ps) as i128;
        let ts = |x: i128| x.max(0) as Ps;
        let (cle, ale) = match kind {
            Cycle::Cmd => (true, false),
            Cycle::Addr => (false, true),
            Cycle::Din => (false, false),
        };
        let mut ev: Vec<(Ps, Box<dyn FnOnce(&mut crate::pins::PinsIn)>)> = Vec::new();
        if first {
            let cs = r - m("tCS") - k(Rule::Tcs);
            ev.push((ts(cs), Box::new(|p| p.ce_n = false)));
            self.ce_pending = false;
            self.ce_fall_t = Some(ts(cs));
            self.ce_long = self.ce_rise.is_some_and(|c| ts(cs) - c > 1_000_000);
        }
        if cle {
            ev.push((ts(r - m("tCALS") - k(Rule::Tcls)), Box::new(|p| p.cle = true)));
        }
        if ale {
            ev.push((ts(r - m("tCALS") - k(Rule::Tals)), Box::new(|p| p.ale = true)));
        }
        if self.nv_wr_low {
            ev.push((ts(r - m("tCALS") - k(Rule::WrS)), Box::new(|p| p.re_n = true)));
            self.nv_wr_low = false;
        }
        let inj = self.inj_dq_x;
        ev.push((ts(r - m("tCAS") - k(Rule::Tds)), Box::new(move |p| {
            p.dq = v;
            p.dq_x = inj;
            p.host_dq_oe = true;
        })));
        let cx = self.inj_ctl_x;
        if cx != 0 {
            ev.push((ts(r - m("tCALS") - 1), Box::new(move |p| p.ctl_x = cx)));
        }
        if cle {
            let h = r + m("tCALH") + k(Rule::Tclh);
            ev.push((ts(h), Box::new(|p| p.cle = false)));
            self.cle_fall = Some(ts(h));
        }
        if ale {
            let h = r + m("tCALH") + k(Rule::Talh);
            ev.push((ts(h), Box::new(|p| p.ale = false)));
            self.ale_fall = Some(ts(h));
        }
        ev.push((ts(r + m("tCAH") + k(Rule::Tdh)), Box::new(|p| p.dq_x = 0xFF)));
        let tmax = ev.iter().map(|e| e.0).max().unwrap_or(0);
        for (t, f) in ev {
            self.put(t, f);
        }
        let r = ts(r);
        self.we_rise = Some(r);
        self.nv_prev = Some(r);
        self.nv_ca = Some(r);
        self.t = tmax.max(r);
        self.last_kind = Some(kind);
        if matches!(kind, Cycle::Addr) {
            self.addr_rise = Some(r);
        }
        if let Cycle::Cmd = kind {
            self.last_op = v;
            if matches!(v, 0x30 | 0x31 | 0x32 | 0x35 | 0x3F | 0x10 | 0x11 | 0x15 | 0xD0 | 0xD1 | 0xFF | 0xFC | 0xFA) {
                self.last_confirm = Some(r);
            }
        }
        // (ZQ calibration starts at its LUN address cycle)
        if matches!(kind, Cycle::Addr) && matches!(self.last_op, 0xEC | 0xEE | 0xD9 | 0xF9) {
            self.last_confirm = Some(r);
        }
        self.re_rise = None;
        self.last_in_edge = None;
    }

    /// Data input burst (NV-DDR): `data.len()` even, two bytes per CLK period.
    pub(crate) fn din_burst_nvddr(&mut self, data: &[u8]) {
        let tim = self.tim.clone();
        let m = |n: &str| tim.min(n) as i128;
        let kn = self.k.clone();
        let k = |r: Rule| kn.get(r) as i128;
        let has = |r: Rule| kn.has(r);
        let ceil = |v: i64| (v + 999).div_euclid(1000) as i128;
        let p = self.nv_period() as i128;
        let cycles = data.len() / 2;
        let mut fc = self.nv_start_cands();
        if let Some(a) = self.addr_rise {
            if matches!(self.last_kind, Some(Cycle::Addr)) {
                fc.push((a as i128 + m("tADL"), Rule::Tadl));
            }
        }
        let f0 = self.conf(&fc) as i128;
        let setup = m("tCALS");
        let x = f0.max(self.t as i128 + setup + 4).max(self.sim.now as i128 + setup + 4);
        // the burst resumes after a deselect: CE_n falls tCS (tCS3 when it had been high longer than 1 us) before its first edge
        let first = self.ce_pending;
        let mut x = x;
        let mut tcs_first = 0i128;
        let mut ce_fall_at = 0i128;
        if first {
            let ce_floor = self.ce_rise.map(|c| c as i128 + m("tCEH") + k(Rule::Tceh)).unwrap_or(0);
            let long_at = |fall: i128| self.ce_rise.is_some_and(|c| fall - c as i128 > 1_000_000);
            let (tcs, kcs) = (m("tCS"), k(Rule::Tcs));
            let (tcs3, kcs3) = (m("tCS3"), k(Rule::Tcs3));
            // is the deselect long? decided at the earliest legal fall
            let long = long_at(ce_floor.max(self.t as i128).max(self.sim.now as i128));
            tcs_first = if long { tcs3 + kcs3 } else { tcs + kcs };
            x = x.max(ce_floor + tcs_first).max((self.t as i128).max(self.sim.now as i128) + tcs_first);
            let base = (self.t as i128).max(self.sim.now as i128);
            let j = ((x - base) / p).max(0);
            self.nv_start((x - j * p).max(0) as Ps);
        }
        // clock rises of the data-input bus states
        let s0 = self.nv_rise_at_or_after(x.max(0) as Ps) as i128;
        if first {
            ce_fall_at = s0 - tcs_first;
            let at = ce_fall_at.max(0) as Ps;
            self.put(at, Box::new(|p| p.ce_n = false));
            self.ce_pending = false;
            self.ce_fall_t = Some(at);
            self.ce_long = self.ce_rise.is_some_and(|c| at > c && at - c > 1_000_000);
        }
        let _ = ce_fall_at;
        let mut s = vec![s0];
        for _ in 1..cycles {
            let nxt = self.nv_rise_at_or_after(*s.last().unwrap() as Ps + 1) as i128;
            s.push(nxt);
        }
        // DQS geometry
        let mx = self.nv_clk_max;
        let sub = |a: i128, b: i128| a - b;
        let mut phi = p;
        let mut hi = p / 2;
        let mut per = p;
        let dqsh_min = ceil(tim.min_fs("tDQSH").unwrap_or(0));
        let dqsl_min = ceil(tim.min_fs("tDQSL").unwrap_or(0));
        let dqsh_max = (tim.max_fs("tDQSH").unwrap_or(0) / 1000) as i128;
        let dqsl_max = (tim.max_fs("tDQSL").unwrap_or(0) / 1000) as i128;
        if has(Rule::Tdqss) {
            phi = if mx { (tim.max_fs("tDQSS").unwrap_or(0) / 1000) as i128 - k(Rule::Tdqss) } else { ceil(tim.min_fs("tDQSS").unwrap_or(0)) + k(Rule::Tdqss) };
        }
        if has(Rule::Tdqsh) {
            if mx {
                hi = dqsh_max - k(Rule::Tdqsh);
                per = if k(Rule::Tdqsh) < 0 { p + 1 } else { p };
            } else {
                hi = dqsh_min + k(Rule::Tdqsh);
                per = if k(Rule::Tdqsh) < 0 { p - 1 } else { p };
            }
        }
        let mut lo_knob: Option<i128> = None;
        if has(Rule::Tdqsl) {
            if mx {
                lo_knob = Some(dqsl_max - k(Rule::Tdqsl));
                per = if k(Rule::Tdqsl) < 0 { p + 1 } else { p };
            } else {
                lo_knob = Some(dqsl_min + k(Rule::Tdqsl));
                per = if k(Rule::Tdqsl) < 0 { p - 1 } else { p };
            }
        }
        if let Some(lo) = lo_knob {
            hi = per - lo;
        }
        if has(Rule::Tdsc) {
            per = ceil(tim.min_fs("tDSC").unwrap_or(0)) + k(Rule::Tdsc);
            hi = per / 2;
        }
        if has(Rule::Tdsh) {
            phi = ceil(tim.min_fs("tDQSS").unwrap_or(0));
            hi = p + ceil(tim.min_fs("tDSH").unwrap_or(0)) + k(Rule::Tdsh) - phi;
        }
        if has(Rule::Tdss) {
            phi = (tim.max_fs("tDQSS").unwrap_or(0) / 1000) as i128;
            hi = sub(2 * p - phi, ceil(tim.min_fs("tDSS").unwrap_or(0)) + k(Rule::Tdss));
        }
        let r0 = s0 + phi;
        let mut edges: Vec<(i128, bool)> = Vec::new();
        let pre = m("tWPRE") + k(Rule::Twpre);
        edges.push((r0 - pre, false));
        for j in 0..cycles as i128 {
            edges.push((r0 + j * per, true));
            edges.push((r0 + j * per + hi, false));
        }
        let ds = tim.ds_name().map(|n| tim.min(n) as i128).unwrap_or(0);
        let dh = tim.dh_name().map(|n| tim.min(n) as i128).unwrap_or(0);
        let ts = |x: i128| x.max(0) as Ps;
        let (kds, kdh) = (k(Rule::TdsDq), k(Rule::TdhDq));
        for (j, &b) in data.iter().enumerate() {
            let edge = edges[j + 1].0;
            let prev_edge = if j == 0 { None } else { Some(edges[j].0) };
            let mut c = edge - ds - kds;
            if has(Rule::TdhDq) {
                if let Some(pe) = prev_edge {
                    c = pe + dh + kdh;
                }
            }
            if let Some(pe) = prev_edge {
                c = c.max(pe + 1);
            }
            self.put(ts(c), Box::new(move |p| {
                p.dq = b;
                p.dq_x = 0;
                p.host_dq_oe = true;
            }));
        }
        for &(t, lvl) in &edges {
            self.put(ts(t), Box::new(move |p| p.dqs = lvl));
        }
        // control pins: both high from tCALS before S0 to tCALH after the last rise
        self.put(ts(s0 - setup - k(Rule::Tcls)), Box::new(|p| p.cle = true));
        self.put(ts(s0 - setup - k(Rule::Tals)), Box::new(|p| p.ale = true));
        let last_s = *s.last().unwrap();
        let hold = m("tCALH");
        self.put(ts(last_s + hold + k(Rule::Tclh)), Box::new(|p| p.cle = false));
        self.put(ts(last_s + hold + k(Rule::Talh)), Box::new(|p| p.ale = false));
        let last_edge = edges.last().unwrap().0;
        self.put(ts(last_edge + dh + kdh), Box::new(|p| p.dq_x = 0xFF));
        // postamble: DQS returns high tWPST after the last falling edge
        let ret = last_edge + m("tWPST") + k(Rule::Twpst);
        self.put(ts(ret), Box::new(|p| p.dqs = true));
        self.we_rise = Some(ts(last_s));
        self.nv_prev = Some(ts(last_s));
        self.last_in_edge = Some(ts(last_edge));
        self.dqs_low = false;
        self.t = ts((last_s + hold + 4).max(last_edge + dh + kdh + 1));
        self.last_kind = None;
        self.cle_fall = Some(ts(last_s + hold));
        self.ale_fall = Some(ts(last_s + hold));
        self.re_rise = None;
    }

    /// Data output burst (NV-DDR): returns the `n` bytes sampled (Read ID / Status / Get Features repeat each byte: sampled once).
    pub(crate) fn dout_nvddr(&mut self, n: usize) -> Vec<u8> {
        let tim = self.tim.clone();
        let m = |s: &str| tim.min(s) as i128;
        let kn = self.k.clone();
        let k = |r: Rule| kn.get(r) as i128;
        let p = self.nv_period() as i128;
        let dup = matches!(self.last_op, 0x70 | 0x78 | 0x90 | 0xEE);
        let items = if dup { 2 * n } else { n };
        let cycles = items.div_ceil(2);
        let mut fc = self.nv_start_cands();
        if let Some(c) = self.nv_ca {
            match self.last_op {
                0x70 | 0x78 | 0x90 => fc.push((c as i128 + m("tWHR"), Rule::Twhr)),
                0xE0 => fc.push((c as i128 + self.tccs as i128, Rule::Tccs)),
                _ => {}
            }
        }
        if let Some(rb) = self.sim.chk.s_rb_rise() {
            fc.push((rb as i128 + m("tRR"), Rule::Trr));
        }
        // only a page read awaiting its data: a status read (70h / 78h) during the busy time must still see R/B_n low
        let read_wait = matches!(self.last_op, 0x30 | 0x31 | 0x32 | 0x35 | 0x3F);
        if read_wait {
            // let the device see the confirm so that its busy time is known
            self.finish();
        }
        if let Some(b) = self.sim.dev.nand.busy
            && read_wait
            && b.rise > self.sim.now
        {
            // the host did not wait for R/B_n (it polls the ready time): W/R_n falls tWRCK before the data edge, which is tRR after
            // R/B_n rises. tRR and tWRCK are both 20 ns, so the W/R_n fall can sit exactly at (or, for tRR - 1 ps, just before) the rise.
            fc.push((b.rise as i128 + m("tRR"), Rule::Trr));
        }
        let floor = self.t.max(self.sim.now) as i128;
        let (f0, sh) = crate::host::pick(&fc, &self.k, floor);
        self.shadow.extend(sh);
        let wrck = m("tWRCK");
        let setup = m("tCALS");
        let mut x = f0.max(floor + wrck + 4);
        x = x.max(floor + setup + 4);
        // W/R_n falls tWRCK before the first data-output rising edge, away from the CLK rising edges (tCALS / tCALH)
        let knobbed = self.k.has(Rule::Twrck) || self.k.has(Rule::WrH);
        let (mut rd, mut fw);
        loop {
            rd = self.nv_rise_at_or_after(x.max(0) as Ps) as i128;
            fw = rd - wrck - k(Rule::Twrck);
            if self.k.has(Rule::WrH) {
                if let Some(r) = self.nv_ca {
                    fw = r as i128 + m("tCALH") + k(Rule::WrH);
                }
            }
            if !knobbed {
                let rises: Vec<i128> = self.nv_rises.iter().map(|&r| r as i128).collect();
                let (cs, ch) = (m("tCALS"), m("tCALH"));
                while let Some(r) = rises.iter().find(|&&r| fw > r - cs && fw < r + ch).copied() {
                    fw = r - cs;
                }
            }
            if fw >= floor || knobbed {
                break;
            }
            x = rd + 1;
        }
        let fw = if knobbed { fw } else { fw.max(floor) };
        let ts = |x: i128| x.max(0) as Ps;
        self.put(ts(fw), Box::new(|p| {
            p.re_n = false;
            p.host_dqs_oe = false;
        }));
        // DQ is released after its tCAH hold (the previous cycle's own events), never because of W/R_n alone
        self.put(ts(fw.max(self.t as i128)), Box::new(|p| {
            p.host_dq_oe = false;
            p.dq_x = 0xFF;
        }));
        let mut s = vec![rd];
        for _ in 1..cycles {
            let nxt = self.nv_rise_at_or_after(*s.last().unwrap() as Ps + 1) as i128;
            s.push(nxt);
        }
        let last_s = *s.last().unwrap();
        self.put(ts(rd - setup - k(Rule::Tcls)), Box::new(|p| p.cle = true));
        self.put(ts(rd - setup - k(Rule::Tals)), Box::new(|p| p.ale = true));
        let hold = m("tCALH");
        self.put(ts(last_s + hold + k(Rule::Tclh)), Box::new(|p| p.cle = false));
        self.put(ts(last_s + hold + k(Rule::Talh)), Box::new(|p| p.ale = false));
        // W/R_n high: sampled tCKWR clocks after the last data-output cycle (one clock early for a negative knob)
        let nck = (tim.max("tDQSCK") as i128 + p + p - 1) / p;
        let lag = if self.k.has(Rule::Tckwr) && k(Rule::Tckwr) < 0 { nck - 1 } else if self.k.has(Rule::Tckwr) && k(Rule::Tckwr) > 0 { nck + 1 } else { nck };
        // 50 ps of margin: a landing re-plan of the clock may move the rising edge this hold is counted from by a few ps
        let margin = if self.k.has(Rule::WrS) || self.k.has(Rule::WrH) || self.k.has(Rule::Tckwr) { 0 } else { 50 };
        let mut fr = last_s + (lag - 1) * p + hold + margin;
        if self.k.has(Rule::WrS) {
            // W/R_n rises tCALS (+ knob) before the CLK rising edge that samples it
            fr = last_s + lag * p - m("tCALS") - k(Rule::WrS);
        }
        self.put(ts(fr), Box::new(|p| p.re_n = true));
        let hz = tim.max("tDQSHZ") as i128;
        self.put(ts(fr + hz + 1), Box::new(|p| {
            p.host_dqs_oe = true;
            p.dqs = true;
        }));
        // sample every item in the middle of its DQ valid window
        let dqsck = tim.max("tDQSCK") as i128;
        let dqsq = tim.max("tDQSQ") as i128;
        let tqh = ((tim.min_fs("tCKH(abs)").unwrap_or(0) - tim.max_fs("tQHS").unwrap_or(0)) as i128 + 999) / 1000;
        let mid = (dqsq + tqh) / 2;
        let mut out = Vec::new();
        for i in 0..items {
            let cyc = i / 2;
            let edge = if i % 2 == 0 { s[cyc] } else { s[cyc] + p / 2 };
            self.sadv(ts(edge + dqsck + mid));
            let v = if self.sim.out.dq_x == 0 { self.sim.out.dq } else { 0xEE };
            if !dup || i % 2 == 0 {
                out.push(v);
            }
        }
        self.nv_wr_low = false;
        self.we_rise = Some(ts(last_s));
        self.nv_prev = Some(ts(last_s));
        self.re_rise = Some(ts(last_s));
        self.re_fall = Some(ts(rd));
        self.cle_fall = Some(ts(last_s + hold));
        self.ale_fall = Some(ts(last_s + hold));
        self.t = ts(fr + hz + 2);
        self.last_in_edge = None;
        self.sampled.extend(&out);
        out
    }
}
