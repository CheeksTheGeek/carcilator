// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training and calibration modes: command bus training (§4.28.1), write leveling (§4.30), the DQS interval oscillator (§4.33),
//! ZQ calibration (§4.38).

use crate::data::odt_ohm;
use crate::device::{Device, K, NEVER, ONLY_DES};
use crate::mr;
use crate::pins::ChanIn;
use crate::rules::Rule;

impl Device {
    // ------------------------------------------------------------------ command bus training
    /// CKE LOW with MR13 OP0 = 1: enter CBT, the alternate FSP register set becomes the one in operation.
    pub(crate) fn cbt_enter(&mut self, c: usize, t: i64) {
        // DQS_t low / DQS_c high for tDQSCKE before CKE low (Table 132 note 1)
        let ch = &self.ch[c];
        let (cur, chg) = (ch.cur, ch.dqs_chg_t);
        let lim = self.min_ps(c, "tDQSCKE");
        let lim = self.lim(c, "tDQSCKE", lim);
        let levels_ok = cur.dqs_t.get(0) == Some(false) && cur.dqs_c.get(0) == Some(true);
        if !levels_ok || (chg > NEVER / 2 && t - chg < lim) {
            self.v(c, Rule::tDQSCKE, t, None, None, format!("DQS_t[0]/DQS_c[0] not held low/high for {lim} ps before CKE low (last change {} ps before)", t - chg));
        }
        let old = self.ch[c].mr.fsp_op();
        let m = &mut self.ch[c].mr;
        m.shared[13] ^= 0x80;
        let new = m.fsp_op();
        let class = self.vref_class(c, old, new);
        let ch = &mut self.ch[c];
        // CBT mode 2 (byte mode die, MR12 OP7 = 1 of the set point used for training; defined here: the specification says "to set MR12
        // OP[7] = 1" before entry and the training runs from the alternate set point, so that set point's register decides)
        ch.cbt2 = self.cfg.byte_mode && ch.mr.op(12) & 0x80 != 0;
        ch.cbt2_edges = 0;
        ch.cbt2_last_dqs = NEVER;
        ch.cbt2_win = [NEVER; 4];
        ch.cbt2_phase = 4;
        ch.cbt2_settle = NEVER;
        ch.cbt2_exit_t = NEVER;
        ch.cbt_active = true;
        ch.cbt_enter_t = t;
        ch.cbt_class = class;
        ch.cbt_vref_ca = None;
        ch.cbt_cap_valid = false;
        ch.cbt_cs_t = NEVER;
        ch.cbt_vref_t = NEVER;
        ch.cbt_hold_until = NEVER;
    }

    /// CKE HIGH: leave CBT; the FSP register set in use before training returns.
    pub(crate) fn cbt_exit(&mut self, c: usize, t: i64) {
        let cs = self.ch[c].cbt_cs_t;
        if cs > NEVER / 2 {
            let lim = self.min_ps(c, "tCKPSTCS");
            self.need(c, Rule::tCKPSTCS, "tCKPSTCS", cs, lim, t, None, None, "CKE high after the last CS high of training");
        }
        if self.ch[c].cbt2 {
            self.cbt2_flush(c, t);
            // CKE stays LOW from the CS sample until tCBTRTW after the end of the valid read data (Figure 116 note 3)
            let w = self.ch[c].cbt2_win[3];
            let lim = self.min_ps(c, "tCBTRTW");
            self.need(c, Rule::tCBTRTW, "tCBTRTW", w, lim, t, None, None, "CKE high after the asynchronous read data of the last CA training sample");
            // the DQ ODT in ohms to report while it turns off (the set point of training is left now)
            self.ch[c].cbt2_ohm = odt_ohm(self.ch[c].mr.dq_odt());
            self.ch[c].cbt2_exit_t = t;
        }
        self.ch[c].mr.shared[13] ^= 0x80;
        self.ch[c].cbt_active = false;
        self.ch[c].cbt_cap_valid = false;
        let lim = self.lim(c, "tVREFCA_LONG", self.max_ps(c, "tVREFCA_LONG"));
        self.gate(c, Rule::cbt_mode, t + lim, ONLY_DES, "tVREFCA_LONG after CKE high before the MRW that clears MR13 OP0");
    }

