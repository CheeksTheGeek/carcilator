// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LTTPR rule checker (rules `DP-R1` .. `DP-R10`, DP2 3.6): it watches the AUX transactions that address the LTTPR DPCD field (F0000h..F02FFh) and the DPRX's
//! TRAINING_PATTERN_SET, and judges the DPTX's recognition, the mode change and the per-hop link training order, and the repeater's replies.

use crate::aux::{Rep, Req};
use crate::lttpr::{CAP, END, count_of, rep_reg};
use crate::mutation::limu;
use crate::rules::Rule;

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;

#[derive(Default)]
pub struct LttprChk {
    pub viol: Vec<(Rule, String)>,
    recognised: bool,
    /// PHY_REPEATER_CNT as read (80h .. 01h, FFh), and the repeater count it announces.
    cnt: Option<u8>,
    mode: u8,
    /// Repeater field registers read so far (rd interval and transmitter capability, per repeater).
    caps_read: [[bool; 2]; 8],
    rd_interval: [u8; 8],
    /// Training state per repeater: the pattern register is non-zero, the status reads showed everything achieved, the pattern was cleared after that.
    active: [bool; 8],
    done: [bool; 8],
    cleared: [bool; 8],
    /// The hop trained last (the repeater index, 0 = none yet) and the end of the last equalization pattern write per repeater.
    cur: usize,
    lanes_hint: usize,
    coding: u8,
    eq_t: [Option<u64>; 8],
    eq_started: [bool; 8],
    pub hops_trained: u64,
}

impl LttprChk {
    pub fn new() -> LttprChk {
        LttprChk { mode: 0x55, ..Default::default() }
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        self.viol.push((r, m.into()));
    }

    /// The link went away (HPD low for longer than 2 ms): the LTTPRs reset to Transparent mode (3.6.7).
    pub fn reset(&mut self) {
        let hops = self.hops_trained;
        *self = LttprChk::new();
        self.hops_trained = hops;
    }

    /// The repeaters are in Non-transparent mode and were recognised: the PHY_REPEATERx registers are valid.
    pub fn nontransparent(&self) -> bool {
        self.mode == 0xaa && self.recognised
    }

    /// The number of repeaters PHY_REPEATER_CNT announced (None: not read or reserved).
    pub fn count(&self) -> Option<usize> {
        self.n()
    }

    fn n(&self) -> Option<usize> {
        self.cnt.and_then(count_of)
    }

    /// One native AUX transaction with its reply: request start `t_req`, reply end `t_end` (ps); `nlanes` the lane count last written, `coding` the channel coding select.
    pub fn txn(&mut self, req: &Req, rep: &Rep, t_req: u64, t_end: u64, nlanes: usize, coding: u8) {
        if !req.is_native() {
            return;
        }
        self.lanes_hint = nlanes;
        self.coding = coding;
        let (a, n) = (req.addr, req.count() as u32);
        let in_field = a < END && a + n > CAP;
        if req.is_write()
            && a <= 0x102
            && rep.native == 0
            && let Some(&b) = req.data.get((0x102 - a) as usize)
        {
            self.dprx_pattern(b);
        }
        if !in_field {
            return;
        }
        let nonzero_use = a + n > rep_reg(1, 0);
        if nonzero_use {
            if self.mode != 0xAA {
                self.v(Rule::LttprTransparent, format!("access to {a:05x} while the LTTPRs are in Transparent mode (the replies are invalid)"));
            } else if !self.recognised {
                self.v(Rule::LttprRecognition, format!("{a:05x} accessed before the LTTPR capability read"));
            }
        }
        if req.is_read() && rep.native == 0 {
            self.read(a, &rep.data);
            if self.mode == 0xAA {
                self.read_rep(a, &rep.data, t_req);
            }
        } else if req.is_write() {
            if self.mode == 0xAA && a >= rep_reg(1, 0) && rep.native != 0 {
                self.v(Rule::LttprAck, format!("write to {a:05x} answered with {:?}", rep));
            }
            if rep.native == 0 || a == CAP + 3 {
                self.write(a, &req.data, t_end, coding);
            }
        }
    }

