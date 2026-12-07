// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `LinkChk` rules of RPMB round 2 (UFS-R9 .. UFS-R16): Secure Write Protect Configuration Block, RPMB Purge, the RPMB mode and Advanced RPMB
//! messages. The checker holds an ideal [`Rpmb`] engine (no defects) that it feeds with every request that crossed the link and compares the
//! response with: the expected result code names the rule that a different one breaks (Table 12.11). A child module of `chk`, so it reaches the
//! private state of the monitor.

use super::*;
use crate::rpmb::{adv_from_ehs, adv_mac, req, res, Msg, PURGE_PS};

/// Guard band (defined here) around the end of a purge: a device may finish a little before or after the checker's estimate; inside the
/// band the checker accepts either status.
pub const PURGE_GUARD: Ps = 100 * PS_US;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Idle,
    InProgress,
    Done,
    Unsure,
}

fn rule_of_result(exp: u16) -> Rule {
    match exp {
        res::AUTH => Rule::RpmbAuth,
        res::COUNTER => Rule::RpmbReplay,
        res::ADDRESS => Rule::RpmbAddress,
        res::SWP_PARAM => Rule::RpmbSwpParam,
        res::PURGING => Rule::RpmbPurgeBusy,
        _ => Rule::RpmbKeyOnce,
    }
}

impl LinkChk {
    fn purge_phase(&self, t: Ps) -> Phase {
        match self.purge_t {
            None => Phase::Idle,
            Some(t0) => {
                if t + PURGE_GUARD < t0 + PURGE_PS {
                    Phase::InProgress
                } else if t > t0 + PURGE_PS + PURGE_GUARD {
                    Phase::Done
                } else {
                    Phase::Unsure
                }
            }
        }
    }

    /// Reset of the device (power on, hardware): the write protect flags follow Table 12.4.
    pub(super) fn rpmb_reset(&mut self) {
        let before: Vec<_> = self.ideal.swp.clone();
        self.ideal.power_reset();
        if before != self.ideal.swp || self.ideal.swp.iter().flatten().any(|e| e.wpt != rpmb::wpt::NV) {
            self.swp_dirty = true;
        }
    }

    /// R15 for a SECURITY PROTOCOL IN / OUT of the RPMB W-LUN: a request of the wrong mode must fail with ILLEGAL REQUEST. Returns true when the
    /// request is of the right mode and the caller goes on.
    pub(super) fn rpmb_mode(&mut self, t: Ps, r: &Req, is_cc: bool, key_: Option<u8>) -> bool {
        let adv_req = r.u.ehs_len != 0;
        if adv_req == self.cfg.rpmb_adv {
            return true;
        }
        if !(is_cc && key_ == Some(sk::ILLEGAL_REQUEST)) {
            self.rep.flag(t, Rule::RpmbMode, format!("{} request accepted by a device in {} mode", if adv_req { "Advanced" } else { "Normal" }, if self.cfg.rpmb_adv { "Advanced" } else { "Normal" }));
        }
        false
    }

    /// Whether an authenticated read / write of the Normal mode path is certainly rejected for the purge in progress (a request in the guard band
    /// is not judged: the monitor loses track of the engine state).
    pub(super) fn rpmb_purge_busy(&mut self, t: Ps) -> bool {
        match self.purge_phase(t) {
            Phase::InProgress => true,
            Phase::Unsure => {
                self.desync = true;
                false
            }
            _ => false,
        }
    }

    /// Normal mode request of type 0006h - 0009h (one frame): run the ideal engine and keep the response it requires.
    pub(super) fn rpmb_ext_request(&mut self, t: Ps, frames: &[Frame]) -> bool {
        let typ = rpmb::get16(&frames[0], rpmb::OFF_TYPE);
        if !(req::SWP_WRITE..=req::PURGE_STATUS).contains(&typ) {
            return false;
        }
        self.ideal.key = self.rpmb.key;
        self.ideal.counter = self.rpmb.counter;
        let exp = self.ideal.normal_ext(frames);
        self.rpmb.counter = self.ideal.counter;
        self.want_ext = Some((typ, exp));
        if typ == req::PURGE {
            self.purge_pend = Some(t);
        }
        true
    }

    /// The response to a Normal mode request of type 0006h - 0009h.
    pub(super) fn rpmb_ext_response(&mut self, t: Ps, frames: &[Frame]) {
        let Some((typ, exp)) = self.want_ext.clone() else { return };
        let (f, e) = (&frames[0], &exp[0]);
        let got = Msg {
            typ: rpmb::get16(f, rpmb::OFF_TYPE),
            nonce: f[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16].try_into().unwrap(),
            counter: rpmb::get32(f, rpmb::OFF_COUNTER),
            addr: rpmb::get16(f, rpmb::OFF_ADDR),
            count: rpmb::get16(f, rpmb::OFF_COUNT),
            result: rpmb::get16(f, rpmb::OFF_RESULT),
            mac: f[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].try_into().unwrap(),
            data: f[rpmb::OFF_DATA..rpmb::OFF_DATA + 256].to_vec(),
        };
        let want = Msg {
            typ: rpmb::get16(e, rpmb::OFF_TYPE),
            nonce: e[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16].try_into().unwrap(),
            counter: rpmb::get32(e, rpmb::OFF_COUNTER),
            addr: 0,
            count: 0,
            result: rpmb::get16(e, rpmb::OFF_RESULT),
            mac: [0; 32],
            data: e[rpmb::OFF_DATA..rpmb::OFF_DATA + 256].to_vec(),
        };
        let mac_ok = self.rpmb.key.is_none_or(|k| rpmb::mac(&k, frames)[..] == f[rpmb::OFF_MAC..rpmb::OFF_MAC + 32]);
        self.compare_msg(t, typ, &got, &want, mac_ok);
        self.rpmb.counter = self.ideal.counter;
        self.want_ext = None;
    }

