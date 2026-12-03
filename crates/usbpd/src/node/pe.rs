// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Protocol Layer receive / retry side and the Policy Engine of [`Node`].

use super::*;
use crate::msg::{epr, svdm};

const SRC_5V: u32 = 5000;
/// The VESA DisplayPort SVID (USB PD 8.4 and the DisplayPort Alt Mode specification).
pub const DP_SVID: u16 = 0xFF01;

impl Node {
    // ---- protocol layer ----------------------------------------------------------------------------------------------------------------

    pub(super) fn on_msg_frame(&mut self, t: Ps, t_end: Ps, m: Msg) {
        let pos = pos_of(m.sop);
        self.last_traffic = t_end;
        if m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC {
            let mut hit = self.infl.as_ref().is_some_and(|i| i.id == m.hdr.id && i.msg.sop == m.sop && i.timer.is_some());
            if hit && self.has(Fault::IgnoreFirstGoodCrc) && !self.ignored_gc {
                self.ignored_gc = true;
                hit = false;
            }
            if hit {
                let inf = self.infl.take().unwrap();
                if !self.has(Fault::IdStuck) {
                    self.txid[pos] = (inf.id + 1) & 7;
                }
                self.on_tx_ok(t, t_end, inf.msg);
            }
            return;
        }
        if m.sop != Sop::Sop {
            return;
        }
        if !self.has(Fault::NoGoodCrc) {
            let mut id = m.hdr.id;
            if self.has(Fault::GoodCrcWrongId) {
                id = (id + 1) & 7;
            }
            let gap = if self.has(Fault::GoodCrcLate) { 400 * US } else { self.cfg.good_crc_gap };
            self.pending_gc = Some((t_end + gap, id, m.sop));
        }
        let is_soft = m.hdr.is_control() && m.hdr.mtype == ctl::SOFT_RESET;
        if self.rxid[pos] == Some(m.hdr.id) && !is_soft && !self.has(Fault::DuplicateProcessed) {
            self.note(t, "rx duplicate dropped");
            return;
        }
        self.rxid[pos] = Some(m.hdr.id);
        self.partner_rev = m.hdr.rev.max(1);
        self.pe_msg(t, t_end, m);
    }

    pub(super) fn pl_timers(&mut self, t: Ps) {
        let Some(inf) = &self.infl else { return };
        let Some(due) = inf.timer else { return };
        if t < due {
            self.arm(due);
            return;
        }
        let max = if self.has(Fault::TooManyRetries) { 4 } else { t::N_RETRY };
        if inf.retries < max {
            let mut inf = self.infl.take().unwrap();
            inf.retries += 1;
            inf.timer = None;
            let mut m = inf.msg.clone();
            if self.has(Fault::RetryNewId) {
                inf.id = (inf.id + 1) & 7;
                m.hdr.id = inf.id;
            }
            self.infl = Some(Inflight { msg: m.clone(), ..inf });
            self.txq.push_front(Job { msg: m, earliest: due + 50 * US, ams_start: false, retry: true });
            self.arm(due + 50 * US);
        } else {
            let inf = self.infl.take().unwrap();
            let pos = pos_of(inf.msg.sop);
            self.txid[pos] = (inf.id + 1) & 7;
            self.note(t, "tx failed after the retries");
            self.on_tx_fail(t, inf.msg);
        }
    }

    // ---- policy engine ---------------------------------------------------------------------------------------------------------------------

    fn src_caps(&self) -> Vec<u32> {
        let mut v: Vec<Pdo> = self.cfg.src_pdos.clone();
        if self.has(Fault::BadCapsOrder) && v.len() > 1 {
            v.swap(0, 1);
        }
        if self.has(Fault::DuplicateVoltagePdo) && v.len() > 1 {
            v.insert(2, v[1]);
        }
        let mut o: Vec<u32> = v.iter().map(|p| p.to_u32()).collect();
        if let Some(Pdo::Fixed { flags, peak, mv50, ma10 }) = v.first().copied() {
            let mut f = flags | msg::PDO_FLAG_UNCHUNKED;
            if self.cfg.epr {
                f |= msg::PDO_FLAG_EPR;
            }
            if self.cfg.tc.role == PortRole::Drp {
                f |= msg::PDO_FLAG_DRP | msg::PDO_FLAG_DRD;
            }
            let _ = (flags, peak);
            o[0] = Pdo::Fixed { flags: f & !msg::PDO_FLAG_UNCHUNKED, peak, mv50, ma10 }.to_u32();
        }
        o
    }

    fn send_caps(&mut self, t: Ps) {
        self.caps_count += 1;
        let o = self.src_caps();
        self.data(t, dat::SOURCE_CAP, o, false);
        self.s = S::SrcWaitReq(Ps::MAX);
    }

    fn become_ready(&mut self, t: Ps) {
        self.s = S::Ready;
        self.t_ready.get_or_insert(t);
        self.last_ams_end = t;
    }

