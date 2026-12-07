// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE USB-mode protocol checker: watches the MAC and PHY signals of one lane every PCLK (and, for the latency rules, the line items on both sides) and reports
//! violations of [`PipeRule`]. MAC-side rules (U3-PIPE-1..6) check the MAC under test; PHY-side rules (7, 8) check the PHY.

use crate::pipe::*;
use crate::rules::PipeRule;
use periph::Violation;
use usb3::checker::LineItem;

pub struct PipeChecker {
    pub v: Vec<Violation<PipeRule>>,
    /// The MAC associates BH0 and BH1 (7.3.13, Gen 2x2): an uncorrectable header on one lane is no reason for Recovery by itself, so a pin-level checker of one lane cannot require it (the line
    /// checker's `U3-W6` judges the pair); a corrected header still must not cause Recovery.
    pub bh_assoc: bool,
    cyc: u64,
    prev: Option<MacSigs>,
    pd: u8,
    pending_pd: bool,
    detect_open: bool,
    detect_seen_status: bool,
    in_reset: bool,
    prev_rx_idle: bool,
    lfps_line_start: Option<u64>,
    lfps_reflected: bool,
    req_start: Option<u64>,
    tx_lfps_seen: bool,
    detect_start: Option<u64>,
    last_term: bool,
    pub max_wait: u64,
    // 10 GT/s block mode: the transmitted and the received byte stream
    rate_open: bool,
    tx_blk: Blk,
    rx_blk: Blk,
    /// Consecutive delivered symbols that are the complement of the symbols sent (`PhySigs::rx_inverted`).
    inv_run: u32,
    /// The last block the MAC transmitted was a data block.
    tx_last_data: bool,
    /// A block header error was received: (it was uncorrectable, transmitted bytes since, a TS1 ordered set started since).
    bh: Option<(bool, u32, bool)>,
}

/// Symbols the MAC has to correct a swapped pair in (defined here: two Gen 1 TSEQ ordered sets, four Gen 2 blocks; the tests of USB3 6.4.2 need one TSEQ / one SYNC).
pub const POLARITY_SYMBOLS: u32 = 64;

/// Transmitted bytes in which the MAC reacts to a block header error (defined here, `U3-PIPE-13`).
pub const HEADER_ERROR_BYTES: u32 = 1024;
/// A power state change this many transmitted bytes after an uncorrectable header (or later) without Recovery is a violation (defined here, see the rule).
pub const HEADER_MOOT_BYTES: u32 = 64;

/// Block framing of one byte stream (16-byte blocks, SKP ordered set until three bytes after SKPEND).
#[derive(Default, Clone, Copy)]
struct Blk {
    pos: usize,
    ctl: bool,
    skp: bool,
    skp_end: Option<usize>,
}

impl Blk {
    /// One byte; returns `Err(text)` for a framing violation.
    fn byte(&mut self, start: bool, header: u8, d: u8) -> Result<(), String> {
        if start {
            if self.pos != 0 {
                return Err(format!("TxStartBlock / RxStartBlock after {} bytes of a block", self.pos));
            }
            if header & 15 != 0b0011 && header & 15 != 0b1100 {
                return Err(format!("sync header {:04b}", header & 15));
            }
            self.ctl = header & 15 == 0b1100;
            self.skp = self.ctl && d == 0xcc;
            self.skp_end = None;
        } else if self.pos == 0 {
            return Err("byte outside a block (no start of block)".into());
        }
        self.pos += 1;
        let done = if self.skp {
            match self.skp_end {
                None => {
                    if d == 0x33 {
                        self.skp_end = Some(self.pos + 3);
                    }
                    false
                }
                Some(e) => self.pos >= e,
            }
        } else {
            self.pos == 16
        };
        if done {
            self.pos = 0;
        }
        Ok(())
    }
}

impl PipeChecker {
    /// A checker for a MAC that associates BH0 and BH1 (`bh_assoc`, README 7.44) or not.
    pub fn with_bh_assoc(assoc: bool) -> Self {
        PipeChecker { bh_assoc: assoc, ..Default::default() }
    }
}