    /// A CK_t rising edge while CKE is LOW (CBT: CS high latches CA[5:0] to DQ[13:8]).
    pub(crate) fn cbt_edge(&mut self, c: usize, t: i64, s: &ChanIn) {
        if !self.ch[c].cbt_active {
            return;
        }
        if self.ch[c].cbt2 {
            self.cbt2_flush(c, t);
        }
        if s.cs.level() != Some(true) {
            return;
        }
        let (en, tck) = (self.ch[c].cbt_enter_t, self.ch[c].tck);
        self.need(c, Rule::tCAENT, "tCAENT", en, self.min_ps(c, "tCAENT"), t, None, None, "first CS high after CKE low");
        let pre = self.tm.min_ps("tCKPRECS_add", tck) + self.min_ps(c, "tXP");
        let pre = self.lim(c, "tCKPRECS", pre);
        let clk = self.ch[c].clk_start;
        if clk > NEVER / 2 && t - clk < pre {
            self.v(c, Rule::tCKPRECS, t, None, None, format!("clock valid only {} ps before CS high, minimum {pre} ps", t - clk));
        }
        let (vt, wait) = (self.ch[c].cbt_vref_t, self.ch[c].cbt_vref_wait);
        if vt > NEVER / 2 && t - vt < wait {
            self.v(c, Rule::cbt_mode, t, None, None, format!("CS high {} ps after a VREF(CA) update, settling time {wait} ps (tVREFCA)", t - vt));
        }
        if self.ch[c].cbt2 {
            // CA training command to CA training command (Table 138)
            let (prev, lim) = (self.ch[c].cbt_cs_t, self.min_ps(c, "tCACD_m2"));
            self.need(c, Rule::tCACD, "tCACD_m2", prev, lim, t, None, None, "CA training command after the previous one");
        }
        if !s.ca.is_known(0x3F) {
            self.v(c, Rule::x_cmd, t, None, None, "CA is unknown while CS is HIGH in command bus training".into());
        } else {
            self.ch[c].cbt_ca_cap = (s.ca.val & 0x3F) as u8;
            self.ch[c].cbt_cap_valid = true;
            if self.ch[c].cbt2 {
                // the asynchronous read of the captured CA (defined here, every value at its worst case of Table 138: data valid tADR(max)
                // after the CS sample, DQ7 rises tAD2DQ7(min) later for tADSPW(min), the data hold tDQ7SH(min) after DQ7: tADVW = 16 ns)
                let a = t + self.lim(c, "tADR", self.max_ps(c, "tADR"));
                let r = a + self.lim(c, "tAD2DQ7", self.min_ps(c, "tAD2DQ7"));
                let f = r + self.lim(c, "tADSPW", self.min_ps(c, "tADSPW"));
                let e = f + self.lim(c, "tDQ7SH", self.min_ps(c, "tDQ7SH"));
                self.ch[c].cbt2_win = [a, r, f, e];
                self.ch[c].cbt2_phase = 0;
            }
        }
        self.ch[c].cbt_cs_t = t;
    }

    /// CBT mode 2: a lone DQS_t pulse (no second pulse within tDQSICYC(max)) is a VREF(CA) update that was never captured.
    pub(crate) fn cbt2_flush(&mut self, c: usize, t: i64) {
        let (n, last) = (self.ch[c].cbt2_edges, self.ch[c].cbt2_last_dqs);
        if n == 1 && last > NEVER / 2 {
            let mx = self.lim(c, "tDQSICYC_max", self.max_ps(c, "tDQSICYC_max"));
            if t - last > mx {
                self.v(c, Rule::tDQSICYC, last + mx, None, None, format!("a single DQS_t pulse: no second pulse within {mx} ps; at least two consecutive pulses are required to update VREF(CA)"));
                self.ch[c].cbt2_edges = 0;
            }
        }
    }