    /// A message of ours was acknowledged with a GoodCRC.
    fn on_tx_ok(&mut self, t: Ps, t_end: Ps, m: Msg) {
        let mt = m.hdr.mtype;
        if m.hdr.is_control() {
            match (mt, self.s) {
                (ctl::ACCEPT, _) if self.soft_reset_pending => {
                    self.soft_reset_pending = false;
                    if self.pr_src {
                        let at = t + 30 * MS;
                        self.s = S::SrcStartup(at);
                        self.arm(at);
                    } else {
                        self.s = S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP));
                    }
                }
                (ctl::ACCEPT, S::SoftWait(_)) => {}
                (ctl::ACCEPT, _) if self.swap_kind.is_some() => self.swap_accept_acked(t, t_end),
                (ctl::ACCEPT, S::SrcWaitReq(_) | S::Ready) if self.req_pos != 0 => {
                    let wait = self.pick(t::T_SRC_TRANSITION);
                    let wait = if self.has(Fault::EarlyPsRdy) { 10 * MS } else { wait };
                    self.accept_gc_t = t_end;
                    self.s = S::SrcTransition(t_end + wait);
                    self.arm(t_end + wait);
                }
                (ctl::PS_RDY, S::SrcPsRdy(_)) => {
                    self.become_ready(t);
                    self.req_pos = 0;
                    self.maybe_sink_tx_ok(t);
                }
                (ctl::PS_RDY, S::PrOldSrcOff(_)) => {
                    let by = t + self.pick(t::T_PS_SOURCE_ON);
                    self.s = S::PrOldSrcWaitOn(by);
                    self.arm(by);
                }
                (ctl::PS_RDY, S::PrNewSrcSettle(_)) => {
                    self.tc.hold = false;
                    self.swap_kind = None;
                    let at = t + t::T_SWAP_SOURCE_START_MIN + 3 * MS;
                    self.s = S::SwapSourceStart(at);
                    self.arm(at);
                }
                (ctl::DATA_RESET_COMPLETE, S::DrRun) => {
                    self.dr = None;
                    self.dr_done += 1;
                    self.become_ready(t);
                }
                (ctl::PS_RDY, S::VcOn(_)) => {
                    let by = t + self.pick(t::T_VCONN_SOURCE_TIMEOUT);
                    let _ = by;
                    self.swap_kind = None;
                    self.become_ready(t);
                }
                (ctl::SOFT_RESET, _) => {
                    let by = t + self.pick(t::T_SENDER_RESPONSE);
                    self.s = S::SoftWait(by);
                    self.arm(by);
                }
                (ctl::GET_SOURCE_CAP | ctl::GET_SINK_CAP | ctl::DR_SWAP | ctl::PR_SWAP | ctl::VCONN_SWAP | ctl::GET_SOURCE_CAP_EXT | ctl::FR_SWAP | ctl::DATA_RESET, S::WaitResp(a, _)) => {
                    let by = t + self.pick(t::T_SENDER_RESPONSE);
                    self.s = S::WaitResp(a, by);
                    self.arm(by);
                }
                (ctl::ACCEPT | ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED | ctl::PS_RDY, S::Ready) => {}
                (ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED, _) => {
                    if self.pr_src && self.contract.is_none() && matches!(self.s, S::SrcWaitReq(_)) {
                        self.s = S::SrcWaitReq(Ps::MAX);
                    } else if self.s != S::Ready && !matches!(self.s, S::SnkWaitCaps(_)) {
                        self.become_ready(t);
                    }
                    self.maybe_sink_tx_ok(t);
                }
                _ => {}
            }
        } else if m.hdr.is_data() {
            match mt {
                dat::SOURCE_CAP => {
                    let by = t + self.pick(t::T_SENDER_RESPONSE);
                    self.s = S::SrcWaitReq(by);
                    self.arm(by);
                }
                dat::REQUEST | dat::EPR_REQUEST => {
                    let by = t + self.pick(t::T_SENDER_RESPONSE);
                    self.s = S::SnkWaitAccept(by);
                    self.arm(by);
                }
                dat::VENDOR_DEFINED => {
                    if let S::WaitResp(a, _) = self.s {
                        let by = t + self.pick(t::T_VDM_SENDER_RESPONSE);
                        self.s = S::WaitResp(a, by);
                        self.arm(by);
                    }
                }
                dat::EPR_MODE => {
                    let d = (m.objs[0] >> 24) as u8;
                    if d == epr::ENTER {
                        let by = t + self.pick(t::T_SENDER_RESPONSE);
                        self.s = S::WaitResp(Ams::EnterEpr, by);
                        self.arm(by);
                    } else if d == epr::ENTER_ACK {
                        // the Source goes on with the cable check and Enter Succeeded
                        let at = t + 20 * MS;
                        self.s = S::EprWaitSucceeded(at);
                        self.arm(at);
                    } else if d == epr::ENTER_SUCCEEDED {
                        // the Source is in EPR Mode: it sends EPR_Source_Capabilities, never Source_Capabilities (PD 7.30.2, 7.30.5)
                        self.epr_mode = true;
                        self.pending_epr_caps = true;
                        self.become_ready(t);
                        self.arm(t + MS);
                    }
                }
                _ => {}
            }
        } else if m.ext.is_some() {
            if m.hdr.mtype == ext::EPR_SOURCE_CAP {
                let by = t + self.pick(t::T_SENDER_RESPONSE);
                self.s = S::SrcWaitReq(by);
                self.arm(by);
            }
        }
    }

    fn on_tx_fail(&mut self, t: Ps, m: Msg) {
        match self.s {
            S::SrcWaitReq(_) if m.hdr.mtype == dat::SOURCE_CAP => {
                if self.caps_count >= t::N_CAPS_COUNT {
                    self.s = S::Idle;
                } else {
                    let at = t + self.pick(t::T_TYPEC_SEND_SOURCE_CAP);
                    self.s = S::SrcCapsRetry(at);
                    self.arm(at);
                }
            }
            S::Hr(..) => {}
            _ => {
                self.soft_reset_start(t);
            }
        }
    }

    fn soft_reset_start(&mut self, t: Ps) {
        self.txid[0] = 0;
        self.rxid[0] = None;
        let h = self.hdr(ctl::SOFT_RESET, Sop::Sop);
        let id = if self.has(Fault::SoftResetId) { 1 } else { 0 };
        self.txid[0] = id;
        self.queue(t, Sop::Sop, Msg::control(Sop::Sop, h), false, 0);
        self.s = S::SoftWait(Ps::MAX);
    }

    fn maybe_sink_tx_ok(&mut self, _t: Ps) {}

    /// Called from `eval` at every step: deadlines of the policy engine and the script.
    pub(super) fn pe_timers(&mut self, t: Ps) {
        if !self.attached() {
            return;
        }
        if let Some(at) = self.bist_carrier_at {
            if t >= at && self.tx.is_none() && self.pending_gc.is_none() {
                self.bist_carrier_at = None;
                self.start_carrier(t);
            } else {
                self.arm(at);
            }
        }
        // Rp back to SinkTxOK at the end of an AMS (Source)
        if self.pr_src && self.tc.rp() == RpLevel::A15 && self.s == S::Ready && self.txq.is_empty() && self.infl.is_none() && self.tx.is_none() && !self.has(Fault::NoSinkTxOk) {
            self.tc.set_rp(self.cfg.tc.rp);
            self.rp_ng_at = None;
        }
        // Fast Role Swap, New Source: sources vSafe5V as soon as VBUS is at or below vSafe5V (max) (PD 10.4.1)
        if self.frs_hit && !self.pr_src && !self.vbus_pinned && self.vbus_seen <= 5500 {
            self.vbus_out = SRC_5V;
            self.vbus_pinned = true;
        } else if self.frs_hit && !self.pr_src && !self.vbus_pinned {
            self.arm(t + US);
        }
        // PD starts when the Source sees vSafe5V
        if self.tc.st == St::AttachedSrc && self.s == S::Idle && self.cfg.pd && self.vbus_out == 0 && self.tc.vbus_ovr.is_none() {
            // wait until the Type-C machine applied VBUS
        }
        if self.tc.st == St::AttachedSrc && self.s == S::Idle && self.cfg.pd {
            if self.vbus_seen >= typec::t::VSAFE5V_MIN_MV {
                let at = t + if self.has(Fault::LateSourceCap) { 400 * MS } else { 30 * MS + self.rng.next_u64() % (60 * MS) };
                self.vbus_ready_t = Some(t);
                self.s = S::SrcStartup(at);
                self.arm(at);
            }
        }
        // the Source supplies VBUS as the Type-C machine says unless a contract changed the voltage
        if self.tc.st == St::AttachedSrc && self.s != S::Idle && !matches!(self.s, S::Hr(..)) {
            // vbus_out follows the state machine until the first contract
        }
        if self.tc.st == St::AttachedSrc && self.contract.is_none() && !matches!(self.s, S::Hr(..) | S::PrOldSrcOff(_) | S::PrOldSrcWaitOn(_) | S::PrNewSrcWaitOff(_) | S::PrNewSrcSettle(_)) {
            let v = if self.tc.vbus_ovr == Some(false) { 0 } else if self.tc_vbus_on() { SRC_5V } else { 0 };
            if self.vbus_out != v && !self.vbus_pinned {
                self.vbus_out = v;
            }
        }
        match self.s {
            S::SrcStartup(at) | S::SrcCapsRetry(at) => {
                if t >= at {
                    self.s = S::Idle;
                    self.send_caps(t);
                } else {
                    self.arm(at);
                }
            }
            S::SrcWaitReq(by) if by != Ps::MAX => {
                if t >= by {
                    self.note(t, "SenderResponseTimer expired (no Request)");
                    self.send_hard_reset(t);
                } else {
                    self.arm(by);
                }
            }
            S::SrcTransition(at) => {
                if t >= at {
                    let c = self.contract_pending.clone().unwrap_or_default();
                    self.vbus_out = c.mv;
                    self.vbus_pinned = true;
                    self.contract = Some(c);
                    self.contract_t = Some(t);
                    if !self.has(Fault::NoPsRdy) {
                        self.ctl(t, ctl::PS_RDY, false);
                    }
                    self.s = S::SrcPsRdy(Ps::MAX);
                } else {
                    self.arm(at);
                }
            }
            S::SnkWaitCaps(by) => {
                if t >= by {
                    self.note(t, "SinkWaitCapTimer expired");
                    if self.has(Fault::NoHardResetOnTimeout) {
                        self.s = S::SnkWaitCaps(t + 10 * MS * 1000);
                    } else {
                        self.send_hard_reset(t);
                    }
                } else {
                    self.arm(by);
                }
            }
            S::SnkWaitAccept(by) => {
                if t >= by {
                    self.send_hard_reset(t);
                } else {
                    self.arm(by);
                }
            }
            S::SnkWaitPsRdy(by) => {
                if t >= by {
                    self.note(t, "PSTransitionTimer expired");
                    if self.has(Fault::NoHardResetOnTimeout) {
                        self.s = S::SnkWaitPsRdy(Ps::MAX);
                    } else {
                        self.send_hard_reset(t);
                    }
                } else if by != Ps::MAX {
                    self.arm(by);
                }
            }
            S::WaitResp(_, by) if by != Ps::MAX => {
                if t >= by {
                    self.note(t, "SenderResponseTimer expired in an AMS");
                    self.become_ready(t);
                } else {
                    self.arm(by);
                }
            }
            S::SoftWait(by) if by != Ps::MAX => {
                if t >= by {
                    self.send_hard_reset(t);
                } else {
                    self.arm(by);
                }
            }
            S::EprWaitSucceeded(at) => {
                if t >= at {
                    self.s = S::Idle;
                    self.data(t, dat::EPR_MODE, vec![msg::eprmdo(epr::ENTER_SUCCEEDED, 0)], false);
                    self.s = S::Idle;
                    self.s = S::Ready;
                    self.pending_epr_caps = true;
                } else {
                    self.arm(at);
                }
            }
            S::PrOldSrcOff(at) => {
                if t >= at {
                    if !self.has(Fault::PrSwapKeepVbus) {
                        self.vbus_out = 0;
                        self.vbus_pinned = true;
                    }
                    if !self.has(Fault::NoPrsPsRdyOld) {
                        self.ctl(t, ctl::PS_RDY, false);
                    }
                    self.s = S::PrOldSrcOff(Ps::MAX);
                } else {
                    self.arm(at);
                }
            }
            S::PrOldSrcWaitOn(by) => {
                if t >= by {
                    self.send_hard_reset(t);
                } else {
                    self.arm(by);
                }
            }
            S::PrNewSrcWaitOff(by) => {
                if t >= by {
                    self.send_hard_reset(t);
                } else {
                    self.arm(by);
                }
            }
            S::SwapSourceStart(at) => {
                if t >= at {
                    self.contract = None;
                    self.caps_count = 0;
                    self.s = S::Idle;
                    self.send_caps(t);
                } else {
                    self.arm(at);
                }
            }
            S::VcWaitPsRdy(by) => {
                if t >= by {
                    self.become_ready(t);
                } else {
                    self.arm(by);
                }
            }
            S::FrsWaitSwap(by) => {
                if t >= by {
                    self.note(t, "tFRSResponse expired: ErrorRecovery");
                    self.tc.direct_error_recovery(t);
                } else {
                    self.arm(by);
                }
            }
            S::FrsInit(at) => {
                if t >= at {
                    if !self.has(Fault::NoFrSwap) {
                        self.ctl(t, ctl::FR_SWAP, false);
                    }
                    self.s = S::WaitResp(Ams::FrSwap, Ps::MAX);
                } else {
                    self.arm(at);
                }
            }
            S::FrsNewSinkPsRdy(at) => {
                if t >= at {
                    // the New Sink's PS_RDY carries the Sink role (PD 10.4)
                    self.pr_src = false;
                    if !self.has(Fault::NoPrsPsRdyOld) {
                        self.ctl(t, ctl::PS_RDY, false);
                    }
                    self.s = S::PrOldSrcOff(Ps::MAX);
                } else {
                    self.arm(at);
                }
            }
            S::Hr(ph, at) => self.hr_step(t, ph, at),
            S::DrRun => self.dr_step(t),
            S::Ready => {
                if self.pending_epr_caps && self.txq.is_empty() && self.infl.is_none() {
                    self.pending_epr_caps = false;
                    self.send_epr_caps(t);
                    return;
                }
                self.keep_alive(t);
                self.run_script(t);
            }
            _ => {}
        }
    }

    /// BIST Carrier Mode: a continuous alternating 1 / 0 BMC bit stream, not a packet, for 45 ms (tBISTContMode 30 .. 60 ms).
    fn start_carrier(&mut self, t: Ps) {
        let ui = self.cfg.ui;
        let n = (45 * MS / ui) as usize;
        let data: Vec<bool> = (0..n).map(|i| i % 2 == 1).collect();
        let (edges, end) = bmc::edges(&data, t, ui);
        self.note(t, "BIST carrier");
        self.tx = Some(Tx { edges, end, release: end + 5 * US, is_good_crc: false, msg: None });
    }

    fn tc_vbus_on(&self) -> bool {
        // the Type-C machine's VBUS decision is visible as `vbus_applied` through the output; the node mirrors it with the port's override or its timing
        self.tc_vbus
    }

    fn send_epr_caps(&mut self, t: Ps) {
        let mut b = Vec::new();
        let spr: Vec<u32> = self.src_caps();
        for i in 0..7 {
            b.extend_from_slice(&spr.get(i).copied().unwrap_or(0).to_le_bytes());
        }
        let epr_pdos = [Pdo::fixed(28000, 5000), Pdo::EprAvs { peak: 0, max_mv100: 280, min_mv100: 150, pdp_w: 140 }];
        for p in epr_pdos {
            b.extend_from_slice(&p.to_u32().to_le_bytes());
        }
        self.ext_msg(t, ext::EPR_SOURCE_CAP, b);
        self.s = S::SrcWaitReq(Ps::MAX);
    }

    /// The keep alive duties of PPS Mode and EPR Mode (PD 7.31.16, 7.31.18, 7.30.5).
    fn keep_alive(&mut self, t: Ps) {
        if !self.txq.is_empty() || self.infl.is_some() || self.tx.is_some() || self.pending_gc.is_some() {
            return;
        }
        if let Some((at, svid, pos)) = self.alt_retry {
            if t >= at {
                // the Initiator repeats its Enter Mode request tVDMBusy after the BUSY
                self.alt_retry = None;
                self.data(t, dat::VENDOR_DEFINED, vec![msg::svdm_hdr(svid, 1, 1, pos, svdm::REQ, svdm::ENTER_MODE)], true);
                self.s = S::WaitResp(Ams::Vdm(svdm::ENTER_MODE), Ps::MAX);
                return;
            }
            self.arm(at);
        }
        if self.pr_src {
            let (limit, why) = if self.epr_mode { (t::T_SOURCE_EPR_KEEP_ALIVE, "SourceEPRKeepAliveTimer") } else if self.contract.as_ref().is_some_and(|c| c.pps) { (t::T_PPS_TIMEOUT.0 + (t::T_PPS_TIMEOUT.1 - t::T_PPS_TIMEOUT.0) / 2, "SourcePPSCommTimer") } else { return };
            let due = self.last_traffic + limit;
            if t >= due {
                self.note(t, format!("{why} expired"));
                self.send_hard_reset(t);
            } else {
                self.arm(due);
            }
            return;
        }
        if self.epr_mode && !self.has(Fault::NoEprKeepAlive) {
            let due = self.last_traffic + t::T_SINK_EPR_KEEP_ALIVE;
            if t >= due {
                self.ext_msg(t, ext::EXTENDED_CONTROL, vec![msg::ectl::EPR_KEEP_ALIVE, 0]);
                self.last_traffic = t;
            } else {
                self.arm(due);
            }
        } else if self.contract.as_ref().is_some_and(|c| c.pps) && !self.has(Fault::NoPpsKeepAlive) {
            let due = self.last_traffic + t::T_PPS_REQUEST_NOM;
            if t >= due {
                if let Some((pos, p, epr)) = self.apdo_req {
                    self.send_request_apdo(t, pos, p, epr);
                    self.last_traffic = t;
                }
            } else {
                self.arm(due);
            }
        }
    }

    fn run_script(&mut self, t: Ps) {
        let Some(tr) = self.t_ready else { return };
        if !self.txq.is_empty() || self.infl.is_some() || self.tx.is_some() {
            return;
        }
        let Some((delay, act)) = self.script.front().cloned() else { return };
        let due = tr + delay;
        if t < due {
            self.arm(due);
            return;
        }
        // the Rp of a Source goes to SinkTxOK before a new AMS only after the previous one ended
        self.script.pop_front();
        self.start_act(t, act);
    }

    fn start_act(&mut self, t: Ps, act: Act) {
        let by = Ps::MAX;
        match act {
            Act::GetSourceCap => {
                self.ctl(t, ctl::GET_SOURCE_CAP, true);
                self.s = S::WaitResp(Ams::GetSourceCap, by);
            }
            Act::GetSinkCap => {
                self.ctl(t, ctl::GET_SINK_CAP, true);
                self.s = S::WaitResp(Ams::GetSinkCap, by);
            }
            Act::DrSwap => {
                self.ctl(t, ctl::DR_SWAP, true);
                self.s = S::WaitResp(Ams::DrSwap, by);
            }
            Act::PrSwap => {
                self.ctl(t, ctl::PR_SWAP, true);
                self.s = S::WaitResp(Ams::PrSwap, by);
            }
            Act::VconnSwap => {
                self.ctl(t, ctl::VCONN_SWAP, true);
                self.s = S::WaitResp(Ams::VconnSwap, by);
            }
            Act::SoftReset => self.soft_reset_start(t),
            Act::HardReset => self.send_hard_reset(t),
            Act::DiscoverIdentity | Act::DiscoverSvids | Act::DiscoverModes | Act::EnterMode | Act::ExitMode => {
                let (cmd, pos) = match act {
                    Act::DiscoverIdentity => (svdm::DISCOVER_IDENTITY, 0),
                    Act::DiscoverSvids => (svdm::DISCOVER_SVIDS, 0),
                    Act::DiscoverModes => (svdm::DISCOVER_MODES, 0),
                    Act::EnterMode => (svdm::ENTER_MODE, 1),
                    _ => (svdm::EXIT_MODE, 1),
                };
                let svid = if cmd == svdm::DISCOVER_IDENTITY || cmd == svdm::DISCOVER_SVIDS { svdm::PD_SID } else { self.alt_svids.first().copied().unwrap_or(0x1234) };
                self.data(t, dat::VENDOR_DEFINED, vec![msg::svdm_hdr(svid, 1, 1, pos, svdm::REQ, cmd)], true);
                self.s = S::WaitResp(Ams::Vdm(cmd), by);
            }
            Act::EnterModeDp | Act::ExitModeDp => {
                let cmd = if act == Act::EnterModeDp { svdm::ENTER_MODE } else { svdm::EXIT_MODE };
                self.data(t, dat::VENDOR_DEFINED, vec![msg::svdm_hdr(DP_SVID, 1, 1, 1, svdm::REQ, cmd)], true);
                self.s = S::WaitResp(Ams::Vdm(cmd), by);
            }
            Act::DpStatus => {
                self.data(t, dat::VENDOR_DEFINED, vec![msg::svdm_hdr(DP_SVID, 1, 1, 1, svdm::REQ, 16), 0x0000_0001], true);
                self.s = S::WaitResp(Ams::Vdm(16), by);
            }
            Act::Attention => {
                let (svid, pos) = self.alt_active.first().copied().unwrap_or((DP_SVID, 1));
                self.data(t, dat::VENDOR_DEFINED, vec![msg::svdm_hdr(svid, 1, 1, pos, svdm::REQ, svdm::ATTENTION), 0x0000_0001], true);
                self.s = S::WaitResp(Ams::Other, by);
            }
            Act::Request(pos, ma10) => {
                self.send_request(t, pos, ma10);
            }
            Act::EnterEpr => {
                self.data(t, dat::EPR_MODE, vec![msg::eprmdo(epr::ENTER, 60)], true);
                self.s = S::WaitResp(Ams::EnterEpr, by);
            }
            Act::GetSourceCapExt => {
                self.ctl(t, ctl::GET_SOURCE_CAP_EXT, true);
                self.s = S::WaitResp(Ams::GetSourceCapExt, by);
            }
            Act::Reserved(ty) => {
                let h = self.hdr(ty, Sop::Sop);
                self.queue(t, Sop::Sop, Msg::control(Sop::Sop, h), true, 0);
                self.s = S::WaitResp(Ams::Other, by);
            }
            Act::GetSourceCapAgain => {
                self.ctl(t, ctl::GET_SOURCE_CAP, true);
                self.s = S::WaitResp(Ams::GetSourceCap, by);
            }
            Act::BistRaw(o) => {
                self.data(t, dat::BIST, vec![o], true);
                self.s = S::WaitResp(Ams::Other, by);
            }
            Act::FastRoleSwap => {
                // the Initial Source lost its power: discard pending messages, stop sourcing VBUS, pull CC low for tFRSwapTx (PD 10.3)
                self.txq.clear();
                self.infl = None;
                self.pending_gc = None;
                self.vbus_out = 0;
                self.vbus_pinned = true;
                self.tc.vbus_ovr = Some(false);
                let dur = if self.has(Fault::FrsLongSignal) { 130 * US } else { self.pick(t::T_FRS_TX) };
                self.frs_signal_at = Some(t);
                self.tx = Some(Tx { edges: vec![(t, false)], end: t + dur, release: t + dur, is_good_crc: false, msg: None });
                self.note(t, "FRS signal");
                let by = t + t::T_FRS_RESPONSE;
                self.s = S::FrsWaitSwap(by);
                self.arm(by);
            }
            Act::DataReset => {
                self.ctl(t, ctl::DATA_RESET, true);
                self.s = S::WaitResp(Ams::DataReset, by);
            }
            Act::BistCarrier => {
                self.data(t, dat::BIST, vec![5 << 28], true);
                self.s = S::WaitResp(Ams::Other, by);
            }
        }
    }

    /// The PDOs of the Source's EPR_Source_Capabilities: seven SPR positions, then the EPR PDOs.
    fn epr_pdo_list(&self) -> Vec<Pdo> {
        let mut v: Vec<Pdo> = self.cfg.src_pdos.clone();
        v.resize(7, Pdo::fixed(0, 0));
        v.push(Pdo::fixed(28000, 5000));
        v.push(Pdo::EprAvs { peak: 0, max_mv100: 280, min_mv100: 150, pdp_w: 140 });
        v
    }

    /// The APDO the Sink asks for (`epr`: in EPR Mode, from the EPR capabilities): the PPS APDO, or the AVS APDO.
    fn apdo_choice(&self, epr: bool) -> Option<(u8, Pdo)> {
        let find = |f: &dyn Fn(&Pdo) -> bool| self.src_caps_rx.iter().position(f).map(|i| (i as u8 + 1, self.src_caps_rx[i]));
        if self.cfg.snk_avs {
            let r = if epr { find(&|p| matches!(p, Pdo::EprAvs { .. })) } else { find(&|p| matches!(p, Pdo::SprAvs { .. })) };
            if r.is_some() {
                return r;
            }
        }
        if self.cfg.snk_pps && !epr {
            return find(&|p| matches!(p, Pdo::Pps { .. }));
        }
        None
    }

    /// Request an APDO: PPS 9 V (20 mV units) / AVS 9 V (SPR) or 20 V (EPR) in 25 mV units, 2 A.
    fn send_request_apdo(&mut self, t: Ps, pos: u8, p: Pdo, epr: bool) {
        let (out_raw, mv, pps) = match p {
            Pdo::Pps { .. } => (450u16, 9000, true),
            Pdo::SprAvs { .. } => (360, 9000, false),
            _ => (800, 20000, false),
        };
        let r = Rdo { pos, epr_capable: self.cfg.epr, out_raw, op: 40, ..Default::default() };
        let mut objs = vec![r.to_u32_apdo()];
        if epr {
            objs.push(p.to_u32());
        }
        self.pending_pdo = Some(p);
        self.contract_pending = Some(Contract { pos, mv, ma: 2000, apdo: true, pps });
        self.apdo_req = Some((pos, p, epr));
        let h = self.hdr(if epr { dat::EPR_REQUEST } else { dat::REQUEST }, Sop::Sop);
        self.queue(t, Sop::Sop, Msg::data(Sop::Sop, h, objs), true, 0);
        self.req_pos = pos;
        self.s = S::SnkWaitAccept(Ps::MAX);
    }

    fn pdo_choice(&self) -> Option<(u8, Pdo)> {
        let mut best: Option<(u8, Pdo)> = None;
        for (i, p) in self.src_caps_rx.iter().enumerate() {
            if let Pdo::Fixed { mv50, .. } = p {
                let mv = u32::from(*mv50) * 50;
                if mv <= self.cfg.snk_max_mv && best.is_none_or(|(_, b)| b.fixed_mv().unwrap_or(0) < mv) {
                    best = Some((i as u8 + 1, *p));
                }
            }
        }
        best
    }

    fn send_request(&mut self, t: Ps, pos: u8, ma10: u16) {
        let Some(p) = self.src_caps_rx.get(pos as usize - 1).copied() else { return };
        let mut r = Rdo { pos, epr_capable: self.cfg.epr, unchunked: false, ..Default::default() };
        match p {
            Pdo::Fixed { ma10: m, .. } | Pdo::Variable { ma10: m, .. } => {
                r.op = ma10.min(m);
                r.max_op = r.op;
            }
            _ => {
                r.op = ma10;
                r.max_op = ma10;
            }
        }
        if self.has(Fault::OverCurrentRequest) {
            if let Pdo::Fixed { ma10: m, .. } = p {
                r.op = m + 1;
                r.max_op = r.op;
            }
        }
        if self.has(Fault::RdoMaxOpCurrent) {
            r.max_op = r.op + 1;
        }
        if self.has(Fault::BadRequestPos) {
            r.pos = self.src_caps_rx.len() as u8 + 1;
        }
        let epr_req = self.epr_mode;
        let mut objs = vec![r.to_u32_fixed()];
        if epr_req {
            objs.push(p.to_u32());
        }
        self.pending_pdo = Some(p);
        let delay = if self.has(Fault::SlowRequest) { 45 * MS } else { 0 };
        let h = self.hdr(if epr_req { dat::EPR_REQUEST } else { dat::REQUEST }, Sop::Sop);
        self.queue(t, Sop::Sop, Msg::data(Sop::Sop, h, objs), true, delay);
        self.req_pos = pos;
        self.s = S::SnkWaitAccept(Ps::MAX);
    }

    /// The Initial Sink watches CC for the FRS signal: the line held low by the other side's strong driver for tFRSwapRx (a BMC line never stays low that long).
    pub(super) fn frs_detect(&mut self, t: Ps, sense: &[Sense; 2]) {
        if !self.cfg.frs || !self.attached() || self.pr_src || self.contract.is_none() || self.frs_hit {
            self.lo_since = None;
            return;
        }
        // an Initial Sink initialised for FRS does not take a loss of VBUS for a disconnect (PD 10.4.1)
        self.tc.hold = true;
        if sense[self.orient()].line == crate::cc::Line::Lo {
            let since = *self.lo_since.get_or_insert(t);
            if t >= since + t::T_FRS_RX_DETECT {
                self.frs_hit = true;
                self.frs_signal_at = Some(since);
                self.note(t, "FRS signal detected");
                self.txq.clear();
                self.infl = None;
                self.pending_gc = None;
                self.tc.hold = true;
                let at = t + 2 * MS;
                self.s = S::FrsInit(at);
                self.arm(at);
            } else {
                self.arm(since + t::T_FRS_RX_DETECT);
            }
        } else {
            self.lo_since = None;
        }
    }

    fn pe_msg(&mut self, t: Ps, t_end: Ps, m: Msg) {
        self.note(t, format!("rx type {} ndo {} ext {}", m.hdr.mtype, m.hdr.ndo, m.hdr.ext));
        if let Some(eh) = m.ext {
            self.on_ext(t, t_end, m, eh);
            return;
        }
        if m.hdr.is_control() {
            self.on_control(t, t_end, m);
        } else {
            self.on_data(t, m);
        }
    }

    fn reply(&mut self, t: Ps, mtype: u8) {
        self.ctl(t, mtype, false);
    }

    fn not_supported(&mut self, t: Ps) {
        if self.has(Fault::NoNotSupported) {
            return;
        }
        self.reply(t, if self.cfg.rev >= 2 { ctl::NOT_SUPPORTED } else { ctl::REJECT });
    }

    fn on_control(&mut self, t: Ps, t_end: Ps, m: Msg) {
        let mt = m.hdr.mtype;
        match mt {
            ctl::ACCEPT => self.on_accept(t, t_end),
            ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED => {
                self.last_reject_at = Some(t_end);
                match self.s {
                    S::SnkWaitAccept(_) => {
                        if self.contract.is_some() {
                            self.become_ready(t);
                        } else {
                            self.s = S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP));
                        }
                    }
                    S::WaitResp(..) | S::SoftWait(_) => {
                        self.become_ready(t);
                    }
                    _ => {}
                }
            }
            ctl::PS_RDY => self.on_ps_rdy(t, t_end),
            ctl::GET_SOURCE_CAP => {
                if self.pr_src || self.cfg.tc.role == PortRole::Drp {
                    let o = self.src_caps();
                    self.data(t, dat::SOURCE_CAP, o, false);
                    self.s = S::SrcWaitReq(Ps::MAX);
                    self.s = if self.contract.is_some() { S::Ready } else { S::SrcWaitReq(Ps::MAX) };
                } else {
                    self.reply(t, ctl::REJECT);
                }
            }
            ctl::GET_SINK_CAP => {
                if self.cfg.snk_pdos.is_empty() {
                    self.reply(t, ctl::REJECT);
                } else {
                    let o: Vec<u32> = self.cfg.snk_pdos.iter().map(|p| p.to_u32()).collect();
                    self.data(t, dat::SINK_CAP, o, false);
                }
            }
            ctl::DR_SWAP => {
                if self.cfg.accept_swaps {
                    self.swap_kind = Some(Ams::DrSwap);
                    self.reply(t, ctl::ACCEPT);
                } else {
                    self.reply(t, ctl::REJECT);
                }
            }
            ctl::PR_SWAP => {
                if self.cfg.accept_swaps && self.contract.is_some() && self.cfg.tc.role == PortRole::Drp {
                    self.swap_kind = Some(Ams::PrSwap);
                    self.reply(t, ctl::ACCEPT);
                } else if self.cfg.tc.role == PortRole::Drp {
                    self.reply(t, ctl::WAIT);
                } else {
                    self.not_supported(t);
                }
            }
            ctl::VCONN_SWAP => {
                if self.cfg.accept_swaps && self.cfg.vconn_capable {
                    self.swap_kind = Some(Ams::VconnSwap);
                    self.reply(t, ctl::ACCEPT);
                } else {
                    self.not_supported(t);
                }
            }
            ctl::SOFT_RESET => {
                self.txid[0] = 0;
                self.rxid[0] = Some(m.hdr.id);
                self.infl = None;
                self.txq.clear();
                self.contract = None;
                let h = self.hdr(ctl::ACCEPT, Sop::Sop);
                let id = if self.has(Fault::SoftResetAcceptId) { 1 } else { 0 };
                self.txid[0] = id;
                self.queue(t, Sop::Sop, Msg::control(Sop::Sop, h), false, 0);
                self.s = S::Idle;
                self.soft_reset_pending = true;
            }
            ctl::GET_SOURCE_CAP_EXT => {
                if self.pr_src {
                    let mut b = vec![0u8; 25];
                    b[0] = 0x18;
                    b[1] = 0xd1;
                    self.ext_msg(t, ext::SOURCE_CAP_EXT, b);
                } else {
                    self.not_supported(t);
                }
            }
            ctl::FR_SWAP if matches!(self.s, S::FrsWaitSwap(_)) => {
                self.swap_kind = Some(Ams::FrSwap);
                self.reply(t, ctl::ACCEPT);
            }
            ctl::DATA_RESET if self.cfg.data_reset && self.contract.is_some() => {
                self.swap_kind = Some(Ams::DataReset);
                self.reply(t, ctl::ACCEPT);
            }
            ctl::DATA_RESET_COMPLETE if matches!(self.s, S::DrRun) && !self.dfp => {
                self.dr = None;
                self.dr_done += 1;
                self.become_ready(t);
            }
            ctl::GET_STATUS | ctl::GET_PPS_STATUS | ctl::GET_COUNTRY_CODES | ctl::GET_SINK_CAP_EXT | ctl::GET_SOURCE_INFO | ctl::GET_REVISION | ctl::FR_SWAP | ctl::DATA_RESET | ctl::GOTO_MIN | ctl::PING => {
                self.not_supported(t);
            }
            _ => self.not_supported(t),
        }
    }

    fn on_accept(&mut self, t: Ps, t_end: Ps) {
        match self.s {
            S::SnkWaitAccept(_) => {
                let by = t + self.pick(t::T_PS_TRANSITION);
                self.s = S::SnkWaitPsRdy(by);
                self.arm(by);
            }
            S::SoftWait(_) => {
                self.rxid[0] = None;
                self.contract = None;
                if self.pr_src {
                    self.s = S::SrcStartup(t + 30 * MS);
                    self.arm(t + 30 * MS);
                } else {
                    self.s = S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP));
                }
            }
            S::WaitResp(a, _) => {
                self.swap_kind = Some(a);
                self.accept_gc_t = t_end + 200 * US;
                self.swap_accept_acked(t, t_end + 200 * US);
            }
            _ => {}
        }
    }

    /// The Accept of a swap was acknowledged (responder) / received (initiator): start the swap at `t_end`.
    fn swap_accept_acked(&mut self, t: Ps, t_end: Ps) {
        let kind = self.swap_kind;
        match kind {
            Some(Ams::DrSwap) => {
                if !self.has(Fault::DrSwapNoFlip) || self.is_initiator_marker() {
                    self.dfp = !self.dfp;
                }
                self.swap_kind = None;
                self.become_ready(t);
            }
            Some(Ams::PrSwap) => {
                self.tc.hold = true;
                if self.pr_src {
                    self.tc.pr_swap_to_sink(t_end);
                    let at = t_end + self.pick(t::T_SRC_TRANSITION);
                    self.s = S::PrOldSrcOff(at);
                    self.arm(at);
                } else {
                    let by = t_end + self.pick(t::T_PS_SOURCE_OFF);
                    self.s = S::PrNewSrcWaitOff(by);
                    self.arm(by);
                    if self.has(Fault::PrSwapEarlyVbus) {
                        self.tc.pr_swap_to_source(t_end);
                        self.vbus_out = SRC_5V;
                        self.vbus_pinned = true;
                    }
                }
            }
            Some(Ams::DataReset) => {
                self.swap_kind = None;
                self.dr_begin(t_end);
            }
            Some(Ams::FrSwap) => {
                self.tc.hold = true;
                if self.pr_src {
                    // the New Sink: it asserts Rd and sends PS_RDY within tFRSwap5V (the New Source's vSafe5V is already on VBUS)
                    self.tc.pr_swap_to_sink(t_end);
                    let at = t_end + 3 * MS;
                    self.s = S::FrsNewSinkPsRdy(at);
                    self.arm(at);
                } else {
                    // the New Source waits for the PS_RDY of the New Sink (PSSourceOffTimer)
                    let by = t_end + self.pick(t::T_PS_SOURCE_OFF);
                    self.s = S::PrNewSrcWaitOff(by);
                    self.arm(by);
                }
            }
            Some(Ams::VconnSwap) => {
                if self.vconn_src {
                    // the partner turns VCONN on, then sends PS_RDY
                    let by = t_end + self.pick(t::T_VCONN_SOURCE_TIMEOUT);
                    self.s = S::VcWaitPsRdy(by);
                    self.arm(by);
                    if self.has(Fault::VconnBreakBeforeMake) {
                        self.tc.vconn_ovr = Some(false);
                        self.vconn_src = false;
                    }
                } else {
                    self.tc.vconn_ovr = Some(true);
                    self.vconn_src = true;
                    self.s = S::VcOn(t_end);
                    self.ctl(t, ctl::PS_RDY, false);
                }
            }
            _ => {}
        }
    }

    fn dr_begin(&mut self, t0: Ps) {
        self.alt_active.clear();
        self.note(t0, "Data Reset begins");
        self.dr = Some(Dr { t0, holder_me: self.vconn_src, off_at: None, on_done: false, ps_queued: false, ps_gc: None });
        self.s = S::DrRun;
        self.arm(t0 + 20 * MS);
    }

    /// The Data Reset process (PD 7.1.2, 4.6): the VCONN power cycle, then after tDataReset the DFP sends Data_Reset_Complete.
    fn dr_step(&mut self, t: Ps) {
        let Some(mut d) = self.dr else {
            self.become_ready(t);
            return;
        };
        let dfp = self.dfp;
        if d.holder_me && d.off_at.is_none() && t >= d.t0 + 20 * MS {
            self.tc.vconn_ovr = Some(false);
            self.vconn_src = false;
            d.off_at = Some(t);
            self.arm(t + US);
            self.note(t, "Data Reset: VCONN off");
        }
        if let Some(off) = d.off_at {
            if d.holder_me && dfp && !d.on_done && t >= off + 15 * MS {
                self.tc.vconn_ovr = Some(true);
                self.vconn_src = true;
                d.on_done = true;
                self.arm(t + US);
            }
            if d.holder_me && !dfp && !d.ps_queued && t >= off + 2 * MS {
                self.ctl(t, ctl::PS_RDY, false);
                d.ps_queued = true;
            }
        }
        if !d.holder_me && dfp && !d.on_done {
            if let Some(g) = d.ps_gc {
                if t >= g + 15 * MS {
                    self.tc.vconn_ovr = Some(true);
                    self.vconn_src = true;
                    d.on_done = true;
                    self.arm(t + US);
                }
            }
        }
        let cycle_done = if d.holder_me { d.on_done || !dfp } else { d.on_done || d.ps_gc.is_none() && t >= d.t0 + 100 * MS };
        if dfp {
            let at = d.t0 + 225 * MS;
            if t >= at && cycle_done && self.txq.is_empty() && self.infl.is_none() && self.tx.is_none() {
                if self.has(Fault::NoDataResetComplete) {
                    self.dr = Some(d);
                    return;
                }
                self.ctl(t, ctl::DATA_RESET_COMPLETE, false);
                self.dr = Some(d);
                self.s = S::DrRun;
                return;
            }
            self.arm(at.max(t + US));
        } else if t >= d.t0 + t::T_DATA_RESET_FAIL_UFP_MIN + 50 * MS {
            self.note(t, "DataResetFailUFPTimer expired: ErrorRecovery");
            self.dr = None;
            self.tc.direct_error_recovery(t);
            return;
        } else {
            self.arm(d.t0 + t::T_DATA_RESET_FAIL_UFP_MIN + 50 * MS);
        }
        if let Some(off) = d.off_at {
            if !d.on_done {
                self.arm((off + 15 * MS).max(t + US));
            }
        }
        self.dr = Some(d);
    }

    fn is_initiator_marker(&self) -> bool {
        false
    }

    fn on_ps_rdy(&mut self, t: Ps, t_end: Ps) {
        match self.s {
            S::SnkWaitPsRdy(_) => {
                let c = self.contract_pending.clone().unwrap_or_default();
                self.contract = Some(c);
                self.contract_t = Some(t);
                self.become_ready(t);
            }
            S::PrOldSrcWaitOn(_) => {
                // the new source is up: we are a sink now
                self.pr_src = false;
                self.contract = None;
                self.tc.hold = false;
                self.swap_kind = None;
                self.rxid = [None; 3];
                self.s = S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP));
            }
            S::PrNewSrcWaitOff(_) => {
                // the old source removed VBUS: we become the source
                self.tc.pr_swap_to_source(t_end);
                self.tc.set_vbus(true);
                self.frs_hit = false;
                self.pr_src = true;
                self.vbus_out = SRC_5V;
                self.vbus_pinned = true;
                self.rxid = [None; 3];
                if !self.has(Fault::PrSwapKeepStoredId) {
                    self.rxid = [None; 3];
                }
                self.contract = None;
                if !self.has(Fault::NoPrsPsRdyNew) {
                    self.ctl(t, ctl::PS_RDY, false);
                }
                self.s = S::PrNewSrcSettle(Ps::MAX);
            }
            S::VcWaitPsRdy(_) => {
                // make before break: the partner's VCONN is on, ours goes off
                self.tc.vconn_ovr = Some(false);
                self.vconn_src = false;
                self.swap_kind = None;
                self.become_ready(t);
            }
            S::DrRun => {
                if let Some(d) = self.dr.as_mut() {
                    d.ps_gc = Some(t_end + 600 * US);
                }
            }
            S::WaitResp(..) | S::Ready => {}
            _ => {}
        }
    }

    fn on_data(&mut self, t: Ps, m: Msg) {
        match m.hdr.mtype {
            dat::SOURCE_CAP => {
                self.src_caps_rx = m.objs.iter().map(|&o| Pdo::from_u32(o)).collect();
                self.partner_epr = self.src_caps_rx.first().is_some_and(|p| matches!(p, Pdo::Fixed { flags, .. } if flags & msg::PDO_FLAG_EPR != 0));
                if self.pr_src {
                    // two sources: a Source does not take Source_Capabilities
                    self.not_supported(t);
                    return;
                }
                if let Some((pos, p)) = self.apdo_choice(false) {
                    self.send_request_apdo(t, pos, p, false);
                    return;
                }
                if let Some((pos, p)) = self.pdo_choice() {
                    let ma = match p {
                        Pdo::Fixed { ma10, .. } => ma10,
                        _ => 0,
                    };
                    let mv = p.fixed_mv().unwrap_or(0);
                    self.contract_pending = Some(Contract { pos, mv, ma: u32::from(ma) * 10, apdo: false, pps: false });
                    self.send_request(t, pos, self.cfg.snk_op_ma10);
                }
            }
            dat::REQUEST | dat::EPR_REQUEST => {
                if !self.pr_src {
                    self.not_supported(t);
                    return;
                }
                self.s = S::SrcWaitReq(Ps::MAX);
                let o = m.objs[0];
                let pos = (o >> 28) as usize;
                let mut caps = self.cfg.src_pdos.clone();
                if m.hdr.mtype == dat::EPR_REQUEST {
                    caps = self.epr_pdo_list();
                }
                let pdo = if pos >= 1 { caps.get(pos - 1).copied() } else { None };
                let Some(pdo) = pdo else {
                    self.slow_reply(t, ctl::REJECT);
                    self.req_pos = 0;
                    return;
                };
                let rdo = Rdo::from_u32(o, pdo.is_apdo());
                if msg::rdo_valid(&rdo, &pdo).is_err() {
                    self.slow_reply(t, ctl::REJECT);
                    self.req_pos = 0;
                    return;
                }
                let (mv, ma) = match pdo {
                    Pdo::Fixed { mv50, .. } => (u32::from(mv50) * 50, u32::from(rdo.op) * 10),
                    Pdo::Pps { .. } => (u32::from(rdo.out_raw) * 20, u32::from(rdo.op) * 50),
                    _ => (u32::from(rdo.out_raw) * 25, u32::from(rdo.op) * 50),
                };
                self.contract_pending = Some(Contract { pos: pos as u8, mv, ma, apdo: pdo.is_apdo(), pps: matches!(pdo, Pdo::Pps { .. }) });
                self.req_pos = pos as u8;
                self.slow_reply(t, ctl::ACCEPT);
            }
            dat::EPR_MODE => {
                let a = (m.objs[0] >> 24) as u8;
                match a {
                    epr::ENTER => {
                        if self.pr_src && self.cfg.epr && self.contract.is_some() {
                            self.data(t, dat::EPR_MODE, vec![msg::eprmdo(epr::ENTER_ACK, 0)], false);
                            self.s = S::WaitResp(Ams::EnterEpr, Ps::MAX);
                        } else {
                            self.data(t, dat::EPR_MODE, vec![msg::eprmdo(epr::ENTER_FAILED, 4)], false);
                        }
                    }
                    epr::ENTER_ACK | epr::ENTER_SUCCEEDED | epr::ENTER_FAILED => {
                        if a == epr::ENTER_SUCCEEDED {
                            self.epr_mode = true;
                            self.s = S::SnkWaitCaps(t + 450 * MS);
                        } else if a == epr::ENTER_FAILED {
                            self.become_ready(t);
                        } else {
                            let by = t + self.pick(t::T_ENTER_EPR);
                            self.s = S::WaitResp(Ams::EnterEpr, by);
                            self.arm(by);
                        }
                    }
                    _ => {}
                }
            }
            dat::VENDOR_DEFINED => self.on_vdm(t, m),
            dat::BIST => {
                // 0101b BIST Carrier Mode, 1000b BIST Test Data; deprecated and invalid modes are ignored (PD Table 6.23)
                match m.objs.first().map_or(0, |o| (o >> 28) as u8) {
                    5 => self.bist_carrier_at = Some(t + 20 * MS),
                    8 => self.bist_td = true,
                    _ => {}
                }
            }
            dat::SINK_CAP => {
                if matches!(self.s, S::WaitResp(Ams::GetSinkCap, _)) {
                    self.become_ready(t);
                }
            }
            dat::ALERT | dat::BATTERY_STATUS | dat::GET_COUNTRY_INFO | dat::ENTER_USB | dat::SOURCE_INFO | dat::REVISION => self.not_supported(t),
            _ => self.not_supported(t),
        }
    }

    fn slow_reply(&mut self, t: Ps, mtype: u8) {
        let h = self.hdr(mtype, Sop::Sop);
        let d = if self.has(Fault::SlowAccept) { 40 * MS } else { 0 };
        self.queue(t, Sop::Sop, Msg::control(Sop::Sop, h), false, d);
    }

    /// The Mode VDOs of an SVID of this port (the port is a DisplayPort capable UFP and has a vendor mode).
    fn alt_modes(svid: u16) -> Option<Vec<u32>> {
        match svid {
            DP_SVID => Some(vec![0x0000_0c05, 0x0000_0c06]),
            0x1234 => Some(vec![0x0000_0001]),
            _ => None,
        }
    }

    /// The Discover SVIDs ACK objects: two SVIDs per VDO, the list ends with an SVID of 0000h (a VDO of two when the last VDO is full).
    fn alt_svid_vdos(&self, hdr: u32) -> Vec<u32> {
        let list = [DP_SVID, 0x1234];
        let mut v = vec![hdr];
        let mut it = list.iter().copied().chain(std::iter::repeat(0));
        for _ in 0..list.len() / 2 + 1 {
            let (a, b) = (it.next().unwrap(), it.next().unwrap());
            v.push((u32::from(a) << 16) | u32::from(b));
        }
        v
    }

    fn on_vdm(&mut self, t: Ps, m: Msg) {
        let h = msg::svdm_parse(m.objs[0]);
        if !h.structured {
            self.not_supported(t);
            return;
        }
        if h.ctype != svdm::REQ {
            // the response to a request of ours
            match (h.ctype, h.cmd) {
                (svdm::ACK, svdm::ENTER_MODE) => self.alt_active.push((h.svid, h.pos)),
                (svdm::ACK, svdm::EXIT_MODE) => self.alt_exit(h.svid, h.pos),
                (svdm::BUSY, svdm::ENTER_MODE) => {
                    self.alt_busy_seen += 1;
                    if self.alt_busy_seen <= 3 {
                        let at = t + t::T_VDM_BUSY;
                        self.alt_retry = Some((at, h.svid, h.pos));
                        self.arm(at);
                    }
                }
                (svdm::ACK, svdm::DISCOVER_SVIDS) => {
                    self.alt_svids = m.objs[1..].iter().flat_map(|o| [(o >> 16) as u16, *o as u16]).take_while(|&s| s != 0).collect();
                }
                _ => {}
            }
            if matches!(self.s, S::WaitResp(Ams::Vdm(_), _)) {
                self.become_ready(t);
            }
            return;
        }
        if h.cmd == svdm::ATTENTION {
            return;
        }
        let delay = if self.has(Fault::SlowVdm) { 40 * MS } else { 0 };
        let rh = |ct: u8, cmd: u8, pos: u8| msg::svdm_hdr(h.svid, h.major.min(1), h.minor.min(1), pos, ct, cmd);
        if self.dfp {
            // a DFP is not the responder of the UFP-directed commands
            self.not_supported(t);
            return;
        }
        if !self.alt_busy_init {
            self.alt_busy_init = true;
            self.alt_busy_left = self.cfg.busy_enter;
        }
        let objs = match h.cmd {
            svdm::DISCOVER_IDENTITY => {
                let mut v = vec![rh(svdm::ACK, h.cmd, 0)];
                if self.has(Fault::ShortIdentity) {
                    v.push(self.cfg.identity[0]);
                } else {
                    v.extend_from_slice(&self.cfg.identity);
                }
                v
            }
            svdm::DISCOVER_SVIDS => self.alt_svid_vdos(rh(svdm::ACK, h.cmd, 0)),
            svdm::DISCOVER_MODES => match Self::alt_modes(h.svid) {
                Some(mv) => std::iter::once(rh(svdm::ACK, h.cmd, 0)).chain(mv).collect(),
                None => vec![rh(svdm::NAK, h.cmd, 0)],
            },
            svdm::ENTER_MODE => {
                let n = Self::alt_modes(h.svid).map_or(0, |v| v.len());
                if h.pos == 0 || usize::from(h.pos) > n {
                    vec![rh(svdm::NAK, h.cmd, h.pos)]
                } else if self.alt_busy_left > 0 {
                    self.alt_busy_left -= 1;
                    vec![rh(svdm::BUSY, h.cmd, h.pos)]
                } else {
                    self.alt_active.push((h.svid, h.pos));
                    vec![rh(svdm::ACK, h.cmd, h.pos)]
                }
            }
            svdm::EXIT_MODE => {
                if self.alt_active.iter().any(|&(s, p)| s == h.svid && (h.pos == 7 || p == h.pos)) {
                    self.alt_exit(h.svid, h.pos);
                    vec![rh(svdm::ACK, h.cmd, h.pos)]
                } else {
                    vec![rh(svdm::NAK, h.cmd, h.pos)]
                }
            }
            c if c >= 16 => {
                if self.alt_active.iter().any(|&(s, _)| s == h.svid) {
                    let mut v = vec![rh(svdm::ACK, c, h.pos)];
                    v.extend_from_slice(&m.objs[1..]);
                    v
                } else {
                    vec![rh(svdm::NAK, c, h.pos)]
                }
            }
            _ => vec![rh(svdm::NAK, h.cmd, h.pos)],
        };
        let hd = self.hdr(dat::VENDOR_DEFINED, Sop::Sop);
        self.queue(t, Sop::Sop, Msg::data(Sop::Sop, hd, objs), false, delay);
    }

    /// The Alternate Mode `(svid, pos)` ends (object position 7: every mode of the SVID).
    fn alt_exit(&mut self, svid: u16, pos: u8) {
        self.alt_active.retain(|&(s, p)| !(s == svid && (pos == 7 || p == pos)));
    }

    fn on_ext(&mut self, t: Ps, t_end: Ps, m: Msg, eh: msg::ExtHdr) {
        let _ = t_end;
        if m.hdr.mtype == ext::EXTENDED_CONTROL {
            match m.bytes.first().copied() {
                Some(msg::ectl::EPR_KEEP_ALIVE) if self.pr_src && self.epr_mode => self.ext_msg(t, ext::EXTENDED_CONTROL, vec![msg::ectl::EPR_KEEP_ALIVE_ACK, 0]),
                Some(msg::ectl::EPR_KEEP_ALIVE_ACK) => {}
                _ => self.not_supported(t),
            }
            return;
        }
        if eh.chunked && eh.req_chunk {
            // the partner asks for chunk n of our message
            let n = eh.chunk_no as usize;
            if n >= 1 && n <= self.chunk_tx.len() {
                let c = self.chunk_tx[n - 1].clone();
                let d = if self.has(Fault::SlowChunkRequest) { 40 * MS } else { 0 };
                self.queue(t, Sop::Sop, c, false, d);
            }
            return;
        }
        if !eh.chunked && eh.data_size as usize > msg::MAX_LEGACY_LEN {
            self.not_supported(t);
            return;
        }
        if eh.chunked && eh.chunk_no == 0 {
            self.ext_rx.clear();
            self.ext_type = m.hdr.mtype;
            self.ext_size = eh.data_size as usize;
            self.ext_next = 1;
        }
        let want = self.ext_size.saturating_sub(self.ext_rx.len()).min(msg::MAX_CHUNK_LEN);
        self.ext_rx.extend_from_slice(&m.bytes[..want.min(m.bytes.len())]);
        if self.ext_rx.len() < self.ext_size {
            let n = self.ext_next;
            self.ext_next += 1;
            let h = self.hdr(m.hdr.mtype, Sop::Sop);
            let d = if self.has(Fault::SlowChunkRequest) { 40 * MS } else { 0 };
            self.queue(t, Sop::Sop, msg::chunk_request(Sop::Sop, h, n), false, d);
        } else {
            let data = std::mem::take(&mut self.ext_rx);
            self.on_ext_complete(t, m.hdr.mtype, data);
        }
    }

    fn on_ext_complete(&mut self, t: Ps, ty: u8, data: Vec<u8>) {
        if ty == ext::EPR_SOURCE_CAP && !self.pr_src {
            self.src_caps_rx = data.chunks(4).map(|c| Pdo::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
            // EPR: object positions 1..7 are the SPR PDOs, 8.. the EPR PDOs; ask for the 28 V fixed one when the sink wants it
            let pos = (self.src_caps_rx.iter().position(|p| p.fixed_mv() == Some(self.cfg.snk_max_mv.max(5000))).unwrap_or(0) + 1) as u8;
            let pos = if self.cfg.snk_max_mv >= 28000 { 8 } else { pos };
            if let Some((apos, p)) = self.apdo_choice(true) {
                self.send_request_apdo(t, apos, p, true);
                return;
            }
            let p = self.src_caps_rx[pos as usize - 1];
            self.contract_pending = Some(Contract { pos, mv: p.fixed_mv().unwrap_or(5000), ma: 0, apdo: false, pps: false });
            self.send_request(t, pos, 100);
        } else if matches!(self.s, S::WaitResp(Ams::GetSourceCapExt, _)) {
            self.become_ready(t);
        }
    }

    // ---- hard reset -------------------------------------------------------------------------------------------------------------------

    pub(super) fn send_hard_reset(&mut self, t: Ps) {
        if self.hr_count >= 2 {
            self.note(t, "HardResetCounter exhausted: error recovery");
            self.tc.direct_error_recovery(t);
            return;
        }
        self.hr_count += 1;
        self.bist_td = false;
        let m = Msg { sop: Sop::HardReset, hdr: Hdr::default(), ext: None, objs: vec![], bytes: vec![] };
        self.txq.clear();
        self.infl = None;
        self.txq.push_front(Job { msg: m, earliest: t, ams_start: false, retry: false });
        self.s = S::Hr(Hr::SnkWait, Ps::MAX);
        self.hr_pending_tx = true;
    }

    pub(super) fn start_hard_reset(&mut self, t: Ps, t_end: Ps, mine: bool) {
        let _ = t;
        self.alt_active.clear();
        self.reset_link();
        self.bist_td = false;
        self.contract = None;
        self.epr_mode = false;
        self.t_ready = None;
        self.hr_started = t_end;
        self.hr_pending_tx = false;
        let _ = mine;
        if self.pr_src {
            let at = t_end + self.pick(t::T_PS_HARD_RESET);
            self.s = S::Hr(Hr::SrcWait, at);
            self.arm(at);
        } else {
            self.tc.hold = true;
            self.s = S::Hr(Hr::SnkWait, t_end + 3 * MS * 1000);
            self.saw_low = false;
        }
        self.contract = None;
    }

    fn hr_step(&mut self, t: Ps, ph: Hr, at: Ps) {
        match ph {
            Hr::SrcWait => {
                if t >= at {
                    if self.vconn_src {
                        self.tc.vconn_ovr = Some(false);
                        self.tc.rp_off = true;
                    }
                    if !self.has(Fault::NoVbusOffOnHardReset) {
                        self.vbus_out = 0;
                        self.vbus_pinned = true;
                    }
                    self.s = S::Hr(Hr::SrcOff, Ps::MAX);
                    self.hr_low_at = None;
                } else {
                    self.arm(at);
                }
            }
            Hr::SrcOff => {
                if self.vbus_seen <= typec::t::VSAFE0V_MAX_MV || self.has(Fault::NoVbusOffOnHardReset) {
                    let due = *self.hr_low_at.get_or_insert(t) + if self.has(Fault::EarlyRecover) { 100 * MS } else { self.pick_recover() };
                    if t >= due {
                        if self.vconn_src {
                            self.tc.vconn_ovr = None;
                            self.tc.rp_off = false;
                        }
                        self.vbus_out = SRC_5V;
                        self.vbus_pinned = true;
                        self.s = S::Hr(Hr::SrcOn, t + t::T_SRC_TURN_ON_MAX);
                    } else {
                        self.arm(due);
                    }
                }
            }
            Hr::SrcOn => {
                if self.vbus_seen >= typec::t::VSAFE5V_MIN_MV {
                    self.tc.vbus_ovr = None;
                    self.hr_count = 0;
                    self.vbus_pinned = false;
                    self.s = S::SrcStartup(t + 40 * MS);
                    self.arm(t + 40 * MS);
                }
            }
            Hr::SnkWait => {
                if self.hr_pending_tx {
                    return;
                }
                if self.vbus_seen <= typec::t::VSAFE0V_MAX_MV {
                    self.saw_low = true;
                }
                if self.saw_low && self.vbus_seen >= typec::t::VSAFE5V_MIN_MV {
                    self.tc.hold = false;
                    self.s = S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP));
                } else if at != Ps::MAX && t >= at {
                    self.tc.hold = false;
                } else if at != Ps::MAX {
                    self.arm(at);
                }
            }
        }
    }

    fn pick_recover(&mut self) -> Ps {
        self.pick(t::T_SRC_RECOVER)
    }
}
