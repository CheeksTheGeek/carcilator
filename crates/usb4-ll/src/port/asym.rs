// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 asymmetric Link transitions (USB4 4.2.2.5, 4.2.2.6, ECN "Updating Sideband Register 12 on Asymmetric Transitions"): Symmetric to 3 transmitters + 1 receiver or
//! 1 transmitter + 3 receivers and back.
//!
//! Two roles: the **initiator** (the Port whose Connection Manager set `start_asym_flow`) switches one of its transmitters to a receiver: UNBOND block, then data on the
//! remaining transmitters only, CL_OFF on the switching lane, LT_SwitchRx2Tx, LT_SwitchAck, LFPS detection on the new receiver, then the CL0s exit responder flow of that one
//! receiver (CL0s_EXIT Ordered Sets 00t, 01t, 02t, 10t on its transmitters), and all receivers are used once the De-skew Block is received. The **responder** is the partner: after
//! the UNBOND Ordered Set it takes data from one receiver less, shuts the receiver that sees CL_OFF, switches it to a transmitter on LT_SwitchRx2Tx (LT_SwitchAck after tSwitchAck,
//! LFPS on the new transmitter tActivateNewTx later) and then runs the CL0s exit initiator flow on that one transmitter, ending with the De-skew Block on all transmitters.
//! Lane index of the lane that changes direction: `k` transmitter of the initiator (1 for Symmetric to 3 receivers, 2 for 3 transmitters to Symmetric); it becomes receiver `3 - k`.

use super::*;
use crate::sb::Map14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsymSt {
    None,
    /// Initiator: the UNBOND block is the next block.
    IUnbond,
    /// Initiator: CL_OFF on the switching lane is queued; the lane goes off when it drained.
    IClOff,
    /// Initiator: LT_SwitchRx2Tx sent, waiting for LT_SwitchAck.
    IWaitAck,
    /// Initiator: LFPS detection on the new receiver.
    ILfps,
    /// Initiator: the new receiver trains (CL0s exit responder flow).
    ITrain,
    /// Responder: UNBOND seen, waiting for CL_OFF on the switching receiver.
    RUnbond,
    /// Responder: receiver shut down, waiting for LT_SwitchRx2Tx.
    RWaitSwitch,
    /// Responder: LT_SwitchAck due at `until`.
    RAck { until: u64 },
    /// Responder: LT_SwitchAck is on the sideband.
    RAckSent,
    /// Responder: LFPS on the new transmitter due at `until`.
    RNew { until: u64 },
    /// Responder: the new transmitter runs LFPS and trains.
    RTrain,
}

impl Port {
    /// Number of transmit lanes / receive lanes in force (Gen 4).
    pub fn ntx_v(&self) -> usize {
        if self.ntx == 0 { self.n_lanes() } else { self.ntx }
    }

    pub fn nrx_v(&self) -> usize {
        if self.nrx == 0 { self.n_lanes() } else { self.nrx }
    }

    fn asym_possible(&self) -> bool {
        self.gn == Gen::G4 && self.phase == Phase::Lanes && self.rec.is_none() && self.c4 == C4St::None
    }

    fn all_up(&self) -> bool {
        (0..self.ntx_v().max(self.nrx_v())).all(|l| self.lane[l].st == AdapterState::Cl0)
    }

    /// Every step: start of the initiator flow, timers of the responder, the switching lane going off.
    pub(super) fn asym_tick(&mut self, rx: &Pins) {
        let now = self.t_now;
        match self.asym_st {
            AsymSt::None => {
                if !self.cfg.ll.start_asym_flow || !self.asym_possible() || !self.all_up() {
                    return;
                }
                let target = self.cfg.ll.target_asym;
                let (k, to) = match (self.asym, target) {
                    (0, 2) => (1usize, 2u8),
                    (1, 0) => (2, 0),
                    _ => return,
                };
                self.cfg.ll.start_asym_flow = false;
                self.asym_k = k;
                self.asym_j = 3 - k;
                self.asym_to = to;
                self.asym_t0 = now;
                self.asym_st = AsymSt::IUnbond;
                self.note(&format!("asymmetric transition: initiator, Tx{k} to Rx{}", 3 - k));
            }
            AsymSt::IClOff => {
                let k = self.asym_k;
                if self.lane[k].tx4.q.is_empty() {
                    // the CL_OFF run is on the wire: the lane goes off (tTxOff) and its pair is the new receiver; the Gen 4 TxFFE register takes the new mapping
                    self.lane[k].tx_on = false;
                    self.lane[k].st = AdapterState::Cl0s;
                    self.regs.set_map14(if self.asym_to == 2 { Map14::ThreeRx } else { Map14::Symmetric });
                    self.sb.send(&Txn::lt(LtKind::SwitchRx2Tx, 1));
                    self.lt_log.push((now, 4));
                    self.asym_st = AsymSt::IWaitAck;
                    self.note("asymmetric transition: LT_SwitchRx2Tx sent");
                }
            }
            AsymSt::ILfps => {
                let j = self.asym_j;
                if rx.lane[j].kind == Kind::Lfps {
                    // 4.2.2.5.2 step 7: 24 CL0s_EXIT with Phase 00t on the active transmitters, then the receiver trains
                    self.c4 = C4St::X0sResp;
                    self.x0s_resp_start(1u8 << j);
                    self.asym_st = AsymSt::ITrain;
                }
            }
            AsymSt::RAck { until } if now >= until => {
                self.sb.send(&Txn::lt(LtKind::SwitchAck, 1));
                self.lt_log.push((now, 7));
                self.asym_st = AsymSt::RAckSent;
                self.note("asymmetric transition: LT_SwitchAck sent");
            }
            AsymSt::RAckSent if !self.sb.busy() => {
                // tActivateNewTx runs from the end of the LT_SwitchAck Transaction
                let d = self.asym_active_delay();
                self.asym_st = AsymSt::RNew { until: now + d };
            }
            AsymSt::RNew { until } if now >= until => {
                // the first LFPS cycle of the new transmitter tActivateNewTx or more after the LT_SwitchAck (4.2.2.5.1 step 4)
                let kn = self.asym_k;
                self.lane[kn].tx_on = true;
                self.c4 = C4St::X0sInit;
                self.x0s_init_start(1u8 << kn);
                self.asym_st = AsymSt::RTrain;
            }
            _ => {}
        }
    }

