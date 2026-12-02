// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Completion Timeout observer of the pcieVhost requester (`pcievhost::cto`, rule `CHK-TL:CplTimeout`) against the six revisions: one
//! simulated run of the fault scenario (`usercodeCtoFault`: a Memory Read that no Completion answers for 12 ms) is judged at every revision and
//! every Completion Timeout Value, the verdict expected from `pcie_rev::Limits` (the proprietary table) and from the hand-written oracle.

use pcie_rev::SpecRev;
use pcievhost::specrev::{RevFilter, SpecRev as G};
use pcievhost_scenarios::b2b::run_report;

fn filter(r: G) -> RevFilter {
    RevFilter { rev: r, applies: pcie_rev::applies_index }
}

fn run(scenario: &str, value: u8) -> pcievhost_scenarios::b2b::Report {
    let args = vec![scenario.to_string(), "--cto".to_string(), value.to_string()];
    let rep = run_report(args, None);
    assert!(rep.finished, "{scenario}: the simulation did not finish (edge {})", rep.edges);
    rep
}

/// 12 ms outstanding: every revision and every Completion Timeout Value is judged by the upper bound of its range.
#[test]
fn the_uncompleted_request_is_judged_by_the_range_of_the_revision() {
    let rep = run("usercodeCtoFault", 2);
    let w = rep.cto.expect("the observer was asked for");
    assert!(w.seen >= 2, "the observer saw {} requests", w.seen);
    assert!(w.peak_ns >= 12_000_000 && w.peak_ns < 12_100_000, "the request was outstanding for {} ns", w.peak_ns);
    let mut reported = 0;
    for (i, r) in SpecRev::ALL.iter().enumerate() {
        let g = G::ALL[i];
        for v in 0..16u8 {
            let want = r.limits().cto_bounds_us(v).is_some_and(|(_, hi)| 12_000 > hi);
            assert_eq!(w.reported_at(g, v), want, "value {v:04b} at {r}");
            // the rule exists at every revision (CHK-TL:CplTimeout is a 1.0 rule): the filter does not hide it
            assert!(filter(g).keeps(pcievhost::cto::RULE));
            reported += usize::from(want);
        }
        // the programmed value of the run, 0010b (1 ms to 10 ms): reported from 2.0, not at 1.0 (50 ms)
        let mut at = pcievhost::cto::CtoWatch::new(2);
        at.peak_ns = w.peak_ns;
        let got = at.violations(filter(g));
        assert_eq!(got.is_empty(), *r == SpecRev::V1_0, "0010b at {r}: {got:?}");
        assert_eq!(pcie_rev::oracle::applies("CHK-TL:CplTimeout", *r), true);
    }
    assert!(reported > 0, "nothing was ever reported");
}

/// A run in which every request is completed within microseconds is clean at every revision and every value whose range is longer than the
/// round trip (0001b: Range A, 50 us to 100 us, the shortest).
#[test]
fn a_clean_run_reports_nothing_at_any_revision() {
    for sc in ["usercodeGen2", "usercode"] {
        let rep = run(sc, 1);
        let w = rep.cto.expect("the observer was asked for");
        assert!(w.seen > 0, "{sc}: the observer saw no request");
        assert!(w.peak_ns < 50_000, "{sc}: a request stayed outstanding for {} ns", w.peak_ns);
        for (i, r) in SpecRev::ALL.iter().enumerate() {
            for v in 0..16u8 {
                assert!(!w.reported_at(G::ALL[i], v), "{sc}: value {v:04b} at {r}");
            }
        }
    }
}
