// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The inner half shared by the Intel shells (P-tile and R-tile): the pcie4 transaction core behind its PG213 CQ/CC/RQ/RC streams, with
//! the TLPs the application sends turned into CC (completion) or RQ (request) items and the CQ / RC items the core delivers turned into
//! TLPs; the FLR handshake of the inner core; the delayed link-up report; 10-bit tags and TLP prefixes.
//!
//! * **10-bit tags** (P-tile guide 4.4.8, R-tile 4.3.1.5): the inner core's tag is 8 bits. The bridge strips T9/T8 (DW0 bits 23 / 19) from a
//!   request and remembers them per low-8-bit tag (the guides forbid sharing the low 8 bits between 8-bit and 10-bit tags); the
//!   completion that comes back gets them again.
//! * **TLP prefixes** (PASID, 32 bits): accepted and counted; the inner link carries none, so the prefix is dropped (`[I]`: a gap).

use crate::conv::{self, FnMap};
use pcie4_axis::{tuser_width, Beat, CcPacker, CqUnpacker, Interface, RcUnpacker, RqPacker};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, Outputs, StreamIn};
use ptile_axis::Tlp;
use std::collections::VecDeque;

/// `coreclkout_hip` cycles between the inner link coming up and the shell reporting link-up (flow-control initialisation: the credit limits
/// are meaningful from then on; the guides do not say how long after link-up they are, `[I]`).
pub const LINK_UP_DELAY: u64 = 128;

/// DW0 bits of the two high tag bits of a 10-bit tag.
const T9: u32 = 1 << 23;
const T8: u32 = 1 << 19;

fn stream(b: Option<&Beat>, words: usize, uw: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; uw] },
    }
}

pub fn trace_line(tag: &str, cyc: u64, what: &str, t: &Tlp, desc: &[u32]) -> String {
    let d: Vec<String> = t.data.iter().take(4).map(|x| format!("{x:08x}")).collect();
    format!("{tag}: cyc {cyc} {what} hdr {:08x?} data[{}]({}) bar {} desc {:08x?}", t.hdr, t.data.len(), d.join(" "), t.bar, desc)
}

/// What one bridge step produced.
pub struct StepOut {
    /// TLPs the inner core delivered this edge (requests of the root complex and completions), in order.
    pub rx: Vec<Tlp>,
    /// The inner core's outputs of this edge (`lnk_up` is the REPORTED link state, [`LINK_UP_DELAY`] after the engine's).
    pub out: Outputs,
    /// Beats of CC / RQ queued and not yet taken by the core.
    pub backlog: usize,
    /// `flr_rcvd_pf_o`: high from the inner core's FLR until it has finished after the application's completion.
    pub flr_rcvd: bool,
    /// `flr_rcvd_pf_o` of every PF as a mask (bit 0 = [`StepOut::flr_rcvd`]).
    pub flr_pf: u8,
    /// `flr_rcvd_vf_o` this edge: (parent PF, VF number) of the VF whose FLR was received (a one-cycle pulse).
    pub flr_vf: Option<(u8, u16)>,
}

/// What the application answered on the FLR interface at this edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct FlrIn {
    /// `flr_completed_pf_i` (one bit per PF).
    pub pf: u8,
    /// `flr_completed_vf_i` with `flr_completed_pf_num_i` / `flr_completed_vf_num_i`.
    pub vf: Option<(u8, u16)>,
}

/// A set of function offsets (16-bit: up to 8 PFs + 2048 VFs).
#[derive(Clone, Default)]
struct FnBits(Vec<u64>);

impl FnBits {
    fn get(&self, f: u16) -> bool {
        self.0.get(usize::from(f) / 64).is_some_and(|w| w >> (f % 64) & 1 != 0)
    }
    fn set(&mut self, f: u16) {
        let i = usize::from(f) / 64;
        if self.0.len() <= i {
            self.0.resize(i + 1, 0);
        }
        self.0[i] |= 1 << (f % 64);
    }
    fn clear(&mut self, f: u16) {
        if let Some(w) = self.0.get_mut(usize::from(f) / 64) {
            *w &= !(1 << (f % 64));
        }
    }
    fn any(&self) -> bool {
        self.0.iter().any(|w| *w != 0)
    }
}

