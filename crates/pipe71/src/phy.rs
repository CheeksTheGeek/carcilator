// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A behavioural PHY lane for every mode of PIPE 7.1 (one call per PCLK): reset handshake, power states with their PhyStatus / PCLK behaviour, rate / width / PCLK changes with the
//! PclkChangeOk / PclkChangeAck handshake, receiver detect, USB4 LFPS reflection, SATA OOB and idle matching, deep power management, MacCLK lane, the message-bus slave (NELB,
//! lane enables, MAC transmit LFPS) and, on the SerDes architecture, a pass-through data path. It is the PHY the checker runs against in the bench and the reference of the
//! Carcilator foreign modules. Latencies are parameters ([`PhyParams`], "defined here"); `faults` make it misbehave in exactly one way each.

use crate::mbus::{encode, Decoder, Txn};
use crate::mode::{Arch, Mode};
use crate::pins::{reg, Env, MacPins, PhyPins};
use crate::time::Ps;
use std::collections::{HashMap, VecDeque};

/// What the PHY is told about the line each cycle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    /// The far end's receiver termination is present (what a detect measures).
    pub far_end: bool,
    /// The receive pair is in electrical idle (the receiver view); LFPS burst on the pair; the far end is sending OOB.
    pub rx_idle: bool,
    pub rx_lfps: bool,
}

/// Latencies (cycles unless noted) and behaviours of the PHY; the specification leaves them to the datasheet.
#[derive(Clone, Debug)]
pub struct PhyParams {
    pub mode: Mode,
    pub arch: Arch,
    pub pclk_hz: u64,
    /// Reset: cycles after Reset# release until PhyStatus deasserts.
    pub reset_cycles: u32,
    /// Cycles from a PowerDown change to PhyStatus, per entry into state `n`.
    pub power_cycles: [u32; 16],
    pub rate_cycles: u32,
    pub detect_cycles: u32,
    /// Cycles from the rate request to PclkChangeOk, and from PclkChangeAck to PhyStatus.
    pub ok_cycles: u32,
    pub ack_cycles: u32,
    /// LFPS / idle reflect latency (cycles) of RxElecIdle.
    pub reflect_cycles: u32,
    /// OOB / LFPS transmit latency (cycles) from the PIPE request to the line.
    pub tx_latency: u32,
    pub deep_pm_cycles: u32,
    pub mac_clk_cycles: u32,
    pub mac_clk_hz: u64,
    /// Message bus: cycles from a committed write to the write_ack; from an enable write to the Ready write.
    pub mb_ack_cycles: u32,
    pub mb_resp_cycles: u32,
    pub pclk_input: bool,
    /// PowerDown values without PCLK.
    pub pclk_off_states: u16,
    /// Rate-change handshake required for every rate change.
    pub handshake_always: bool,
}

impl PhyParams {
    pub fn new(mode: Mode, arch: Arch, pclk_hz: u64) -> Self {
        let mut pc = [3u32; 16];
        pc[0] = 4;
        PhyParams {
            mode,
            arch,
            pclk_hz,
            reset_cycles: 6,
            power_cycles: pc,
            rate_cycles: 4,
            detect_cycles: 5,
            ok_cycles: 3,
            ack_cycles: 2,
            reflect_cycles: 2,
            tx_latency: 3,
            deep_pm_cycles: 2,
            mac_clk_cycles: 3,
            mac_clk_hz: 125_000_000,
            mb_ack_cycles: 2,
            mb_resp_cycles: 3,
            pclk_input: true,
            pclk_off_states: match mode {
                Mode::Pcie => 1 << 3,
                Mode::Usb => 1 << 3,
                Mode::Sata => (1 << 3) | (1 << 4),
                _ => 0,
            },
            handshake_always: false,
        }
    }
}

