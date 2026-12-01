// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol rules of the checker that need to know what a Path carries (PCIe, USB3, DP tunneling, time synchronization packets, host interface and inter-domain packets).

use crate::chk::Proto;
use crate::net::Dir;
use crate::router::Ps;
use crate::rules::Rule;
use crate::tlp::Tlp;

type Found = Vec<(Rule, String)>;

#[derive(Default)]
pub struct ProtoChk {}

impl ProtoChk {
    pub fn tmu_pkt(&mut self, _t: Ps, _link: usize, _dir: Dir, _p: &Tlp) -> Found {
        vec![]
    }

    pub fn tunneled(&mut self, _t: Ps, _link: usize, _dir: Dir, _pr: Proto, _p: &Tlp) -> Found {
        vec![]
    }
}