    /// A read of the LTTPR field: the capability and ID bytes are checked, the mode is learnt.
    fn read(&mut self, a: u32, d: &[u8]) {
        if a == CAP && d.len() == 5 {
            self.recognised = true;
        }
        for (i, &b) in d.iter().enumerate() {
            let x = a + i as u32;
            if x < CAP {
                continue;
            }
            let ok = match x - CAP {
                0 => matches!(b, 0x14 | 0x20),
                1 => matches!(b, 0x06 | 0x0a | 0x14 | 0x1e),
                2 => count_of(b).is_some() || b == 0xff,
                3 => matches!(b, 0x55 | 0xaa),
                4 => matches!(b, 1 | 2 | 4),
                8..=15 => b == 0,
                _ => true,
            };
            if (CAP..CAP + 16).contains(&x) && !ok {
                self.v(Rule::LttprCapValues, format!("F000{:x}h reads {b:02x}", x - CAP));
            }
            if x == CAP + 2 {
                self.cnt = Some(b);
            }
            if x == CAP + 3 && matches!(b, 0x55 | 0xaa) {
                self.mode = b;
            }
        }
    }

    /// Reads of the repeater fields (Non-transparent mode): the capabilities and the status.
    fn read_rep(&mut self, a: u32, d: &[u8], t_req: u64) {
        for (i, &b) in d.iter().enumerate() {
            let x = a + i as u32;
            if x < rep_reg(1, 0) || x >= END {
                continue;
            }
            let rel = x - rep_reg(1, 0);
            let (rx, off) = ((rel / 0x50) as usize, rel % 0x50);
            if rx >= 8 {
                continue;
            }
            match off {
                // the 8b/10b read interval is at +10h, the 128b/132b one at +12h (a 128b/132b link reads only that one and needs no transmitter capability)
                0x10 if self.coding != 2 => {
                    self.caps_read[rx][0] = true;
                    self.rd_interval[rx] = b & 0x7f;
                }
                0x12 if self.coding == 2 => {
                    self.caps_read[rx][0] = true;
                    self.caps_read[rx][1] = true;
                    self.rd_interval[rx] = b & 0x7f;
                }
                0x11 => self.caps_read[rx][1] = true,
                0x20 if self.active[rx] && self.eq_t[rx].is_some() => {
                    // the status of the link into repeater rx + 1, read after the equalization pattern was written
                    let t = self.eq_t[rx].unwrap_or(0);
                    let need = if self.rd_interval[rx] == 0 { limu("R_rd_zero", 400 * US) } else { u64::from(self.rd_interval[rx]) * limu("R_rd_unit", 4 * MS) };
                    if t_req < t + need {
                        self.v(Rule::LttprRdInterval, format!("status of LTTPR{} read {} us after the equalization pattern (TRAINING_AUX_RD_INTERVAL {} -> {} us)", rx + 1, (t_req.saturating_sub(t)) / US, self.rd_interval[rx], need / US));
                    }
                }
                _ => {}
            }
        }
        // the achieved state of repeater rx + 1: LANE0_1_STATUS, LANE2_3_STATUS and LANE_ALIGN_STATUS_UPDATED of one read
        let rel0 = a.wrapping_sub(rep_reg(1, 0));
        if a >= rep_reg(1, 0) && rel0 % 0x50 == 0x20 && d.len() >= 3 {
            let rx = (rel0 / 0x50) as usize;
            if rx < 8 {
                let lanes = self.lanes_hint.clamp(1, 4);
                // a missing byte is "not achieved"
                let ok = (0..lanes).all(|l| d.get(l / 2).is_some_and(|b| (b >> (4 * (l % 2))) & 7 == 7)) && d.get(2).is_some_and(|b| b & 1 != 0);
                if ok {
                    self.done[rx] = true;
                }
            }
        }
    }