pub struct Bridge {
    core: Core,
    cqu: CqUnpacker,
    rcu: RcUnpacker,
    ccp: CcPacker,
    rqp: RqPacker,
    cc_q: VecDeque<Beat>,
    rq_q: VecDeque<Beat>,
    next_in: Inputs,
    core_out: Outputs,
    words: usize,
    uwords: [usize; 2],
    pub cyc: u64,
    flr_latch: bool,
    flr_acked: bool,
    flr_done_hold: u8,
    up_since: Option<u64>,
    seq: u8,
    /// T9/T8 of the 10-bit tag in flight per low-8-bit tag (bit 1 = T9, bit 0 = T8).
    tag_hi: [u8; 256],
    pub trace: bool,
    /// Device Serial Number (`cfg_dsn` of the inner core), served when the DSN capability is enabled.
    pub dsn: u64,
    pub tag: &'static str,
    /// TLPs with a prefix accepted (the prefix is dropped).
    pub prefixes: u64,
    /// 10-bit-tag requests carried.
    pub wide_tags: u64,
    /// The function numbering of the core as the interface names functions.
    pub fm: FnMap,
    /// Functions other than 0 whose FLR was notified (bit = ARI function number) and those the application has completed.
    fn_latch: FnBits,
    fn_acked: FnBits,
    /// VFs whose notification pulse is still to come, one pulse per two edges.
    vf_q: VecDeque<u16>,
    vf_gap: bool,
    /// Requests and completions the IP dropped / answered Unsupported Request for functions in FLR (guide 3.2.1.4).
    pub flr_dropped: u64,
    pub flr_ur: u64,
    /// Legacy INTA level of PFs 1..7 (the R-tile's `app_int_i[7:1]`), forwarded to the inner core.
    pub intx_pf: u8,
    /// Send a PTM Request message on the next edge (the shell's PTM requester; consumed).
    pub ptm_req: bool,
}

impl Bridge {
    pub fn new(c: &CoreCfg, core: Core) -> Result<Bridge, String> {
        let e = |x: pcie4_axis::Error| x.to_string();
        let words = c.width.bits() / 64;
        let uw = |i| tuser_width(i, c.width).div_ceil(64);
        let mut b = Bridge {
            core,
            cqu: CqUnpacker::new(c.axi(Interface::Cq)).map_err(e)?,
            rcu: RcUnpacker::new(c.axi(Interface::Rc)).map_err(e)?,
            ccp: CcPacker::new(c.axi(Interface::Cc)).map_err(e)?,
            rqp: RqPacker::new(c.axi(Interface::Rq)).map_err(e)?,
            cc_q: VecDeque::new(),
            rq_q: VecDeque::new(),
            next_in: Inputs::default(),
            core_out: Outputs::default(),
            words,
            uwords: [uw(Interface::Cc), uw(Interface::Rq)],
            cyc: 0,
            flr_latch: false,
            flr_acked: false,
            flr_done_hold: 0,
            up_since: None,
            seq: 0,
            tag_hi: [0; 256],
            trace: false,
            dsn: 0,
            tag: "TRACE",
            prefixes: 0,
            wide_tags: 0,
            fm: FnMap(c.multi.clone()),
            fn_latch: FnBits::default(),
            fn_acked: FnBits::default(),
            vf_q: VecDeque::new(),
            vf_gap: false,
            flr_dropped: 0,
            flr_ur: 0,
            intx_pf: 0,
            ptm_req: false,
        };
        b.next_in = b.idle_inputs();
        Ok(b)
    }

    /// The bus number of the endpoint (the Requester / Completer ID of the TLPs the core sends).
    fn bus(&self) -> u8 {
        (self.core.cpl_id() >> 8) as u8
    }

    /// Is the function (ARI number) between its FLR notification and the application's completion? Only on a multi-function core.
    fn in_flr(&self, f: u16) -> bool {
        if !self.fm.is_multi() {
            return false;
        }
        if f == 0 {
            return self.flr_latch && !self.flr_acked;
        }
        self.fn_latch.get(f) && !self.fn_acked.get(f)
    }

