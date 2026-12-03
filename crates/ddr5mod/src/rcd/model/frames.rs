// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Frame completion, command forwarding, parity errors, slot stepping and pin driving of the RCD model (a child of `model` for access
//! to the private state).

use super::*;
use ddr5::command::enc_nop;

pub(super) fn parity_x(dca: Bits, dpar: Bits, ignore_par: bool) -> bool {
    let mut x = (dca.val & 0x7f).count_ones() % 2 == 1;
    if !ignore_par {
        x ^= dpar.val & 1 == 1;
    }
    x
}

const MASK14: u32 = 0x3fff;

impl Rcd {
    /// SDR host mode: pair the first sample of a frame (taken on the previous rising edge) with this edge's sample.
    pub(super) fn sdr_pair(&mut self, t: i64, c: usize, cyc: i64, pin: &ChIn) {
        let rw02 = self.rw(0, cw::RW02);
        let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
        if tm != 0 || self.rw(0, cw::RW03) & 1 == 1 {
            return;
        }
        if let Some(cap) = self.ch[c].cap
            && cap.cyc < cyc
        {
            self.ch[c].cap = None;
            self.frame_done(t, c, [(cap.ui0, cap.p0), (pin.dca, pin.dpar)], cap.cs0, cap.cyc, false);
        }
    }

    /// The frame as forwarded: the O1 defect swaps the two DCA halves of what is driven on QCA (the decode keeps the true halves).
    fn fwd_bits(&self, b: Bits) -> Bits {
        if self.cfg.fault == Some(RcdFault::SwapHalves) {
            Bits { val: ((b.val & 0x7f) << 7) | ((b.val >> 7) & 0x7f), unk: ((b.unk & 0x7f) << 7) | ((b.unk >> 7) & 0x7f) }
        } else {
            b
        }
    }

    fn cs_slot(&self, slot: i64, ddr: bool) -> i64 {
        if ddr || self.rw(0, cw::RW00) & 2 != 0 { slot } else { slot + 1 }
    }

    fn training_active(&self, c: usize) -> bool {
        let rw02 = self.rw(0, cw::RW02);
        let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
        tm != 0 || self.rw(0, cw::RW03) & 1 == 1
    }

    /// Control word read for the MR63 transfer (RW5E pointer, page window through RW5F).
    fn cw_read(&self, c: usize) -> u8 {
        let ptr = self.rw(c, cw::RW5E) & 0x7f;
        if ptr == 0x28 { self.ch[0].cw[0x28] } else { self.rw(c, ptr) }
    }