    fn write(&mut self, a: u32, d: &[u8], t_end: u64, coding: u8) {
        if a <= CAP + 3 && a + d.len() as u32 > CAP + 3 {
            let b = d[(CAP + 3 - a) as usize];
            if !matches!(b, 0x55 | 0xaa) {
                self.v(Rule::LttprMode, format!("PHY_REPEATER_MODE written with {b:02x}"));
            } else {
                if !self.recognised {
                    self.v(Rule::LttprRecognition, "PHY_REPEATER_MODE written before the LTTPR capability read");
                }
                if b == 0xaa && self.n().is_none() {
                    self.v(Rule::LttprMode, format!("Non-transparent mode with PHY_REPEATER_CNT {:02x?}", self.cnt));
                }
                if b == 0x55 && coding == 2 {
                    self.v(Rule::LttprMode, "Transparent mode with 128b/132b channel coding");
                }
                if b == 0x55 && self.mode == 0xaa {
                    self.hops_reset();
                }
                self.mode = b;
            }
        }
        if self.mode != 0xaa || a < rep_reg(1, 0) || a >= END {
            return;
        }
        let rel = a - rep_reg(1, 0);
        let (rx, off) = ((rel / 0x50) as usize, rel % 0x50);
        if rx < 8 && off == 0 && !d.is_empty() {
            self.rep_pattern(rx, d[0], t_end);
        }
    }

    fn hops_reset(&mut self) {
        self.active = [false; 8];
        self.done = [false; 8];
        self.cleared = [false; 8];
        self.eq_t = [None; 8];
        self.eq_started = [false; 8];
        self.cur = 0;
    }

    /// TRAINING_PATTERN_SET_PHY_REPEATER(rx + 1) written.
    fn rep_pattern(&mut self, rx: usize, b: u8, t_end: u64) {
        let p = b & 0xf;
        let n = self.n().unwrap_or(0);
        if p == 0 {
            if self.active[rx] {
                self.cleared[rx] = true;
                if self.done[rx] {
                    self.hops_trained += 1;
                }
            }
            self.active[rx] = false;
            return;
        }
        let x = rx + 1;
        if !self.active[rx] && self.cur != x {
            // a new hop: the first one is the repeater nearest the DPTX, the next ones follow in order once the previous one is done and cleared
            let first = n != 0 && x == n;
            let next = self.cur == x + 1 && self.done[self.cur - 1] && self.cleared[self.cur - 1];
            if first {
                self.hops_reset();
            } else if !next {
                self.v(Rule::LttprHopOrder, format!("training of LTTPR{x} started (the previous link LTTPR{} not complete, {n} repeaters)", self.cur));
            }
            if !(self.caps_read[rx][0] && self.caps_read[rx][1]) {
                self.v(Rule::LttprCapsFirst, format!("LTTPR{x} trained without reading its TRAINING_AUX_RD_INTERVAL / TRANSMITTER_CAPABILITY"));
            }
            self.cur = x;
            self.eq_started[rx] = false;
        }
        self.active[rx] = true;
        // TPS1 for clock recovery, TPS4 for the equalization of an LTTPR link (the 8b/10b patterns; the 128b/132b flow is not checked here)
        // (the SCRAMBLING_DISABLE bit of the pattern is judged by DP-L12 on every link)
        if p == 1 {
            self.eq_t[rx] = None;
        } else {
            if self.coding != 2 && p != 7 {
                self.v(Rule::LttprPatterns, format!("equalization of LTTPR{x} with pattern {b:02x} (TPS4 = 07h expected)"));
            }
            if !self.eq_started[rx] {
                self.eq_started[rx] = true;
            }
            self.eq_t[rx] = Some(t_end);
        }
    }

    /// The DPRX's TRAINING_PATTERN_SET written with a pattern: every repeater link must be complete.
    fn dprx_pattern(&mut self, b: u8) {
        if b & 0xf == 0 || self.mode != 0xaa {
            return;
        }
        if let Some(n) = self.n()
            && !(1..=n).all(|x| self.done[x - 1] && self.cleared[x - 1])
        {
            self.v(Rule::LttprDprxWait, format!("DPRX TRAINING_PATTERN_SET {b:02x} before every LTTPR link was trained (done {:?})", &self.done[..n]));
        }
    }
}
