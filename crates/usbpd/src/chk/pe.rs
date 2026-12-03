// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol layer, policy engine, VDM and BIST rules of the checker (rules `UPD-L*`, `UPD-E*`, `UPD-V*`, `UPD-B*`).

use super::{Checker, Class, Entry, Frame, Key, limu};
use crate::bmc::Sop;
use crate::cc::{MS, Ps, Term, US};
use crate::ev::Side;
use crate::msg::{self, Msg, Pdo, Rdo, ctl, dat, ext, svdm};
use crate::rules::Rule;
use crate::typec::t as tc;


#[derive(Clone, Default)]
struct PlTx {
    /// The last message sent on this SOP type: entry index.
    last: Option<usize>,
    /// The MessageID the next new message must carry (after a reset: 0).
    expect: Option<u8>,
}

#[derive(Clone, Copy, Default)]
struct Roles {
    pr_src: bool,
    dfp: bool,
}

#[derive(Clone)]
struct PendingReq {
    valid: bool,
}

#[derive(Clone, Copy)]
struct Prs {
    /// The side that is the old Source.
    old: Side,
    accept_gc: Ps,
    old_ps_rdy_gc: Option<Ps>,
    new_ps_rdy_gc: Option<Ps>,
    /// The end of the old Source's PS_RDY frame.
    old_ps_rdy_end: Option<Ps>,
}

#[derive(Clone, Copy)]
struct Vcs {
    old: Option<Side>,
    accept_gc: Ps,
    ps_rdy_gc: Option<Ps>,
}

#[derive(Clone, Copy)]
struct Hr {
    end: Ps,
    started: bool,
    zero_at: Option<Ps>,
}

mod alt;
mod dr;
mod ka;
mod frs;

/// A Data Reset in progress.
#[derive(Clone, Copy)]
pub(crate) struct Dr {
    t0: Ps,
    dfp: Side,
    holder: Option<Side>,
    off_at: Option<Ps>,
    ps_rdy_gc: Option<Ps>,
}

/// A Fast Role Swap in progress.
#[derive(Clone, Copy)]
pub(crate) struct Frs {
    /// The side that signalled (the Initial Source, the New Sink).
    new_sink: Side,
    start: Ps,
    accept_gc: Option<Ps>,
    new_sink_ps_rdy_gc: Option<Ps>,
}

#[derive(Default)]
pub(crate) struct PeSt {
    alt: alt::AltSt,
    dr: Option<Dr>,
    /// The last Request named a PPS APDO (PPS Mode starts with the PS_RDY), the explicit contract is on a PPS APDO.
    pps_pending: bool,
    pps_mode: bool,
    /// The end of the last GoodCRC on the link.
    last_gc: Option<Ps>,
    frs: Option<Frs>,
    frs_t0: Option<Ps>,
    tx: [[PlTx; 3]; 2],
    roles: [Roles; 2],
    roles_init: bool,
    lp_rev: Option<u8>,
    caps: Vec<Pdo>,
    caps_epr: Vec<Pdo>,
    caps_from: Option<Side>,
    pending_req: Option<PendingReq>,
    accept_gc: Option<Ps>,
    contract_mv: u32,
    ps_trans_gc: Option<Ps>,
    hr: Option<Hr>,
    prs: Option<Prs>,
    vcs: Option<Vcs>,
    /// The negative response history: normalised payload and the end of the response.
    neg: Vec<(Vec<u8>, Ps)>,
    last_dut_unacked_caps: Option<(Ps, u32)>,
    epr_mode: bool,
    epr_enter_gc: Option<Ps>,
    chunk_next: [u8; 2],
    chunk_ty: [u8; 2],
    chunk_size: [usize; 2],
    chunk_got: [usize; 2],
    pend_chunk_req: [Option<u8>; 2],
    bist_test_data: bool,
    bist_ignore_until: Ps,
    lp_dup_resp_from: Option<usize>,
    last_dut_response_payload: Option<Vec<u8>>,
    dut_msgs_since_lp: Vec<Vec<u8>>,
    carrier_after: Option<Ps>,
    swap_pending: [Option<(u8, usize)>; 2],
    prs_caps_gc: Option<Ps>,
    ext_buf: Vec<u8>,
    ext_buf_dut: Vec<u8>,
    norm_zero: bool,
    vconn_holder: Option<Side>,
    /// The VCONN Source at the time of a VCONN_Swap request, watched for make before break until the time.
    vconn_watch: Option<(Side, Ps)>,
    /// The GoodCRC of the Accept of a PR_Swap the DUT is the Initial Sink of (PSSourceOffTimer start).
    prs_off_t0: Option<Ps>,
    /// The GoodCRC of the PS_RDY of the DUT as the old Source (PSSourceOnTimer start).
    prs_on_t0: Option<Ps>,
}

fn pos_of(sop: Sop) -> Option<usize> {
    match sop {
        Sop::Sop => Some(0),
        Sop::SopP => Some(1),
        Sop::SopPP => Some(2),
        _ => None,
    }
}

fn norm(p: &[u8]) -> Vec<u8> {
    let mut v = p.to_vec();
    if v.len() >= 2 {
        v[1] &= !0x0e;
    }
    v
}

fn reserved(m: &Msg) -> bool {
    let ty = m.hdr.mtype;
    if m.hdr.ext {
        return matches!(ty, 0 | 19..=29 | 31);
    }
    if m.hdr.ndo == 0 {
        return ty == 0 || ty >= 25;
    }
    ty == 0 || ty == 13 || ty == 14 || (16..=31).contains(&ty)
}

impl Checker {
    fn other(s: Side) -> Side {
        s.other()
    }

    pub(crate) fn pe_hr_active(&self) -> bool {
        self.pe.hr.is_some()
    }

    pub(crate) fn pe_frs_active(&self) -> bool {
        self.pe.frs.is_some() || self.frs_cand
    }

    pub(crate) fn pe_prs_active(&self) -> bool {
        self.pe.prs.is_some()
    }

    pub(crate) fn pe_vconn_swap_active(&self) -> bool {
        self.pe.vcs.is_some()
    }

    pub(crate) fn vconn_hist_pin(&self, side: Side, pin: usize) -> &Vec<(Ps, bool)> {
        &self.vconn_hist[side.idx()][pin]
    }

    fn init_roles(&mut self) {
        if self.pe.roles_init {
            return;
        }
        let src = matches!(self.drive[Side::Dut.idx()][self.cfg.cable.a_pin].term(), Some(Term::Rp(_)));
        self.pe.roles[Side::Dut.idx()] = Roles { pr_src: src, dfp: src };
        self.pe.roles[Side::Lp.idx()] = Roles { pr_src: !src, dfp: !src };
        self.pe.roles_init = true;
    }

    // ---- entry points from the core ---------------------------------------------------------------------------------------------------------

    pub(crate) fn on_message(&mut self, f: &Frame, m: Msg) {
        self.init_roles();
        let is_gc = m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC;
        if is_gc {
            self.pl_goodcrc(f, &m);
            return;
        }
        let side = f.side;
        let Some(pos) = pos_of(m.sop) else { return };
        let idx = self.log.len();
        let mut entry = Entry { side, msg: m.clone(), start: f.start, end: f.end, gc_end: None, attempts: 1 };
        // the retry / sequence checks
        let retry_of = self.pl_check_tx(f, &m, pos, idx);
        if let Some(prev) = retry_of {
            self.log[prev].end = f.end;
            self.log[prev].attempts += 1;
            // the retry is judged as the same message: wait for its GoodCRC again
            if Self::other(side) == Side::Dut {
                self.expect(Key::GoodCrc(prev), f.end + limu("tTransmit_us", 195) * US, 1100 * US, Rule::GoodCrcMissing, "no GoodCRC for a message received with a good CRC");
            }
            self.pl_dup_check(prev, f);
            return;
        }
        if side == Side::Lp {
            self.pe.lp_rev = Some(m.hdr.rev);
            self.pe.dut_msgs_since_lp.clear();
        } else {
            self.judge_dut_header(f, &m);
        }
        entry.attempts = 1;
        self.log.push(entry);
        if std::mem::take(&mut self.pe.norm_zero) {
            // the Accept of a Soft_Reset restarts the counter: whatever it carried, the sequence goes on from 0
            self.log.last_mut().unwrap().msg.hdr.id = 0;
        }
        if m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY {
            if let Some(p) = self.pe.prs.as_mut() {
                if p.old == side && p.old_ps_rdy_end.is_none() {
                    p.old_ps_rdy_end = Some(f.end);
                }
            }
        }
        if m.hdr.is_control() && m.hdr.mtype == ctl::VCONN_SWAP {
            self.pe.vconn_holder = if self.vconn_at(Side::Dut, f.start) {
                Some(Side::Dut)
            } else if self.vconn_at(Side::Lp, f.start) {
                Some(Side::Lp)
            } else {
                None
            };
            self.pe.vconn_watch = self.pe.vconn_holder.map(|h| (h, f.start + 200 * MS));
        }
        self.pe.tx[side.idx()][pos].last = Some(idx);
        if !(m.hdr.is_control() && m.hdr.mtype == ctl::SOFT_RESET) {
            self.pe.tx[side.idx()][pos].expect = None;
        }
        if Self::other(side) == Side::Dut {
            self.expect(Key::GoodCrc(idx), f.end + limu("tTransmit_us", 195) * US, 1100 * US, Rule::GoodCrcMissing, "no GoodCRC for a message received with a good CRC");
        }
        if side == Side::Dut {
            self.pe_dut_msg(idx, f);
        }
        if m.hdr.is_data() && m.hdr.mtype == dat::BIST && side == Side::Dut {
            let mode = m.objs.first().map_or(0, |o| (o >> 28) as u8);
            if mode == 9 || mode == 10 {
                self.flag(Rule::BistDeprecated, f.start, format!("BIST mode {mode:#x} (Shared Test Mode) sent"));
            }
        }
        if m.sop != Sop::Sop && side == Side::Dut && !self.vconn_at(Side::Dut, f.start) {
            self.flag(Rule::CablePlugVconn, f.start, "message on SOP' / SOP'' while not the VCONN Source");
        }
    }

