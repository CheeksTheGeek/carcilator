// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A scripted MAC lane for every mode of PIPE 7.1: it executes a list of [`Op`]s, each a legal PIPE sequence of the specification (power change, rate change with the
//! PclkChangeOk / PclkChangeAck handshake, receiver detect, MAC-transmitted LFPS, deep power management, a MacCLK request, committed message-bus writes), reacting to the PHY's
//! pins one cycle after it sees them. [`MacFault`] makes a sequence break exactly one rule.

use crate::mbus::{encode, Decoder, Txn};
use crate::pins::{MacPins, PhyPins};
use crate::time::{ns, Ps};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub enum Op {
    /// Wait `n` cycles.
    Wait(u32),
    /// Change PowerDown and wait for the PhyStatus.
    Power(u8),
    /// Rate / width / PCLK Rate change; waits for the handshake (when the PHY offers it) and the PhyStatus.
    Rate { rate: u8, width: u8, pclk_rate: u8 },
    /// Receiver detect (TxDetectRx until PhyStatus).
    Detect,
    /// MAC-transmitted LFPS (USB4 / DisplayPort): lead, burst and tail in ps.
    Lfps { lead: Ps, burst: Ps, tail: Ps },
    /// A committed message-bus write; waits for the write_ack.
    Write(u16, u8),
    /// Wait for the PHY's committed write and acknowledge it.
    WaitPhyWrite,
    /// Deep power management request held for `n` cycles after the PHY's acknowledge, then released.
    DeepPm(u32),
    /// MacCLK request held for `n` cycles after the PHY's acknowledge, then released.
    MacClk(u32),
    /// (internal) the request itself, one cycle after MacCLKReset# was released.
    MacClkReq(u32),
    /// TxElecIdle value.
    Idle(u8),
    /// Change a pin directly.
    Pins(fn(&mut MacPins)),
}

/// One misbehaviour of the MAC (each is one rule's violation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacFault {
    /// RateMacHandshake: PclkChangeAck without PclkChangeOk.
    AckWithoutOk,
    /// PwrWait: a second PowerDown change before the PhyStatus.
    DoublePower,
    /// RateWait: TxElecIdle deasserted before the PhyStatus of a rate change.
    IdleDropInRate,
    /// LfpsLead: TxElecIdle deasserts 20 ns after TxDetectRx.
    LfpsLeadShort,
    /// LfpsTail: high-speed data resumes 20 ns after LFPS.
    LfpsTailShort,
    /// MclkRateChange: MacCLKRate changes while MacCLK is requested.
    MacClkRateWhileReq,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum St {
    Next,
    Wait(u32),
    PowerWait,
    /// Rate change: 0 waiting for Ok or the PhyStatus, 1 acknowledged and waiting for the PhyStatus, 2 dropping the acknowledge.
    Rate(u8),
    DetectWait,
    Lfps(u8, Ps),
    BusWait,
    PhyWriteWait,
    /// Deep power management / MacCLK: (cycles to hold, phase).
    Hold(u32, u8, bool),
}

pub struct MacModel {
    pub m: MacPins,
    pub ops: VecDeque<Op>,
    pub faults: Vec<MacFault>,
    st: St,
    cycle: u64,
    reset_left: u32,
    out: VecDeque<u8>,
    dec: Decoder,
    awaiting_ack: bool,
    ack_sent: bool,
    dpm_released: bool,
    started: bool,
    pp: PhyPins,
    lfps: (Ps, Ps, Ps, Ps),
    pub done: bool,
    /// Time of the cycle that carried the last byte of the last committed write.
    pub last_commit: Ps,
}

impl MacModel {
    /// `init` is what the MAC drives during reset (PHY mode, architecture, rate, width, PowerDown ...).
    pub fn new(init: MacPins, ops: Vec<Op>) -> Self {
        MacModel { m: init, ops: ops.into(), faults: vec![], st: St::Wait(14), cycle: 0, reset_left: 8, out: VecDeque::new(), dec: Decoder::new(), awaiting_ack: false, ack_sent: false, dpm_released: false, started: false, pp: PhyPins::default(), lfps: (0, 0, 0, 0), done: false, last_commit: 0 }
    }

    fn has(&self, f: MacFault) -> bool {
        self.faults.contains(&f)
    }