    /// Step the CBT mode 2 read window of channel `c` to time `t` (one phase per evaluation at most, so that a window shorter than the evaluation
    /// interval is still seen: phases 0 = before data valid, 1 = data valid, 2 = DQ7 high, 3 = DQ7 low and data held, 4 = Hi-Z).
    pub(crate) fn cbt2_step(&mut self, c: usize, t: i64) {
        let ch = &mut self.ch[c];
        if ch.cbt2_phase >= 4 {
            return;
        }
        let w = ch.cbt2_win;
        let target = if t < w[0] { 0 } else if t < w[1] { 1 } else if t < w[2] { 2 } else if t < w[3] { 3 } else { 4 };
        if target > ch.cbt2_phase {
            ch.cbt2_phase += 1;
        }
    }

    /// DQS_t[0] rising edge in CBT: DQ[6:0] set VREF(CA) (range = DQ6).
    pub(crate) fn cbt_dqs(&mut self, c: usize, t: i64) {
        let en = self.ch[c].cbt_enter_t;
        self.need(c, Rule::tCAENT, "tCAENT", en, self.min_ps(c, "tCAENT"), t, None, None, "VREF(CA) update after CKE low");
        let cs = self.ch[c].cbt_cs_t;
        let mode2 = self.ch[c].cbt2;
        if mode2 {
            // Hi-Z of the read data to the VREF(CA) data (Table 138); the controller must not drive while the device does
            let (w, lim) = (self.ch[c].cbt2_win[3], self.min_ps(c, "tHZ2VREF"));
            self.need(c, Rule::tHZ2VREF, "tHZ2VREF", w, lim, t, None, None, "DQS_t pulse after the asynchronous read data of the last CA training sample");
        } else if cs > NEVER / 2 {
            let lim = self.min_ps(c, "tCS_VREF");
            self.need(c, Rule::tCS_VREF, "tCS_VREF", cs, lim, t, None, None, "DQS toggle after CS");
        }
        // CBT mode 2 captures the DQ[6:0] level at the second and every later pulse of a run (the first edge may not be captured, note 1 of
        // Figure 114: defined here as never captured); a run's pulses are tDQSICYC apart
        if mode2 {
            let (n, last) = (self.ch[c].cbt2_edges, self.ch[c].cbt2_last_dqs);
            let (mn, mx) = (self.lim(c, "tDQSICYC_min", self.min_ps(c, "tDQSICYC_min")), self.lim(c, "tDQSICYC_max", self.max_ps(c, "tDQSICYC_max")));
            let mut n = n;
            if last > NEVER / 2 {
                let d = t - last;
                if d > mx {
                    if n == 1 {
                        self.v(c, Rule::tDQSICYC, last + mx, None, None, format!("a single DQS_t pulse: no second pulse within {mx} ps; at least two consecutive pulses are required to update VREF(CA)"));
                    }
                    n = 0;
                } else if d < mn {
                    self.v(c, Rule::tDQSICYC, t, None, None, format!("DQS_t pulses {d} ps apart, minimum period {mn} ps"));
                }
            }
            self.ch[c].cbt2_edges = n + 1;
            self.ch[c].cbt2_last_dqs = t;
        }
        // setup: DQ[6:0] stable for tDStrain before the edge
        let (setup, hold) = (self.min_ps(c, "tDStrain"), self.min_ps(c, "tDHtrain"));
        let setup = self.lim(c, "tDStrain", setup);
        let hold = self.lim(c, "tDHtrain", hold);
        let mut dq = crate::pins::Bits::x(16);
        let mut last_chg = NEVER;
        let mut prev6 = None;
        for &(et, d, _) in self.ch[c].dq_hist.iter() {
            if et > t {
                break;
            }
            if let Some(p) = prev6
                && d.masked(0x7F) != p {
                    last_chg = et;
                }
            prev6 = Some(d.masked(0x7F));
            dq = d;
        }
        if last_chg > NEVER / 2 && t - last_chg < setup {
            self.v(c, Rule::tDTRAIN, t, None, None, format!("DQ[6:0] changed {} ps before the DQS_t edge, tDStrain minimum {setup} ps", t - last_chg));
        }
        self.ch[c].cbt_hold_until = t + hold;
        if mode2 && self.ch[c].cbt2_edges < 2 {
            return;
        }
        if !dq.is_known(0x7F) {
            self.v(c, Rule::x_data, t, None, None, "DQ[6:0] unknown at the DQS_t capture edge of VREF(CA) training".into());
            return;
        }
        let code = (dq.val & 0x7F) as u8;
        if mr::vref_permille(code).is_none() {
            self.v(c, Rule::mr_reserved, t, None, None, format!("VREF(CA) training code {:06b} is reserved (above 110010)", code & 0x3F));
            return;
        }
        // settling time: one step in one range = tVREFCA_SHORT, else tVREFCA_LONG
        let prev = self.ch[c].cbt_vref_ca.unwrap_or(self.ch[c].mr.op(12));
        let single = (prev ^ code) & 0x40 == 0 && ((prev & 0x3F) as i32 - (code & 0x3F) as i32).abs() <= 1;
        if mode2 {
            // Table 138: one step = Short, two or more steps within one range = Middle, a range change = Long; the level settles from the
            // last pulse, and not before the settling of an earlier pulse of the same update (defined here)
            let steps = ((prev & 0x3F) as i32 - (code & 0x3F) as i32).abs();
            let nm = if (prev ^ code) & 0x40 != 0 { "tVREFCA2_LONG" } else if steps <= 1 { "tVREFCA2_SHORT" } else { "tVREFCA2_MIDDLE" };
            let wait = self.lim(c, nm, self.max_ps(c, nm));
            let until = (t + wait).max(self.ch[c].cbt2_settle);
            self.ch[c].cbt2_settle = until;
            self.ch[c].cbt_vref_wait = until - t;
            self.ch[c].cbt_vref_t = t;
            self.ch[c].cbt_vref_ca = Some(code);
            return;
        }
        let nm = if single { "tVREFCA_SHORT" } else { "tVREFCA_LONG" };
        self.ch[c].cbt_vref_wait = self.lim(c, nm, self.max_ps(c, nm));
        self.ch[c].cbt_vref_t = t;
        self.ch[c].cbt_vref_ca = Some(code);
    }