    fn judge_dut_header(&mut self, f: &Frame, m: &Msg) {
        // power / data role bits on SOP
        if m.sop == Sop::Sop {
            let mut r = self.pe.roles[Side::Dut.idx()];
            // the PS_RDY of the new Source carries the new role already
            if m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY && self.pe.prs.is_some_and(|p| p.old == Side::Lp && p.old_ps_rdy_gc.is_some()) {
                r.pr_src = true;
            }
            // the PS_RDY of both ports of a Fast Role Swap carries the new role
            if let Some(fr) = self.pe.frs {
                if m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY && fr.accept_gc.is_some() {
                    r.pr_src = fr.new_sink != Side::Dut;
                }
            }
            if m.hdr.b8 != r.pr_src || m.hdr.drole != r.dfp {
                self.flag(Rule::HeaderRoles, f.start, format!("header says power role {} data role {}, the port is {} / {}", m.hdr.b8 as u8, m.hdr.drole as u8, r.pr_src as u8, r.dfp as u8));
            }
        }
        let rev = m.hdr.rev;
        let bad = rev == 3 || rev == 0 || self.pe.lp_rev.is_some_and(|l| rev > l.max(1));
        if bad {
            self.flag(Rule::RevisionField, f.start, format!("specification revision field {rev}b against the partner's {:?}", self.pe.lp_rev));
        }
    }

    /// Sequence / retry checks of the protocol layer for the message `m` of `f.side`. Returns the log index of the message it retries.
    fn pl_check_tx(&mut self, f: &Frame, m: &Msg, pos: usize, _idx: usize) -> Option<usize> {
        let side = f.side;
        let judged = side == Side::Dut;
        let st = self.pe.tx[side.idx()][pos].clone();
        let id = m.hdr.id;
        let soft = m.hdr.is_control() && m.hdr.mtype == ctl::SOFT_RESET;
        let answers_soft = judged && m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT && st.last.is_none() && st.expect == Some(0) && self.log.iter().rev().find(|x| x.side == Side::Lp).is_some_and(|x| x.msg.hdr.is_control() && x.msg.hdr.mtype == ctl::SOFT_RESET);
        if answers_soft {
            if id != 0 {
                self.flag(Rule::SoftResetId, f.start, format!("Accept of a Soft_Reset with MessageID {id}"));
            }
            self.pe.norm_zero = true;
            return None;
        }
        if soft {
            if id != 0 && judged {
                self.flag(Rule::SoftResetId, f.start, format!("Soft_Reset with MessageID {id}"));
            }
            self.pe_soft_reset_sent(f);
            return None;
        }
        if let Some(pi) = st.last {
            let prev = self.log[pi].clone();
            let same_payload = norm(&prev.msg.payload()) == norm(&m.payload());
            let since = f.start.saturating_sub(prev.end);
            let window = limu("tReceive_max_us", 1100) * US + limu("tRetry_us", 195) * US;
            if prev.gc_end.is_none() && prev.msg.hdr.id == id && same_payload {
                if judged {
                    let attempts = prev.attempts;
                    if since < limu("tReceive_min_us", 900) * US || since > window {
                        self.flag(Rule::RetryTiming, f.start, format!("retry {} us after the message", since / US));
                    }
                    if attempts > limu("nRetryCount", 2) as u32 {
                        self.flag(Rule::RetryCount, f.start, format!("{} retries", attempts));
                    }
                }
                return Some(pi);
            }
            if prev.gc_end.is_none() && since < window + 100 * US {
                if prev.msg.hdr.id != id && same_payload && judged {
                    self.flag(Rule::RetrySameId, f.start, "a retry with a new MessageID");
                    return Some(pi);
                }
                if prev.msg.hdr.id == id && !same_payload && judged {
                    self.flag(Rule::RetrySameId, f.start, "a retry that is not the same message");
                    return Some(pi);
                }
            }
            if prev.gc_end.is_some() && prev.msg.hdr.id == id && same_payload && side == Side::Lp {
                // a duplicate of an acknowledged message of the partner: the DUT has to acknowledge but not process it again
                return Some(pi);
            }
            let want = st.expect.unwrap_or((prev.msg.hdr.id + 1) & 7);
            if id != want && judged {
                let r = if st.expect.is_some() { Rule::ResetCounters } else { Rule::MessageIdSequence };
                self.flag(r, f.start, format!("MessageID {id}, expected {want}"));
            }
        } else if let Some(want) = st.expect {
            if id != want && judged {
                self.flag(Rule::ResetCounters, f.start, format!("MessageID {id} after a reset, expected {want}"));
            }
        }
        None
    }

    /// An LP message that is a duplicate of one the DUT already acknowledged: the DUT must not answer it a second time.
    fn pl_dup_check(&mut self, prev: usize, f: &Frame) {
        if f.side == Side::Lp && self.log[prev].gc_end.is_some() {
            self.pe.lp_dup_resp_from = Some(prev);
            self.pe.last_dut_response_payload = self.pe.dut_msgs_since_lp.last().cloned();
        }
    }

    fn pl_goodcrc(&mut self, f: &Frame, m: &Msg) {
        let from = f.side;
        let to = Self::other(from);
        let Some(pos) = pos_of(m.sop) else { return };
        let Some(ei) = self.pe.tx[to.idx()][pos].last else { return };
        let e = self.log[ei].clone();
        // a retry of a message that was already acknowledged earlier does not change its acknowledged state
        if e.gc_end.is_some() && self.pe.lp_dup_resp_from != Some(ei) {
            return;
        }
        let gap = f.start.saturating_sub(e.end);
        if from == Side::Dut {
            if gap > limu("tTransmit_us", 195) * US {
                self.flag(Rule::GoodCrcTiming, f.start, format!("GoodCRC {} us after the message", gap / US));
            }
            if e.msg.hdr.rev == 1 && m.hdr.rev != 1 {
                self.flag(Rule::GoodCrcForm, f.start, format!("GoodCRC with revision {} for a Revision 2.0 message", m.hdr.rev));
            }
            if m.hdr.id != e.msg.hdr.id {
                self.flag(Rule::GoodCrcId, f.start, format!("GoodCRC with MessageID {} for {}", m.hdr.id, e.msg.hdr.id));
            }
        }
        self.cancel(Key::GoodCrc(ei));
        if e.gc_end.is_none() {
            self.ka_traffic(f.end);
            self.log[ei].gc_end = Some(f.end);
            if m.hdr.id == e.msg.hdr.id {
                self.pe_acked(ei);
            }
        }
    }

    // ---- the DUT's own messages ----------------------------------------------------------------------------------------------------------------

