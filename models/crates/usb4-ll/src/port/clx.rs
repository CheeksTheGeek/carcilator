// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Low power states of the Lane Adapter (USB4 4.2.1.6): CL0s, CL1, CL2 entry and exit at Gen 2 / Gen 3 (no re-timers) and at Gen 4.
//! Both lanes of a Symmetric Link run the flow in lockstep; a Single-Lane Link runs it on lane 0 (4.2.1.6.1.2).

use super::*;

/// Where this Port is in a CLx entry or exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClxSt {
    None,
    /// Sending CL1_REQ / CL2_REQ (`kind` 1 / 2) until a response arrives.
    Req(u8),
    /// Responding: sending `ack` `left` more times; `off` = after the last one the transmitter shuts down (CL1 / CL2).
    Ack { ack: Os, left: u32, off: bool, kind: u8 },
    /// Crossing requests, this Port is the PM primary: it sent a request and received the same one. It rejects with CL_NACK for as long as the partner's request arrives (4.2.1.6.1.2);
    /// the partner's CLx_ACK in the meantime is the answer to this Port's own request.
    NackReq(u8),
    /// Requesting side after a CLx_ACK: sending CL_OFF `left` more times, then the transmitter shuts down; `kind` 0 = CL0s.
    Off { left: u32, kind: u8 },
    /// Low power: `until` is the time LFPS may be enabled.
    Low { kind: u8, tx_off: bool, rx_off: bool, since: u64, lfps_ok_at: u64 },
    /// Exit: this Port sends LFPS (`cycles` sent, response seen or not).
    ExitLfps { cycles: u32, t0: u64 },
    /// Exit: electrical idle for tPreData until `until`, then SLOS1.
    ExitIdle { until: u64 },
    /// Responding to an exit LFPS: wait `until`, then send `cycles` LFPS cycles.
    RespWarm { until: u64, cl2: bool },
    RespLfps { cycles: u32 },
}

#[derive(Clone, Debug)]
pub struct Clx {
    pub st: ClxSt,
    pub t_cl0: u64,
    pub lfps_rx: u32,
    pub lfps_last: bool,
    pub lfps_rx_t0: u64,
    pub ts2_rx_run: u32,
    pub slos_seen: u32,
    pub log: Vec<(u64, String)>,
    pub requested: Option<u8>,
    pub low_kind: u8,
    pub entered: u32,
    pub exited: u32,
    pub nack_t: u64,
    /// Time of the last CL1_REQ / CL2_REQ received and its kind.
    pub req_rx_t: u64,
    pub req_rx_kind: u8,
    /// Time between the last two request Ordered Sets received: a request after a gap of `T_CLX_CROSS_QUIET` starts a new exchange.
    pub req_gap: u64,
    /// The request of this Port reached the transmit queue (a request that is still behind queued data has not been sent: a request that arrives first is simply answered).
    pub req_produced: bool,
    pub half: u64,
    pub lfps_tick: u64,
    pub exit_slos_t: u64,
    /// CL0s exit sub-state: 0 none, 1 initiator sends SLOS1, 2 initiator sends TS2, 3 responder waits for SLOS, 4 responder sends TS2.
    pub x0s: u8,
    pub x0s_sent: u32,
    pub x0s_t: u64,
}

impl Clx {
    pub fn new() -> Clx {
        Clx {
            st: ClxSt::None,
            t_cl0: 0,
            lfps_rx: 0,
            lfps_last: false,
            lfps_rx_t0: 0,
            ts2_rx_run: 0,
            slos_seen: 0,
            log: Vec::new(),
            requested: None,
            low_kind: 0,
            entered: 0,
            exited: 0,
            nack_t: 0,
            req_rx_t: 0,
            req_rx_kind: 0,
            req_gap: 0,
            req_produced: false,
            half: 3,
            lfps_tick: 0,
            exit_slos_t: 0,
            x0s: 0,
            x0s_sent: 0,
            x0s_t: 0,
        }
    }
}