    // ------------------------------------------------------------------ write leveling
    pub(crate) fn wl_enter(&mut self, c: usize, t: i64) {
        self.ch[c].wl_en_t = t;
        self.ch[c].wl_lane_cap = [None; 2];
        self.ch[c].wl_dqs_t = NEVER;
    }

    pub(crate) fn wl_exit(&mut self, c: usize, _t: i64) {
        self.ch[c].wl_en_t = NEVER;
        self.ch[c].wl_lane_cap = [None; 2];
        self.ch[c].wl_dqs_t = NEVER;
    }

    /// DQS_t rising edge in write leveling: the CK_t level is returned on the byte's DQ.
    pub(crate) fn wl_dqs(&mut self, c: usize, t: i64, l: usize) {
        let en = self.ch[c].wl_en_t;
        let a = self.min_ps(c, "tWLDQSEN");
        self.need(c, Rule::tWLDQSEN, "tWLDQSEN", en, a, t, None, None, "DQS toggling after the write leveling MRW");
        let m = self.min_ps(c, "tWLMRD");
        self.need(c, Rule::tWLMRD, "tWLMRD", en, m, t, None, None, "first DQS_t rising edge after the write leveling MRW");
        let lr = self.ch[c].last_rise;
        let hold = self.min_ps(c, "tWLH");
        self.need(c, Rule::tWLH, "tWLH", lr, hold, t, None, None, "DQS_t rising edge after the CK_t rising edge (hold)");
        let ck = self.ch[c].settled.ck_t.level();
        self.ch[c].wl_lane_cap[l] = ck;
        self.ch[c].wl_dqs_t = t;
    }