    /// tActivateNewTx of this Port (defined here: 1.5 ms, the specification gives a minimum of 1 ms); `FAST_ACTIVATE` uses 0.5 ms.
    fn asym_active_delay(&self) -> u64 {
        let min = self.cfg.scaled(T_ACTIVATE_NEW_TX_MIN);
        if self.cfg.fault == fault::ASYM_FAST_ACTIVATE { min / 2 } else { min * 3 / 2 }
    }

    /// tSwitchAck of this Port (defined here: 2 ms inside 1 ms .. 10 ms); `FAST_ACK` answers after 0.3 ms.
    fn asym_ack_delay(&self) -> u64 {
        let min = self.cfg.scaled(T_SWITCH_ACK_MIN);
        if self.cfg.fault == fault::ASYM_FAST_ACK { min * 3 / 10 } else { min * 2 }
    }

    /// LT_SwitchRx2Tx received.
    pub(super) fn asym_on_switch(&mut self) {
        if self.asym_st != AsymSt::RWaitSwitch {
            return;
        }
        self.regs.set_map14(if self.asym_to == 1 { Map14::ThreeTx } else { Map14::Symmetric });
        let d = self.asym_ack_delay();
        self.asym_st = AsymSt::RAck { until: self.t_now + d };
    }

    /// LT_SwitchAck received.
    pub(super) fn asym_on_ack(&mut self) {
        if self.asym_st == AsymSt::IWaitAck {
            self.asym_st = AsymSt::ILfps;
            self.lane[self.asym_j].rx_on = false;
        }
    }

    /// The UNBOND Ordered Set was seen on lane `l` (the first Set of a block): the responder prepares to take data from one receiver less.
    pub(super) fn asym_on_unbond(&mut self, l: usize) {
        let n = self.nrx_v();
        if self.asym_st == AsymSt::None && self.asym_possible() && self.all_up() {
            let (j, to) = match (self.asym, self.cfg.ll.target_asym) {
                (0, 1) => (1usize, 1u8),
                (2, 0) => (2, 0),
                _ => return,
            };
            self.asym_j = j;
            self.asym_k = 3 - j;
            self.asym_to = to;
            self.asym_t0 = self.t_now;
            self.asym_st = AsymSt::RUnbond;
            self.note(&format!("asymmetric transition: responder, Rx{j} to Tx{}", 3 - j));
        }
        if self.asym_st == AsymSt::RUnbond {
            self.lane[l].rx4.set_next_lanes(n - 1);
        }
    }

    /// CL_OFF with Index 0t on a receiver of the responder.
    pub(super) fn asym_on_cl_off(&mut self, l: usize) -> bool {
        if self.asym_st == AsymSt::RUnbond && l == self.asym_j {
            self.lane[l].rx_on = false;
            self.asym_st = AsymSt::RWaitSwitch;
            return true;
        }
        false
    }

    /// The Ordered Set UNBOND was decoded in a merged block of this Port (initiator and responder): the receivers of the responder use one lane less from the next block.
    pub(super) fn asym_unbond_done(&mut self) {
        if self.asym_st == AsymSt::RUnbond {
            self.nrx = self.nrx_v() - 1;
        }
    }

    /// DESKEW.0 at the start of a block while the initiator waits for its new receiver: this block is distributed over one lane more.
    pub(super) fn asym_on_deskew_first(&mut self, l: usize) {
        if self.asym_st == AsymSt::ITrain && self.x0s.ts_seen[0] != 0 {
            let n = self.nrx_v() + 1;
            self.lane[l].rx4.set_lanes_now(n);
        }
    }