impl Port {
    pub fn in_low_power(&self) -> bool {
        matches!(self.clx.st, ClxSt::Low { .. } | ClxSt::ExitLfps { .. } | ClxSt::ExitIdle { .. } | ClxSt::RespWarm { .. } | ClxSt::RespLfps { .. })
    }

    pub(super) fn clx_note(&mut self, s: String) {
        self.log.push((self.t_now, s));
    }

    pub(super) fn objects(&self, kind: u8) -> bool {
        match kind {
            2 => self.cfg.ll.object_cl2 || !self.cfg.ll.cl2_enable,
            1 => self.cfg.ll.object_cl1 || !self.cfg.ll.cl1_enable,
            _ => !self.cfg.ll.cl0s_enable,
        }
    }

    fn clx_possible(&self) -> bool {
        self.gn != Gen::G4 && self.phase == Phase::Lanes && self.lane[0].st == AdapterState::Cl0 && (self.lanes_en() == 1 || (self.bonded && self.lane[0].deskew_sent)) && !self.was_bonding_open()
    }

    fn was_bonding_open(&self) -> bool {
        self.was_bonding && !self.bonded
    }

    /// Decide whether this Port starts a CLx entry now (called every tick in CL0).
    pub(super) fn clx_tick(&mut self) {
        if !self.clx_possible() {
            return;
        }
        let enter = self.lane[0].t_enter;
        if self.clx.t_cl0 < enter {
            self.clx.t_cl0 = enter;
        }
        let Some(delay) = self.cfg.clx_delay else { return };
        if self.clx.st != ClxSt::None || self.t_now < self.tl_busy_until || (self.tl_busy_until != 0 && !self.tl_tx.is_empty()) {
            return;
        }
        if self.cfg.clx_at.is_some_and(|at| self.t_now < at) {
            return;
        }
        let fast = self.cfg.fault == fault::RETRY_FAST && self.clx.nack_t != 0;
        if !fast && (self.t_now < self.clx.t_cl0 + delay || self.t_now < self.clx.nack_t + T_CLX_RETRY_MIN) {
            return;
        }
        if fast && self.t_now < self.clx.nack_t + 300 * NS {
            return;
        }
        let kind = if !self.objects(2) {
            2
        } else if !self.objects(1) || self.cfg.ll.cl0s_enable {
            1
        } else {
            return;
        };
        self.clx.st = ClxSt::Req(kind);
        self.clx.req_produced = false;
        self.clx.requested = Some(kind);
        self.clx_note(format!("CL{kind}_REQ start"));
    }

    fn req_os(kind: u8) -> Os {
        if kind == 2 { Os::Cl2Req } else { Os::Cl1Req }
    }

