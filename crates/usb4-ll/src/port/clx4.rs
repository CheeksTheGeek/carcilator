// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 low power states CL0s, CL1 and CL2 (USB4 4.2.1.6.2.2 entry, 4.2.1.6.5.1.2 CL0s exit, 4.2.1.6.5.4 CL1 / CL2 exit).
//!
//! Each Port initiates the entry of its own transmitters (126 CL_OFF Ordered Sets with Index 0t and the CLx State field, then one run of 126 per Re-timer on the Link with
//! its Index, then every transmitter off within tTxOff) and turns its receivers off when it sees CL_OFF with Index 0t on Lane 0. A Port whose transmitters are off and
//! whose receivers are on is in CL0s (TX); one whose receivers are off and whose transmitters are on is in CL0s (RX); a Port that has done both is in CL1 (or CL2, when both
//! CL_OFF carried 2t).
//!
//! CL0s exit: only the CL0s (TX) Port starts it: LFPS on Lane 0 until at least 16 cycles were sent and the CL0s_EXIT Ordered Set with Phase 00t arrived, then tPreData of idle,
//! then TS1 (Indication 2h, no SSC), TS2 (4h), TS3 (5h), TS4 on the CL0s_EXIT phases 01t, 02t, 10t of the CL0s (RX) Port, which keeps sending data and inserts 24 CL0s_EXIT at the
//! start of an RS-FEC block per phase. CL1 / CL2 exit: LFPS handshake and training from TS1 with the TxFFE Preset of before and no TxFFE negotiation.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C4St {
    None,
    /// Entry in progress.
    Entering { tx_kind: u8, rx_kind: u8, tx_sent: bool, rx_off: bool },
    /// CL0s (TX): this Port's transmitters are off since `since`, its receivers are on.
    Cl0sTx { kind: u8, since: u64 },
    /// CL0s (RX): this Port's receivers are off since `since`, its transmitters are on.
    Cl0sRx { kind: u8, since: u64 },
    /// CL1 / CL2 (`kind` 1 / 2): both directions off since `since`.
    Low { kind: u8, since: u64 },
    /// CL0s exit, initiating side (this Port's transmitters restart).
    X0sInit,
    /// CL0s exit, responding side (this Port's receivers restart).
    X0sResp,
    /// CL1 / CL2 exit: LFPS handshake and training running.
    Exiting,
}

/// CL0s exit state of this Port.
#[derive(Clone, Copy, Debug, Default)]
pub struct X0s {
    /// Initiator: 1 LFPS, 2 electrical idle (tPreData), 3 TS1, 4 TS2, 5 TS3, 6 TS4. Responder: 11 receiving LFPS, 12 waiting for the Training Sequences.
    pub st: u8,
    pub t0: u64,
    /// CL0s_EXIT phases received (initiator) / sent (responder), by phase 0 .. 3.
    pub phase_seen: [bool; 4],
    /// Responder: the lanes that saw the Training Sequence of each stage 1 .. 3 (index 0: TS4 with Counter Fh).
    pub ts_seen: [u8; 4],
    pub lfps_last_t: u64,
    /// Lanes that restart: the transmit lanes of an initiator, the receive lanes of a responder (bit per lane); a CL0s exit restarts all lanes, an asymmetric transition one.
    pub mask: u8,
    pub rmask: u8,
    /// TS4 Counter of a new transmitter that joins a running Link.
    pub ctr: u8,
    /// Initiator: both conditions to stop the LFPS held since, and the start of TS1.
    pub cond_t: u64,
    pub ts1_t: u64,
}

impl X0s {
    /// The receive lane the responder watches for LFPS: the lowest lane of the mask (Lane 0 on a CL0s exit).
    pub fn rlane(&self) -> usize {
        if self.rmask == 0 { 0 } else { self.rmask.trailing_zeros() as usize }
    }

    pub fn lfps_lane(&self) -> usize {
        if self.mask == 0 { 0 } else { self.mask.trailing_zeros() as usize }
    }
}

impl Port {
    pub(super) fn clx4_possible(&self) -> bool {
        self.gn == Gen::G4 && self.phase == Phase::Lanes && self.rec.is_none() && self.asym_st == AsymSt::None
    }

    /// The CLx State a Port without objections initiates (2 = CL2, 1 = CL1, 0 = none).
    fn clx4_kind(&self) -> u8 {
        if !self.objects(2) {
            2
        } else if !self.objects(1) {
            1
        } else {
            0
        }
    }