/// One misbehaviour of the PHY (each is one rule's violation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhyFault {
    /// RstPclkStable: PhyStatus falls with PCLK stopped.
    ResetPclkStopped,
    /// PwrStatusPulse: PhyStatus held for two cycles after a power change.
    StatusTwoCycles,
    /// PwrStatusPulse: a PhyStatus pulse with no request.
    SpuriousStatus,
    /// PwrPclkOff: PCLK stops before the PhyStatus of a PCLK-less state.
    PclkStopsEarly,
    /// RatePhyHandshake: a PCLK Rate change completes without PclkChangeOk.
    NoOk,
    /// RateComplete: PhyStatus held for two cycles after a rate change.
    RateStatusTwoCycles,
    /// DetResult: the receiver detect reports the wrong result.
    DetectWrong,
    /// SdsRxStatus: an original-PIPE RxStatus code on the SerDes architecture.
    SerdesRxStatus,
    /// SdsRxClk: RxCLK stops two clocks after RxValid falls.
    RxClkStops,
    /// DpmAck: DeepPMAck# without a request.
    SpuriousDpmAck,
    /// ClkHandshake: MacCLKAck without MacCLKReq.
    SpuriousMacClkAck,
    /// ClkRunning: MacCLK moves while requested.
    MacClkMoves,
    /// LfpsReflect: RxElecIdle does not follow LFPS.
    LfpsNotReflected,
    /// NelbStatus: the NELB status write reports the wrong state.
    NelbWrongState,
    /// NelbDetect: in NELB the detect result ignores RxTermination.
    NelbDetectIgnoresTermination,
    /// PairReady: the lane Ready bit does not follow Enable.
    ReadyWrongValue,
    /// SyncOut: outputs valid late in the cycle.
    SlowOutput,
}

#[derive(Clone, Copy, Debug)]
enum Pend {
    Reset(u32),
    Power { to: u8, left: u32 },
    Rate { left: u32, stage: u8 },
    Detect(u32),
}

pub struct PhyModel {
    pub p: PhyParams,
    pub faults: Vec<PhyFault>,
    pins: PhyPins,
    pend: Option<Pend>,
    pd: u8,
    pm: Option<MacPins>,
    in_reset: bool,
    pclk_on: bool,
    pclk_hz: u64,
    cycle: u64,
    ack_left: Option<u32>,
    pclk_change_pending_rate: Option<(u8, u8, u8, u8)>,
    // line / OOB
    oob_q: VecDeque<bool>,
    idle_q: VecDeque<bool>,
    line_tx_oob: bool,
    // deep PM
    dpm_left: Option<u32>,
    dpm_exit_left: Option<u32>,
    // MacCLK
    mclk_left: Option<u32>,
    mclk_on: bool,
    mclk_hz: u64,
    // message bus
    dec: Decoder,
    unc: Vec<(u16, u8)>,
    regs: HashMap<u16, u8>,
    out_q: VecDeque<u8>,
    ack_q: VecDeque<u32>,
    resp: VecDeque<(u32, u16, u8)>,
    nelb_on: bool,
    awaiting_mac_ack: bool,
    // rx clk / data
    rx_valid_prev: bool,
    rx_clk_edges: u32,
    rx_clk_stopped: bool,
    /// Data path (SerDes): the last TxData the PHY sent to the line, and the RxData it presents.
    pub line_tx_data: crate::pins::Bits,
    pub line_rx_data: crate::pins::Bits,
    rxv_count: u32,
    /// The Env the checker sees after the last call.
    pub env: Env,
}

fn has(f: &[PhyFault], x: PhyFault) -> bool {
    f.contains(&x)
}

impl PhyModel {
    pub fn new(p: PhyParams) -> Self {
        let hz = p.pclk_hz;
        let env = Env { pclk_hz: hz, ..Env::default() };
        PhyModel {
            p,
            faults: vec![],
            pins: PhyPins { phy_status: true, ..PhyPins::default() },
            pend: None,
            pd: 0,
            pm: None,
            in_reset: true,
            pclk_on: true,
            pclk_hz: hz,
            cycle: 0,
            ack_left: None,
            pclk_change_pending_rate: None,
            oob_q: VecDeque::new(),
            idle_q: VecDeque::new(),
            line_tx_oob: false,
            dpm_left: None,
            dpm_exit_left: None,
            mclk_left: None,
            mclk_on: false,
            mclk_hz: 0,
            dec: Decoder::new(),
            unc: vec![],
            regs: HashMap::new(),
            out_q: VecDeque::new(),
            ack_q: VecDeque::new(),
            resp: VecDeque::new(),
            nelb_on: false,
            awaiting_mac_ack: false,
            rx_valid_prev: false,
            rx_clk_edges: 0,
            rx_clk_stopped: false,
            line_tx_data: [0; 3],
            line_rx_data: [0; 3],
            rxv_count: 0,
            env,
        }
    }