    /// Transmit side: returns `true` when this refill of lane `l` was produced by the CLx machine. On a bonded pair the Ordered Sets of the entry flow are produced
    /// for both Lanes together by the call for Lane 0, like the Data Symbols (`bonded_pair`): the two Lanes carry the same number of request / response Ordered Sets
    /// and the end of the flow falls on the same Symbol of both, so Lane 1 never has to produce Data Symbols of the bonded stream on its own (4.3.1.1).
    pub(super) fn clx_refill23(&mut self, l: usize) -> bool {
        let n = self.lanes_en();
        let pair = self.bonded_pair();
        let ls: Vec<usize> = if pair { (0..n).collect() } else { vec![l] };
        let last = pair || l + 1 == n;
        if let Some((until, kind)) = self.clx_hold {
            // TXOFF_LATE: Transport Layer data keeps going before the transmitter idles
            if self.t_now < until {
                for &k in &ls {
                    let sym = self.lane[k].tx23.data_bytes();
                    let bytes = self.idle_bytes(sym);
                    self.lane[k].tx23.data_sym(&bytes);
                }
                return true;
            }
            if l == 0 {
                self.clx_hold = None;
                self.clx_shutdown_tx(kind);
            }
            return true;
        }
        match self.clx.st {
            ClxSt::None | ClxSt::Low { .. } => false,
            ClxSt::Req(k) => {
                self.clx.req_produced = true;
                if self.cfg.fault == fault::REQ_DATA && l == 0 {
                    self.clx_cnt += 1;
                    if self.clx_cnt % 2 == 1 {
                        for &q in &ls {
                            let sym = self.lane[q].tx23.data_bytes();
                            let bytes = self.idle_bytes(sym);
                            self.lane[q].tx23.data_sym(&bytes);
                        }
                        return true;
                    }
                }
                for &q in &ls {
                    self.lane[q].tx23.os(Self::req_os(k));
                }
                true
            }
            ClxSt::NackReq(_) => {
                for &q in &ls {
                    self.lane[q].tx23.os(Os::ClNack);
                }
                true
            }
            ClxSt::Ack { ack, left, off, kind } => {
                for &q in &ls {
                    self.lane[q].tx23.os(ack);
                }
                if last {
                    let nl = left - 1;
                    if nl == 0 {
                        if off {
                            self.clx_shutdown_tx(kind);
                        } else if ack == Os::ClNack {
                            self.clx.st = ClxSt::None;
                            self.clx.t_cl0 = self.t_now;
                            self.clx.nack_t = self.t_now;
                        } else {
                            // CL0s_ACK sent: this Port goes on with Transport Layer traffic until CL_OFF arrives
                            self.clx.st = ClxSt::None;
                            if self.clx_rx_off {
                                self.clx_enter_cl0s_rx();
                            }
                        }
                    } else {
                        self.clx.st = ClxSt::Ack { ack, left: nl, off, kind };
                    }
                }
                true
            }
            ClxSt::Off { left, kind } => {
                for &q in &ls {
                    self.lane[q].tx23.os(Os::ClOff);
                }
                if last {
                    if left == 1 {
                        if self.cfg.fault == fault::TXOFF_LATE {
                            self.clx_hold = Some((self.t_now + 300 * NS, kind));
                        } else {
                            self.clx_shutdown_tx(kind);
                        }
                    } else {
                        self.clx.st = ClxSt::Off { left: left - 1, kind };
                    }
                }
                true
            }
            ClxSt::ExitLfps { .. } | ClxSt::ExitIdle { .. } | ClxSt::RespWarm { .. } | ClxSt::RespLfps { .. } => {
                self.clx_exit_refill(l);
                true
            }
        }
    }

    /// The transmitter goes to electrical idle (after the last CL_OFF / ACK, within tTxOff); the Adapter enters CL0s / CL1 / CL2.
    fn clx_shutdown_tx(&mut self, kind: u8) {
        for l in 0..self.lanes_en() {
            if self.lane[l].tx23.fec_partial() {
                self.lane[l].tx23.pad_fec();
            }
            self.lane[l].tx_on = false;
            self.lane[l].tx23.stop_fec();
            self.lane[l].st = match kind {
                2 => AdapterState::Cl2,
                1 => AdapterState::Cl1,
                _ => AdapterState::Cl0s,
            };
        }
        let rx_off = kind != 0;
        // the requester shuts its receiver down on the CLx_ACK (CL1 / CL2); the responder on the CL_OFF
        let lfps_ok = self.t_now + if kind == 0 { T_ENTER_LFPS4_MIN } else { T_ENTER_LFPS1_MAX_G23 };
        self.clx.st = ClxSt::Low { kind, tx_off: true, rx_off, since: self.t_now, lfps_ok_at: lfps_ok };
        self.clx.low_kind = kind;
        self.clx.entered += 1;
        self.clx_note(format!("entered {}", ["CL0s", "CL1", "CL2"][kind as usize]));
        for l in 0..self.lanes_en() {
            self.events.push_back(LlEvent::AdapterState { lane: l as u8, state: self.lane[l].st });
        }
    }

