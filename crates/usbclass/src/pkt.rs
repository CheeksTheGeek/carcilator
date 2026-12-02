// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The packetisation rules: what a transfer looked like on the bus, from the data packets the host recorded ([`Ev::Pkts`]) and the iso
//! transactions ([`Ev::IsoOut`]). Rules PKT-1 .. PKT-5 (control read ended by a short packet, USBTMC Bulk-IN termination and NAK
//! behaviour, audio isochronous packet sizes).

use crate::Ps;
use crate::bytes::B;
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::uac::{self, UacFn};
use crate::walk::{Cfg, T_CS_ENDPOINT};
use crate::xfer::{Ev, PktEnd, PktRec, R, Rate};
use periph::Violation;
use usb::desc::Setup;

/// The last transfer the checker saw, for the packets that follow it.
#[derive(Clone, Debug)]
enum Last {
    None,
    Ctl { s: Setup, res: R<Vec<u8>> },
    BulkIn { ep: u8 },
}

pub struct PktCheck {
    vs: Vs,
    last: Last,
    mps0: usize,
    rate: Rate,
    tmc_in: Option<(u8, usize)>,
    tmc_out: Option<u8>,
    tmc_req: bool,
    uac: Option<UacPk>,
    /// The isochronous endpoints of the configuration: (number, IN, wMaxPacketSize as the descriptor has it).
    iso_eps: Vec<(u8, bool, u16)>,
}

/// What the audio rules need of the streaming endpoint.
struct UacPk {
    ep: u8,
    mps: usize,
    interval: u8,
    max_only: bool,
    rate_hz: Option<u32>,
}

impl PktCheck {
    pub fn new(cfg: &Cfg, cx: &crate::msc::Ctx) -> PktCheck {
        let tmc = cfg.ifaces.iter().find(|f| f.class == crate::inst::CLS_TMC && f.alt == 0);
        let tmc_in = tmc.and_then(|f| f.eps.iter().find(|e| e.is_in() && e.ty() == 2)).map(|e| (e.number(), usize::from(e.mps & 0x7FF)));
        let tmc_out = tmc.and_then(|f| f.eps.iter().find(|e| !e.is_in() && e.ty() == 2)).map(|e| e.number());
        let uac = uac::uac_ifaces(cfg).into_iter().find(|f| f.sub == uac::SUB_AS && f.alt == 1).and_then(|f| {
            let e = f.eps.iter().find(|e| e.ty() == 1 && (e.attr >> 4) & 3 == 0 && !e.is_in())?;
            let max_only = e.extra_of(T_CS_ENDPOINT).next().is_some_and(|d| B(d).u8(3) & 0x80 != 0);
            Some(UacPk { ep: e.number(), mps: usize::from(e.mps & 0x7FF) * (1 + if matches!(cx.rate, Some(Rate::Hs | Rate::Ss)) { usize::from((e.mps >> 11) & 3) } else { 0 }), interval: e.interval, max_only, rate_hz: None })
        });
        PktCheck { vs: Vs::default(), last: Last::None, mps0: if cx.mps0 == 0 { 64 } else { usize::from(cx.mps0) }, rate: cx.rate.unwrap_or(Rate::Fs), tmc_in, tmc_out, tmc_req: false, uac, iso_eps: cfg.ifaces.iter().flat_map(|f| f.eps.iter()).filter(|e| e.ty() == 1).map(|e| (e.number(), e.is_in(), e.mps)).collect() }
    }

    /// PKT-1: the data stage of a control read that returned less than wLength ends with a short packet.
    fn ctl_pkts(&mut self, s: Setup, res: &R<Vec<u8>>, recs: &[PktRec]) {
        if !s.dir_in() || s.w_length == 0 {
            return;
        }
        let data: Vec<&PktRec> = recs.iter().filter(|r| r.ep == 0 && r.dir_in).collect();
        let Some(last) = data.last() else { return };
        let got: usize = data.iter().filter(|r| r.end == PktEnd::Data).map(|r| r.len).sum();
        let full_before = !data.is_empty() && data.iter().filter(|r| r.end == PktEnd::Data).all(|r| r.len == self.mps0) && got > 0;
        if res.is_err() && matches!(last.end, PktEnd::Nak | PktEnd::Timeout) && full_before && got < usize::from(s.w_length) {
            self.vs.viol(Rule::PktCtlShort, format!("control read of {} bytes asked: {} full-size packets ({got} bytes), then the device answered {:?} instead of a short or zero-length packet", s.w_length, data.len().saturating_sub(1), last.end));
        }
    }

    /// PKT-2 and PKT-3: the USBTMC Bulk-IN endpoint.
    fn tmc_pkts(&mut self, recs: &[PktRec]) {
        let Some((ep, mps)) = self.tmc_in else { return };
        let data: Vec<&PktRec> = recs.iter().filter(|r| r.ep == ep && r.dir_in).collect();
        let Some(last) = data.last() else { return };
        let got: Vec<&&PktRec> = data.iter().filter(|r| r.end == PktEnd::Data).collect();
        if !self.tmc_req && !got.is_empty() {
            self.vs.viol(Rule::PktTmcNak, format!("Bulk-IN answered with {} data packets although no command message that expects a response was sent", got.len()));
        }
        if self.tmc_req && matches!(last.end, PktEnd::Nak | PktEnd::Timeout) && !got.is_empty() && got.iter().all(|r| r.len == mps) {
            self.vs.viol(Rule::PktTmcShort, format!("Bulk-IN transfer of {} packets of {mps} bytes is not terminated by a short packet (the device answered {:?})", got.len(), last.end));
        }
    }