    pub fn power(&self) -> u8 {
        self.pd
    }

    fn pclk_off(&self, pd: u8) -> bool {
        self.p.pclk_off_states & (1 << (pd & 15)) != 0
    }

    /// One PCLK edge. Returns the PHY's pins for this cycle (registered at the edge) and updates [`PhyModel::env`].
    pub fn tick(&mut self, _t: Ps, m: &MacPins, line: &Line) -> PhyPins {
        self.cycle += 1;
        let pm = self.pm.unwrap_or(*m);
        let mut o = self.pins;
        o.phy_status = false;
        o.rx_status = 0;
        o.pclk_change_ok = self.pins.pclk_change_ok;
        o.p2m = 0;
        let mode = self.p.mode;
        // ---- reset
        if !m.reset_n {
            self.in_reset = true;
            self.pend = None;
            self.pd = m.power_down;
            self.pclk_on = true;
            self.pclk_hz = self.p.pclk_hz;
            o = PhyPins { phy_status: true, ..PhyPins::default() };
            self.regs.clear();
            self.nelb_on = false;
            self.out_q.clear();
            self.ack_q.clear();
            self.resp.clear();
            self.pm = Some(*m);
            self.pins = o;
            self.env = Env { pclk_hz: self.pclk_hz, far_end: line.far_end, line_rx_idle: line.rx_idle, ..Env::default() };
            return o;
        }
        if self.in_reset {
            self.in_reset = false;
            self.pend = Some(Pend::Reset(self.p.reset_cycles));
        }
        // ---- requests from the MAC
        let pd_changed = m.power_down != pm.power_down;
        let rate_changed = m.rate != pm.rate || m.width != pm.width || m.rx_width != pm.rx_width || (mode != Mode::Usb4 && m.pclk_rate != pm.pclk_rate);
        if self.pend.is_none() {
            if pd_changed {
                let to = m.power_down;
                // waking from a state without PCLK: PCLK first
                if self.pclk_off(self.pd) {
                    self.pclk_on = true;
                    self.pclk_hz = self.p.pclk_hz;
                }
                self.pend = Some(Pend::Power { to, left: self.p.power_cycles[(to & 15) as usize] });
            } else if rate_changed {
                self.pclk_change_pending_rate = Some((m.rate, m.width, m.pclk_rate, 0));
                let pclk_changed = mode != Mode::Usb4 && m.pclk_rate != pm.pclk_rate;
                let handshake = self.p.pclk_input && !matches!(mode, Mode::Usb4 | Mode::Dp) && (pclk_changed || self.p.handshake_always) && !has(&self.faults, PhyFault::NoOk);
                self.pend = Some(Pend::Rate { left: self.p.ok_cycles, stage: if handshake { 0 } else { 2 } });
                if !handshake {
                    self.pend = Some(Pend::Rate { left: self.p.rate_cycles, stage: 2 });
                }
            } else if m.tx_detect_rx && !pm.tx_detect_rx && matches!(mode, Mode::Pcie | Mode::Usb) && (m.power_down == 2 || m.power_down == 3) {
                self.pend = Some(Pend::Detect(self.p.detect_cycles));
            }
        }
        // ---- pending request progress
        match self.pend {
            Some(Pend::Reset(n)) => {
                if n == 0 {
                    // PhyStatus falls (it was high during reset)
                    o.phy_status = false;
                    if has(&self.faults, PhyFault::ResetPclkStopped) {
                        self.pclk_hz = 0;
                    }
                    self.pend = None;
                } else {
                    o.phy_status = true;
                    self.pend = Some(Pend::Reset(n - 1));
                }
            }
            Some(Pend::Power { to, left }) => {
                if left == 0 {
                    o.phy_status = true;
                    self.pd = to;
                    if self.pclk_off(to) {
                        if has(&self.faults, PhyFault::PclkStopsEarly) {
                            self.pclk_hz = 0;
                        }
                        // PhyStatus stays asserted until PCLK is fully off (section 8.3.2); then PCLK stops
                        self.pend = Some(Pend::Power { to, left: u32::MAX });
                    } else {
                        if has(&self.faults, PhyFault::StatusTwoCycles) {
                            self.pend = Some(Pend::Power { to, left: u32::MAX - 1 });
                        } else {
                            self.pend = None;
                        }
                        self.pclk_on = true;
                        self.pclk_hz = self.p.pclk_hz;
                    }
                } else if left == u32::MAX {
                    // second cycle of a PCLK-less entry: PhyStatus still asserted, PCLK still on
                    o.phy_status = true;
                    self.pend = Some(Pend::Power { to, left: u32::MAX - 2 });
                } else if left == u32::MAX - 2 {
                    // third cycle: PCLK stops, PhyStatus deasserts (section 8.3.2)
                    self.pclk_on = false;
                    self.pclk_hz = 0;
                    o.phy_status = false;
                    self.pend = None;
                } else if left == u32::MAX - 1 {
                    o.phy_status = true;
                    self.pend = None;
                } else {
                    self.pend = Some(Pend::Power { to, left: left - 1 });
                }
            }
            Some(Pend::Rate { left, stage }) => match stage {
                0 => {
                    if left == 0 {
                        o.pclk_change_ok = true;
                        self.pend = Some(Pend::Rate { left: 0, stage: 1 });
                    } else {
                        self.pend = Some(Pend::Rate { left: left - 1, stage: 0 });
                    }
                }
                1 => {
                    if m.pclk_change_ack && !self.pins.phy_status {
                        self.ack_left = Some(self.p.ack_cycles);
                        self.pend = Some(Pend::Rate { left: self.p.ack_cycles, stage: 2 });
                    }
                }
                2 => {
                    if left == 0 {
                        o.phy_status = true;
                        o.pclk_change_ok = false;
                        self.pclk_hz = self.p.pclk_hz;
                        if has(&self.faults, PhyFault::RateStatusTwoCycles) {
                            self.pend = Some(Pend::Rate { left: 0, stage: 3 });
                        } else {
                            self.pend = None;
                        }
                    } else {
                        self.pend = Some(Pend::Rate { left: left - 1, stage: 2 });
                    }
                }
                _ => {
                    o.phy_status = true;
                    self.pend = None;
                }
            },
            Some(Pend::Detect(n)) => {
                if n == 0 {
                    o.phy_status = true;
                    let present = if self.nelb_on && !has(&self.faults, PhyFault::NelbDetectIgnoresTermination) { m.rx_termination } else { line.far_end };
                    let mut present = present;
                    if has(&self.faults, PhyFault::DetectWrong) {
                        present = !present;
                    }
                    o.rx_status = if present { 3 } else { 0 };
                    self.pend = None;
                } else {
                    self.pend = Some(Pend::Detect(n - 1));
                }
            }
            None => {}
        }
        if has(&self.faults, PhyFault::SpuriousStatus) && self.cycle == 40 && self.pend.is_none() {
            o.phy_status = true;
        }
        if has(&self.faults, PhyFault::SerdesRxStatus) && self.cycle == 30 {
            o.rx_status = 2; // an original-PIPE "SKP removed" on the SerDes architecture
        }
        if o.pclk_change_ok && m.pclk_change_ack && matches!(self.pend, Some(Pend::Rate { stage: 2, .. })) {
            // Ok falls with the PhyStatus pulse (Table 6-7)
        }
        // ---- RxElecIdle: from the line, with the reflect latency; LFPS (USB4)
        self.idle_q.push_back(if line.rx_lfps && has(&self.faults, PhyFault::LfpsNotReflected) { true } else { line.rx_idle && !line.rx_lfps });
        while self.idle_q.len() > self.p.reflect_cycles as usize + 1 {
            self.idle_q.pop_front();
        }
        let idle_now = *self.idle_q.front().unwrap_or(&true);
        o.rx_elec_idle = if m.rx_ei_detect_disable { true } else { idle_now };
        o.rx_standby_status = m.rx_standby;
        o.power_present = true;
        // ---- OOB transmit (SATA) / LFPS announce: the line follows the request with the latency
        self.oob_q.push_back(m.tx_detect_rx && m.tx_elec_idle & 1 != 0 && self.p.mode == Mode::Sata && self.pd == 0);
        while self.oob_q.len() > self.p.tx_latency as usize + 1 {
            self.oob_q.pop_front();
        }
        self.line_tx_oob = *self.oob_q.front().unwrap_or(&false);
        // ---- deep power management
        self.deep_pm(m, &mut o);
        // ---- MacCLK
        self.mac_clk(m, &mut o);
        // ---- message bus
        self.message_bus(m, &mut o);
        // ---- SerDes data path: pass through
        if self.p.arch == Arch::SerDes {
            self.line_tx_data = m.tx_data;
            o.rx_data = self.line_rx_data;
            o.rx_valid = !line.rx_idle && self.pd == 0;
            o.rx_valid2 = o.rx_valid;
        }
        // RxCLK bookkeeping for the checker
        if self.rx_valid_prev && !o.rx_valid {
            self.rx_clk_edges = 0;
            self.rx_clk_stopped = false;
        } else if !o.rx_valid {
            self.rx_clk_edges += 1;
        }
        if has(&self.faults, PhyFault::RxClkStops) && !o.rx_valid && self.rx_clk_edges >= 1 {
            self.rx_clk_stopped = true;
        }
        self.rx_valid_prev = o.rx_valid;
        self.rxv_count += 1;
        self.pm = Some(*m);
        self.pins = o;
        self.env = Env {
            pclk_hz: self.pclk_hz,
            line_rx_idle: line.rx_idle,
            line_rx_lfps: line.rx_lfps,
            line_tx_oob: self.line_tx_oob,
            far_end: line.far_end,
            out_change_ps: if has(&self.faults, PhyFault::SlowOutput) { 3 * (1_000_000_000_000 / self.p.pclk_hz.max(1)) / 4 } else { 0 },
            in_change_ps: 0,
            mac_clk_hz: if self.mclk_on { self.mclk_hz } else { 0 },
            rx_clk_edges_since_fall: self.rx_clk_edges,
            rx_clk_stopped: self.rx_clk_stopped,
        };
        o
    }