    pub(super) fn frame_done(&mut self, t: i64, c: usize, u: [(Bits, Bits); 2], cs0: u8, start: i64, ddr: bool) {
        let fault = self.cfg.fault;
        let (u0, u1) = (u[0].0, u[1].0);
        let mut bits = Bits { val: (u0.val & 0x7f) | ((u1.val & 0x7f) << 7), unk: (u0.unk & 0x7f) | ((u1.unk & 0x7f) << 7) };
        let par = [parity_ok(u[0].0, u[0].1), parity_ok(u[1].0, u[1].1)];
        let launch_cyc = if ddr { start } else { start + 1 };
        let slot = launch_cyc + self.adder();
        self.ch[c].second_after = launch_cyc;
        let hold = if ddr || fault == Some(RcdFault::No2N) { 1 } else { 2 };
        let sel = (self.rw(0, cw::RW00) >> 3) & 1;
        let mut cs_eff = cs0;
        let mut fwd_ok = true;
        // CA pass-through: every cycle's DCA to QCA, the selected rank's DCS to QCS; the other rank is processed as a normal rank
        if self.passthru() {
            let qcs = if fault == Some(RcdFault::PassRank) { cs0 } else { cs0 & (1 << sel) };
            let cs_at = self.cs_slot(slot, ddr);
            self.ch[c].ev.push_back(Ev::Frame { slot, bits: self.fwd_bits(bits), hold });
            if qcs != 0 {
                self.ch[c].ev.push_back(Ev::Cs { slot: cs_at, mask: qcs });
            }
            let np = cs0 & !(1 << sel);
            if np == 0 && self.ch[c].second.is_none() {
                return;
            }
            cs_eff = np;
            fwd_ok = false;
        }
        let train = self.training_active(c);
        let parity_on = self.parity_on(c);
        let perr = parity_on && par.contains(&Some(false));
        let err_blocked = self.ch[c].err_state && fault != Some(RcdFault::NoBlock);
        let frame_fwd = fwd_ok && self.fwd_on(c) && !train;
        let cs_at = self.cs_slot(slot, ddr);
        match self.ch[c].second.take() {
            None => {
                let kind = decode_first(bits.val as u16);
                let mut cs_fwd = frame_fwd && !err_blocked && fault != Some(RcdFault::CsDropped);
                if perr {
                    cs_fwd = frame_fwd && fault == Some(RcdFault::CsOnParity);
                    self.parity_error(c, u, cs0, start, ddr);
                }
                if frame_fwd {
                    self.ch[c].ev.push_back(Ev::Frame { slot, bits: self.fwd_bits(bits), hold });
                    if cs_fwd && cs_eff != 0 {
                        self.ch[c].ev.push_back(Ev::Cs { slot: cs_at, mask: cs_eff });
                    }
                }
                self.track_power(c, kind, cs0, start, t);
                if self.ch[c].log_next {
                    self.log_next_frame(c, u, cs0);
                }
                if kind.two_cycle() {
                    self.ch[c].second = Some(Pend { cs: if cs_fwd { cs_eff } else { 0 }, kind, start, perr });
                }
            }
            Some(pend) => {
                let mut qcs2 = if perr {
                    if fault == Some(RcdFault::No2ndCs) { 0 } else { pend.cs }
                } else if err_blocked {
                    0
                } else {
                    cs_eff
                };
                if !frame_fwd || fault == Some(RcdFault::CsDropped) {
                    qcs2 = 0;
                }
                if perr {
                    self.parity_error(c, u, pend.cs.max(cs0), start, ddr);
                }
                let sec = Second { raw: bits.val as u16 };
                let mut forward = frame_fwd;
                if let First::Mrw { ma } = pend.kind {
                    let db = ma & 0x80 != 0;
                    if sec.cw() && !db {
                        let rw = ma & 0x7f;
                        let data = sec.mrw_op();
                        let old = self.rw(c, rw);
                        if !perr && !pend.perr {
                            self.ch[c].last_cw = Some((pend.start, cw::class(rw, data, old)));
                            self.write_cw(t, c, rw, data, false);
                        }
                        if fault == Some(RcdFault::NoCwForward) {
                            forward = false;
                        }
                    } else if !sec.cw() && ma == 0x3f && self.passthru() {
                        self.v(RcdRule::I18, t, "MRW to DRAM MR63 while CA pass-through is enabled".to_string());
                    } else if !sec.cw() && ma == 0x3f && fault != Some(RcdFault::NoMr63) {
                        let d = self.cw_read(c);
                        bits = Bits { val: (bits.val & !0xff) | u32::from(d), unk: bits.unk & !0xff };
                    }
                }
                if self.ch[c].log_next {
                    self.log_next_frame(c, u, cs0);
                }
                if forward {
                    self.ch[c].ev.push_back(Ev::Frame { slot, bits: self.fwd_bits(bits), hold });
                    if qcs2 != 0 {
                        self.ch[c].ev.push_back(Ev::Cs { slot: cs_at, mask: qcs2 });
                    }
                }
            }
        }
    }

    fn track_power(&mut self, c: usize, kind: First, cs: u8, cyc: i64, t: i64) {
        match kind {
            First::Pde { .. } => {
                for r in 0..2 {
                    if cs >> r & 1 == 1 {
                        self.ch[c].pde_cyc[r] = Some(cyc);
                    }
                }
            }
            First::Sre => self.ch[c].sre_pending_t = Some(t),
            _ => {}
        }
    }

    /// First parity error: status, log, ALERT_n; later errors only set the `> 1 Error` bit.
    fn parity_error(&mut self, c: usize, u: [(Bits, Bits); 2], cs: u8, start: i64, ddr: bool) {
        let fault = self.cfg.fault;
        let ch = &mut self.ch[c];
        let was = ch.par_status;
        if was {
            ch.multi_err = true;
        }
        ch.par_status = true;
        ch.err_state = true;
        let base = if ddr { start } else { start + 1 };
        let delay = 3 + i64::from(fault == Some(RcdFault::AlertLate));
        if ch.alert_at.is_none() && !ch.alert_low {
            ch.alert_at = Some(base + delay);
        }
        if fault != Some(RcdFault::NoLog) && !was {
            let b = |x: Bits, p: Bits| ((x.val & 0x7f) << 1 | (p.val & 1)) as u8;
            ch.cw[0x21] = b(u[0].0, u[0].1);
            ch.cw[0x20] = b(u[1].0, u[1].1);
            ch.log_cs = cs;
            ch.log_next = true;
        }
        let r24 = &mut ch.cw[0x24];
        *r24 = (*r24 & 0x0f) | (u8::from(ch.multi_err) << 7) | (1 << 6);
        let (c1, c0) = (u8::from(cs & 2 == 0), u8::from(cs & 1 == 0));
        *r24 = (*r24 & !0x18) | (c1 << 4) | (c0 << 3);
        // RW28 is the sideband status, not touched here
    }

