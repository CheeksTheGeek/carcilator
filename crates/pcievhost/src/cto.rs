// SPDX-License-Identifier: GPL-3.0-or-later
//! Completion Timeout observer of the requester (the pcieVhost engine that sends Non-Posted Requests), rule `CHK-TL:CplTimeout`
//! (PCI Express Base Specification 2.8 in 1.0, 2.8 / Device Control 2 from 2.0: "The Completion Timeout timer must expire if a Request is not
//! completed in 50 ms"; from 2.0 the Completion Timeout Value of Device Control 2 selects the range, see
//! [`crate::specrev::SpecRev::cto_bounds_us`]).
//!
//! Two halves, joined by four wrapper registers (outside the C register map, like `specphy::REG_EN`):
//!
//! * the engine ([`Engine::cto_issue`], [`Engine::cto_complete`]) keeps the issue time of every outstanding Non-Posted Request and publishes the
//!   oldest one (tag, `CLK_COUNT` at its issue, the symbol time of its data rate). Bookkeeping only and off unless the harness switched it on
//!   ([`REG_CTO_EN`]): nothing on the wires changes, and a node without the observer behaves as before;
//! * the harness ([`CtoWatch`], driven once per clock edge by `b2b --cto`) reads the registers, computes how long the oldest request has been
//!   outstanding and keeps the peak. Whether that peak is a violation depends on the revision and on the programmed Completion Timeout Value
//!   ([`CtoWatch::reported`]): the revision filter (`RevFilter`, `pcie-rev` being proprietary) decides whether the rule exists at the
//!   revision, the limit table is [`crate::specrev::SpecRev::cto_bounds_us`].

use crate::exec::Runner;
use crate::node::Engine;
use crate::specrev::{RevFilter, SpecRev};

/// Wrapper register: the harness sets it to 1 to switch the observer on (read by the engine).
pub const REG_CTO_EN: u32 = 242;
/// Wrapper register (written by the engine): the tag of the oldest outstanding Non-Posted Request, [`NONE`] if there is none.
pub const REG_CTO_TAG: u32 = 243;
/// Wrapper register (written by the engine): `CLK_COUNT` at the issue of that request.
pub const REG_CTO_T0: u32 = 244;
/// Wrapper register (written by the engine): the symbol time of the engine's data rate in 1/32 ns (Gen1 128).
pub const REG_CTO_SYM: u32 = 245;
/// [`REG_CTO_TAG`] when no request is outstanding.
pub const NONE: u32 = 0xffff_ffff;

/// The rule this observer reports.
pub const RULE: &str = "CHK-TL:CplTimeout";

/// Per engine: the outstanding Non-Posted Requests in issue order, `(tag, CLK_COUNT at issue)`.
#[derive(Clone, Debug, Default)]
pub struct CtoObs {
    outstanding: Vec<(u8, u32)>,
}

impl Engine {
    fn cto_on(&self) -> bool {
        self.port.access_now(REG_CTO_EN, 0, false) != 0
    }

    fn cto_publish(&self) {
        let (tag, t0) = self.cto.outstanding.first().map_or((NONE, 0), |&(t, c)| (u32::from(t), c));
        self.port.access_now(REG_CTO_TAG, tag, true);
        self.port.access_now(REG_CTO_T0, t0, true);
        self.port.access_now(REG_CTO_SYM, crate::link_opts::symbol_time_32ns(self.usrconf.data_rate) as u32, true);
    }

    /// A Non-Posted Request with `tag` was transmitted (called where the engine counts an outstanding completion).
    pub(crate) fn cto_issue(&mut self, tag: u8) {
        if !self.cto_on() {
            return;
        }
        let now = self.port.access_now(crate::bus::addr::CLK_COUNT, 0, false);
        self.cto.outstanding.retain(|&(t, _)| t != tag);
        self.cto.outstanding.push((tag, now));
        self.cto_publish();
    }

    /// The engine was reset: no Request is outstanding.
    pub(crate) fn cto_reset(&mut self) {
        if !self.cto.outstanding.is_empty() {
            self.cto.outstanding.clear();
            self.cto_publish();
        }
    }

    /// The last Completion of the Request with `tag` was received.
    pub(crate) fn cto_complete(&mut self, tag: u8) {
        if self.cto.outstanding.is_empty() {
            return;
        }
        let n = self.cto.outstanding.len();
        self.cto.outstanding.retain(|&(t, _)| t != tag);
        if self.cto.outstanding.len() != n {
            self.cto_publish();
        }
    }
}