    fn pe_dut_msg(&mut self, idx: usize, f: &Frame) {
        let e = self.log[idx].clone();
        let m = &e.msg;
        self.ka_dut_msg();
        self.pe.dut_msgs_since_lp.push(norm(&m.payload()));
        // a DUT message that answers a duplicate: the same response twice
        if self.pe.lp_dup_resp_from.is_some() {
            let again = self.pe.last_dut_response_payload.as_ref().is_some_and(|p| *p == norm(&m.payload()));
            if again {
                self.flag(Rule::DuplicateDropped, f.start, "the DUT processed a duplicate message again");
            }
            self.pe.lp_dup_resp_from = None;
        }
        // BIST: nothing but GoodCRC after Test Data until Hard Reset; nothing at all for an invalid BIST
        if self.pe.bist_test_data {
            self.flag(Rule::BistTestData, f.start, "a message after BIST Test Data");
        }
        if f.start < self.pe.bist_ignore_until {
            self.flag(Rule::BistInvalidIgnored, f.start, "a message answering a BIST with an invalid / deprecated mode");
        }
        // collision avoidance
        self.pe_collision_avoidance(idx, f);
        // chunking
        if m.ext.is_some() {
            self.pe_chunks_dut(idx, f);
        }
        // AMS repetition (ECN Standardize AMS Repetition)
        let n = norm(&m.payload());
        let hit = self.pe.neg.iter().find(|(p, until)| *p == n && f.start < *until).map(|x| x.1);
        if let Some(until) = hit {
            self.flag(Rule::AmsRepeat, f.start, format!("the same AMS repeated {} ms before tAMSRepeat is over", (until - f.start) / MS));
        }
        let ty = m.hdr.mtype;
        let ctlm = m.hdr.is_control();
        // answers resolve obligations
        let answers: Vec<Key> = self.obl.iter().filter_map(|o| if let Key::Resp(i) = o.key { Some(Key::Resp(i)) } else { None }).collect();
        for k in answers {
            let Key::Resp(i) = k else { continue };
            if self.resp_ok(i, m) {
                if let Some(o) = self.resolve(k) {
                    if f.start > o.due {
                        self.flag(o.rule, f.start, format!("{} ({} us late)", o.what, (f.start - o.due) / US));
                    }
                }
            }
        }
        if m.hdr.is_data() {
            match ty {
                dat::SOURCE_CAP => self.dut_source_cap(idx, f),
                dat::SINK_CAP => {
                    // the SPR AVS Sink APDO is deprecated (PD-ECN SPR Sink AVS deprecation)
                    let pdos: Vec<Pdo> = m.objs.iter().map(|&o| Pdo::from_u32(o)).collect();
                    if pdos.iter().any(|p| matches!(p, Pdo::SprAvs { .. })) {
                        self.flag(Rule::CapsContent, f.start, "an SPR AVS APDO in Sink_Capabilities (deprecated)");
                    } else if let Some(w) = pdos.iter().find_map(|p| p.valid().err()) {
                        self.flag(Rule::CapsContent, f.start, w);
                    }
                }
                dat::REQUEST | dat::EPR_REQUEST => self.dut_request(idx, f),
                dat::EPR_MODE => self.dut_epr_mode(idx, f),
                dat::VENDOR_DEFINED => self.dut_vdm(idx, f),
                _ => {}
            }
        } else if ctlm {
            match ty {
                ctl::PS_RDY => self.dut_ps_rdy(f),
                ctl::FR_SWAP => self.frs_dut_fr_swap(f),
                ctl::DATA_RESET_COMPLETE => self.dr_dut_complete(f),
                ctl::ACCEPT | ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED => {}
                _ => {}
            }
        }
        if let Some(k) = ka::ectl_type(m) {
            if k == msg::ectl::EPR_KEEP_ALIVE && !self.pe.roles[Side::Dut.idx()].pr_src {
                self.ka_dut_keep_alive(f);
            }
        }
        if m.hdr.ext && ty == ext::EPR_SOURCE_CAP && m.ext.is_some_and(|e| e.chunk_no == 0) {
            if let Some(o) = self.resolve(Key::EprCaps) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, o.what);
                }
            }
        }
        // the first Source_Capabilities after a power role swap
        if m.hdr.is_data() && ty == dat::SOURCE_CAP {
            if let Some(g) = self.pe.prs_caps_gc.take() {
                if f.start < g + limu("tSwapSourceStart_ms", 20) * MS {
                    self.flag(Rule::SwapSourceStart, f.start, "Source_Capabilities before tSwapSourceStart");
                }
            }
        }
    }

    fn resp_ok(&self, i: usize, m: &Msg) -> bool {
        let q = &self.log[i].msg;
        let ty = m.hdr.mtype;
        let ctlm = m.hdr.is_control();
        let reply = |t: &[u8]| ctlm && t.contains(&ty);
        match (q.hdr.ndo > 0 || q.hdr.ext, q.hdr.mtype) {
            (true, dat::REQUEST) | (true, dat::EPR_REQUEST) if !q.hdr.ext => reply(&[ctl::ACCEPT, ctl::REJECT, ctl::WAIT]),
            _ if q.hdr.is_control() && q.hdr.mtype == ctl::SOFT_RESET => reply(&[ctl::ACCEPT]),
            _ if q.hdr.is_control() && matches!(q.hdr.mtype, ctl::DR_SWAP | ctl::PR_SWAP | ctl::VCONN_SWAP | ctl::FR_SWAP | ctl::DATA_RESET) => reply(&[ctl::ACCEPT, ctl::REJECT, ctl::WAIT, ctl::NOT_SUPPORTED]),
            _ if q.hdr.is_control() && q.hdr.mtype == ctl::GET_SOURCE_CAP => (m.hdr.is_data() && ty == dat::SOURCE_CAP) || reply(&[ctl::REJECT, ctl::NOT_SUPPORTED]),
            _ if q.hdr.is_control() && q.hdr.mtype == ctl::GET_SINK_CAP => (m.hdr.is_data() && ty == dat::SINK_CAP) || reply(&[ctl::REJECT, ctl::NOT_SUPPORTED]),
            _ if q.hdr.is_control() && q.hdr.mtype == ctl::GET_SOURCE_CAP_EXT => (m.hdr.ext && ty == ext::SOURCE_CAP_EXT) || reply(&[ctl::NOT_SUPPORTED]),
            _ if ka::ectl_type(q) == Some(msg::ectl::EPR_KEEP_ALIVE) => ka::ectl_type(m) == Some(msg::ectl::EPR_KEEP_ALIVE_ACK),
            _ if reserved(q) => reply(&[ctl::NOT_SUPPORTED, ctl::REJECT]),
            _ if q.hdr.is_data() && q.hdr.mtype == dat::VENDOR_DEFINED => m.hdr.is_data() && ty == dat::VENDOR_DEFINED || reply(&[ctl::NOT_SUPPORTED]),
            _ => true,
        }
    }

    fn pe_collision_avoidance(&mut self, idx: usize, f: &Frame) {
        let e = &self.log[idx];
        let ty = e.msg.hdr.mtype;
        let ctlm = e.msg.hdr.is_control();
        if e.msg.sop != Sop::Sop || self.pe.lp_rev.is_none_or(|r| r < 2) || e.msg.hdr.rev < 2 {
            return;
        }
        let dut_src = self.pe.roles[Side::Dut.idx()].pr_src;
        // is this the first message of an AMS the DUT starts (not a response, not Soft_Reset for a Sink)?
        let last_lp_answered = self.log[..idx].iter().rev().find(|x| x.side == Side::Lp);
        let after_lp = last_lp_answered.is_some_and(|x| x.gc_end.is_some() && f.start.saturating_sub(x.end) < 300 * MS && x.msg.hdr.mtype != ctl::GOOD_CRC && !x.msg.hdr.is_control());
        let _ = after_lp;
        let initiator = if ctlm {
            matches!(ty, ctl::GET_SOURCE_CAP | ctl::GET_SINK_CAP | ctl::DR_SWAP | ctl::PR_SWAP | ctl::VCONN_SWAP | ctl::GET_SOURCE_CAP_EXT | ctl::GET_STATUS | ctl::SOFT_RESET)
        } else {
            ty == dat::BIST || (ty == dat::EPR_MODE && e.msg.objs.first().is_some_and(|o| matches!((o >> 24) as u8, msg::epr::ENTER | msg::epr::EXIT))) || (ty == dat::VENDOR_DEFINED && (e.msg.objs.first().is_some_and(|h| (h >> 6) & 3 == 0)))
        };
        if !initiator {
            return;
        }
        if dut_src {
            if ctlm && ty == ctl::SOFT_RESET && false {
                return;
            }
            let ng = self.rp_level_since(Side::Dut, f.start);
            match ng {
                Some((2, since)) => {
                    if f.start < since + limu("tSinkTx_ms", 16) * MS {
                        self.flag(Rule::SourceSinkTx, f.start, format!("AMS (type {ty}) started {} us after Rp became SinkTxNG", (f.start - since) / US));
                    }
                }
                _ => self.flag(Rule::SourceSinkTx, f.start, "AMS started while Rp is not SinkTxNG"),
            }
        } else if !(ctlm && ty == ctl::SOFT_RESET) {
            // the Sink: SinkTxOK (3 A) at the start, or SinkTxNG for less than tSinkDelay
            let lp = self.rp_level_since(Side::Lp, f.start);
            match lp {
                Some((3, _)) => {}
                Some((_, since)) if f.start <= since + limu("tSinkDelay_ms", 5) * MS => {}
                _ => self.flag(Rule::SinkAmsRp, f.start, "AMS started while Rp is not SinkTxOK"),
            }
        }
    }

    /// The Rp code the side presents on its connected CC pin at `t` and since when (the history is the pin events; reconstructed from the frames' time stamps).
    fn rp_level_since(&self, side: Side, _t: Ps) -> Option<(u8, Ps)> {
        let pin = if side == Side::Dut { self.cfg.cable.a_pin } else { self.cfg.cable.b_pin };
        let h = &self.rp_hist[side.idx()][pin];
        let (t0, code) = *h.iter().rev().find(|e| e.0 <= _t)?;
        let mut since = t0;
        for e in h.iter().rev().filter(|e| e.0 <= t0) {
            if e.1 == code {
                since = e.0;
            } else {
                break;
            }
        }
        if code == 0 { None } else { Some((code, since)) }
    }

    fn pe_chunks_dut(&mut self, idx: usize, f: &Frame) {
        let e = self.log[idx].clone();
        let m = &e.msg;
        let eh = m.ext.unwrap();
        if !eh.chunked {
            self.pe.chunk_ty[Side::Dut.idx()] = m.hdr.mtype;
            if eh.data_size as usize > msg::MAX_LEGACY_LEN && !self.cfg.unchunked_ok {
                self.flag(Rule::UnchunkedLong, f.start, format!("unchunked extended message of {} bytes", eh.data_size));
            }
            return;
        }
        if eh.chunk_no > 9 {
            self.flag(Rule::ChunkSequence, f.start, "chunk number above 9");
        }
        if eh.req_chunk {
            // the DUT asks for a chunk: it has to be the next one of the message it is receiving
            let want = self.pe.chunk_next[Side::Dut.idx()];
            if eh.chunk_no != want {
                self.flag(Rule::ChunkSequence, f.start, format!("chunk request {} while chunk {want} is next", eh.chunk_no));
            }
            self.pe.chunk_next[Side::Dut.idx()] = want + 1;
            if let Some(o) = self.resolve(Key::Chunk(0)) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, o.what);
                }
            }
            self.pe.pend_chunk_req[Side::Lp.idx()] = None;
            return;
        }
        // a chunk response / the first chunk of a message of the DUT
        let n = eh.chunk_no as usize;
        if n > 0 {
            match self.pe.pend_chunk_req[Side::Dut.idx()] {
                Some(r) if r as usize == n => {}
                _ => self.flag(Rule::ChunkSequence, f.start, format!("chunk {n} sent without a request for it")),
            }
            if m.hdr.mtype != self.pe.chunk_ty[Side::Dut.idx()] {
                self.flag(Rule::ChunkSequence, f.start, "chunk response with another message type than the first chunk");
            }
            if let Some(o) = self.resolve(Key::Chunk(1)) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, o.what);
                }
            }
        } else {
            self.pe.chunk_ty[Side::Dut.idx()] = m.hdr.mtype;
        }
        let size = eh.data_size as usize;
        let rem = size.saturating_sub(msg::MAX_CHUNK_LEN * n);
        let want = if rem > msg::MAX_CHUNK_LEN { msg::MAX_CHUNK_LEN } else { (rem + 2).div_ceil(4) * 4 - 2 };
        if m.bytes.len() != want {
            self.flag(Rule::ChunkSize, f.start, format!("chunk {n} carries {} bytes, expected {want}", m.bytes.len()));
        }
        if rem > msg::MAX_CHUNK_LEN {
            self.pe.pend_chunk_req[Side::Dut.idx()] = None;
            self.pe.chunk_next[Side::Lp.idx()] = n as u8 + 1;
        }
    }

    fn dut_source_cap(&mut self, idx: usize, f: &Frame) {
        let e = self.log[idx].clone();
        let pdos: Vec<Pdo> = e.msg.objs.iter().map(|&o| Pdo::from_u32(o)).collect();
        if let Err(w) = msg::source_cap_order(&pdos) {
            self.flag(Rule::CapsContent, f.start, w);
        } else if let Some(w) = pdos.iter().find_map(|p| p.valid().err()) {
            self.flag(Rule::CapsContent, f.start, w);
        } else if let Err(w) = msg::source_cap_ecn(&pdos) {
            self.flag(Rule::CapsContent, f.start, w);
        }
        self.pe.caps = pdos;
        self.pe.caps_from = Some(Side::Dut);
        if let Some(o) = self.resolve(Key::FirstCap) {
            if f.start > o.due {
                self.flag(o.rule, f.start, o.what);
            }
        }
        if let Some(o) = self.resolve(Key::SoftCaps) {
            if f.start > o.due {
                self.flag(o.rule, f.start, o.what);
            }
        }
        // repeats while no GoodCRC arrives
        if let Some((prev_start, n)) = self.pe.last_dut_unacked_caps {
            let gap = f.start - prev_start;
            if gap < limu("tTypeCSendSourceCap_min_ms", 100) * MS || gap > limu("tTypeCSendSourceCap_max_ms", 200) * MS {
                self.flag(Rule::CapsInterval, f.start, format!("Source_Capabilities repeated after {} ms", gap / MS));
            }
            if n + 1 > limu("nCapsCount", 50) as u32 {
                self.flag(Rule::CapsInterval, f.start, "more than nCapsCount Source_Capabilities");
            }
            self.pe.last_dut_unacked_caps = Some((f.start, n + 1));
        } else {
            self.pe.last_dut_unacked_caps = Some((f.start, 1));
        }
    }

    fn dut_request(&mut self, idx: usize, f: &Frame) {
        self.ka_dut_request(f);
        let e = self.log[idx].clone();
        let m = &e.msg;
        let epr = m.hdr.mtype == dat::EPR_REQUEST;
        if epr != self.pe.epr_mode {
            self.flag(Rule::EprRequest, f.start, if epr { "EPR_Request outside EPR Mode" } else { "Request in EPR Mode" });
        }
        if let Some(o) = self.resolve(Key::Req(0)) {
            if f.start > o.due {
                self.flag(o.rule, f.start, format!("{} ({} us late)", o.what, (f.start - o.due) / US));
            }
        }
        let caps = if epr { self.pe.caps_epr.clone() } else { self.pe.caps.clone() };
        let rdo_w = m.objs[0];
        let pos = (rdo_w >> 28) as usize;
        if caps.is_empty() {
            return;
        }
        match pos.checked_sub(1).and_then(|i| caps.get(i)) {
            None => self.flag(Rule::RequestValid, f.start, format!("object position {pos} of {}", caps.len())),
            Some(p) => {
                self.pe.pps_pending = matches!(p, Pdo::Pps { .. });
                let rdo = Rdo::from_u32(rdo_w, p.is_apdo());
                if let Err(w) = msg::rdo_valid(&rdo, p) {
                    self.flag(Rule::RequestValid, f.start, w);
                }
                let mv = match p {
                    Pdo::Fixed { mv50, .. } => u32::from(*mv50) * 50,
                    _ => 0,
                };
                self.pe.contract_mv = mv;
            }
        }
    }

    fn dut_epr_mode(&mut self, idx: usize, f: &Frame) {
        let m = self.log[idx].msg.clone();
        let a = m.objs.first().map_or(0, |o| (o >> 24) as u8);
        match a {
            msg::epr::ENTER_ACK => {
                if let Some(o) = self.pe.epr_enter_gc {
                    let _ = o;
                }
            }
            msg::epr::ENTER_SUCCEEDED | msg::epr::ENTER_FAILED => {
                if self.pe.swap_pending[Side::Dut.idx()].is_none_or(|x| x.0 != msg::epr::ENTER_ACK) {
                    self.flag(Rule::EprEnterAck, f.start, "Enter Succeeded / Failed without Enter Acknowledged first");
                }
                if let Some(o) = self.resolve(Key::EprDone) {
                    if f.start > o.due {
                        self.flag(o.rule, f.start, o.what);
                    }
                }
            }
            _ => {}
        }
        if a == msg::epr::ENTER_ACK {
            self.pe.swap_pending[Side::Dut.idx()] = Some((a, idx));
            if let Some(o) = self.resolve(Key::EprAck(0)) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, o.what);
                }
            }
        }
    }

    fn dut_ps_rdy(&mut self, f: &Frame) {
        if self.pe.frs.is_some() && self.frs_dut_ps_rdy(f) {
            return;
        }
        if self.pe.dr.is_some() && self.dr_dut_ps_rdy(f) {
            return;
        }
        // after an Accept of a Request
        if let (Some(acc), Some(_)) = (self.pe.accept_gc, self.pe.pending_req.clone()) {
            if self.obl.iter().any(|o| o.key == Key::PsRdy) {
                self.cancel(Key::PsRdy);
                let dt = f.start.saturating_sub(acc);
                if dt < limu("tSrcTransition_ms", 25) * MS {
                    self.flag(Rule::PsRdyTiming, f.start, format!("PS_RDY {} ms after the Accept, before tSrcTransition", dt / MS));
                } else if dt > limu("tSrcTransReq_ms", 325) * MS {
                    self.flag(Rule::PsRdyTiming, f.start, format!("PS_RDY {} ms after the Accept", dt / MS));
                }
                let v = self.vbus_at(Side::Dut, f.start);
                let want = self.pe.contract_mv;
                if want != 0 && (u64::from(v) * 100 < u64::from(want) * limu("vSrcValid_lo_pct", 95) || u64::from(v) * 100 > u64::from(want) * limu("vSrcValid_hi_pct", 105)) {
                    self.flag(Rule::VoltageAtPsRdy, f.start, format!("VBUS {v} mV at PS_RDY for a {want} mV contract"));
                }
                self.pe.pending_req = None;
                self.pe.accept_gc = None;
                self.pe.pps_mode = std::mem::take(&mut self.pe.pps_pending);
                return;
            }
        }
        // power role swap
        if let Some(mut p) = self.pe.prs {
            if p.old == Side::Dut && p.old_ps_rdy_gc.is_none() {
                let dt = f.start.saturating_sub(p.accept_gc);
                if dt < limu("tSrcTransition_ms", 25) * MS || dt > limu("tSrcTransOff_ms", 690) * MS {
                    self.flag(Rule::PrSwapOffTiming, f.start, format!("old Source PS_RDY {} ms after the Accept", dt / MS));
                }
                if self.vbus_at(Side::Dut, f.start) != 0 {
                    self.flag(Rule::PrSwapVbusOff, f.start, "the old Source still supplies VBUS at its PS_RDY");
                }
                if self.term_at(Side::Dut, self.cfg.cable.a_pin, f.start) != Some(Term::Rd) {
                    self.flag(Rule::PrSwapRpToRd, f.start, "the old Source sends PS_RDY while its termination is not Rd");
                }
                self.cancel(Key::PrsOld);
                self.pe.prs = Some(p);
            } else if p.old != Side::Dut && p.old_ps_rdy_gc.is_some() && p.new_ps_rdy_gc.is_none() {
                let dt = f.start.saturating_sub(p.old_ps_rdy_gc.unwrap());
                if dt > limu("tSrcTransOn_ms", 280) * MS || self.vbus_at(Side::Dut, f.start) < tc::VSAFE5V_MIN_MV {
                    self.flag(Rule::PrSwapOnTiming, f.start, format!("new Source PS_RDY {} ms after the old one, VBUS {} mV", dt / MS, self.vbus_at(Side::Dut, f.start)));
                }
                self.cancel(Key::PrsNew);
                // the roles flip when it is acknowledged
                self.pe.roles[Side::Dut.idx()].pr_src = true;
                p.new_ps_rdy_gc = Some(f.end);
                self.pe.prs = Some(p);
            }
        }
        // VCONN swap
        if let Some(v) = self.pe.vcs {
            if v.old.is_some_and(|o| o != Side::Dut) {
                let dt = f.start.saturating_sub(v.accept_gc);
                self.cancel(Key::VcsPsRdy);
                if dt > limu("tVconnSourceOn_ms", 50) * MS || !self.vconn_at(Side::Dut, f.start) {
                    self.flag(Rule::VconnSwapTiming, f.start, format!("new VCONN Source PS_RDY {} ms after the Accept (VCONN on: {})", dt / MS, self.vconn_at(Side::Dut, f.start)));
                }
            }
        }
    }

    fn dut_vdm(&mut self, idx: usize, f: &Frame) {
        let m = self.log[idx].msg.clone();
        let h = msg::svdm_parse(m.objs[0]);
        if !h.structured {
            return;
        }
        if h.major != 1 || (h.cmd == 0) || (h.cmd < 16 && !(1..=6).contains(&h.cmd)) {
            self.flag(Rule::VdmHeader, f.start, format!("Structured VDM header {:#x}", m.objs[0]));
            return;
        }
        let pos_ok = if matches!(h.cmd, 4..=6) { h.pos != 0 } else { h.pos == 0 || h.cmd >= 16 };
        if !pos_ok && h.ctype == svdm::REQ {
            self.flag(Rule::VdmHeader, f.start, "object position of the command");
        }
        if h.ctype == svdm::REQ {
            if matches!(h.cmd, 1..=5) && !self.pe.roles[Side::Dut.idx()].dfp && m.sop == Sop::Sop {
                self.flag(Rule::VdmInitiator, f.start, "a UFP initiates a DFP-only Structured VDM command");
            }
            self.alt_dut_request(f, &m, &h);
            return;
        }
        // a response
        let Some(req) = self.log[..idx].iter().rev().find(|x| x.side == Side::Lp && x.msg.hdr.is_data() && x.msg.hdr.mtype == dat::VENDOR_DEFINED) else { return };
        let rq = msg::svdm_parse(req.msg.objs[0]);
        if rq.cmd != h.cmd || rq.svid != h.svid {
            self.flag(Rule::VdmResponseType, f.start, "response command / SVID differ from the request");
        }
        if h.ctype == svdm::ACK && h.cmd == svdm::DISCOVER_IDENTITY && m.objs.len() < 4 {
            self.flag(Rule::VdmResponseType, f.start, format!("Discover Identity ACK with {} objects", m.objs.len()));
        }
        let want = rq.minor.min(1);
        if h.major != rq.major.min(1) || h.minor != want {
            self.flag(Rule::VdmVersion, f.start, format!("response version {}.{} for a request of {}.{}", h.major, h.minor, rq.major, rq.minor));
        }
        self.alt_dut_response(f, &m, &h, &rq);
    }

    // ---- acknowledged messages: the flows start at the GoodCRC ---------------------------------------------------------------------------------------------

    fn pe_acked(&mut self, idx: usize) {
        let e = self.log[idx].clone();
        let t = e.gc_end.unwrap();
        let m = &e.msg;
        let ty = m.hdr.mtype;
        let ctlm = m.hdr.is_control();
        let from = e.side;
        // negative acknowledgements remember the AMS they answer
        if from == Side::Lp && ctlm && matches!(ty, ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED) {
            if let Some(q) = self.log[..idx].iter().rev().find(|x| x.side == Side::Dut && !(x.msg.hdr.is_control() && matches!(x.msg.hdr.mtype, ctl::ACCEPT | ctl::PS_RDY))) {
                let key = norm(&q.msg.payload());
                self.pe.neg.push((key, e.end + limu("tAMSRepeat_ms", 100) * MS));
            }
        }
        if from == Side::Dut && ctlm && matches!(ty, ctl::REJECT | ctl::WAIT | ctl::NOT_SUPPORTED) {
            // the LP's AMS answered negatively by the DUT: the LP repeats it, no rule on the LP
        }
        // the DUT's response to an LP request is due within tReceiverResponse of this GoodCRC (the DUT's own GoodCRC end `t`)
        if from == Side::Lp {
            let resp_due = t + limu("tReceiverResponse_ms", 15) * MS;
            let reply = |me: &mut Checker, rule: Rule, what: &str| {
                me.expect(Key::Resp(idx), resp_due, 2 * MS, rule, what.to_string());
            };
            if ctlm {
                match ty {
                    ctl::SOFT_RESET => reply(self, Rule::SoftResetAccept, "no Accept for a Soft_Reset within tReceiverResponse"),
                    ctl::DR_SWAP | ctl::PR_SWAP | ctl::VCONN_SWAP => reply(self, Rule::SwapResponse, "no answer to a swap request within tReceiverResponse"),
                    ctl::DATA_RESET => reply(self, Rule::DataResetResponse, "no answer to Data_Reset within tReceiverResponse"),
                    ctl::DATA_RESET_COMPLETE => self.dr_lp_complete(),
                    ctl::FR_SWAP => {
                        self.frs_lp_fr_swap(e.end);
                        reply(self, Rule::SwapResponse, "no answer to FR_Swap within tReceiverResponse")
                    }
                    ctl::GET_SOURCE_CAP | ctl::GET_SINK_CAP | ctl::GET_SOURCE_CAP_EXT => reply(self, Rule::RequestResponse, "no answer within tReceiverResponse"),
                    ctl::ACCEPT => self.lp_accept(idx, t),
                    ctl::PS_RDY => self.lp_ps_rdy(idx, t),
                    _ if reserved(m) => reply(self, Rule::NotSupported, "no Not_Supported for a reserved message type"),
                    _ => {}
                }
            } else if m.hdr.is_data() {
                match ty {
                    dat::SOURCE_CAP => {
                        self.pe.caps = m.objs.iter().map(|&o| Pdo::from_u32(o)).collect();
                        self.pe.caps_from = Some(Side::Lp);
                        if self.cfg.class != Class::Source {
                            self.expect(Key::Req(0), t + limu("tSenderResponse_ms", 27) * MS, 2 * MS, Rule::RequestTiming, "no Request within tSenderResponse of Source_Capabilities");
                        }
                    }
                    dat::REQUEST | dat::EPR_REQUEST => self.lp_request(idx, t),
                    dat::VENDOR_DEFINED => {
                        let h = msg::svdm_parse(m.objs[0]);
                        if h.structured && h.ctype == svdm::REQ {
                            if h.cmd != svdm::ATTENTION {
                                reply(self, Rule::VdmResponseTime, "no response to a Structured VDM request within tVDMReceiverResponse");
                            }
                        } else if h.structured {
                            self.alt_lp_response(idx);
                        }
                    }
                    dat::EPR_MODE => {
                        let a = m.objs[0] >> 24;
                        if a as u8 == msg::epr::ENTER_SUCCEEDED {
                            self.pe.epr_mode = true;
                        }
                        if a as u8 == msg::epr::ENTER && self.cfg.class != Class::Sink {
                            self.pe.epr_enter_gc = Some(t);
                            self.expect(Key::EprAck(0), resp_due, 2 * MS, Rule::EprEnterAck, "no Enter Acknowledged within tReceiverResponse");
                            self.expect(Key::EprDone, t + limu("tEnterEPR_ms", 550) * MS, 2 * MS, Rule::EprEnterTiming, "no Enter Succeeded / Failed within tEnterEPR");
                        }
                    }
                    dat::BIST => self.lp_bist(m, t),
                    _ if reserved(m) => reply(self, Rule::NotSupported, "no Not_Supported for a reserved message type"),
                    _ => {}
                }
            } else if ka::ectl_type(m) == Some(msg::ectl::EPR_KEEP_ALIVE) {
                if self.pe.epr_mode && self.pe.roles[Side::Dut.idx()].pr_src {
                    reply(self, Rule::EprKeepAliveAck, "no EPR_KeepAlive_Ack within tReceiverResponse");
                }
            } else if reserved(m) {
                reply(self, Rule::NotSupported, "no Not_Supported for a reserved message type");
            } else if m.hdr.ext && ty == ext::EPR_SOURCE_CAP {
                // the LP is the Source: the DUT is the Sink, it requests chunks
            }
            // chunks from the LP
            if let Some(eh) = m.ext {
                if eh.chunked && !eh.req_chunk {
                    let n = eh.chunk_no as usize;
                    if n == 0 {
                        self.pe.chunk_size[Side::Lp.idx()] = eh.data_size as usize;
                        self.pe.chunk_got[Side::Lp.idx()] = 0;
                        self.pe.chunk_next[Side::Dut.idx()] = 1;
                        self.pe.chunk_ty[Side::Lp.idx()] = ty;
                    }
                    if n == 0 {
                        self.pe.ext_buf.clear();
                    }
                    let take = self.pe.chunk_size[Side::Lp.idx()].saturating_sub(self.pe.ext_buf.len()).min(msg::MAX_CHUNK_LEN).min(m.bytes.len());
                    self.pe.ext_buf.extend_from_slice(&m.bytes[..take]);
                    self.pe.chunk_got[Side::Lp.idx()] += m.bytes.len().min(msg::MAX_CHUNK_LEN);
                    if self.pe.chunk_got[Side::Lp.idx()] < self.pe.chunk_size[Side::Lp.idx()] {
                        self.expect(Key::Chunk(0), t + limu("tChunkReceiverRequest_ms", 15) * MS, 2 * MS, Rule::ChunkRequestTiming, "no chunk request within tChunkReceiverRequest");
                    } else if ty == ext::EPR_SOURCE_CAP {
                        self.pe.caps_epr = self.pe.ext_buf.chunks_exact(4).map(|c| Pdo::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
                    }
                } else if eh.chunked && eh.req_chunk {
                    self.pe.pend_chunk_req[Side::Dut.idx()] = Some(eh.chunk_no);
                    self.expect(Key::Chunk(1), t + limu("tChunkReceiverResponse_ms", 15) * MS, 2 * MS, Rule::ChunkResponseTiming, "no chunk response within tChunkReceiverResponse");
                }
            }
        } else {
            // the DUT's message was acknowledged by the LP
            if let (Some(eh), true) = (m.ext, ty == ext::EPR_SOURCE_CAP) {
                // the EPR_Source_Capabilities of the DUT (a Source): the PDOs of the chunks
                if eh.chunk_no == 0 {
                    self.pe.ext_buf_dut.clear();
                }
                let take = (eh.data_size as usize).saturating_sub(self.pe.ext_buf_dut.len()).min(msg::MAX_CHUNK_LEN).min(m.bytes.len());
                self.pe.ext_buf_dut.extend_from_slice(&m.bytes[..take]);
                if self.pe.ext_buf_dut.len() >= eh.data_size as usize {
                    self.pe.caps_epr = self.pe.ext_buf_dut.chunks_exact(4).map(|c| Pdo::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
                }
            }
            if m.hdr.is_data() && ty == dat::SOURCE_CAP {
                self.pe.last_dut_unacked_caps = None;
                self.pe.caps_from = Some(Side::Dut);
            }
            if ctlm {
                match ty {
                    ctl::ACCEPT => self.dut_accept(idx, t),
                    ctl::PS_RDY => self.dut_ps_rdy_acked(idx, t),
                    _ => {}
                }
            }
            if m.hdr.is_data() && ty == dat::EPR_MODE {
                let a = (m.objs[0] >> 24) as u8;
                if a == msg::epr::ENTER_SUCCEEDED {
                    self.pe.epr_mode = true;
                    self.expect(Key::EprCaps, t + limu("tFirstSourceCap_ms", 250) * MS, 2 * MS, Rule::EprCaps, "no EPR_Source_Capabilities within tFirstSourceCap after Enter Succeeded");
                }
            }
            if m.hdr.is_data() && ty == dat::REQUEST || (m.hdr.is_data() && ty == dat::EPR_REQUEST) {
                self.pe.accept_gc = None;
            }
            if m.hdr.ext && ty == ext::EPR_SOURCE_CAP && m.ext.is_some_and(|x| x.chunk_no == 0) {
                // content of the EPR caps: seven SPR positions then EPR PDOs
                let b = &m.bytes;
                if b.len() >= 28 {
                    let n = m.ext.map_or(0, |x| x.data_size as usize) / 4;
                    let _ = n;
                }
            }
        }
    }

    fn lp_request(&mut self, idx: usize, t: Ps) {
        // the LP is the Sink: the DUT is a Source and judges the Request
        let m = self.log[idx].msg.clone();
        let rdo_w = m.objs[0];
        let pos = (rdo_w >> 28) as usize;
        let epr = m.hdr.mtype == dat::EPR_REQUEST;
        // positions of an EPR_Request refer to the EPR_Source_Capabilities (seven SPR positions, then the EPR PDOs)
        let caps = if epr && !self.pe.caps_epr.is_empty() { self.pe.caps_epr.clone() } else { self.pe.caps.clone() };
        let mut valid = false;
        let mut mv = 0;
        if let Some(p) = pos.checked_sub(1).and_then(|i| caps.get(i)) {
            let rdo = Rdo::from_u32(rdo_w, p.is_apdo());
            valid = msg::rdo_valid(&rdo, p).is_ok();
            self.pe.pps_pending = matches!(p, Pdo::Pps { .. });
            mv = match p {
                Pdo::Fixed { mv50, .. } => u32::from(*mv50) * 50,
                Pdo::Pps { .. } => u32::from(rdo.out_raw) * 20,
                _ => u32::from(rdo.out_raw) * 25,
            };
        }
        self.pe.pending_req = Some(PendingReq { valid });
        self.pe.contract_mv = mv;
        self.expect(Key::Resp(idx), t + limu("tReceiverResponse_ms", 15) * MS, 2 * MS, Rule::RequestResponse, "no Accept / Reject / Wait within tReceiverResponse of the Request");
    }

    fn lp_accept(&mut self, idx: usize, t: Ps) {
        // the LP accepted something the DUT asked for
        let q = self.log[..idx].iter().rev().find(|x| x.side == Side::Dut).cloned();
        let Some(q) = q else { return };
        let qt = q.msg.hdr.mtype;
        if q.msg.hdr.is_data() && (qt == dat::REQUEST || qt == dat::EPR_REQUEST) {
            // the Sink waits for PS_RDY: tPSTransition, Hard Reset when it does not come
            self.pe.ps_trans_gc = Some(t);
            self.expect(Key::PsTrans, t + (limu("tPSTransition_max_ms", 550) + limu("tSendHardReset_ms", 15)) * MS, 2 * MS, Rule::PsTransitionTimeout, "no PS_RDY and no Hard Reset within tPSTransition");
        }
        if q.msg.hdr.is_control() {
            match qt {
                ctl::DR_SWAP => self.flip_dfp(),
                ctl::PR_SWAP => self.start_prs(idx, t, Side::Lp),
                ctl::VCONN_SWAP => self.start_vcs(t),
                ctl::DATA_RESET => self.dr_start(t),
                ctl::FR_SWAP => {
                    // the DUT is the New Source (the Initial Sink) and waits for the PS_RDY of the New Sink: PSSourceOffTimer
                    self.frs_accept(t, false);
                    self.pe.prs_off_t0 = Some(t);
                    self.expect(Key::PrsOffEr, t + (limu("tPSSourceOff_max_ms", 920) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::PsSourceOffTimeout, "no PS_RDY from the New Sink and no ErrorRecovery within tPSSourceOff");
                }
                _ => {}
            }
        }
    }

    fn dut_accept(&mut self, idx: usize, t: Ps) {
        let q = self.log[..idx].iter().rev().find(|x| x.side == Side::Lp).cloned();
        let Some(q) = q else { return };
        let qt = q.msg.hdr.mtype;
        if q.msg.hdr.is_data() && (qt == dat::REQUEST || qt == dat::EPR_REQUEST) {
            if let Some(p) = self.pe.pending_req.clone() {
                if !p.valid {
                    self.flag(Rule::AcceptInvalid, self.log[idx].start, "Accept for an invalid Request");
                }
                self.pe.accept_gc = Some(t);
                let due = t + limu("tSrcTransReq_ms", 325) * MS;
                self.expect(Key::PsRdy, due, 2 * MS, Rule::PsRdyTiming, "no PS_RDY within tSrcTransReq of the Accept");
            }
        }
        if q.msg.hdr.is_control() {
            match qt {
                ctl::SOFT_RESET => {
                    if self.cfg.class != Class::Sink {
                        self.expect(Key::SoftCaps, t + limu("tFirstSourceCap_ms", 250) * MS, 2 * MS, Rule::FirstSourceCap, "no Source_Capabilities within tFirstSourceCap of the Soft_Reset Accept");
                    }
                }
                ctl::DR_SWAP => self.flip_dfp(),
                ctl::PR_SWAP => self.start_prs(idx, t, Side::Dut),
                ctl::FR_SWAP => self.frs_accept(t, true),
                ctl::DATA_RESET => self.dr_start(t),
                ctl::VCONN_SWAP => self.start_vcs(t),
                _ => {}
            }
        }
    }

    fn flip_dfp(&mut self) {
        for s in 0..2 {
            self.pe.roles[s].dfp = !self.pe.roles[s].dfp;
        }
    }

    fn start_prs(&mut self, _idx: usize, t: Ps, _acceptor: Side) {
        let old = if self.pe.roles[Side::Dut.idx()].pr_src { Side::Dut } else { Side::Lp };
        self.pe.prs = Some(Prs { old, accept_gc: t, old_ps_rdy_gc: None, new_ps_rdy_gc: None, old_ps_rdy_end: None });
        if old == Side::Dut {
            self.expect(Key::PrsOld, t + limu("tSrcTransOff_ms", 690) * MS, 2 * MS, Rule::PrSwapOffTiming, "no PS_RDY from the old Source within tSrcTransOff");
        } else {
            self.pe.prs_off_t0 = Some(t);
            self.expect(Key::PrsOffEr, t + (limu("tPSSourceOff_max_ms", 920) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::PsSourceOffTimeout, "no PS_RDY from the old Source and no ErrorRecovery within tPSSourceOff");
        }
    }

    fn start_vcs(&mut self, t: Ps) {
        let old = self.pe.vconn_holder.take();
        self.pe.vcs = Some(Vcs { old, accept_gc: t, ps_rdy_gc: None });
        if old == Some(Side::Lp) {
            self.expect(Key::VcsPsRdy, t + limu("tVconnSourceOn_ms", 50) * MS, 2 * MS, Rule::VconnSwapTiming, "no PS_RDY from the new VCONN Source within tVconnSourceOn");
        }
    }

    fn lp_ps_rdy(&mut self, _idx: usize, t: Ps) {
        // PS_RDY of the LP clears the Sink's PSTransition timer
        self.cancel(Key::PsTrans);
        if self.pe.ps_trans_gc.is_some() {
            self.pe.pps_mode = std::mem::take(&mut self.pe.pps_pending);
        }
        self.pe.ps_trans_gc = None;
        if self.pe.dr.is_some() && self.dr_lp_ps_rdy(t) {
            return;
        }
        if let Some(fr) = self.pe.frs {
            if fr.accept_gc.is_some() {
                if fr.new_sink == Side::Lp && fr.new_sink_ps_rdy_gc.is_none() {
                    self.cancel(Key::PrsOffEr);
                    self.frs_lp_ps_rdy(t);
                } else if fr.new_sink == Side::Dut {
                    self.frs_lp_new_source_ps_rdy();
                }
                return;
            }
        }
        if let Some(mut p) = self.pe.prs {
            if p.old == Side::Lp && p.old_ps_rdy_gc.is_none() {
                p.old_ps_rdy_gc = Some(t);
                self.pe.prs = Some(p);
                self.cancel(Key::PrsOffEr);
                // the new Source (the DUT) must send its PS_RDY within tSrcTransOn
                self.expect(Key::PrsNew, t + limu("tSrcTransOn_ms", 280) * MS, 2 * MS, Rule::PrSwapOnTiming, "no PS_RDY from the new Source within tSrcTransOn");
            } else if p.old == Side::Dut && p.old_ps_rdy_gc.is_some() && p.new_ps_rdy_gc.is_none() {
                // the new Source's PS_RDY is acknowledged: the swap is complete
                self.cancel(Key::PrsOnEr);
                self.pe.roles[Side::Lp.idx()].pr_src = true;
                self.pe.roles[Side::Dut.idx()].pr_src = false;
                self.cancel(Key::PrsNew);
                self.pe.prs = None;
            }
        }
        if let Some(mut v) = self.pe.vcs {
            if v.old == Some(Side::Dut) && v.ps_rdy_gc.is_none() {
                v.ps_rdy_gc = Some(t);
                self.pe.vcs = Some(v);
                if self.vconn_at(Side::Dut, t) {
                    self.expect(Key::VcsOff, t + limu("tVconnSourceOff_ms", 25) * MS, 0, Rule::VconnSwapTiming, "the old VCONN Source did not turn VCONN off within tVconnSourceOff");
                }
            }
        }
    }

    fn dut_ps_rdy_acked(&mut self, _idx: usize, t: Ps) {
        if self.pe.frs.is_some() {
            self.frs_dut_ps_rdy_acked(t);
            return;
        }
        if let Some(mut p) = self.pe.prs {
            if p.old == Side::Dut && p.old_ps_rdy_gc.is_none() {
                p.old_ps_rdy_gc = Some(t);
                self.pe.prs = Some(p);
                self.pe.prs_on_t0 = Some(t);
                self.expect(Key::PrsOnEr, t + (limu("tPSSourceOn_max_ms", 480) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::PsSourceOnTimeout, "no PS_RDY from the new Source and no ErrorRecovery within tPSSourceOn");
            } else if p.old == Side::Lp && p.old_ps_rdy_gc.is_some() && p.new_ps_rdy_gc.is_some() {
                // the new Source's PS_RDY is acknowledged: the swap is complete; the old Source's role flips now
                self.pe.roles[Side::Lp.idx()].pr_src = false;
                self.pe.prs_caps_gc = Some(t);
                self.pe.prs = None;
            }
        }
        if let Some(v) = self.pe.vcs {
            if v.old.is_some_and(|o| o != Side::Dut) {
                self.pe.vcs = None;
            }
        }
    }

    // ---- HR, signalling, VBUS / VCONN observations -----------------------------------------------------------------------------------------------------------

    pub(crate) fn pe_reset_signal(&mut self, f: &Frame, sop: Sop) {
        if sop != Sop::HardReset {
            return;
        }
        self.init_roles();
        // PS_TRANSITION: the Sink's Hard Reset
        if f.side == Side::Dut {
            self.ka_dut_hard_reset(f);
            if let Some(o) = self.resolve(Key::PsTrans) {
                let gc = self.pe.ps_trans_gc.unwrap_or(0);
                let dt = f.start.saturating_sub(gc);
                if dt < limu("tPSTransition_min_ms", 450) * MS || f.start > o.due {
                    self.flag(Rule::PsTransitionTimeout, f.start, format!("Hard Reset {} ms after the Accept", dt / MS));
                }
            }
        }
        for s in 0..2 {
            for p in 0..3 {
                self.pe.tx[s][p] = PlTx { last: None, expect: Some(0) };
            }
        }
        let src = matches!(self.drive[Side::Dut.idx()][self.cfg.cable.a_pin].term(), Some(Term::Rp(_))) || self.pe.roles[Side::Dut.idx()].pr_src;
        // the Type-C roles come back at a Hard Reset
        self.pe.roles[Side::Dut.idx()] = super::pe::Roles { pr_src: src, dfp: src };
        self.pe.roles[Side::Lp.idx()] = super::pe::Roles { pr_src: !src, dfp: !src };
        self.pe.prs = None;
        self.pe.vcs = None;
        self.pe.dr = None;
        self.pe.alt = Default::default();
        self.pe.pps_mode = false;
        self.pe.pps_pending = false;
        self.pe.pending_req = None;
        self.pe.accept_gc = None;
        self.pe.epr_mode = false;
        self.pe.bist_test_data = false;
        self.pe.last_dut_unacked_caps = None;
        self.obl.retain(|o| matches!(o.key, Key::HrVbusOff | Key::HrRecover));
        self.pe.neg.clear();
        let dut_vbus = self.vbus_at(Side::Dut, f.end);
        self.pe.hr = Some(Hr { end: f.end, started: false, zero_at: None });
        if dut_vbus >= tc::VSAFE5V_MIN_MV && self.cfg.class != Class::Sink {
            let due = f.end + (limu("tPSHardReset_max_ms", 35) + limu("tSafe0V_ms", 650)) * MS;
            self.expect(Key::HrVbusOff, due, 0, Rule::HardResetVbus, "VBUS not at vSafe0V within tPSHardReset + tSafe0V after the Hard Reset");
        } else if dut_vbus == 0 && self.cfg.class != Class::Sink {
            self.pe.hr = Some(Hr { end: f.end, started: true, zero_at: Some(f.end) });
        }
    }

    pub(crate) fn pe_dut_vbus(&mut self, t: Ps, prev: u32, mv: u32) {
        let lo = tc::VSAFE0V_MAX_MV;
        let hi = tc::VSAFE5V_MIN_MV;
        self.frs_dut_vbus(t, mv);
        if let Some(mut h) = self.pe.hr {
            if !h.started && mv < prev {
                h.started = true;
                if t < h.end + limu("tPSHardReset_min_ms", 25) * MS {
                    self.flag(Rule::HardResetVbus, t, format!("VBUS removal {} ms after the Hard Reset, before tPSHardReset", t.saturating_sub(h.end) / MS));
                }
            }
            if mv <= lo && h.zero_at.is_none() && h.started {
                h.zero_at = Some(t);
                self.cancel(Key::HrVbusOff);
                self.expect(Key::HrRecover, t + (limu("tSrcRecover_max_ms", 1000) + limu("tSrcTurnOn_ms", 275)) * MS, 0, Rule::HardResetRecover, "VBUS not back at vSafe5V within tSrcRecover + tSrcTurnOn");
            }
            if let Some(z) = h.zero_at {
                if mv >= hi && prev < hi {
                    if t < z + limu("tSrcRecover_min_ms", 660) * MS {
                        self.flag(Rule::HardResetRecover, t, format!("VBUS back {} ms after vSafe0V, before tSrcRecover", (t - z) / MS));
                    }
                    self.cancel(Key::HrRecover);
                    self.pe.hr = None;
                    if self.cfg.pd && self.cfg.class != Class::Sink {
                        self.expect(Key::FirstCap, t + limu("tFirstSourceCap_ms", 250) * MS, 2 * MS, Rule::FirstSourceCap, "no Source_Capabilities within tFirstSourceCap of vSafe5V after the Hard Reset");
                    }
                    return;
                }
            }
            self.pe.hr = Some(h);
        }
        // Swap Standby of the old Source: VBUS discharged to vSafe0V
        if let Some(p) = self.pe.prs {
            if p.old == Side::Dut && mv <= lo && prev > lo && t > p.accept_gc + (limu("tSrcTransition_ms", 25) + limu("tSrcSwapStdby_ms", 650)) * MS {
                self.flag(Rule::PrSwapStandby, t, format!("VBUS at vSafe0V {} ms after the Accept", (t - p.accept_gc) / MS));
            }
        }
        // VBUS application of a new Source (power role swap)
        if let Some(p) = self.pe.prs {
            if mv > lo && prev <= lo && p.old != Side::Dut && p.old_ps_rdy_end.is_none_or(|e| t < e) {
                self.flag(Rule::PrSwapVbusOn, t, "VBUS applied before the PS_RDY of the old Source");
            }
        }
        // a Source that started: the first Source_Capabilities are due
        if self.cfg.pd && prev <= lo && mv >= hi && self.cfg.class != Class::Sink && self.pe.hr.is_none() && self.pe.prs.is_none() && !self.pe_frs_active() {
            self.expect(Key::FirstCap, t + limu("tFirstSourceCap_ms", 250) * MS, 2 * MS, Rule::FirstSourceCap, "no Source_Capabilities within tFirstSourceCap of vSafe5V");
        }
        if let Some(h) = self.pe.hr {
            if h.zero_at.is_some() && mv >= hi {
                self.pe.hr = None;
            }
        }
    }

    pub(crate) fn pe_lp_vbus(&mut self, t: Ps, prev: u32, mv: u32) {
        // the LP recovering from a Hard Reset: the sink DUT is only waiting
        if let Some(h) = self.pe.hr {
            if self.cfg.class == Class::Sink && mv >= tc::VSAFE5V_MIN_MV && prev < tc::VSAFE5V_MIN_MV && t > h.end {
                self.pe.hr = None;
            }
        }
        if let Some(mut p) = self.pe.prs {
            if p.old == Side::Dut && mv == 0 && prev > 0 {
                let _ = &mut p;
            }
        }
    }

    pub(crate) fn pe_vconn(&mut self, t: Ps, side: Side, _pin: usize, on: bool) {
        if side == Side::Dut {
            self.dr_dut_vconn(t, on);
        }
        if side == Side::Dut && !on {
            // make before break: the new VCONN Source has to be on before the old one lets go
            if let Some((Side::Dut, until)) = self.pe.vconn_watch {
                if t <= until && !self.vconn_at(Side::Lp, t) {
                    self.flag(Rule::VconnSwapMbb, t, "the old VCONN Source turned VCONN off before the new one was on");
                    self.pe.vconn_watch = None;
                }
            }
            if let Some(v) = self.pe.vcs {
                if v.old == Some(Side::Dut) {
                    if let Some(o) = self.resolve(Key::VcsOff) {
                        if t > o.due {
                            self.flag(o.rule, t, o.what);
                        }
                    }
                }
            }
        }
        if side == Side::Dut && on {
            if let Some(v) = self.pe.vcs {
                if v.old.is_some_and(|o| o != Side::Dut) && !self.vconn_at(Side::Lp, t) && false {
                    self.flag(Rule::VconnSwapMbb, t, "the new VCONN Source turned VCONN on after the old one was off");
                }
            }
        }
    }

    fn lp_bist(&mut self, m: &Msg, t: Ps) {
        let mode = m.objs.first().map_or(0, |o| (o >> 28) as u8);
        match mode {
            5 => {
                self.expect(Key::Bist(0), t + limu("tBISTCarrierMode_ms", 300) * MS, 2 * MS, Rule::BistCarrierEntry, "no BIST carrier within tBISTCarrierMode");
                self.pe.carrier_after = Some(t);
            }
            8 => self.pe.bist_test_data = true,
            _ => self.pe.bist_ignore_until = t + 100 * MS,
        }
    }

    pub(crate) fn pe_carrier(&mut self, f: &Frame) {
        if let Some(o) = self.resolve(Key::Bist(0)) {
            if f.start > o.due {
                self.flag(o.rule, f.start, o.what);
            }
        }
        let d = f.release - f.start;
        if d < limu("tBISTContMode_min_ms", 30) * MS || d > limu("tBISTContMode_max_ms", 60) * MS {
            self.flag(Rule::BistCarrierDuration, f.start, format!("BIST carrier of {} ms", d / MS));
        }
    }

    pub(crate) fn pe_bad_attempt(&mut self, _f: &Frame, _m: &Msg) {}

    pub(crate) fn pe_soft_reset_sent(&mut self, f: &Frame) {
        // both ports restart at MessageID 0: the sender's next is 1, the receiver's Accept 0
        let (s, o) = (f.side.idx(), f.side.other().idx());
        self.pe.tx[s][0] = PlTx { last: None, expect: Some(1) };
        self.pe.tx[o][0] = PlTx { last: None, expect: Some(0) };
        self.pe.pending_req = None;
        self.pe.accept_gc = None;
        self.pe.pps_mode = false;
        self.pe.pps_pending = false;
        self.pe.prs = None;
        self.pe.vcs = None;
        self.cancel(Key::PsRdy);
        self.cancel(Key::PsTrans);
        self.pe.last_dut_unacked_caps = None;
        self.pe.neg.clear();
        let _ = f;
    }

    /// The DUT removed its termination on `pin` (ErrorRecovery or a detach): the PSSourceOff / PSSourceOn timers of a power role swap.
    pub(crate) fn pe_dut_open(&mut self, t: Ps, pin: usize) {
        if pin != self.cfg.cable.a_pin {
            return;
        }
        self.frs_dut_open(t);
        for (key, t0, min, name) in [(Key::PrsOffEr, self.pe.prs_off_t0, limu("tPSSourceOff_min_ms", 750), "tPSSourceOff"), (Key::PrsOnEr, self.pe.prs_on_t0, limu("tPSSourceOn_min_ms", 390), "tPSSourceOn"), (Key::DrFail, self.pe.dr.map(|d| d.t0), limu("tDataResetFail_min_ms", 300), "tDataResetFail"), (Key::DrFailUfp, self.pe.dr.map(|d| d.t0), limu("tDataResetFailUFP_min_ms", 450), "tDataResetFailUFP")] {
            if let (Some(o), Some(t0)) = (self.resolve(key), t0) {
                if t < t0 + min * MS {
                    self.flag(o.rule, t, format!("ErrorRecovery {} ms after the start of the timer, before {name}", t.saturating_sub(t0) / MS));
                } else if t > o.due {
                    self.flag(o.rule, t, format!("ErrorRecovery {} ms after the start of the timer, after {name} + tInitiateErrorRecovery", (t - t0) / MS));
                }
                self.pe.prs = None;
            }
        }
        // the port is not attached any more (or starts over after ErrorRecovery): the PD state of the connection is gone (not during a Hard Reset: a Source that supplies VCONN removes Rp then)
        if self.pe.hr.is_some() {
            return;
        }
        self.obl.retain(|o| matches!(o.key, Key::VbusOn | Key::VbusOff | Key::VconnOn | Key::VconnOff));
        self.pe = PeSt::default();
    }

    pub(crate) fn pe_finish(&mut self, _t_end: Ps) {}
}