    /// Compare a response message with the ideal one (both modes): type and nonce (R3), result (rule of the expected result), Write Counter (R2),
    /// MAC (R1; `mac_ok` is the check of the MAC of the response itself) and the data of the reads that have a rule of their own.
    fn compare_msg(&mut self, t: Ps, typ: u16, got: &Msg, want: &Msg, mac_ok: bool) {
        if got.typ != want.typ || got.nonce != want.nonce {
            self.rep.flag(t, Rule::RpmbEcho, format!("response type {:04x} (expected {:04x}) or nonce differs", got.typ, want.typ));
        }
        let (gr, wr) = (got.result & 0x7f, want.result);
        if gr != wr {
            self.rep.flag(t, rule_of_result(wr), format!("RPMB result {gr:04x}, expected {wr:04x} for request {typ:04x}"));
            self.desync = true;
        } else if typ != req::KEY && got.counter != want.counter {
            self.rep.flag(t, Rule::RpmbCounter, format!("Write Counter {}, expected {}", got.counter, want.counter));
        }
        if self.rpmb.key.is_some() && typ != req::KEY && !mac_ok {
            self.rep.flag(t, Rule::RpmbMac, "MAC of the response differs".into());
        }
        if gr == wr && wr == res::OK {
            match typ {
                req::READ if !self.desync && got.data != want.data => {
                    self.rep.flag(t, Rule::RpmbReadData, "Advanced RPMB data differs from the last write".into());
                }
                req::SWP_READ if got.data != want.data => {
                    let rule = if self.swp_dirty { Rule::RpmbSwpReset } else { Rule::RpmbSwpRead };
                    self.rep.flag(t, rule, "Secure Write Protect Configuration Block differs from the last one written".into());
                    // follow the device: its entries are the configuration from now on
                    let lun = got.data[0] as usize;
                    if let Some(slot) = self.ideal.swp.get_mut(lun) {
                        *slot = (0..(got.data[1] as usize / 16).min(4)).map(|i| rpmb::SwpEntry::from_bytes(&got.data[16 + 16 * i..32 + 16 * i])).collect();
                    }
                }
                req::PURGE_STATUS => self.purge_status(t, got.data[0]),
                _ => {}
            }
            if typ == req::SWP_READ || typ == req::SWP_WRITE {
                self.swp_dirty = false;
            }
            if typ == req::PURGE {
                self.purge_t = self.purge_pend.take().or(Some(t));
            }
        }
        // follow the device on the counter so that one defect is reported once
        if gr == wr {
            self.ideal.counter = got.counter;
        }
    }

    fn purge_status(&mut self, t: Ps, status: u8) {
        let ok = match self.purge_phase(t) {
            Phase::Idle => status == 0,
            Phase::InProgress => status == 1,
            Phase::Done => status == 2,
            Phase::Unsure => status == 1 || status == 2,
        };
        if !ok {
            self.rep.flag(t, Rule::RpmbPurgeStatus, format!("purge status {status:02x} in phase {:?}", self.purge_phase(t)));
        }
        if status == 2 {
            self.purge_t = None;
        }
    }

    /// Advanced RPMB: one command (OUT or IN) carries the request in its EHS and returns the response in the EHS of its RESPONSE UPIU.
    pub(super) fn rpmb_adv(&mut self, t: Ps, r: &Req, u: &Upiu) {
        let is_out = r.u.cdb()[0] == op::SECURITY_OUT;
        let mut buf = vec![0u8; if is_out { r.u.edtl() as usize } else { 0 }];
        for (o, d) in &r.sent {
            let o = *o as usize;
            if o + d.len() <= buf.len() {
                buf[o..o + d.len()].copy_from_slice(d);
            }
        }
        let Some(rq) = adv_from_ehs(&r.u.ehs, buf) else { return };
        let got_data = if is_out { Vec::new() } else { r.data_in.clone() };
        let Some(got) = adv_from_ehs(&u.ehs, got_data) else {
            self.rep.flag(t, Rule::RpmbAdvEhs, format!("RESPONSE EHS of {} bytes, bLength {:02x}", u.ehs.len(), u.ehs.first().copied().unwrap_or(0)));
            return;
        };
        // the purge phase decides the result of reads and writes
        let phase = self.purge_phase(t);
        let rw = rq.typ == req::WRITE || rq.typ == req::READ;
        let busy = self.rpmb.key.is_some() && rw && (phase == Phase::InProgress || (phase == Phase::Unsure && got.result & 0x7f == res::PURGING));
        let want = if busy {
            let mut o = Msg::new(rq.typ << 8);
            o.nonce = rq.nonce;
            o.counter = self.ideal.counter;
            o.addr = rq.addr;
            o.count = rq.count;
            o.result = res::PURGING;
            o.data = got.data.clone();
            o
        } else {
            self.ideal.adv_request(&rq)
        };
        let mac_ok = match self.ideal.key {
            Some(k) => adv_mac(&k, &got.data, &got.meta()) == got.mac,
            None => true,
        };
        self.rpmb.key = self.ideal.key;
        self.compare_msg(t, rq.typ, &got, &want, mac_ok);
    }
}