    /// Receive side of the entry flow (called for every decoded item of lane 0).
    pub(super) fn clx_on_item23(&mut self, l: usize, it: &Rx23) {
        if l != 0 {
            return;
        }
        let Rx23::Os(o) = it else { return };
        if self.lane[0].st != AdapterState::Cl0 && !matches!(self.lane[0].st, AdapterState::Cl1 | AdapterState::Cl2 | AdapterState::Cl0s) {
            return;
        }
        let o = *o;
        match o {
            Os::Cl1Req | Os::Cl2Req => {
                let k = if o == Os::Cl2Req { 2 } else { 1 };
                self.clx.req_gap = self.t_now.saturating_sub(self.clx.req_rx_t);
                self.clx.req_rx_t = self.t_now;
                self.clx.req_rx_kind = k;
                self.clx_on_req(k)
            }
            Os::Cl2Ack | Os::Cl1Ack | Os::Cl0sAck => {
                if let ClxSt::Req(_) | ClxSt::NackReq(_) = self.clx.st
                    && self.clx_cross_slow.is_none()
                {
                    let off_n = if self.cfg.fault == fault::OFF_SHORT { 300 } else { 375 };
                    let (k, left) = match o {
                        Os::Cl2Ack => (2, off_n),
                        Os::Cl1Ack => (1, off_n),
                        _ => (0, off_n),
                    };
                    self.clx_note(format!("{} rx", o.name()));
                    // CLx_ACK: stop requesting, send 375 CL_OFF at once and shut the receiver down (CL1 / CL2)
                    if self.cfg.fault == fault::SLOW_OFF {
                        if self.clx_slow_off.is_none() {
                            self.clx_slow_off = Some((self.t_now + 2 * US, ClxSt::Off { left, kind: k }));
                        }
                        return;
                    }
                    self.clx.st = ClxSt::Off { left, kind: k };
                    if k != 0 {
                        for ll in 0..self.lanes_en() {
                            self.lane[ll].rx_on = false;
                        }
                    }
                    // drop pending request words so that the first CL_OFF goes out within tCLxResponse
                    for _ll in 0..self.lanes_en() {
                        
                    }
                }
            }
            Os::ClNack => {
                                if let ClxSt::Req(_) | ClxSt::NackReq(_) = self.clx.st
                    && self.clx_cross_slow.is_none()
                {
                    self.clx_note("CL_NACK rx".into());
                    self.clx.st = ClxSt::None;
                    self.clx.t_cl0 = self.t_now;
                    self.clx.nack_t = self.t_now;
                    for _ll in 0..self.lanes_en() {
                        
                    }
                }
            }
            Os::ClOff => {
                // the responder: shut the receiver down; CL0s_ACK senders go to CL0s (their transmitter stays on)
                if self.clx.st == ClxSt::None || matches!(self.clx.st, ClxSt::Ack { .. }) {
                    for ll in 0..self.lanes_en() {
                        self.lane[ll].rx_on = false;
                    }
                    self.clx.requested = None;
                    self.clx_rx_off = true;
                    if self.clx.st == ClxSt::None {
                        self.clx_enter_cl0s_rx();
                    }
                }
            }
            _ => {}
        }
    }

    fn clx_enter_cl0s_rx(&mut self) {
        self.clx_rx_off = false;
        self.clx.low_kind = 0;
        for ll in 0..self.lanes_en() {
            self.lane[ll].st = AdapterState::Cl0s;
            self.events.push_back(LlEvent::AdapterState { lane: ll as u8, state: AdapterState::Cl0s });
        }
        self.clx.entered += 1;
        self.clx.st = ClxSt::Low { kind: 0, tx_off: false, rx_off: true, since: self.t_now, lfps_ok_at: self.t_now + T_ENTER_LFPS5_MIN };
        self.clx_note("entered CL0s (RX)".into());
    }

    /// The response of a Port without a request of its own outstanding (or one that yields) to a request of `kind`: CLx_ACK, CL0s_ACK or CL_NACK (4.2.1.6.1.2).
    fn clx_response(&self, kind: u8) -> ClxSt {
        let ack_n = if self.cfg.fault == fault::ACK_SHORT { 300 } else { 375 };
        if kind == 2 && !self.objects(2) {
            ClxSt::Ack { ack: Os::Cl2Ack, left: ack_n, off: true, kind: 2 }
        } else if !self.objects(1) {
            ClxSt::Ack { ack: Os::Cl1Ack, left: ack_n, off: true, kind: 1 }
        } else if self.cfg.ll.cl0s_enable {
            ClxSt::Ack { ack: Os::Cl0sAck, left: 16, off: false, kind: 0 }
        } else {
            ClxSt::Ack { ack: Os::ClNack, left: 16, off: false, kind: 0 }
        }
    }

