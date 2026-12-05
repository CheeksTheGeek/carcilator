// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The combined ALLM / EMP / VRR checker: one object fed with the packets, MTW boundaries and frame timing of a source, reporting the rule ids of all three.

use super::allm::AllmChecker;
use super::emp::{EmpChecker, Pos};
use super::vrr::{Base, Frame, VrrChecker};
use crate::hf_vsdb::HfVsdb;
use crate::packet::Packet;
use crate::rev::Rev;
use crate::{Ps, Violation};

#[derive(Clone, Debug)]
pub struct ExtChecker {
    pub allm: AllmChecker,
    pub emp: EmpChecker,
    pub vrr: VrrChecker,
    pub vic: u8,
    printed: [usize; 3],
    pub mtws: u32,
    pub emps: u32,
    pub vsifs: u32,
}

impl ExtChecker {
    pub fn new(rev: Rev, caps: &HfVsdb, base: Base) -> ExtChecker {
        let mut emp = EmpChecker::new(rev, caps);
        emp.set_fapa(base.vblank(), 1);
        ExtChecker { allm: AllmChecker::new(rev, caps), emp, vrr: VrrChecker::new(rev, caps, base), vic: 0, printed: [0; 3], mtws: 0, emps: 0, vsifs: 0 }
    }

    /// A packet of the data island at `t`: HF-VSIF candidates go to ALLM, EMPs (HB0 0x7F) to the EMP checker.
    pub fn packet(&mut self, t: Ps, pos: Pos, p: &Packet) {
        if p.hb[0] == super::emp::EMP_TYPE {
            self.emps += 1;
            self.emp.packet(t, pos, p);
        } else if p.hb[0] == crate::packet::ty::IF_VENDOR {
            self.vsifs += 1;
            self.allm.packet(t, p);
        }
    }

    /// The MTW ends at `t` with the frame timing of the frame whose vertical blanking it was.
    pub fn end_mtw(&mut self, t: Ps, fr: &Frame) {
        let seen = self.emp.end_mtw(t);
        self.vrr.frame(t, &seen, fr, self.vic);
        self.mtws += 1;
    }

    /// Every violation reported since the last call, as `(rule id, time, text)`.
    pub fn drain(&mut self) -> Vec<(&'static str, Ps, String)> {
        let mut v: Vec<(&'static str, Ps, String)> = Vec::new();
        v.extend(self.allm.violations[self.printed[0]..].iter().map(|x: &Violation<_>| (x.rule.id(), x.t, x.msg.clone())));
        v.extend(self.emp.violations[self.printed[1]..].iter().map(|x| (x.rule.id(), x.t, x.msg.clone())));
        v.extend(self.vrr.violations[self.printed[2]..].iter().map(|x| (x.rule.id(), x.t, x.msg.clone())));
        self.printed = [self.allm.violations.len(), self.emp.violations.len(), self.vrr.violations.len()];
        v
    }

    /// The sorted distinct rule ids reported so far.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.allm.violations.iter().map(|x| x.rule.id()).chain(self.emp.violations.iter().map(|x| x.rule.id())).chain(self.vrr.violations.iter().map(|x| x.rule.id())).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}