    fn all_lanes_cl0(&self) -> bool {
        self.lane.iter().take(self.n_lanes()).all(|l| l.st == AdapterState::Cl0)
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
                if !self.all_lanes_cl0() || now < self.lane[0].t_enter + delay || now < self.tl_busy_until || (self.tl_busy_until != 0 && !self.tl_tx.is_empty()) {
                    return;
                }
                let kind = self.clx4_kind();
                if kind != 0 {
                    self.clx4_send_cl_off(kind);
                }
            }
            C4St::Entering { tx_kind, rx_kind, tx_sent, rx_off } => {
                // the CL_OFF run is on the wire when every transmit queue has drained: the transmitters go off
                if !self.c4_tx_done && tx_sent && (0..self.n_lanes()).all(|l| self.lane[l].tx4.q.is_empty()) {
                    self.c4_tx_done = true;
                    for l in 0..self.lane.len() {
                        self.lane[l].tx_on = false;
                    }
                    self.ssc = false;
                    self.c4_off_t = now;
                }
                if self.c4_tx_done {
                    if rx_off {
                        let kind = if tx_kind == 2 && rx_kind == 2 { 2 } else { 1 };
                        self.clx4_enter_low(kind);
                    } else {
                        self.c4 = C4St::Cl0sTx { kind: tx_kind, since: self.c4_off_t };
                        self.clx4_cl0s_enter();
                    }
                }
            }
            C4St::Cl0sRx { since, .. } => {
                // a Port with its own entry to make initiates it one entry delay after it entered CL0s (RX) (CL0s (RX) to CL1 / CL2)
                if matches!(self.cfg.clx_delay, Some(d) if now >= since + d) && self.cfg.fault != fault::CL0S_STAY && self.clx4_kind() != 0 {
                    let k = self.clx4_kind();
                    self.clx4_send_cl_off(k);
                    return;
                }
                if rx.lane[0].kind == Kind::Lfps {
                    let all = (1u8 << self.n_lanes()) - 1;
                    self.x0s_resp_start(all);
                }
            }
            C4St::Cl0sTx { since, .. } => {
                let own = matches!(self.cfg.clx_exit_delay, Some(d) if now >= since + d);
                // LFPS may be enabled tEnterLFPS1 (400 ns .. 500 ns) after the transmitter went off (4.2.1.6.2.2)
                if own && now >= since + if self.cfg.fault == fault::CL0S_LFPS_EARLY { 100 * NS } else { T_ENTER_LFPS1_MAX_G23 } {
                    let mask = (1u8 << self.n_lanes()) - 1;
                    self.c4 = C4St::X0sInit;
                    self.x0s_init_start(mask);
                }
            }
            C4St::Low { since, .. } => {
                let lfps = rx.lane[0].kind == Kind::Lfps;
                // LFPS may be enabled tEnterLFPS1 (400 ns .. 500 ns) after the transmitters went off (4.2.1.6.2.2), also for an exit this Port starts at once
                let own = matches!(self.cfg.clx_exit_delay, Some(d) if now >= since + d) && now >= self.c4_off_t + T_ENTER_LFPS1_MAX_G23;
                if lfps || own {
                    self.clx4_exit(lfps);
                }
            }
            C4St::X0sInit | C4St::X0sResp | C4St::Exiting => {
                self.exit_watchdog();
            }
        }
    }

    fn clx4_cl0s_enter(&mut self) {
        self.c4_cl0s_in += 1;
        for l in 0..self.n_lanes() {
            self.lane[l].st = AdapterState::Cl0s;
            self.events.push_back(LlEvent::AdapterState { lane: l as u8, state: AdapterState::Cl0s });
        }
        let what = match self.c4 {
            C4St::Cl0sTx { kind, .. } => format!("gen4 CL0s (TX) entered, option CL{kind}"),
            C4St::Cl0sRx { kind, .. } => format!("gen4 CL0s (RX) entered, option CL{kind}"),
            _ => String::new(),
        };
        self.note(&what);
    }

    fn clx4_enter_low(&mut self, kind: u8) {
        let now = self.t_now;
        self.c4 = C4St::Low { kind, since: now };
        self.c4_entries += 1;
        self.log.push((now, format!("gen4 CL{kind} entered")));
        let st = if kind == 2 { AdapterState::Cl2 } else { AdapterState::Cl1 };
        for l in 0..self.n_lanes() {
            self.lane[l].st = st;
        }
        self.events.push_back(LlEvent::AdapterState { lane: 0, state: st });
    }

    fn clx4_send_cl_off(&mut self, kind: u8) {
        let n = self.n_lanes();
        let count = if self.cfg.fault == fault::CLX4_FEW_OFF { 125 } else { 126 };
        for l in 0..n {
            self.lane[l].tx4.os_sets(gen4::Ctl::ClOff(kind, 0), count);
            // one more run of 126 per Re-timer on the Link, with the Index of that Re-timer (4.2.1.6.2.2)
            for i in 1..=self.cfg.retimers {
                let idx = if self.cfg.fault == fault::CLX4_BAD_INDEX { 0 } else { i };
                self.lane[l].tx4.os_sets(gen4::Ctl::ClOff(kind, idx), 126);
            }
        }
        if self.cfg.fault == fault::CLX4_TXOFF_LATE {
            // three more valid RS-FEC blocks (3 x 63 Sets per lane, 207 ns) before the transmitters go off
            for _ in 0..3 {
                self.refill4(0);
            }
        }
        let (rx_kind, rx_off) = match self.c4 {
            C4St::Entering { rx_kind, rx_off, .. } => (rx_kind, rx_off),
            C4St::Cl0sRx { kind, .. } => (kind, true),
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
        let now = self.t_now;
        match self.c4 {
            C4St::None => {
                self.c4 = C4St::Cl0sRx { kind: state, since: now };
                self.clx4_cl0s_enter();
            }
            C4St::Entering { tx_kind, tx_sent, .. } => {
                self.c4 = C4St::Entering { tx_kind, rx_kind: state, tx_sent, rx_off: true };
            }
            C4St::Cl0sTx { kind, .. } => {
                // this Port's transmitters were off already: both directions are off now
                let k = if kind == 2 && state == 2 { 2 } else { 1 };
                self.clx4_enter_low(k);
            }
            _ => {}
        }
    }

    // ---- CL0s exit: initiating Port ---------------------------------------------------------------------------------------------------------------

    pub(super) fn x0s_init_start(&mut self, mask: u8) {
        let now = self.t_now;
        self.x0s = X0s { st: 1, t0: now.max(1), mask, ..X0s::default() };
        self.exit_t0 = if mask.count_ones() as usize == self.n_lanes() { now.max(1) } else { 0 };
        let ll = self.x0s.lfps_lane();
        self.lane[ll].lfps_ticks = 0;
        self.lane[ll].lfps_tx_cycles = 0;
        self.note("gen4 CL0s exit: LFPS");
    }

    /// The Ordered Set CL0s_EXIT with `phase` (0 .. 3 = 00t, 01t, 02t, 10t) arrived in a block.
    pub(super) fn x0s_on_phase(&mut self, phase: u8) {
        if self.c4 != C4St::X0sInit || phase > 3 {
            return;
        }
        self.x0s.phase_seen[phase as usize] = true;
        // 4.2.1.6.5.1.2 steps 4 .. 6: TS2 on 01t, TS3 on 02t, TS4 on 10t
        let before = self.x0s.st;
        match (before, phase) {
            (3, 1) => self.x0s.st = 4,
            (4, 2) => self.x0s.st = 5,
            (5, 3) => self.x0s.st = 6,
            _ => {}
        }
        let n = self.n_lanes().max(3);
        let mask = self.x0s.mask;
        if self.x0s.st == 4 && before == 3 {
            // PRTS7 is loaded when TS2 starts; the TS1 in the queue finishes first (a Training Sequence is never cut)
            for k in 0..n {
                if mask & (1 << k) != 0 {
                    self.lane[k].tx4.ts.load_prts(k);
                }
            }
        }
        if self.x0s.st == 6 && before != 6 && self.asym_st == AsymSt::None {
            for k in (0..n).filter(|k| mask & (1 << k) != 0) {
                let a = &mut self.lane[k];
                a.st = AdapterState::Training;
                a.sub = 3;
                a.sent = 0;
                a.ts4_counter = 0;
                a.ts4_started = false;
                a.ts4_last = false;
                a.ts_indication = 0;
            }
        }
    }

    /// Output of lane `l` while this Port restarts its transmitters; `None` when the normal lane datapath takes over (TS4, CL0).
    pub(super) fn x0s_init_tx(&mut self, l: usize) -> Option<Word> {
        let now = self.t_now;
        let tick = self.gn.tick_ps();
        if self.x0s.mask & (1 << l) == 0 {
            return None;
        }
        let ll = self.x0s.lfps_lane();
        match self.x0s.st {
            1 => {
                if l != ll {
                    return Some(Word::EI);
                }
                let half = (20 * NS + tick / 2) / tick;
                let t = self.lane[ll].lfps_ticks;
                let conds = self.lane[ll].lfps_tx_cycles >= LFPS_MIN_CYCLES_INIT && self.x0s.phase_seen[0];
                if conds && self.x0s.cond_t == 0 {
                    self.x0s.cond_t = now;
                }
                let hold = if self.cfg.fault == fault::X0S_LFPS_LATE { 5 * US } else { 0 };
                if t % (2 * half) == 0 && conds && now >= self.x0s.cond_t + hold {
                    // both conditions hold at the end of a cycle: stop (within tStopLFPS2) and return to electrical idle for tPreData
                    self.x0s.st = 2;
                    self.x0s.t0 = now;
                    for k in 0..self.lane.len() {
                        if self.x0s.mask & (1 << k) != 0 {
                            self.lane[k].tx_on = false;
                        }
                    }
                    return Some(Word::EI);
                }
                let lvl = (t / half) % 2 == 0;
                self.lane[ll].lfps_ticks = t + 1;
                if lvl && t % (2 * half) == 0 {
                    self.lane[ll].lfps_tx_cycles += 1;
                }
                Some(Word::lfps(lvl))
            }
            2 => {
                if now < self.x0s.t0 + if self.cfg.fault == fault::G4_PREDATA { 300 * NS } else { 100 * NS } {
                    return Some(Word::EI);
                }
                // TS1 with Indication 2h, no SSC, on every enabled transmitter, the TxFFE Preset of before
                self.x0s.st = 3;
                self.x0s.ts1_t = now;
                for k in 0..self.lane.len() {
                    if self.x0s.mask & (1 << k) != 0 {
                        self.lane[k].tx4 = LaneTx4::new(k);
                        self.lane[k].tx_on = true;
                    }
                }
                if self.asym_st == AsymSt::None {
                    self.ssc = false;
                }
                self.note("gen4 CL0s exit: TS1");
                self.x0s_init_tx(l)
            }
            3..=5 => {
                if !self.lane[l].tx_on {
                    return Some(Word::EI);
                }
                if self.x0s.st == 3 && self.cfg.fault == fault::X0S_TS_EARLY && now >= self.x0s.ts1_t + 100 * NS {
                    self.x0s.st = 4;
                    for k in 0..self.n_lanes() {
                        self.lane[k].tx4.ts.load_prts(k);
                    }
                }
                if self.lane[l].tx4.q.is_empty() {
                    let (kind, ind) = match self.x0s.st {
                        3 => (TsKind::Ts1, 2),
                        4 => (TsKind::Ts2, 4),
                        _ => (TsKind::Ts3, 5),
                    };
                    self.lane[l].tx4.ts(kind, ind);
                }
                Some(self.lane[l].tx4.q.pop_front().unwrap_or(Word::EI))
            }
            6 | 7 if self.asym_st != AsymSt::None => Some(self.asym_new_tx_ts4(l)),
            _ => None,
        }
    }

    // ---- CL0s exit: responding Port ---------------------------------------------------------------------------------------------------------------

    pub(super) fn x0s_resp_start(&mut self, rmask: u8) {
        let now = self.t_now;
        self.c4 = C4St::X0sResp;
        self.x0s = X0s { st: 11, t0: now.max(1), lfps_last_t: now, rmask, ..X0s::default() };
        self.exit_t0 = if rmask.count_ones() as usize == self.n_lanes() { now.max(1) } else { 0 };
        self.x0s_os_from = if self.cfg.fault == fault::X0S_RESP_SLOW { now + 20 * US } else { 0 };
        self.x0s_os = Some(0);
        self.x0s.phase_seen[0] = true;
        self.note("gen4 CL0s exit: LFPS detected");
    }

    /// Every step while the responder runs: the end of the LFPS burst re-enables the receivers tCLxIdleRx later in training mode (PAM2, no descrambling).
    pub(super) fn x0s_resp_lfps(&mut self, w: &Word) {
        if self.c4 != C4St::X0sResp || self.x0s.st != 11 {
            return;
        }
        if w.kind == Kind::Lfps {
            self.x0s.lfps_last_t = self.t_now;
        } else if self.t_now > self.x0s.lfps_last_t + 4 * TICK_G4_PS {
            self.x0s.st = 12;
            self.g4_rx_on_at = Some(self.t_now + T_CLX_IDLE_RX_MIN + 20 * NS);
            for k in 0..self.lane.len() {
                if self.x0s.rmask & (1 << k) != 0 {
                    self.lane[k].rx4.deactivate();
                    self.lane[k].rx4.reset_ts_checker();
                }
            }
            if self.asym_st == AsymSt::None {
                self.pending_shares = [None, None, None];
            }
        }
    }

    /// A Training Sequence of the initiator was received on lane `l` of the responder.
    pub(super) fn x0s_resp_ts(&mut self, l: usize, kind: TsKind, value: u8) {
        let stage = match (kind, value) {
            (TsKind::Ts1, 2) => 1,
            (TsKind::Ts2, 4) => 2,
            (TsKind::Ts3, 5) => 3,
            _ => 0,
        };
        let n = self.n_lanes();
        let all = self.x0s.rmask;
        if stage != 0 {
            self.x0s.ts_seen[stage] |= 1 << l;
            if self.x0s.ts_seen[stage] == all && !self.x0s.phase_seen[stage] && self.x0s.phase_seen[stage - 1] {
                self.x0s.phase_seen[stage] = true;
                if !(self.cfg.fault == fault::X0S_SKIP_PHASE && stage == 1) {
                    self.x0s_os = Some(stage as u8);
                    self.x0s_os_from = 0;
                }
            }
        }
        if kind == TsKind::Ts4 && value == 15 {
            self.x0s.ts_seen[0] |= 1 << l;
            if self.asym_st == AsymSt::None {
                self.lane[l].rx4.activate(n);
                if self.x0s.ts_seen[0] == all {
                    self.x0s_resp_done();
                }
            } else {
                // a receiver that joins a running Link: it takes part from the De-skew Block on, over one lane more than before
                let nn = self.nrx_v() + 1;
                self.lane[l].rx4.activate_at_block(nn);
            }
        }
    }

    fn x0s_resp_done(&mut self) {
        self.c4 = C4St::None;
        self.c4_cl0s_out += 1;
        self.exit_t0 = 0;
        for k in 0..self.n_lanes() {
            self.lane[k].st = AdapterState::Cl0;
            self.lane[k].rx_on = true;
            self.lane[k].t_enter = self.t_now;
            self.events.push_back(LlEvent::AdapterState { lane: k as u8, state: AdapterState::Cl0 });
        }
        self.note("gen4 CL0s exit complete (responder)");
    }

    // ---- CL1 / CL2 exit ---------------------------------------------------------------------------------------------------------------------------

    fn clx4_exit(&mut self, by_lfps: bool) {
        let now = self.t_now;
        let kind = if let C4St::Low { kind, .. } = self.c4 { kind } else { 1 };
        self.log.push((now, format!("gen4 CLx exit ({})", if by_lfps { "LFPS" } else { "internal" })));
        let n = self.lane.len();
        for l in 0..n {
            self.lane[l] = LaneAd::new(l);
        }
        self.g4_flow = [G4Flow { req_sent: true, done_seen: true, complete: true }; 3];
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
        self.exit_t0 = now.max(1);
        // a Port that exits because of the partner's LFPS sends its first LFPS within tWarmUpCL1 / tWarmUpCL2 (defined here: 10 us / 100 us, below the 21 us / 250 us maxima)
        self.g4_lfps_hold = if by_lfps {
            let w = if self.cfg.fault == fault::CLX4_SLOW_WARMUP {
                2 * T_WARMUP_CL1_MAX
            } else if kind == 2 {
                100 * US
            } else {
                10 * US
            };
            now + w
        } else {
            0
        };
        self.start_lanes();
    }

    /// CL0 again after an exit.
    pub(super) fn clx4_done(&mut self) {
        match self.c4 {
            C4St::Exiting => {
                self.c4 = C4St::None;
                self.c4_exits += 1;
                self.rec_restarted = false;
                self.exit_t0 = 0;
                self.log.push((self.t_now, "gen4 CLx exit complete".into()));
            }
            C4St::X0sInit => {
                self.c4 = C4St::None;
                self.c4_cl0s_out += 1;
                self.exit_t0 = 0;
                self.note("gen4 CL0s exit complete (initiator)");
            }
            _ => {}
        }
    }

    /// tTrainingError / tTrainingAbort2 of a Gen 4 CLx exit (4.2.1.6.5.1.2, 4.2.1.6.5.4, Table 4-67): the Port that is not in CL0 by then initiates Gen 4 Link Recovery
    /// (Enable Gen 4 Link Recovery = 1) or disconnects tTrainingAbort2 after the exit started.
    fn exit_watchdog(&mut self) {
        if self.exit_t0 == 0 || self.cfg.comp.is_some() {
            return;
        }
        let el = self.t_now - self.exit_t0;
        let te = if self.cfg.fault == fault::TE_EARLY { 300 * US } else { self.cfg.t_training_error };
        if self.cfg.ll.enable_gen4_recovery {
            if el >= te && self.cfg.fault != fault::TE_NEVER && self.rec.is_none() {
                self.note("gen4 CLx exit: tTrainingError expired, Link Recovery");
                self.exit_to += 1;
                self.err_log.push(LlErr::Te);
                self.events.push_back(LlEvent::ErrLink(LlErr::Te));
                self.exit_t0 = 0;
                // the transmitters go on with the Training Sequences of the exit until the Link Recovery turns them off (4.4.7)
                self.start_recovery_from_training();
            }
        } else if el >= self.cfg.scaled(T_TRAINING_ABORT2_MIN) && self.cfg.fault != fault::NO_ABORT {
            self.note("gen4 CLx exit: tTrainingAbort2 expired");
            self.exit_t0 = 0;
            self.c4 = C4St::None;
            self.disconnect();
        }
    }
}