    fn clx_on_req(&mut self, kind: u8) {
        match self.clx.st {
            ClxSt::Req(_) if !self.clx.req_produced => {
                // this Port's own request is still behind the data in its transmit queue: it has sent none (4.2.1.6.1.2: "has already sent a request"), so the partner's request
                // is answered like any other and the unsent one is withdrawn
                self.clx.st = ClxSt::None;
                self.clx.requested = None;
                self.clx_note(format!("CL{kind}_REQ rx before this Port's request left: withdrawn"));
                self.clx_on_req(kind);
            }
            ClxSt::Req(mine) => {
                let nack16 = ClxSt::Ack { ack: Os::ClNack, left: 16, off: false, kind: 0 };
                if mine == kind && !self.cfg.ll.pm_secondary && self.cfg.fault != fault::CROSS_PRIMARY_ACKS {
                    // both requested the same state and this Port is not the secondary: reject, for as long as the partner's request arrives (4.2.1.6.1.2)
                    self.clx.st = if self.cfg.fault == fault::CROSS_NACK_SHORT { nack16 } else { ClxSt::NackReq(mine) };
                    self.clx_note(format!("CL{kind}_REQ rx while requesting CL{mine}: PM primary rejects"));
                } else if mine == kind {
                    // the secondary does not reject: it answers like any Port that is asked (acceptance when it has no objection)
                    let st = if self.cfg.fault == fault::CROSS_SECONDARY_NACKS { nack16 } else { self.clx_response(kind) };
                    if let ClxSt::Ack { ack, .. } = st {
                        self.clx_note(format!("CL{kind}_REQ rx while requesting CL{mine}: PM secondary answers {}", ack.name()));
                    }
                    if self.cfg.fault == fault::CROSS_SECONDARY_SLOW {
                        if self.clx_cross_slow.is_none() {
                            self.clx_cross_slow = Some((self.t_now + US, st));
                        }
                        return;
                    }
                    self.clx.requested = Some(255);
                    self.clx.st = st;
                } else if mine == 2 && kind == 1 {
                    self.clx.st = if self.cfg.fault == fault::CROSS_KIND_WRONG { nack16 } else { ClxSt::Ack { ack: Os::Cl1Ack, left: 375, off: true, kind: 1 } };
                    self.clx_note("CL1_REQ rx while requesting CL2: accept".into());
                } else if mine == 1 && kind == 2 && self.cfg.fault == fault::CROSS_KIND_WRONG {
                    self.clx.st = ClxSt::Ack { ack: Os::Cl2Ack, left: 375, off: true, kind: 2 };
                }
                // a CL2_REQ while requesting CL1: no response, the CL1_REQ goes on
            }
            ClxSt::None => {
                if self.clx.requested == Some(255) {
                    // an exchange this Port answered: the request Ordered Sets that are still arriving belong to it; one after a pause is a new request (a CL_NACK was not followed
                    // by a CL_OFF, so nothing else cleared the mark)
                    if self.clx.req_gap < T_CLX_CROSS_QUIET {
                        return;
                    }
                    self.clx.requested = None;
                }
                let st = self.clx_response(kind);
                if let ClxSt::Ack { ack, .. } = st {
                    if self.cfg.fault == fault::SLOW_ACK {
                        if self.clx_slow.is_none() { self.clx_slow = Some((self.t_now + 20 * US, st)) }
                        return;
                    }
                    self.clx_note(format!("REQ rx -> {}", ack.name()));
                    self.clx.requested = Some(255);
                }
                self.clx.st = st;
            }
            _ => {}
        }
    }

    // ---- low power: exit ------------------------------------------------------------------------------------------------------------------------