    fn log_next_frame(&mut self, c: usize, u: [(Bits, Bits); 2], cs: u8) {
        let ch = &mut self.ch[c];
        ch.log_next = false;
        let b = |x: Bits, p: Bits| ((x.val & 0x7f) << 1 | (p.val & 1)) as u8;
        ch.cw[0x23] = b(u[0].0, u[0].1);
        ch.cw[0x22] = b(u[1].0, u[1].1);
        let (c1, c0) = (u8::from(cs & 2 == 0), u8::from(cs & 1 == 0));
        ch.cw[0x24] = (ch.cw[0x24] & !0x06) | (c1 << 2) | (c0 << 1);
    }

    /// Process the launch slot `cyc` of channel `c`: choose the frame and QCS of this slot from the scheduled events.
    pub(super) fn step_slot(&mut self, _t: i64, c: usize, cyc: i64) {
        let sr = self.ch[c].sr_stop;
        let qcs_tm = self.rw(0, cw::RW03) & 1 == 1;
        let sel = (self.rw(0, cw::RW03) >> 1) & 1;
        let fault = self.cfg.fault;
        let ch = &mut self.ch[c];
        let mut frame = None;
        let mut cs = 0u8;
        for e in &ch.ev {
            match *e {
                Ev::Frame { slot, bits, hold } if slot <= cyc && cyc < slot + hold => frame = Some(bits),
                Ev::Cs { slot, mask } if slot == cyc => cs |= mask,
                _ => {}
            }
        }
        ch.ev.retain(|e| match *e {
            Ev::Frame { slot, hold, .. } => slot + hold > cyc - 1,
            Ev::Cs { slot, .. } => slot >= cyc,
        });
        if sr {
            frame = None;
            cs = 0;
        }
        if qcs_tm {
            ch.qcs_tm_toggle = !ch.qcs_tm_toggle;
            frame = Some(Bits::known(u32::from(enc_nop())));
            cs = if ch.qcs_tm_toggle && fault != Some(RcdFault::QcsTrainStuck) { 0 } else { 1 << sel };
        }
        ch.cur_frame = frame;
        ch.cur_cs = cs;
    }

    /// Outputs from the current slot state; every `eval` ends here.
    #[allow(clippy::needless_range_loop)]
    pub(super) fn drive(&mut self, t: i64, p: &RcdIn) {
        let _ = t;
        let reset = self.reset;
        let inv = self.inv_on();
        let fault = self.cfg.fault;
        let mut alert = false;
        let mut chs = [self.out.ch[0], self.out.ch[1]];
        let rw01 = self.rw(0, cw::RW01);
        let rw02 = self.rw(0, cw::RW02);
        let mut any_clk = false;
        for c in 0..2 {
            let ch = &self.ch[c];
            let hi = Bits::known(MASK14);
            let mut o = ChOut { qca: [hi; 2], qcs: [Bits::known(3); 2], qrst_n: ch.qrst_n, hiz: false, qlb: false };
            if reset {
                o.qrst_n = false;
                o.qcs = [Bits::known(0); 2];
                o.hiz = true;
            } else {
                let a = match ch.cur_frame {
                    Some(f) => f,
                    None if fault == Some(RcdFault::IdleLow) => Bits::known(MASK14 & !1),
                    None => hi,
                };
                let b = if ch.cur_frame.is_some() && inv { Bits { val: !a.val & MASK14, unk: a.unk } } else { a };
                o.qca = [a, b];
                let mask = u32::from(ch.cur_cs);
                let q = Bits::known(!mask & 3);
                o.qcs = [q, q];
                if !ch.qcs_released || (ch.sr_stop && fault != Some(RcdFault::SrQcsHigh)) {
                    o.qcs = [Bits::known(0); 2];
                }
                if ch.sr_stop {
                    o.hiz = true;
                }
                any_clk |= !ch.sr_stop;
            }
            // alert sources
            let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
            let fb_sel_qlb = rw01 & 0x20 != 0;
            let train_low = match tm {
                2 | 3 => Some(!ch.dcs_fb),
                1 => Some(!ch.dca_fb),
                _ => None,
            };
            let mut a_low = ch.alert_low || ch.alert_static;
            if let Some(l) = train_low {
                if fb_sel_qlb {
                    o.qlb = !l;
                } else {
                    a_low |= l;
                }
            }
            alert |= a_low;
            chs[c] = o;
        }
        if p.derror_in_n.level() == Some(false) && rw01 & 0x20 == 0 {
            alert = true;
        }
        if reset {
            alert = false;
        }
        self.out = RcdOut { ch: chs, alert_low: alert, dly_ps: Self::tpdm_for(&self.cfg), qck_on: !reset && any_clk };
    }
}
