// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The inner half shared by the Intel shells (P-tile and R-tile): the pcie4 transaction core behind its PG213 CQ/CC/RQ/RC streams, with
//! the TLPs the application sends turned into CC (completion) or RQ (request) items and the CQ / RC items the core delivers turned into
//! TLPs; the FLR handshake of the inner core; the delayed link-up report; 10-bit tags and TLP prefixes.
//!
//! * **10-bit tags** (P-tile guide 4.4.8, R-tile 4.3.1.5): the inner core's tag is 8 bits. The bridge strips T9/T8 (DW0 bits 23 / 19) from a
//!   request and remembers them per low-8-bit tag (the guides forbid sharing the low 8 bits between 8-bit and 10-bit tags); the
//!   completion that comes back gets them again.
//! * **TLP prefixes** (PASID, 32 bits): accepted and counted; the inner link carries none, so the prefix is dropped (`[I]`: a gap).

use crate::conv;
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
        };
        b.next_in = b.idle_inputs();
        Ok(b)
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
            let it = conv::cc_from_tlp(&t)?;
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
            let it = conv::rq_from_tlp(&t, self.seq)?;
            let beats = self.rqp.pack(&it).map_err(|e| e.to_string())?;
            self.rq_q.extend(beats);
        }
        Ok(())
    }

    /// One core edge.
    pub fn step(&mut self, sys_reset_n: bool, intx: bool, flr_completed: bool, rx_backlog: usize, log: &mut Vec<String>, fatal: &mut Option<String>) -> StepOut {
        self.cyc += 1;
        let mut rx_new: Vec<Tlp> = Vec::new();
        // ---- handshakes of the inner core's outputs of the last edge
        let out = self.core_out.clone();
        if let (Some(b), true) = (out.cq.as_ref(), self.next_in.cq_tready) {
            match self.cqu.push_all(b) {
                Ok(items) => {
                    for it in items {
                        match conv::tlp_from_cq(&it) {
                            Ok(t) => {
                                if self.trace {
                                    log.push(trace_line(self.tag, self.cyc, "CQ->RX", &t, &it.desc));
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
                        let mut t = conv::tlp_from_rc(it);
                        let tag = (t.hdr[2] >> 8 & 0xff) as usize;
                        let hi = self.tag_hi[tag];
                        if hi != 0 {
                            t.hdr[0] |= if hi & 2 != 0 { T9 } else { 0 } | if hi & 1 != 0 { T8 } else { 0 };
                        }
                        if self.trace {
                            log.push(trace_line(self.tag, self.cyc, "RC->RX", &t, &it.desc));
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
            dsn: self.dsn,
            flr_done: u8::from(flr_done),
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
        StepOut { rx: rx_new, out: o, backlog: self.cc_q.len() + self.rq_q.len(), flr_rcvd: self.flr_latch }
    }
}