/// The harness side of the observer for one node.
#[derive(Clone, Debug, Default)]
pub struct CtoWatch {
    /// The Completion Timeout Value (Device Control 2 bits 3:0) the requester is programmed with (from 2.0; Base 1.0 has no such register).
    pub value: u8,
    /// The longest time any Non-Posted Request has been outstanding so far, ns, and its tag.
    pub peak_ns: u64,
    pub peak_tag: Option<u8>,
    /// Distinct Non-Posted Requests seen (a change of the oldest outstanding one counts).
    pub seen: u64,
    last: Option<(u8, u32)>,
}

impl CtoWatch {
    pub fn new(value: u8) -> Self {
        CtoWatch { value: value & 0xF, ..Default::default() }
    }

    /// Switch the observer on in the engine of `r` (before the first clock).
    pub fn enable(r: &mut Runner) {
        r.cto_enable();
    }

    /// One clock edge of the node `r` (after [`Runner::clock`]).
    pub fn clock(&mut self, r: &Runner) {
        let (tag, t0, sym, clk) = r.cto_state();
        if tag == NONE {
            self.last = None;
            return;
        }
        let key = (tag as u8, t0);
        if self.last != Some(key) {
            self.last = Some(key);
            self.seen += 1;
        }
        let age_ns = u64::from(clk.wrapping_sub(t0)) * u64::from(sym) / 32;
        if age_ns > self.peak_ns {
            self.peak_ns = age_ns;
            self.peak_tag = Some(tag as u8);
        }
    }

    /// Is `CHK-TL:CplTimeout` reported at `rev` for the Completion Timeout Value `value`: a request was outstanding for longer than the upper
    /// bound of the range (a reserved value has no bound: nothing is reported).
    pub fn reported_at(&self, rev: SpecRev, value: u8) -> bool {
        rev.cto_bounds_us(value).is_some_and(|(_, hi_us)| self.peak_ns > hi_us * 1000)
    }

    /// The rule IDs reported at the filter's revision with the programmed value (empty: none; the rule not existing at the revision counts as none).
    pub fn violations(&self, f: RevFilter) -> Vec<&'static str> {
        if self.reported_at(f.rev, self.value) && f.keeps(RULE) { vec![RULE] } else { vec![] }
    }

    /// The finding at any revision (what the observer saw, whatever the revision's rule table says).
    pub fn violations_raw(&self, rev: SpecRev) -> Vec<&'static str> {
        if self.reported_at(rev, self.value) { vec![RULE] } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(peak_ns: u64, value: u8) -> CtoWatch {
        CtoWatch { value, peak_ns, ..Default::default() }
    }

    #[test]
    fn the_bound_follows_the_revision_and_the_programmed_range() {
        // 12 ms outstanding: Range A 0010b (10 ms) is exceeded from 2.0, the one range of 1.0 (50 ms) is not, the default range (50 ms) is not
        let w = watch(12_000_000, 0b0010);
        for r in SpecRev::ALL {
            assert_eq!(w.reported_at(r, 0b0010), r >= SpecRev::V2_0, "0010b at {r:?}");
            assert!(!w.reported_at(r, 0b0000), "default range at {r:?}");
            // 0101b (16 to 55 ms) is not exceeded at 12 ms; a reserved value has no bound
            assert!(!w.reported_at(r, 0b0101));
            assert!(!w.reported_at(r, 0b0011));
        }
        // 60 ms outstanding: exceeded at every revision with the default range / 1.0, not with 0110b (65 to 210 ms)
        let w = watch(60_000_000, 0);
        for r in SpecRev::ALL {
            assert!(w.reported_at(r, 0b0000), "50 ms upper bound at {r:?}");
            assert_eq!(w.reported_at(r, 0b0110), r < SpecRev::V2_0, "0110b at {r:?}: only the 1.0 range ends before 60 ms");
        }
        // exactly the upper bound is not a violation
        assert!(!watch(10_000_000, 0b0010).reported_at(SpecRev::V3_0, 0b0010));
        assert!(watch(10_000_001, 0b0010).reported_at(SpecRev::V3_0, 0b0010));
    }

    #[test]
    fn the_revision_filter_decides_whether_the_rule_exists() {
        let w = watch(12_000_000, 0b0010);
        let none = RevFilter { rev: SpecRev::V4_0, applies: |_, _| false };
        assert_eq!(w.violations(none), Vec::<&str>::new());
        assert_eq!(w.violations_raw(SpecRev::V4_0), vec![RULE]);
        let all = RevFilter { rev: SpecRev::V4_0, applies: |_, _| true };
        assert_eq!(w.violations(all), vec![RULE]);
    }
}