    /// PKT-6 and PKT-7: the data PIDs of the transactions of one microframe of an isochronous endpoint (the records of one transfer).
    fn hb_pids(&mut self, recs: &[PktRec]) {
        let hs = matches!(self.rate, Rate::Hs | Rate::Ss);
        let eps = self.iso_eps.clone();
        for (ep, dir_in, raw) in eps {
            let group: Vec<&PktRec> = recs.iter().filter(|r| r.ep & 0xF == ep && r.dir_in == dir_in && r.end == PktEnd::Iso && r.pid != 0).collect();
            let n = group.len();
            if n == 0 {
                continue;
            }
            let max_tr = 1 + if hs { usize::from((raw >> 11) & 3) } else { 0 };
            // the 4-bit codes of Table 8-1
            const DATA0: u8 = 0b0011;
            const DATA1: u8 = 0b1011;
            const DATA2: u8 = 0b0111;
            const MDATA: u8 = 0b1111;
            let seq: Vec<u8> = group.iter().map(|r| r.pid).collect();
            let want: Vec<u8> = (0..n)
                .map(|i| {
                    if dir_in {
                        match n - 1 - i {
                            0 => DATA0,
                            1 => DATA1,
                            _ => DATA2,
                        }
                    } else if i + 1 < n {
                        MDATA
                    } else {
                        match n {
                            1 => DATA0,
                            2 => DATA1,
                            _ => DATA2,
                        }
                    }
                })
                .collect();
            if n > max_tr || seq != want {
                let rule = if dir_in { Rule::PktHbIn } else { Rule::PktHbOut };
                self.vs.viol(rule, format!("isochronous endpoint {ep} {}: {n} transactions (descriptor allows {max_tr}) with PIDs {:?}, expected {:?} (4-bit codes)", if dir_in { "IN" } else { "OUT" }, seq, want));
            }
        }
    }

    /// PKT-4 and PKT-5: one isochronous audio OUT packet.
    fn iso_out(&mut self, ep: u8, data: &[u8]) {
        let rate = self.rate;
        let Some(u) = &self.uac else { return };
        if ep & 0xF != u.ep {
            return;
        }
        if u.max_only && !data.is_empty() && data.len() != u.mps {
            self.vs.viol(Rule::PktUacMax, format!("isochronous packet of {} bytes on an endpoint that always needs wMaxPacketSize ({}) packets", data.len(), u.mps));
        }
        // a MaxPacketsOnly endpoint gets full packets, and a packet over wMaxPacketSize is rule UAC-9's (and USB-P10's) business
        if u.max_only || data.len() > u.mps {
            return;
        }
        let Some(hz) = u.rate_hz else { return };
        // the service interval: 2^(bInterval-1) frames (full speed, 1 ms) or microframes (high speed, 125 us)
        let per_s: u64 = if matches!(rate, Rate::Hs | Rate::Ss) { 8000 } else { 1000 };
        let shift = u32::from(u.interval.clamp(1, 16)) - 1;
        let div = per_s >> shift.min(20);
        if div == 0 {
            return;
        }
        let nominal_x = u64::from(hz) * 1000 / div; // nominal frames per packet, times 1000
        let n = (data.len() / UacFn::FRAME) as u64 * 1000;
        // defined here: within one audio frame of the nominal number of frames of one service interval
        if n + 1000 < nominal_x || n > nominal_x + 1000 {
            self.vs.viol(Rule::PktUacSize, format!("isochronous packet of {} audio frames, nominal {:.3} at {hz} Hz every {div} per second", n / 1000, nominal_x as f64 / 1000.0));
        }
    }
}

impl ClassCheck for PktCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Rate(r) => self.rate = *r,
            Ev::Device(d) => {
                let m = usize::from(B(d).u8(7));
                if m != 0 {
                    self.mps0 = m;
                }
            }
            Ev::Ctl { s, out, res } => {
                // the sample rate of the audio clock: SET_CUR of the sampling frequency (UAC2 clock source, UAC1 endpoint control)
                if let Some(u) = &mut self.uac
                    && s.b_request == 0x01
                    && (s.w_value >> 8) == 1
                    && res.is_ok()
                    && matches!(out.len(), 3 | 4)
                {
                    u.rate_hz = Some(out.iter().take(4).enumerate().fold(0u32, |a, (i, b)| a | (u32::from(*b) << (8 * i))));
                }
                self.last = Last::Ctl { s: *s, res: res.clone() };
            }
            Ev::BulkOut { ep, data, res: Ok(()), .. } if Some(*ep & 0xF) == self.tmc_out => {
                if B(data).u8(0) == 2 {
                    self.tmc_req = true;
                }
            }
            Ev::BulkIn { ep, .. } => self.last = Last::BulkIn { ep: *ep & 0xF },
            Ev::IsoOut { ep, data } => self.iso_out(*ep, data),
            Ev::Pkts(recs) => {
                self.hb_pids(recs);
                match self.last.clone() {
                    Last::Ctl { s, res } => self.ctl_pkts(s, &res, recs),
                    Last::BulkIn { ep } if Some(ep) == self.tmc_in.map(|x| x.0) => {
                        self.tmc_pkts(recs);
                        // a transfer that carried data answers the request
                        if recs.iter().any(|r| r.ep == ep && r.dir_in && r.end == PktEnd::Data) {
                            self.tmc_req = false;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}