    /// Per-tick work while in CL0s / CL1 / CL2: LFPS detection, exit initiation.
    pub(super) fn clx_low_tick(&mut self, rx: &Pins) {
        let now = self.t_now;
        // LFPS reception: count cycles on lane 0
        let w = rx.lane[0];
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            if lvl && !self.clx.lfps_last {
                if self.clx.lfps_rx == 0 {
                    self.clx.lfps_rx_t0 = now;
                }
                self.clx.lfps_rx += 1;
            }
            self.clx.lfps_last = lvl;
            self.clx_lfps_seen_t = now;
        } else if self.clx.lfps_rx > 0 && now > self.clx_lfps_seen_t + 4 * TICK_G23_PS && !matches!(self.clx.st, ClxSt::RespWarm { .. } | ClxSt::RespLfps { .. }) {
            // a burst ended
        }
        match self.clx.st {
            ClxSt::Low { kind, tx_off, rx_off, since, lfps_ok_at } => {
                // exit initiated here
                if let Some(d) = self.cfg.clx_exit_delay {
                    let tx_side = tx_off;
                    if now >= since + d && now >= lfps_ok_at && (tx_side || kind != 0) && self.clx.lfps_rx == 0 {
                        self.clx_note("exit: LFPS".into());
                        self.clx.st = ClxSt::ExitLfps { cycles: 0, t0: now };
                        self.clx.lfps_tick = 0;
                        return;
                    }
                }
                // exit initiated by the partner: 2 LFPS cycles detected
                if self.clx.lfps_rx >= LFPS_DETECT_CYCLES && now >= lfps_ok_at {
                    if kind == 0 && !tx_off {
                        // CL0s (RX) side: its transmitter is on; it goes to Training when it sees SLOS (handled in the Rx path); enable the receiver after tCLxIdleRx
                        self.clx_rx_enable_at = Some(now + T_CLX_IDLE_RX_MIN + 40 * NS);
                        for ll in 0..self.lanes_en() {
                            self.lane[ll].st = AdapterState::Cl0;
                        }
                        self.clx.st = ClxSt::None;
                        self.clx.x0s = 3;
                        self.clx.x0s_sent = 0;
                        self.arm_deskew_rx();
                        for ll in 0..self.lanes_en() {
                            self.lane[ll].lat = [0; 8];
                            self.lane[ll].run = [0; 8];
                        }
                        self.clx.lfps_rx = 0;
                        self.clx_note("CL0s exit: responder".into());
                    } else {
                        let cl2 = kind == 2;
                        let warm = if cl2 { 100 * US } else { 10 * US };
                        self.clx.st = ClxSt::RespWarm { until: now + warm, cl2 };
                        self.clx_rx_enable_at = Some(now + T_CLX_IDLE_RX_MIN + 40 * NS);
                    }
                }
                let _ = rx_off;
            }
            ClxSt::RespWarm { until, .. } => {
                if now >= until {
                    self.clx.st = ClxSt::RespLfps { cycles: 0 };
                    self.clx.lfps_tick = 0;
                }
            }
            _ => {}
        }
    }

    /// Produce the next words of an exit flow on lane `l` (lane 0 sends the LFPS; every lane the SLOS afterwards).
    fn clx_exit_refill(&mut self, l: usize) {
        let now = self.t_now;
        let half = 3u64; // 3 ticks of 6.6 ns high and low: tPeriod 39.6 ns (Table 3-33: 20 .. 80 ns), duty 50 %
        match self.clx.st {
            ClxSt::ExitLfps { cycles, t0 } => {
                if l == 0 || true {
                    for k in 0..2 * half {
                        self.lane[l].tx23.lfps(k < half);
                    }
                }
                self.lane[l].tx_on = true;
                if l + 1 == self.lanes_en() {
                    let nc = cycles + 1;
                    // the burst lasts until the partner's LFPS is seen (and at least 16 cycles), at most tTrainingAbort2
                    // CL0s exit: a burst of 16 .. tLFPSDuration (2560 ns = 64 cycles); CL1 / CL2 exit: until the partner's LFPS is seen
                    let seen = self.clx.lfps_rx >= 1 || self.clx.low_kind == 0;
                    if nc >= LFPS_MIN_CYCLES_INIT && seen && nc >= 16 {
                        self.clx.st = ClxSt::ExitIdle { until: now + 100 * NS + 2 * half * TICK_G23_PS };
                    } else {
                        self.clx.st = ClxSt::ExitLfps { cycles: nc, t0 };
                    }
                }
            }
            ClxSt::RespLfps { cycles } => {
                for k in 0..2 * half {
                    self.lane[l].tx23.lfps(k < half);
                }
                self.lane[l].tx_on = true;
                if l + 1 == self.lanes_en() {
                    let nc = cycles + 1;
                    if nc >= if self.cfg.fault == fault::SHORT_RESP_LFPS { 2 } else { 8 } {
                        self.clx.st = ClxSt::ExitIdle { until: now + 100 * NS + 2 * half * TICK_G23_PS };
                    } else {
                        self.clx.st = ClxSt::RespLfps { cycles: nc };
                    }
                }
            }
            ClxSt::ExitIdle { until } => {
                // electrical idle for tPreData, then SLOS1 and Training.LOCK1
                if now < until {
                    self.lane[l].tx_on = false;
                    return;
                }
                if self.clx.low_kind == 0 {
                    self.clx_start_x0s(l);
                } else {
                    self.clx_start_training(l);
                }
            }
            _ => {}
        }
    }

    /// The receivers of a bonded pair expect the De-skew Ordered Set that ends the CL0s exit and load the lane seeds with it (4.3.1.5 item 3).
    fn arm_deskew_rx(&mut self) {
        if !(self.bonded && self.lanes_en() == 2) {
            return;
        }
        for l in 0..2 {
            let a = &mut self.lane[l];
            a.rx23.deskew_seed = Some(if l == 0 { crate::scr23::SEED_LANE0 } else { crate::scr23::SEED_LANE1 });
            a.rx23.deskew_need = if self.gn == Gen::G3 { 2 } else { 1 };
            a.rx23.deskew_cnt = 0;
        }
    }

    fn clx_start_x0s(&mut self, _l: usize) {
        for k in 0..self.lanes_en() {
            self.lane[k].tx_on = true;
            self.lane[k].rx_on = true;
            self.lane[k].lat = [0; 8];
            self.lane[k].run = [0; 8];
            self.lane[k].rx23.seeded = true;
        }
        self.clx.st = ClxSt::None;
        self.arm_deskew_rx();
        self.clx.x0s = 1;
        self.clx.x0s_t = self.t_now;
        self.clx.x0s_sent = 0;
        self.clx.lfps_rx = 0;
        self.clx_note("CL0s exit: SLOS1".into());
    }

    /// Produce the units of a CL0s exit on lane `l`; `false` = nothing special, the normal data path runs.
    pub(super) fn clx_x0s_refill(&mut self, l: usize) -> bool {
        let n = self.lanes_en();
        match self.clx.x0s {
            1 | 5 => {
                self.lane[l].tx23.slos(false);
                true
            }
            2 | 4 => {
                if self.clx.x0s == 2 && self.clx.x0s_sent == 0 {
                    // before the first TS2: new seed, RS-FEC activation, SSC (4.2.1.6.5.1.1 step 4)
                    self.lane[l].tx23.load_seed(crate::scr23::SEED_TRAIN);
                    if self.rsfec {
                        self.lane[l].tx23.start_fec();
                    }
                }
                self.lane[l].tx23.ts(Ts::new(true, 0, l as u8));
                if l + 1 == n {
                    self.clx.x0s_sent += 1;
                }
                true
            }
            _ => false,
        }
    }

    /// Items received during a CL0s exit (lane 0 drives the machine).
    pub(super) fn clx_x0s_on_item(&mut self, l: usize, it: &Rx23) {
        if l != 0 {
            return;
        }
        let g = self.gn;
        let tx_slos = if g == Gen::G2 { T_TX_SLOS_MIN_G2 } else { T_TX_SLOS_MIN_G3 };
        let n_ts2 = 16;
        match self.clx.x0s {
            1 => {
                if matches!(it, Rx23::Ts(t) if t.two) && self.lane[0].run[5] >= 2 {
                    // continue SLOS1 for tTxSLOS after the detection of 2 TS2, then send TS2
                    self.clx.x0s_t = self.t_now + tx_slos;
                    self.clx.x0s = 5;
                }
            }
            3 => {
                if matches!(it, Rx23::Slos { .. }) && self.lane[0].run[0] >= 3 {
                    self.clx.x0s = 4;
                    self.clx.x0s_sent = 0;
                }
            }
            _ => {}
        }
        if matches!(self.clx.x0s, 2 | 4) && self.lane[0].lat[5] >= 2 && self.clx.x0s_sent >= n_ts2 {
            // 2 TS2 received and 16 sent: back to CL0
            self.clx.x0s = 0;
            self.clx.t_cl0 = self.t_now;
            self.clx.exited += 1;
            for k in 0..self.lanes_en() {
                self.lane[k].st = AdapterState::Cl0;
                self.lane[k].tx_on = true;
                self.lane[k].rx_on = true;
                // a Symmetric Link sends the De-skew Ordered Set after the last TS2 and loads the lane seeds (4.2.1.6.5.1.1 step 5, 4.4.4, 4.3.1.5)
                self.lane[k].deskew_sent = false;
            }
            self.clx_note("CL0s exit: CL0".into());
        }
    }

    pub(super) fn clx_start_training(&mut self, l: usize) {
        let n = self.lanes_en();
        for k in 0..n {
            self.go_lock1(k);
            self.lane[k].tx_on = true;
            self.lane[k].rx_on = true;
            self.lane[k].t_enter = self.t_now;
            self.lane[k].lat = [0; 8];
        }
        let _ = l;
        self.clx.exit_slos_t = self.t_now;
        self.clx.st = ClxSt::None;
        self.clx.exited += 1;
        self.clx.t_cl0 = self.t_now;
        self.clx.lfps_rx = 0;
        self.clx.lfps_last = false;
        self.clx_note("exit: Training.LOCK1".into());
    }
}