    /// One PCLK edge: the MAC's pins for this cycle, given what the PHY drove in the previous one (`p`).
    pub fn tick(&mut self, t: Ps, p: &PhyPins) -> MacPins {
        self.cycle += 1;
        let prev = self.pp;
        self.pp = *p;
        if !self.m.reset_n {
            if self.reset_left > 0 {
                self.reset_left -= 1;
                return self.m;
            }
            self.m.reset_n = true;
            self.m.tx_elec_idle = 1;
            return self.m;
        }
        // the handshake of the Reset# deassertion first: PhyStatus falls; from then on the script runs whatever PhyStatus does
        if !self.started {
            if p.phy_status {
                return self.m;
            }
            self.started = true;
        }
        if !self.dpm_released {
            // DeepPMReq# is 0 out of reset; the MAC does not use deep power management unless a script asks
            self.m.deep_pm_req_n = true;
            self.dpm_released = true;
        }
        self.bus(t, p);
        match self.st.clone() {
            St::Next => match self.ops.pop_front() {
                None => self.done = true,
                Some(op) => self.start(op, t),
            },
            St::Wait(n) => self.st = if n <= 1 { St::Next } else { St::Wait(n - 1) },
            St::PowerWait => {
                if prev.phy_status {
                    self.st = St::Next;
                }
            }
            St::Rate(ph) => match ph {
                0 => {
                    if p.pclk_change_ok {
                        self.m.pclk_change_ack = true;
                        self.st = St::Rate(1);
                    } else if prev.phy_status {
                        self.st = St::Next;
                    } else if self.has(MacFault::IdleDropInRate) {
                        // one cycle after the request, before the PhyStatus
                        self.faults.retain(|f| *f != MacFault::IdleDropInRate);
                        self.m.tx_elec_idle = 0;
                    }
                }
                _ => {
                    // PclkChangeOk falls with the PhyStatus pulse: drop the acknowledge as soon as that is sampled
                    if !p.pclk_change_ok {
                        self.m.pclk_change_ack = false;
                        self.st = St::Wait(3);
                    }
                }
            },
            St::DetectWait => {
                if prev.phy_status {
                    self.m.tx_detect_rx = false;
                    self.st = St::Next;
                }
            }
            St::Lfps(ph, until) => {
                if t >= until {
                    self.lfps_phase(ph);
                }
            }
            St::BusWait => {
                if !self.awaiting_ack && self.out.is_empty() {
                    self.st = St::Next;
                }
            }
            St::PhyWriteWait => {
                if self.ack_sent && self.out.is_empty() {
                    self.ack_sent = false;
                    self.st = St::Next;
                }
            }
            St::Hold(n, ph, clk) => {
                let ack = if clk { p.mac_clk_ack } else { !p.deep_pm_ack_n };
                match ph {
                    0 => {
                        if ack {
                            self.st = St::Hold(n, 1, clk);
                        }
                    }
                    1 => {
                        if clk && n == 1 && self.has(MacFault::MacClkRateWhileReq) {
                            self.m.mac_clk_rate ^= 1;
                        }
                        if n == 0 {
                            if clk {
                                self.m.mac_clk_req = false;
                            } else {
                                self.m.deep_pm_req_n = true;
                            }
                            self.st = St::Hold(0, 2, clk);
                        } else {
                            self.st = St::Hold(n - 1, 1, clk);
                        }
                    }
                    _ => {
                        if !ack {
                            self.st = St::Wait(2);
                        }
                    }
                }
            }
        }
        self.m
    }

    fn bus(&mut self, t: Ps, p: &PhyPins) {
        if let Some(x) = self.dec.push(p.p2m) {
            match x {
                Txn::WriteAck => self.awaiting_ack = false,
                Txn::WriteCommitted { .. } => {
                    for b in encode(Txn::WriteAck) {
                        self.out.push_back(b);
                    }
                    self.ack_sent = true;
                }
                _ => {}
            }
        }
        // the PHY may be sending: our own transaction goes out only while it is idle is not required (separate buses)
        self.m.m2p = self.out.pop_front().unwrap_or(0);
        if self.m.m2p != 0 && self.awaiting_ack {
            self.last_commit = t;
        }
    }

    fn start(&mut self, op: Op, t: Ps) {
        match op {
            Op::Wait(n) => self.st = St::Wait(n.max(1)),
            Op::Idle(v) => {
                self.m.tx_elec_idle = v;
                self.st = St::Next;
            }
            Op::Pins(f) => {
                f(&mut self.m);
                self.st = St::Next;
            }
            Op::Power(pd) => {
                self.m.power_down = pd;
                self.st = St::PowerWait;
                if self.has(MacFault::DoublePower) {
                    self.faults.retain(|f| *f != MacFault::DoublePower);
                    self.ops.push_front(Op::Power(pd ^ 1));
                    self.st = St::Next;
                }
            }
            Op::Rate { rate, width, pclk_rate } => {
                self.m.rate = rate;
                self.m.width = width;
                self.m.rx_width = width;
                self.m.pclk_rate = pclk_rate;
                if self.has(MacFault::AckWithoutOk) {
                    self.m.pclk_change_ack = true;
                }
                self.st = St::Rate(0);
            }
            Op::Detect => {
                self.m.tx_detect_rx = true;
                self.st = St::DetectWait;
            }
            Op::Lfps { lead, burst, tail } => {
                let lead = if self.has(MacFault::LfpsLeadShort) { ns(20) } else { lead };
                let tail = if self.has(MacFault::LfpsTailShort) { ns(20) } else { tail };
                self.m.tx_detect_rx = true;
                self.lfps = (t, lead, burst, tail);
                self.st = St::Lfps(0, t + lead);
            }
            Op::Write(a, d) => {
                for b in encode(Txn::WriteCommitted { addr: a, data: d }) {
                    self.out.push_back(b);
                }
                self.awaiting_ack = true;
                self.st = St::BusWait;
            }
            Op::WaitPhyWrite => self.st = St::PhyWriteWait,
            Op::DeepPm(n) => {
                self.m.deep_pm_req_n = false;
                self.st = St::Hold(n, 0, false);
            }
            Op::MacClk(n) => {
                self.m.mac_clk_reset_n = true;
                self.ops.push_front(Op::MacClkReq(n));
                self.st = St::Wait(3);
            }
            Op::MacClkReq(n) => {
                self.m.mac_clk_req = true;
                self.st = St::Hold(n, 0, true);
            }
        }
    }

    fn lfps_phase(&mut self, ph: u8) {
        let (t1, lead, burst, tail) = self.lfps;
        match ph {
            0 => {
                self.m.tx_elec_idle = 0;
                self.st = St::Lfps(1, t1 + lead + burst);
            }
            1 => {
                self.m.tx_elec_idle = 1;
                self.m.tx_detect_rx = false;
                self.st = St::Lfps(2, t1 + lead + burst + tail);
            }
            _ => {
                self.m.tx_elec_idle = 0;
                self.st = St::Next;
            }
        }
    }
}
