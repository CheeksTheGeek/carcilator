// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 low power states CL1 and CL2 (USB4 4.2.1.6.2.2 entry, 4.2.1.6.5.4 exit).
//!
//! Each Port initiates the entry of its own transmitters (126 CL_OFF Ordered Sets with Index 0t and the CLx State field, then every transmitter off within tTxOff)
//! and turns its receivers off when it sees CL_OFF with Index 0t on Lane 0; a Port that has done both is in CL1 (or CL2, when both CL_OFF carried 2t).
//! Exit: LFPS on Lane 0 until LFPS was received and 16 cycles were sent after that, then Training from TS1 with the TxFFE Preset of before and no TxFFE
//! negotiation (the flow of a Link Recovery restart). CL0s (TX / RX) alone, the Re-timer index of CL_OFF (Index above 0t), and exit timers beyond the
//! handshake are not modelled (README 11).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C4St {
    None,
    /// Entry in progress / one direction only (CL0s TX or RX in the specification's terms).
    Entering { tx_kind: u8, rx_kind: u8, tx_sent: bool, rx_off: bool },
    /// CL1 / CL2 (`kind` 1 / 2): both directions off since `since`.
    Low { kind: u8, since: u64 },
    /// Exit: LFPS handshake and training running.
    Exiting,
}

impl Port {
    pub(super) fn clx4_possible(&self) -> bool {
        self.gn == Gen::G4 && self.phase == Phase::Lanes && self.rec.is_none()
    }

    /// Called every step before the lanes run.
    pub(super) fn clx4_tick(&mut self, rx: &Pins) {
        if !self.clx4_possible() {
            return;
        }
        let now = self.t_now;
        match self.c4 {
            C4St::None => {
                let Some(delay) = self.cfg.clx_delay else { return };
                if self.lane[0].st != AdapterState::Cl0 || self.lane.iter().take(self.n_lanes()).any(|l| l.st != AdapterState::Cl0) {
                    return;
                }
                if now < self.lane[0].t_enter + delay {
                    return;
                }
                let kind = if !self.objects(2) {
                    2
                } else if !self.objects(1) {
                    1
                } else {
                    return;
                };
                self.clx4_send_cl_off(kind);
            }
            C4St::Entering { tx_kind, rx_kind, tx_sent, rx_off } => {
                // the CL_OFF run is on the wire when every transmit queue has drained: the transmitters go off
                if !self.c4_tx_done && (0..self.n_lanes()).all(|l| self.lane[l].tx4.q.is_empty()) && tx_sent {
                    self.c4_tx_done = true;
                    for l in 0..self.lane.len() {
                        self.lane[l].tx_on = false;
                    }
                    self.ssc = false;
                }
                // a Port that sees the partner's CL_OFF (rx_off) while it has none to send itself initiates its own entry
                if rx_off && !tx_sent && self.cfg.clx_delay.is_some() {
                    let kind = if !self.objects(2) {
                        2
                    } else if !self.objects(1) {
                        1
                    } else {
                        0
                    };
                    if kind != 0 {
                        self.clx4_send_cl_off(kind);
                    }
                }
                if self.c4_tx_done && rx_off {
                    let kind = if tx_kind == 2 && rx_kind == 2 { 2 } else { 1 };
                    self.c4 = C4St::Low { kind, since: now };
                    self.c4_entries += 1;
                    self.log.push((now, format!("gen4 CL{kind} entered")));
                    self.events.push_back(LlEvent::AdapterState { lane: 0, state: AdapterState::Cl1 });
                }
            }
            C4St::Low { since, .. } => {
                let lfps = rx.lane[0].kind == Kind::Lfps;
                let own = matches!(self.cfg.clx_exit_delay, Some(d) if now >= since + d);
                if lfps || own {
                    self.clx4_exit(lfps);
                }
            }
            C4St::Exiting => {}
        }
    }

    fn clx4_send_cl_off(&mut self, kind: u8) {
        let n = self.n_lanes();
        let count = if self.cfg.fault == fault::CLX4_FEW_OFF { 125 } else { 126 };
        for l in 0..n {
            self.lane[l].tx4.os_sets(gen4::Ctl::ClOff(kind, 0), count);
        }
        if self.cfg.fault == fault::CLX4_TXOFF_LATE {
            // three more valid RS-FEC blocks (3 x 63 Sets per lane, 207 ns) before the transmitters go off
            for _ in 0..3 {
                self.refill4(0);
            }
        }
        let (rx_kind, rx_off) = match self.c4 {
            C4St::Entering { rx_kind, rx_off, .. } => (rx_kind, rx_off),
            _ => (0, false),
        };
        self.c4 = C4St::Entering { tx_kind: kind, rx_kind, tx_sent: true, rx_off };
        self.c4_tx_done = false;
        self.log.push((self.t_now, format!("gen4 CL{kind} entry: CL_OFF sent")));
    }

    /// The receiver saw CL_OFF with Index 0t on Lane 0.
    pub(super) fn clx4_rx_cl_off(&mut self, state: u8) {
        if !self.clx4_possible() {
            return;
        }
        for l in 0..self.lane.len() {
            self.lane[l].rx_on = false;
        }
        self.c4 = match self.c4 {
            C4St::None => C4St::Entering { tx_kind: 0, rx_kind: state, tx_sent: false, rx_off: true },
            C4St::Entering { tx_kind, tx_sent, .. } => C4St::Entering { tx_kind, rx_kind: state, tx_sent, rx_off: true },
            x => x,
        };
    }

    fn clx4_exit(&mut self, by_lfps: bool) {
        let now = self.t_now;
        self.log.push((now, format!("gen4 CLx exit ({})", if by_lfps { "LFPS" } else { "internal" })));
        let n = self.lane.len();
        for l in 0..n {
            self.lane[l] = LaneAd::new(l);
        }
        self.g4_flow = [G4Flow { start_seen: true, req_sent: true, done_seen: true, complete: true, tx_req_seen: true, tx_done_sent: true }; 3];
        self.g4_lfps = 0;
        self.g4_lfps_t = 0;
        self.g4_rx_lfps_end = None;
        self.g4_rx_on_at = None;
        self.ssc = false;
        self.ssc_t = 0;
        self.ssc_on_t = 0;
        self.pending_shares = [None, None, None];
        self.c4 = C4St::Exiting;
        self.rec_restarted = true; // no TxFFE negotiation (4.2.1.6.5.4 step 3)
        self.start_lanes();
    }

    /// CL0 again after an exit.
    pub(super) fn clx4_done(&mut self) {
        if self.c4 == C4St::Exiting {
            self.c4 = C4St::None;
            self.c4_exits += 1;
            self.rec_restarted = false;
            self.log.push((self.t_now, "gen4 CLx exit complete".into()));
        }
    }
}
