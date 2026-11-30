// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell of a spec-mode node: a [`Runner`] with the [`SpecLink`] shim on its lane pins.

use super::link::SpecLink;
use super::PhyMode;
use crate::bus::{PinsIn, PinsOut};
use crate::exec::Runner;

/// One node whose lanes carry the spec physical layer.
pub struct SpecNode {
    pub runner: Runner,
    pub link: SpecLink,
}

impl SpecNode {
    pub fn new(mut runner: Runner, width: usize) -> Self {
        runner.enable_spec();
        SpecNode { runner, link: SpecLink::new(width) }
    }

    /// One clock edge (same contract as [`Runner::clock`]).
    pub fn clock(&mut self, pins: PinsIn) -> PinsOut {
        self.link.set_mode(PhyMode::from_reg(self.runner.spec_mode()));
        let (row, ei) = self.link.rx_clock(&pins.link_in, pins.elec_idle_in & 1 != 0);
        let mut p = pins;
        p.link_in = row;
        p.elec_idle_in = (pins.elec_idle_in & !1) | u16::from(ei);
        let mut out = self.runner.clock(p);
        let (wire, wei) = self.link.tx_clock(&out.link_out, out.elec_idle_out & 1 != 0);
        if self.link.mode().block {
            out.link_out = wire;
            out.elec_idle_out = (out.elec_idle_out & !1) | u16::from(wei);
        }
        out
    }

    pub fn finished(&self) -> bool {
        self.runner.finished()
    }
}