    /// CK_t rising edge: tWLS (setup of the DQS_t edge before the CK_t edge).
    pub(crate) fn wl_ck_rise(&mut self, c: usize, t: i64) {
        let d = self.ch[c].wl_dqs_t;
        if d > NEVER / 2 {
            let setup = self.min_ps(c, "tWLS");
            self.need(c, Rule::tWLS, "tWLS", d, setup, t, None, None, "DQS_t rising edge before the CK_t rising edge (setup)");
            self.ch[c].wl_dqs_t = NEVER;
        }
    }

    // ------------------------------------------------------------------ DQS interval oscillator
    pub(crate) fn osc_finish(&mut self, c: usize, t: i64) {
        let Some(st) = self.ch[c].osc_start.take() else { return };
        let n = ((t - st).max(0) as u64 / self.cfg.opts.dqsosc_ps.max(1)).min(0xFFFF) as u16;
        self.ch[c].osc_count = Some(n);
        self.ch[c].osc_stop_t = t;
        self.ch[c].osc_run_clk = None;
    }

    // ------------------------------------------------------------------ ZQ calibration
    pub(crate) fn zq_start_cmd(&mut self, c: usize, t: i64) {
        if self.cfg.channels == 2 && (self.ch[0].mr.op(3) ^ self.ch[1].mr.op(3)) & 1 != 0 {
            self.v(c, Rule::zq_pucal, t, Some("MPC"), None, "ZQCal Start with different PU-CAL (MR3 OP0) on the two channels".into());
        }
        let busy = (0..self.cfg.channels).any(|i| self.ch[i].zq_busy_until > t);
        if busy {
            // an in-progress calibration is not interrupted, the new Start is ignored (§4.38.2 item 5)
            return;
        }
        let lim = self.lim(c, "tZQCAL", self.min_ps(c, "tZQCAL"));
        for i in 0..self.cfg.channels {
            self.ch[i].zq_busy_until = t + lim;
        }
        self.ch[c].zq_start = t;
        self.ch[c].zq_latched = false;
    }

    pub(crate) fn zq_latch_cmd(&mut self, c: usize, t: i64) {
        // a Latch captures the result of the most recent ZQCal Start of the die, whichever channel it was issued to (§4.38.2 notes 1, 6, 8)
        let st = (0..self.cfg.channels).map(|i| self.ch[i].zq_start).max().unwrap_or(NEVER);
        if st <= NEVER / 2 {
            self.v(c, Rule::state, t, Some("MPC"), None, "ZQCal Latch without a ZQCal Start".into());
        } else {
            let lim = self.min_ps(c, "tZQCAL");
            self.need(c, Rule::tZQCAL, "tZQCAL", st, lim, t, Some(K::Mpc), None, "ZQCal Latch after ZQCal Start");
        }
        let busy_dq = !self.ch[c].rd_q.is_empty() || !self.ch[c].wr_q.is_empty();
        if busy_dq {
            self.v(c, Rule::state, t, Some("MPC"), None, "ZQCal Latch while the DQ bus is in use (§4.38)".into());
        }
        let lim = self.lim(c, "tZQLAT", self.min_ps(c, "tZQLAT"));
        self.gate(c, Rule::tZQLAT, t + lim, ONLY_DES, "command during tZQLAT (the CA bus must stay deselected)");
        self.ch[c].zq_latched = true;
    }
}