    fn deep_pm(&mut self, m: &MacPins, o: &mut PhyPins) {
        let spurious = has(&self.faults, PhyFault::SpuriousDpmAck) && self.cycle == 50;
        if spurious {
            o.deep_pm_ack_n = false;
            return;
        }
        if !m.deep_pm_req_n {
            if o.deep_pm_ack_n {
                let n = self.dpm_left.get_or_insert(self.p.deep_pm_cycles);
                if *n == 0 {
                    o.deep_pm_ack_n = false;
                    self.dpm_left = None;
                } else {
                    *n -= 1;
                }
            }
        } else {
            self.dpm_left = None;
            if !o.deep_pm_ack_n {
                let n = self.dpm_exit_left.get_or_insert(self.p.deep_pm_cycles);
                if *n == 0 {
                    o.deep_pm_ack_n = true;
                    self.dpm_exit_left = None;
                } else {
                    *n -= 1;
                }
            }
        }
    }

    fn mac_clk(&mut self, m: &MacPins, o: &mut PhyPins) {
        if !m.mac_clk_reset_n {
            o.mac_clk_ack = false;
            self.mclk_on = false;
            self.mclk_left = None;
            return;
        }
        if has(&self.faults, PhyFault::SpuriousMacClkAck) && self.cycle == 60 {
            // an acknowledge with no request behind it (the clock itself runs, so the only violation is the handshake)
            o.mac_clk_ack = true;
            self.mclk_on = true;
            self.mclk_hz = self.p.mac_clk_hz;
            return;
        }
        if m.mac_clk_req {
            if !o.mac_clk_ack {
                let n = self.mclk_left.get_or_insert(self.p.mac_clk_cycles);
                if *n == 0 {
                    o.mac_clk_ack = true;
                    self.mclk_on = true;
                    self.mclk_hz = self.p.mac_clk_hz;
                    self.mclk_left = None;
                } else {
                    *n -= 1;
                }
            } else if has(&self.faults, PhyFault::MacClkMoves) {
                self.mclk_hz += 1;
            }
        } else if o.mac_clk_ack {
            let n = self.mclk_left.get_or_insert(self.p.mac_clk_cycles);
            if *n == 0 {
                o.mac_clk_ack = false;
                self.mclk_on = false;
                self.mclk_left = None;
            } else {
                *n -= 1;
            }
        }
    }