    fn idle_inputs(&self) -> Inputs {
        Inputs {
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(None, self.words, self.uwords[0]),
            rq: stream(None, self.words, self.uwords[1]),
            ..Default::default()
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Queue a TLP the application sent.
    pub fn queue_tx(&mut self, t: &Tlp, log: &mut Vec<String>) -> Result<(), String> {
        if t.prfx != 0 {
            self.prefixes += 1;
            if self.trace {
                log.push(format!("{}: cyc {} TLP prefix {:#010x} dropped (the inner link carries none)", self.tag, self.cyc, t.prfx));
            }
        }
        let mut t = t.clone();
        let dw0 = t.hdr[0];
        if conv::is_completion(dw0) {
            let it = conv::cc_from_tlp(&t, &self.fm, self.bus())?;
            let beats = self.ccp.pack(&it).map_err(|e| e.to_string())?;
            self.cc_q.extend(beats);
        } else {
            self.seq = self.seq.wrapping_add(1);
            let tag = (t.hdr[1] >> 8 & 0xff) as usize;
            let hi = u8::from(dw0 & T9 != 0) << 1 | u8::from(dw0 & T8 != 0);
            if ptile_axis::credit::class(dw0) == Some(1) {
                self.tag_hi[tag] = hi;
                self.wide_tags += u64::from(hi != 0);
            }
            t.hdr[0] &= !(T9 | T8);
            let it = conv::rq_from_tlp(&t, self.seq, &self.fm, self.bus())?;
            let beats = self.rqp.pack(&it).map_err(|e| e.to_string())?;
            self.rq_q.extend(beats);
        }
        Ok(())
    }

    /// One core edge (PF 0 only: the FLR answer is `flr_completed_pf_i[0]`).
    pub fn step(&mut self, sys_reset_n: bool, intx: bool, flr_completed: bool, rx_backlog: usize, log: &mut Vec<String>, fatal: &mut Option<String>) -> StepOut {
        self.step_ex(sys_reset_n, intx, FlrIn { pf: u8::from(flr_completed), vf: None }, rx_backlog, log, fatal)
    }

    /// A request or completion for a function in FLR: the IP discards posted requests and completions and answers non-posted requests
    /// Unsupported Request (guide 3.2.1.4). `true` = it was consumed here.
    fn flr_reject(&mut self, t: &Tlp, from_rc: bool) -> bool {
        let Some(f) = self.fm.join(t.func, t.vf_active, t.vf_num) else { return false };
        if !self.in_flr(f) {
            return false;
        }
        if !from_rc && ptile_axis::credit::class(t.hdr[0]) == Some(1) {
            let item = conv::ur_cc(t, f, self.bus());
            if let Ok(beats) = self.ccp.pack(&item) {
                self.cc_q.extend(beats);
                self.flr_ur += 1;
            }
        } else {
            self.flr_dropped += 1;
        }
        true
    }

    /// One core edge.
    pub fn step_ex(&mut self, sys_reset_n: bool, intx: bool, flr_in: FlrIn, rx_backlog: usize, log: &mut Vec<String>, fatal: &mut Option<String>) -> StepOut {
        self.cyc += 1;
        let flr_completed = flr_in.pf & 1 != 0;
        let mut rx_new: Vec<Tlp> = Vec::new();
        // ---- handshakes of the inner core's outputs of the last edge
        let out = self.core_out.clone();
        if let (Some(b), true) = (out.cq.as_ref(), self.next_in.cq_tready) {
            match self.cqu.push_all(b) {
                Ok(items) => {
                    for it in items {
                        match conv::tlp_from_cq(&it, &self.fm, out.cq_fn_hi) {
                            Ok(t) => {
                                if self.trace {
                                    log.push(trace_line(self.tag, self.cyc, "CQ->RX", &t, &it.desc));
                                }
                                if self.flr_reject(&t, false) {
                                    continue;
                                }
                                rx_new.push(t);
                            }
                            Err(e) => log.push(format!("dropped a CQ item: {e}")),
                        }
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("CQ beat: {e}"));
                }
            }
        }
        if let (Some(b), true) = (out.rc.as_ref(), self.next_in.rc_tready) {
            match self.rcu.push_all(b) {
                Ok(items) => {
                    for it in &items {
                        let mut t = conv::tlp_from_rc(it, &self.fm, self.bus());
                        let tag = (t.hdr[2] >> 8 & 0xff) as usize;
                        let hi = self.tag_hi[tag];
                        if hi != 0 {
                            t.hdr[0] |= if hi & 2 != 0 { T9 } else { 0 } | if hi & 1 != 0 { T8 } else { 0 };
                        }
                        if self.trace {
                            log.push(trace_line(self.tag, self.cyc, "RC->RX", &t, &it.desc));
                        }
                        if self.flr_reject(&t, true) {
                            continue;
                        }
                        rx_new.push(t);
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("RC beat: {e}"));
                }
            }
        }
        if self.next_in.rq.tvalid && out.rq_tready {
            self.rq_q.pop_front();
        }
        if self.next_in.cc.tvalid && out.cc_tready {
            self.cc_q.pop_front();
        }
        // ---- FLR: flr_rcvd stays high until the application pulses flr_completed. Only the first pulse of an FLR counts: an application that holds
        // the pulse longer must not keep the handshake open; once the inner core has finished (`flr_in_process` low) the output drops and
        // later pulses are ignored.
        if out.flr_in_process && !self.flr_latch {
            self.flr_latch = true;
            self.flr_acked = false;
        }
        if flr_completed && self.flr_latch && !self.flr_acked {
            self.flr_acked = true;
            self.flr_done_hold = 2;
        }
        let flr_done = self.flr_done_hold > 0;
        self.flr_done_hold = self.flr_done_hold.saturating_sub(1);
        if !out.flr_in_process && self.flr_latch && self.flr_acked && !flr_done {
            self.flr_latch = false;
        }
        // ---- the functions other than 0 of a multi-function core: PFs 1.. hold `flr_rcvd_pf_o` until the application's completion pulse (as
        // PF 0); a VF gets a one-cycle `flr_rcvd_vf_o` pulse with its numbers (pulses are spaced by an idle cycle so that two are never one)
        // and the application's `flr_completed_vf_i` names it; the core resets the function when it is told `flr_done_mask`.
        let mut done_mask = vec![0u64; 1 + out.flr_fn_hi.len().max(self.fn_latch.0.len())];
        let mut flr_vf = None;
        let flr_busy = out.flr_fn & !1 != 0 || out.flr_fn_hi.iter().any(|w| *w != 0) || self.fn_latch.any() || flr_in.pf & !1 != 0 || flr_in.vf.is_some() || !self.vf_q.is_empty();
        if let Some(m) = self.fm.0.clone().filter(|_| flr_busy || self.vf_gap) {
            let nf = m.functions();
            let slots = m.pf_slots();
            let fl = |f: usize| if f < 64 { out.flr_fn >> f & 1 != 0 } else { out.flr_fn_hi.get(f / 64 - 1).is_some_and(|w| w >> (f % 64) & 1 != 0) };
            for f in 1..nf {
                let fb = f as u16;
                if fl(f) && !self.fn_latch.get(fb) {
                    self.fn_latch.set(fb);
                    self.fn_acked.clear(fb);
                    if f >= slots {
                        self.vf_q.push_back(fb);
                    }
                }
            }
            for p in 1..slots as u16 {
                if flr_in.pf >> p & 1 != 0 && self.fn_latch.get(p) && !self.fn_acked.get(p) {
                    self.fn_acked.set(p);
                    done_mask[usize::from(p) / 64] |= 1 << (p % 64);
                }
            }
            if let Some((pf, vf)) = flr_in.vf
                && let Some(f) = self.fm.join(pf, true, vf)
                && self.fn_latch.get(f)
                && !self.fn_acked.get(f)
            {
                self.fn_acked.set(f);
                done_mask[usize::from(f) / 64] |= 1 << (f % 64);
            }
            if !self.vf_gap && let Some(f) = self.vf_q.pop_front() {
                let (pf, _, vf) = self.fm.split(f);
                flr_vf = Some((pf, vf));
                self.vf_gap = true;
            } else {
                self.vf_gap = false;
            }
            for f in 1..nf {
                let fb = f as u16;
                if self.fn_acked.get(fb) && !fl(f) && done_mask[f / 64] >> (f % 64) & 1 == 0 {
                    self.fn_latch.clear(fb);
                    self.fn_acked.clear(fb);
                }
            }
        }
        // ---- inputs for the next core edge
        let pending = rx_new.len() + rx_backlog;
        let inp = Inputs {
            sys_reset_n,
            cq_tready: pending < 64,
            rc_tready: pending < 64,
            cq_np_req: 3,
            cc: stream(self.cc_q.front(), self.words, self.uwords[0]),
            rq: stream(self.rq_q.front(), self.words, self.uwords[1]),
            intx_int: u8::from(intx),
            intx_pf: self.intx_pf,
            ptm_req: std::mem::take(&mut self.ptm_req),
            dsn: self.dsn,
            flr_done: u8::from(flr_done),
            flr_done_mask: done_mask[0],
            flr_done_hi: done_mask[1..].to_vec(),
            ..Default::default()
        };
        let prev = std::mem::replace(&mut self.next_in, inp);
        self.core_out = self.core.tick(&prev);
        let mut o = self.core_out.clone();
        // the link is reported up once flow-control initialisation has certainly finished
        if o.lnk_up {
            self.up_since.get_or_insert(self.cyc);
        } else {
            self.up_since = None;
        }
        o.lnk_up = self.up_since.is_some_and(|u| self.cyc - u >= LINK_UP_DELAY);
        log.extend(o.log.iter().cloned());
        if let Some(f) = &o.fatal {
            fatal.get_or_insert(f.clone());
        }
        let slots = self.fm.0.as_ref().map_or(4, |m| m.pf_slots());
        let flr_pf = u8::from(self.flr_latch) | (1..slots as u8).filter(|p| self.fn_latch.get(u16::from(*p))).fold(0u8, |a, p| a | 1 << p);
        StepOut { rx: rx_new, out: o, backlog: self.cc_q.len() + self.rq_q.len(), flr_rcvd: self.flr_latch, flr_pf, flr_vf }
    }
}
