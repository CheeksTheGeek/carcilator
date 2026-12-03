// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Shared helpers of the integration tests.

use ucie::chk::Checker;
use ucie::link::Link;
use ucie::phy::*;
use ucie::pins::Geometry;
use ucie::seq_table::*;

pub const MS: u64 = 20_000;

pub fn cfgs(g: Geometry) -> (PhyCfg, PhyCfg) {
    (PhyCfg::new(g, MS), PhyCfg::new(g, MS))
}

pub struct Run {
    pub reached: bool,
    pub ids: Vec<&'static str>,
    pub text: String,
    pub msgs: u64,
    pub frames: u64,
    pub id_windows: u64,
    pub lfsr_windows: u64,
}

/// Run the link with a checker on every tick until both modules are ACTIVE, then `extra` more ticks.
pub fn run_checked(l: &mut Link, max: u64, extra: u64) -> Run {
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    let mut reached = false;
    let mut left = extra;
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            reached = true;
            if left == 0 {
                break;
            }
            left -= 1;
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    Run { reached, ids: chk.rule_ids(), text, msgs: chk.msgs, frames: chk.frames, id_windows: chk.id_windows, lfsr_windows: chk.lfsr_windows }
}