impl Default for PipeChecker {
    fn default() -> Self {
        PipeChecker {
            v: Vec::new(),
            cyc: 0,
            prev: None,
            pd: pd::P2,
            pending_pd: false,
            detect_open: false,
            detect_seen_status: false,
            in_reset: true,
            prev_rx_idle: true,
            lfps_line_start: None,
            lfps_reflected: false,
            req_start: None,
            tx_lfps_seen: false,
            detect_start: None,
            last_term: false,
            bh_assoc: false,
            max_wait: 1000,
            rate_open: false,
            tx_blk: Blk::default(),
            rx_blk: Blk::default(),
            inv_run: 0,
            tx_last_data: false,
            bh: None,
        }
    }
}

impl PipeChecker {
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    fn flag(&mut self, r: PipeRule, msg: String) {
        self.v.push(Violation { rule: r, t: self.cyc * 2000, msg });
    }

    /// One PCLK. `line_in` / `line_out` are the PHY's line receive and transmit items; `far_term` its detect input.
    pub fn cycle(&mut self, m: &MacSigs, p: &PhySigs, line_in: LineItem, line_out: LineItem, far_term: bool) {
        self.cyc += 1;
        self.last_term = far_term;
        let prev = self.prev.unwrap_or(*m);
        // ---- reset ----
        if !m.reset_n {
            if m.power_down != pd::P2 || !m.tx_elec_idle || m.tx_detect_rx {
                self.flag(PipeRule::ResetState, format!("in reset: PowerDown {} TxElecIdle {} TxDetectRx {}", m.power_down, m.tx_elec_idle, m.tx_detect_rx));
            }
            self.in_reset = true;
            self.pd = m.power_down & 3;
            self.pending_pd = false;
            self.detect_open = false;
            self.prev = Some(*m);
            self.prev_rx_idle = p.rx_elec_idle;
            return;
        }
        if self.in_reset {
            // operation starts after the PHY's PhyStatus for the Reset# deassertion
            if p.phy_status || !prev.reset_n {
                // still in the reset handshake
            } else {
                self.in_reset = false;
            }
            let moved = m.power_down != prev.power_down || m.tx_detect_rx != prev.tx_detect_rx || !m.tx_elec_idle;
            if moved && self.in_reset && prev.reset_n {
                self.flag(PipeRule::ResetState, "operation before PhyStatus of the Reset# deassertion".into());
                self.in_reset = false;
            }
            self.prev = Some(*m);
            self.prev_rx_idle = p.rx_elec_idle;
            return;
        }
        // ---- PowerDown ----
        if m.power_down != prev.power_down {
            let (a, b) = (prev.power_down, m.power_down);
            let legal = matches!((a, b), (0, 1) | (0, 2) | (0, 3) | (1, 0) | (1, 2) | (2, 0) | (2, 3) | (3, 0) | (3, 2));
            if !legal {
                self.flag(PipeRule::PowerMove, format!("PowerDown {a} -> {b}"));
            }
            if self.pending_pd || self.detect_open {
                self.flag(PipeRule::PowerWait, "PowerDown changed before PhyStatus of the previous request".into());
            }
            if (a <= 1) && !m.tx_elec_idle && !prev.tx_elec_idle {
                self.flag(PipeRule::IdleOnMove, format!("PowerDown {a} -> {b} with TxElecIdle deasserted"));
            }
            if b == pd::P0 && a == pd::P1 && !m.tx_elec_idle {
                self.flag(PipeRule::IdleOnMove, "P1 -> P0 with TxElecIdle deasserted".into());
            }
            if b == pd::P2 && !p.rx_elec_idle && a != pd::P3 {
                self.flag(PipeRule::IdleOnMove, "P2 entered while the receiver is not idle".into());
            }
            self.pending_pd = true;
        }
        if self.pending_pd && p.phy_status {
            self.pending_pd = false;
            self.pd = m.power_down & 3;
        }
        // ---- low power: no transmit ----
        if (m.power_down == pd::P2 || m.power_down == pd::P3) && !self.pending_pd && !m.tx_elec_idle {
            self.flag(PipeRule::NoDataLowPower, format!("TxElecIdle deasserted in P{}", m.power_down));
        }
        // ---- receiver detect ----
        let detect_now = m.tx_detect_rx && m.tx_elec_idle && (m.power_down == pd::P2 || m.power_down == pd::P3) && !self.pending_pd;
        let rising = m.tx_detect_rx && !prev.tx_detect_rx;
        if rising {
            if m.power_down <= 1 && m.tx_elec_idle {
                // LFPS request in P0 (TxElecIdle with TxDetectRx): allowed
                if m.power_down == pd::P1 {
                    self.flag(PipeRule::DetectHandshake, "TxDetectRx asserted in P1 (receiver detect only in P2 / P3)".into());
                }
                self.req_start = Some(self.cyc);
                self.tx_lfps_seen = false;
            } else if detect_now {
                if self.detect_open {
                    self.flag(PipeRule::DetectHandshake, "second detect request before the first completed".into());
                }
                self.detect_open = true;
                self.detect_seen_status = false;
                self.detect_start = Some(self.cyc);
            }
        }
        if !m.tx_detect_rx && prev.tx_detect_rx && self.detect_open && !self.detect_seen_status {
            self.flag(PipeRule::DetectHandshake, "TxDetectRx dropped before PhyStatus".into());
            self.detect_open = false;
        }
        if self.detect_open {
            if p.phy_status {
                self.detect_seen_status = true;
                let want = if far_term { rxs::DETECTED } else { rxs::OK };
                if p.rx_status != want {
                    self.flag(PipeRule::DetectResult, format!("RxStatus {:03b} for a far end that is {}", p.rx_status, if far_term { "terminated" } else { "not terminated" }));
                }
                if m.power_down == pd::P2 {
                    self.detect_open = false;
                }
            }
            if let Some(s) = self.detect_start {
                if self.cyc - s > self.max_wait && !self.detect_seen_status {
                    self.detect_start = None;
                    self.flag(PipeRule::DetectResult, "no PhyStatus for a receiver detect".into());
                }
            }
        }
        if !m.tx_detect_rx {
            self.detect_open = false;
            self.detect_start = None;
        }
        // ---- LFPS latency ----
        // RX: LFPS on the line must show on RxElecIdle within 60 cycles (120 ns; 10 us = 5000 cycles in P3)
        let lim = if m.power_down == pd::P3 { 5000 } else { 60 };
        match line_in {
            LineItem::Lfps => {
                if self.lfps_line_start.is_none() {
                    self.lfps_line_start = Some(self.cyc);
                    self.lfps_reflected = false;
                }
                if !p.rx_elec_idle {
                    self.lfps_reflected = true;
                }
                if let Some(s) = self.lfps_line_start {
                    if !self.lfps_reflected && self.cyc - s > lim {
                        self.lfps_reflected = true;
                        self.flag(PipeRule::LfpsLatency, format!("RxElecIdle still asserted {} cycles after LFPS on the line", self.cyc - s));
                    }
                }
            }
            _ => self.lfps_line_start = None,
        }
        // TX: LFPS requested in P0 (TxElecIdle + TxDetectRx) or P1 (TxElecIdle low) must appear on the line within 50 cycles (100 ns)
        let lfps_req = (m.power_down == pd::P0 && m.tx_elec_idle && m.tx_detect_rx && !self.pending_pd) || (m.power_down == pd::P1 && !m.tx_elec_idle && !self.pending_pd);
        if lfps_req {
            let s = *self.req_start.get_or_insert(self.cyc);
            if line_out == LineItem::Lfps {
                self.tx_lfps_seen = true;
            }
            if !self.tx_lfps_seen && self.cyc - s > 50 {
                self.tx_lfps_seen = true;
                self.flag(PipeRule::LfpsLatency, format!("no LFPS on the line {} cycles after the request", self.cyc - s));
            }
        } else {
            self.req_start = None;
        }
        // an LFPS request while a detect is open
        if lfps_req && self.detect_open {
            self.flag(PipeRule::DetectHandshake, "LFPS requested before the receiver detect completed".into());
        }
        // ---- 10 GT/s block mode ----
        if m.rate != prev.rate {
            if !((m.power_down == pd::P0 || m.power_down == pd::P2) && m.tx_elec_idle) {
                self.flag(PipeRule::RateChange, format!("Rate {} -> {} with PowerDown {} TxElecIdle {}", prev.rate, m.rate, m.power_down, m.tx_elec_idle));
            }
            self.rate_open = true;
            self.tx_blk = Blk::default();
            self.rx_blk = Blk::default();
        }
        if self.rate_open {
            if p.phy_status {
                self.rate_open = false;
            } else if !m.tx_elec_idle {
                self.flag(PipeRule::RateChange, "data sent at the new rate before the PhyStatus of the rate change".into());
                self.rate_open = false;
            }
        }
        if m.rate == 1 && !self.rate_open {
            if m.power_down == pd::P0 && !m.tx_elec_idle && !m.tx_detect_rx && !self.pending_pd && !m.tx_ones_zeros {
                if m.tx_data_valid {
                    if let Err(e) = self.tx_blk.byte(m.tx_start_block, m.tx_sync_header, m.tx_data) {
                        self.flag(PipeRule::BlockStart, e);
                        self.tx_blk = Blk::default();
                    }
                }
            } else {
                self.tx_blk = Blk::default();
            }
            if p.rx_valid {
                if !p.rx_data_valid {
                    self.flag(PipeRule::RxBlock, "RxValid without RxDataValid at 10 GT/s".into());
                } else if let Err(e) = self.rx_blk.byte(p.rx_start_block, if p.rx_hdr_injected { 0b0011 } else if p.rx_inverted { !p.rx_sync_header & 15 } else { p.rx_sync_header }, if p.rx_inverted { !p.rx_data } else { p.rx_data }) {
                    self.flag(PipeRule::RxBlock, e);
                    self.rx_blk = Blk::default();
                }
            } else {
                self.rx_blk = Blk::default();
            }
        }
        // ---- block header errors (USB3 7.3.12, PIPE 8.15) ----
        if m.rate == 1 && !self.rate_open {
            let tx_on = m.power_down == pd::P0 && !m.tx_elec_idle && !m.tx_detect_rx && m.tx_data_valid;
            if tx_on && m.tx_start_block {
                let ctl = m.tx_sync_header & 15 == 0b1100;
                if ctl && m.tx_data == 0x1e {
                    if let Some((bad, _, seen)) = self.bh.as_mut() {
                        if !*bad && !*seen {
                            let msg = "Recovery (a TS1 ordered set) after a header error that is one bit away from a valid header";
                            self.flag(PipeRule::HeaderError, msg.into());
                        }
                        if let Some(b) = self.bh.as_mut() {
                            b.2 = true;
                        }
                    }
                }
                self.tx_last_data = !ctl;
            }
            if m.power_down != pd::P0 || m.tx_detect_rx {
                // The link left the data stream. A MAC that read an uncorrectable header as an error went to Recovery at once (7.3.12); one that carried on and entered a low power state
                // 64 or more bytes later ignored it. Within 64 bytes the header may have belonged to the LPMA / LAU of the entry itself (7.2.4.2.1: a corrupted LPMA does not start
                // Recovery, the port stays in U0 until PM_ENTRY_TIMER), so the error is moot there (defined here).
                if let Some((true, n, false)) = self.bh {
                    if n >= HEADER_MOOT_BYTES && !self.bh_assoc {
                        self.flag(PipeRule::HeaderError, format!("the link left P0 {n} transmitted bytes after an uncorrectable block header without a Recovery (TS1 ordered set)"));
                    }
                }
                self.bh = None;
            }
            if tx_on {
                if let Some((bad, n, seen)) = self.bh.as_mut() {
                    *n += 1;
                    if *n == HEADER_ERROR_BYTES {
                        let (bad, seen) = (*bad, *seen);
                        if bad && !seen && !self.bh_assoc {
                            self.flag(PipeRule::HeaderError, format!("no Recovery (TS1 ordered set) within {HEADER_ERROR_BYTES} transmitted bytes of an uncorrectable block header"));
                        }
                        self.bh = None;
                    }
                }
            }
            if p.rx_valid && p.rx_start_block && self.tx_last_data && self.bh.is_none() {
                let h = if p.rx_inverted { !p.rx_sync_header & 15 } else { p.rx_sync_header & 15 };
                let (d1, d2) = ((h ^ 0b0011).count_ones(), (h ^ 0b1100).count_ones());
                if d1 != 0 && d2 != 0 {
                    self.bh = Some((d1 > 1 && d2 > 1, 0, false));
                }
            }
        } else {
            self.bh = None;
        }
        // ---- polarity (PIPE 8.17, USB3 6.4.2): an inverted stream must be corrected by RxPolarity within POLARITY_SYMBOLS delivered symbols ----
        if p.rx_valid && p.rx_inverted {
            self.inv_run += 1;
            if self.inv_run == POLARITY_SYMBOLS + 1 {
                self.flag(PipeRule::Polarity, format!("{POLARITY_SYMBOLS} delivered symbols are inverted (RxPolarity {})", u8::from(m.rx_polarity)));
            }
        } else if p.rx_valid || p.rx_elec_idle {
            self.inv_run = 0;
        }
        self.prev = Some(*m);
        self.prev_rx_idle = p.rx_elec_idle;
        let _ = self.last_term;
    }
}