    /// A merged block with DESKEW Ordered Sets arrived: the initiator uses the new receiver from now on.
    pub(super) fn asym_deskew_done(&mut self) {
        if self.asym_st == AsymSt::ITrain && self.x0s.ts_seen[0] != 0 {
            self.finish_asym(true);
        }
    }

    /// The new Link width is in force: counters, Link Configuration register 12, events (4.2.2.5.1 step 13, 4.2.2.5.2 step 8).
    pub(super) fn finish_asym(&mut self, initiator: bool) {
        let (ntx, nrx) = match self.asym_to {
            1 => (3, 1),
            2 => (1, 3),
            _ => (2, 2),
        };
        self.ntx = ntx;
        self.nrx = nrx;
        self.asym = match self.asym_to {
            1 => 1,
            2 => 2,
            _ => 0,
        };
        // Link Configuration register 12: Asymmetric Decision Tx / Rx follow the Negotiated Link Width (ECN "Updating Sideband Register 12 on Asymmetric Transitions")
        let mut v = self.regs.link_cfg() & !(lc::ASYM_DEC_TX | lc::ASYM_DEC_RX);
        if self.asym == 1 {
            v |= lc::ASYM_DEC_TX;
        }
        if self.asym == 2 {
            v |= lc::ASYM_DEC_RX;
        }
        if self.cfg.fault != fault::ASYM_REG12_STALE {
            self.regs.set_link_cfg(v);
        }
        if initiator {
            // the new receiver is a lane of the Link now; the other lanes use the new block distribution already
            self.lane[self.asym_j].st = AdapterState::Cl0;
            self.lane[self.asym_j].rx_on = true;
        }
        self.x0s = X0s::default();
        if matches!(self.c4, C4St::X0sResp | C4St::X0sInit) {
            self.c4 = C4St::None;
        }
        for l in 0..ntx.max(nrx) {
            self.lane[l].st = AdapterState::Cl0;
        }
        self.asym_st = AsymSt::None;
        self.asym_done += 1;
        self.cfg.ll.target_asym = match self.asym {
            1 => 1,
            2 => 2,
            _ => 0,
        };
        self.events.push_back(LlEvent::NegotiatedWidth { lanes: ntx.max(nrx) as u8, asym: self.asym });
        if self.cfg.dfp {
            self.events.push_back(LlEvent::AsymLink);
        }
        self.note(&format!("asymmetric transition complete: {ntx} transmitters, {nrx} receivers"));
    }

    /// TS4 stage of the responder's new transmitter (`lane` = the new lane): one TS4 per Counter value 0h .. Fh (the SSC is active already: all lanes share one modulation),
    /// then the scrambler starts and DESKEW.0 Sets fill the lane until the next RS-FEC block start (4.2.2.5.1 steps 10 .. 12).
    pub(super) fn asym_new_tx_ts4(&mut self, l: usize) -> Word {
        let ctr = self.x0s.ctr;
        if self.lane[l].tx4.q.is_empty() {
            if self.x0s.st == 6 {
                if ctr > 15 {
                    self.lane[l].tx4.activate();
                    self.x0s.st = 7;
                } else {
                    self.lane[l].tx4.ts(TsKind::Ts4, ctr);
                    self.x0s.ctr = ctr + 1;
                }
            }
            if self.x0s.st == 7 {
                self.lane[l].tx4.os_sets(gen4::Ctl::Deskew(0), 1);
            }
        }
        self.lane[l].tx4.q.pop_front().unwrap_or(Word::EI)
    }

    /// The De-skew Block on all transmitters of the responder is the next block (lane 0 refill): true when it was built and the new lane joins the Link.
    pub(super) fn asym_deskew_block_due(&self) -> bool {
        self.asym_st == AsymSt::RTrain && self.x0s.st == 7
    }
}

/// Test hooks: the asymmetric flow's entry points with the flow's own state set from outside.
impl Port {
    #[doc(hidden)]
    pub fn test_set_asym(&mut self, st: AsymSt, j: usize, k: usize, to: u8) {
        self.asym_st = st;
        self.asym_j = j;
        self.asym_k = k;
        self.asym_to = to;
    }

    #[doc(hidden)]
    pub fn test_asym_tick(&mut self, rx: &Pins) {
        self.asym_tick(rx);
    }

    #[doc(hidden)]
    pub fn test_asym_on_unbond(&mut self, l: usize) {
        self.asym_on_unbond(l);
    }

    #[doc(hidden)]
    pub fn test_asym_unbond_done(&mut self) {
        self.asym_unbond_done();
    }

    #[doc(hidden)]
    pub fn test_asym_on_deskew_first(&mut self, l: usize) {
        self.asym_on_deskew_first(l);
    }

    #[doc(hidden)]
    pub fn test_asym_deskew_done(&mut self) {
        self.asym_deskew_done();
    }

    #[doc(hidden)]
    pub fn test_finish_asym(&mut self, initiator: bool) {
        self.finish_asym(initiator);
    }
}
