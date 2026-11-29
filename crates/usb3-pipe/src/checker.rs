// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE USB-mode protocol checker: watches the MAC and PHY signals of one lane every PCLK (and, for the latency rules, the line items on both sides) and reports
//! violations of [`PipeRule`]. MAC-side rules (U3-PIPE-1..6) check the MAC under test; PHY-side rules (7, 8) check the PHY.

use crate::pipe::*;
use crate::rules::PipeRule;
use periph::Violation;
use usb3::checker::LineItem;

pub struct PipeChecker {
    pub v: Vec<Violation<PipeRule>>,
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
            max_wait: 1000,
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
        self.prev = Some(*m);
        self.prev_rx_idle = p.rx_elec_idle;
        let _ = self.last_term;
    }
}