impl Port {
    /// Test hooks (`#[doc(hidden)]`): the boundary tests of `tests/boundary_clx23.rs` drive the entry / exit machine at chosen instants, which the line unit grid never lands on.
    #[doc(hidden)]
    pub fn test_clx_tick(&mut self) {
        self.clx_tick();
    }

    #[doc(hidden)]
    pub fn test_clx_step(&mut self, rx: &Pins) {
        self.clx_step(rx);
    }

    #[doc(hidden)]
    pub fn test_clx_low_tick(&mut self, rx: &Pins) {
        self.clx_low_tick(rx);
    }

    #[doc(hidden)]
    pub fn test_clx_refill23(&mut self, l: usize) -> bool {
        self.clx_refill23(l)
    }

    #[doc(hidden)]
    pub fn test_clx_on_item23(&mut self, l: usize, it: &Rx23) {
        self.clx_on_item23(l, it);
    }

    #[doc(hidden)]
    pub fn test_clx_x0s_on_item(&mut self, l: usize, it: &Rx23) {
        self.clx_x0s_on_item(l, it);
    }

    /// The Transport Layer hold of the TXOFF_LATE defect: (end instant, CLx kind).
    #[doc(hidden)]
    pub fn test_clx_hold(&self) -> Option<(u64, u8)> {
        self.clx_hold
    }

    /// The instant the receivers are switched on again after an exit LFPS.
    #[doc(hidden)]
    pub fn test_clx_rx_enable_at(&self) -> Option<u64> {
        self.clx_rx_enable_at
    }

    /// The delayed response of the SLOW_ACK defect: (instant, state).
    #[doc(hidden)]
    pub fn test_clx_slow(&self) -> Option<(u64, ClxSt)> {
        self.clx_slow
    }

    /// The delayed first CL_OFF of the SLOW_OFF defect: (instant, state).
    #[doc(hidden)]
    pub fn test_clx_slow_off(&self) -> Option<(u64, ClxSt)> {
        self.clx_slow_off
    }
}