/// Test hooks: the CLx state machines' entry points with their state set from outside (tests/boundary_port.rs).
impl Port {
    #[doc(hidden)]
    pub fn test_clx4_possible(&self) -> bool {
        self.clx4_possible()
    }

    #[doc(hidden)]
    pub fn test_x0s_on_phase(&mut self, phase: u8) {
        self.x0s_on_phase(phase);
    }

    #[doc(hidden)]
    pub fn test_x0s_init_tx(&mut self, l: usize) -> Option<Word> {
        self.x0s_init_tx(l)
    }

    #[doc(hidden)]
    pub fn test_x0s_resp_start(&mut self, rmask: u8) {
        self.x0s_resp_start(rmask);
    }

    #[doc(hidden)]
    pub fn test_x0s_resp_lfps(&mut self, w: &Word) {
        self.x0s_resp_lfps(w);
    }

    #[doc(hidden)]
    pub fn test_x0s_resp_ts(&mut self, l: usize, kind: TsKind, value: u8) {
        self.x0s_resp_ts(l, kind, value);
    }

    /// Run the exit watchdog with the exit having started at `exit_t0` (0: no exit running).
    #[doc(hidden)]
    pub fn test_exit_watchdog(&mut self, exit_t0: u64) {
        self.exit_t0 = exit_t0;
        self.exit_watchdog();
    }

    /// (receivers on at, a Sharing state is pending, first OS from, exit start, the CL0s_EXIT phase to send).
    #[doc(hidden)]
    pub fn test_x0s_vars(&self) -> (Option<u64>, bool, u64, u64, Option<u8>) {
        (self.g4_rx_on_at, self.pending_shares.iter().any(|s| s.is_some()), self.x0s_os_from, self.exit_t0, self.x0s_os)
    }

    #[doc(hidden)]
    pub fn test_ssc(&self) -> bool {
        self.ssc
    }

    #[doc(hidden)]
    pub fn test_set_ssc(&mut self, v: bool) {
        self.ssc = v;
    }

    #[doc(hidden)]
    pub fn test_set_pending_share(&mut self) {
        self.pending_shares[0] = Some(Vec::new());
    }
}

impl Port {
    #[doc(hidden)]
    pub fn test_clx4_tick(&mut self, rx: &Pins) {
        self.clx4_tick(rx);
    }
}

impl Port {
    /// The instant the transmitters of the Gen 4 CLx entry went off.
    #[doc(hidden)]
    pub fn test_c4_off_t(&self) -> u64 {
        self.c4_off_t
    }
}