    fn message_bus(&mut self, m: &MacPins, o: &mut PhyPins) {
        // outgoing byte stream first
        if let Some(b) = self.out_q.pop_front() {
            o.p2m = b;
        }
        if let Some(x) = self.dec.push(m.m2p) {
            match x {
                Txn::WriteUncommitted { addr, data } => self.unc.push((addr, data)),
                Txn::WriteCommitted { addr, data } => {
                    self.unc.push((addr, data));
                    let list = std::mem::take(&mut self.unc);
                    for (a, d) in list {
                        self.apply(a, d);
                    }
                    self.ack_q.push_back(self.p.mb_ack_cycles);
                }
                Txn::WriteAck => self.awaiting_mac_ack = false,
                _ => {}
            }
        }
        // acks and PHY-initiated writes are queued as bytes; one transaction at a time
        if self.out_q.is_empty() && o.p2m == 0 {
            if let Some(n) = self.ack_q.front_mut() {
                if *n == 0 {
                    self.ack_q.pop_front();
                    for b in encode(Txn::WriteAck) {
                        self.out_q.push_back(b);
                    }
                } else {
                    *n -= 1;
                }
            } else if !self.awaiting_mac_ack {
                if let Some(r) = self.resp.front_mut() {
                    if r.0 == 0 {
                        let (_, a, d) = self.resp.pop_front().unwrap();
                        for b in encode(Txn::WriteCommitted { addr: a, data: d }) {
                            self.out_q.push_back(b);
                        }
                        self.awaiting_mac_ack = true;
                    } else {
                        r.0 -= 1;
                    }
                }
            }
            if o.p2m == 0 {
                if let Some(b) = self.out_q.pop_front() {
                    o.p2m = b;
                }
            }
        } else {
            for r in self.resp.iter_mut() {
                r.0 = r.0.saturating_sub(1);
            }
        }
    }

