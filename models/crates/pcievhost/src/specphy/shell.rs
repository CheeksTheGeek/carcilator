// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell of a spec-mode node: a [`Runner`] with the [`SpecLink`] shim on its lane pins.

use super::checker::{Checker128, Checker64, Violation};
use super::link::SpecLink;
use super::os::Rate;
use super::PhyMode;
use crate::bus::{PinsIn, PinsOut};
use crate::exec::Runner;
use crate::specrev::RevFilter;

/// Engine rows (transmit, receive) recorded by the debug tap.
pub type Tap = (Vec<[u16; 16]>, Vec<[u16; 16]>);

/// One node whose lanes carry the spec physical layer.
pub struct SpecNode {
    pub runner: Runner,
    pub link: SpecLink,
    /// The lane checkers on this node's transmit pins (see [`SpecNode::enable_check`]).
    chk: Option<(Option<Checker128>, Option<Checker64>)>,
    /// The Base Specification revision the lane checkers apply (default 6.0: every rule).
    rev: RevFilter,
    width: usize,
    /// Debug taps: the engine rows entering the shim (transmit) and leaving it (receive) while 128b/130b or flit coding is on.
    pub tap: Option<Tap>,
}

impl SpecNode {
    pub fn new(mut runner: Runner, width: usize) -> Self {
        runner.enable_spec();
        SpecNode { runner, link: SpecLink::new(width), chk: None, rev: RevFilter::default(), width, tap: None }
    }

    /// Watch this node's transmit pins with the lane checker (rules in `docs/ref/pcie-phy/rules.md`).
    pub fn enable_check(&mut self) {
        self.chk = Some((None, None));
    }

    /// [`SpecNode::enable_check`] against Base Specification revision `f.rev`: a rule that does not exist at the revision is not reported
    /// ([`SpecNode::violations`]); [`SpecNode::violations_raw`] keeps every finding.
    pub fn enable_check_rev(&mut self, f: RevFilter) {
        self.chk = Some((None, None));
        self.rev = f;
    }

    /// Every violation the checker found so far, whatever the revision (empty when the checker is off).
    pub fn violations_raw(&self) -> Vec<Violation> {
        match &self.chk {
            Some((a, b)) => a.iter().flat_map(|c| c.violations.clone()).chain(b.iter().flat_map(|c| c.violations.clone())).collect(),
            None => vec![],
        }
    }

    /// The violations that exist at the checker's revision (empty when the checker is off).
    pub fn violations(&self) -> Vec<Violation> {
        self.violations_raw().into_iter().filter(|v| self.rev.keeps(v.id)).collect()
    }

    /// Blocks (128b/130b) and flits (64 GT/s) the checker has decoded.
    pub fn checked(&self) -> (u64, u64) {
        match &self.chk {
            Some((a, b)) => (a.as_ref().map_or(0, |c| c.blocks), b.as_ref().map_or(0, |c| c.flits)),
            None => (0, 0),
        }
    }

    fn check(&mut self, row: &[u16; 16], ei: bool) {
        let m = self.link.mode();
        let w = self.width;
        let rev = self.rev;
        let Some((c128, c64)) = &mut self.chk else { return };
        if !m.block || ei {
            if let Some(c) = c128 {
                c.idle();
            }
            if let Some(c) = c64 {
                c.idle();
            }
            return;
        }
        if m.flit && m.rate_gen >= 6 {
            c64.get_or_insert_with(|| Checker64::new(w, m.tx_precode, false).with_spec_rev(rev)).clock(row);
        } else if let Some(r) = Rate::from_gen(m.rate_gen as u32) {
            c128.get_or_insert_with(|| Checker128::new(w, r, m.tx_precode && r == Rate::G5).with_spec_rev(rev)).clock(row);
        }
    }

    /// One clock edge (same contract as [`Runner::clock`]).
    pub fn clock(&mut self, pins: PinsIn) -> PinsOut {
        self.link.set_mode(PhyMode::from_reg(self.runner.spec_mode()));
        let (row, ei) = self.link.rx_clock(&pins.link_in, pins.elec_idle_in & 1 != 0);
        let mut p = pins;
        p.link_in = row;
        p.elec_idle_in = (pins.elec_idle_in & !1) | u16::from(ei);
        let mut out = self.runner.clock(p);
        if let (Some((tx, rx)), true) = (&mut self.tap, self.link.mode().block) {
            rx.push(row);
            tx.push(out.link_out);
        }
        let (wire, wei) = self.link.tx_clock(&out.link_out, out.elec_idle_out & 1 != 0);
        if self.link.mode().block {
            out.link_out = wire;
            out.elec_idle_out = (out.elec_idle_out & !1) | u16::from(wei);
            self.check(&wire, wei);
        }
        out
    }

    pub fn finished(&self) -> bool {
        self.runner.finished()
    }
}
