// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The link layer receiver of a 128b/132b main link (DP2 3.5.2.7, 2.7.2): it takes the super symbols `Rx128` typed (PHY sync symbols removed), converts the physical lanes back to
//! the four link layer lanes (physical lane `p` carries link layer lanes `p`, `p + n`, .. in turn, `n` physical lanes) and cuts the link symbol cycle stream into Link Layer frames at
//! the LLCP_MARKER. Complete frames (`v128::frame_len()` cycles) arrive in `frames`; `viol` has the violations (rules `DP-G11`, `DP-V1`).

use crate::c128::SuperOut;
use crate::rules::Rule;
use crate::v128::{C, ctl, frame_len};

pub struct Link128Rx {
    lanes: usize,
    pend: [Vec<(bool, u32)>; 4],
    started: bool,
    frame: Vec<C>,
    pub frames: Vec<Vec<C>>,
    pub viol: Vec<(Rule, String)>,
    viol_n: std::collections::BTreeMap<Rule, u32>,
    pub cycles: u64,
}

impl Link128Rx {
    pub fn new(lanes: usize) -> Link128Rx {
        Link128Rx { lanes, pend: Default::default(), started: false, frame: vec![], frames: vec![], viol: vec![], viol_n: Default::default(), cycles: 0 }
    }

    fn v(&mut self, r: Rule, m: String) {
        // a broken stream repeats the same report every cycle: keep the first ones
        let n = self.viol_n.entry(r).or_insert(0);
        if *n < 64 {
            self.viol.push((r, m));
        }
        *n += 1;
    }

    pub fn push(&mut self, so: &SuperOut) {
        let n = self.lanes;
        let r = 4 / n;
        for i in 0..4 {
            if so.sync && i == 0 {
                continue;
            }
            // before the first Link Layer frame the cycle grouping is not known (the idle stream is not made of whole cycles): wait for the LLCP_MARKER that opens a cycle
            if !self.started && self.pend[0].is_empty() && !(so.ctl[0][i] && so.w[0][i] & 15 == u32::from(ctl::LLCP_MARKER)) {
                continue;
            }
            for l in 0..n {
                self.pend[l].push((so.ctl[l][i], so.w[l][i]));
            }
            if self.pend[0].len() == r {
                self.cycle();
            }
        }
    }

    fn cycle(&mut self) {
        let n = self.lanes;
        let r = 4 / n;
        let all: Vec<(bool, u32)> = (0..n).flat_map(|l| self.pend[l].iter().copied()).collect();
        let first = self.pend[0][0];
        let same_type = all.iter().all(|x| x.0 == first.0);
        let same_value = !first.0 || all.iter().all(|x| x.1 & 15 == first.1 & 15);
        if !same_type || !same_value {
            self.v(Rule::LinkCycleTypes128, format!("link symbols of one link symbol cycle differ: {:08x?}", all.iter().map(|x| (u8::from(x.0), x.1)).collect::<Vec<_>>()));
        }
        let c = if first.0 {
            C::Ctl((first.1 & 15) as u8)
        } else {
            let mut w = [0u32; 4];
            for p in 0..n {
                for sub in 0..r {
                    w[p + n * sub] = self.pend[p][sub].1;
                }
            }
            C::Data(w)
        };
        for p in &mut self.pend {
            p.clear();
        }
        self.cycles += 1;
        self.on_cycle(c);
    }

    fn on_cycle(&mut self, c: C) {
        let marker = c == C::Ctl(ctl::LLCP_MARKER);
        if !self.started {
            if !marker {
                return;
            }
            self.started = true;
        }
        if marker && !self.frame.is_empty() {
            self.v(Rule::LinkFrame128, format!("LLCP_MARKER after {} link symbol cycles of a frame, {} expected", self.frame.len(), frame_len()));
            self.frame.clear();
        }
        if self.frame.is_empty() && !marker {
            self.v(Rule::LinkFrame128, "no LLCP_MARKER at the start of a Link Layer frame".into());
            return;
        }
        self.frame.push(c);
        if self.frame.len() == frame_len() {
            self.frames.push(std::mem::take(&mut self.frame));
        }
    }
}