    fn apply(&mut self, addr: u16, data: u8) {
        let old = self.regs.insert(addr, data);
        match addr {
            reg::PHY_NELB_CONTROL => {
                let en = data & 0x80 != 0;
                if old.map(|o| o & 0x80 != 0).unwrap_or(false) != en || (en && !self.nelb_on) {
                    self.nelb_on = en;
                    let mut st = if en { 1 } else { 0 };
                    if has(&self.faults, PhyFault::NelbWrongState) {
                        st ^= 1;
                    }
                    self.resp.push_back((self.p.mb_resp_cycles, reg::MAC_NELB_STATUS, st));
                }
            }
            reg::PHY_RX_CONTROL5 if data & 1 != old.map(|o| o & 1).unwrap_or(1) => {
                let mut v = data & 1;
                if has(&self.faults, PhyFault::ReadyWrongValue) {
                    v ^= 1;
                }
                self.resp.push_back((self.p.mb_resp_cycles, reg::MAC_RX_STATUS6, v));
            }
            reg::PHY_TX_CONTROL10 if data & 1 != old.map(|o| o & 1).unwrap_or(1) => {
                let mut v = data & 1;
                if has(&self.faults, PhyFault::ReadyWrongValue) {
                    v ^= 1;
                }
                self.resp.push_back((self.p.mb_resp_cycles, reg::MAC_TX_STATUS10, v));
            }
            _ => {}
        }
    }

    /// The line side: what the PHY transmits.
    pub fn line_tx_oob(&self) -> bool {
        self.line_tx_oob
    }
}
