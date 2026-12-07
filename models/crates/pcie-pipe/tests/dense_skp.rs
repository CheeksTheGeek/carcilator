// SPDX-License-Identifier: GPL-3.0-or-later
//! Root cause of the `--skp 4` failures of the spec-mode shim (docs/ref/pcie-phy/README.md section 7): the shim drops idle rows from the
//! engine's stream whenever its transmit queue runs behind (extra SKP + EDS blocks add 32 symbol times per SKP interval), which compresses
//! the idle time the scenario programs and the engine's own timers count, so a completion arrives outside the window the scenario waits
//! for. With the dropping off (`SpecLink::drop_limit`) the same dense SKP schedule finishes with every symbol delivered, only later.

use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::exec::Runner;
use pcievhost::specphy::shell::SpecNode;

fn run(skp: u32, drop_limit: Option<usize>) -> (bool, u64, u64, usize) {
    let mk = |node: u32| {
        let make = pcievhost_scenarios::program("usercodeGen3", node).expect("scenario");
        let mut sn = SpecNode::new(Runner::new(Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 }, make), 16);
        sn.enable_check();
        sn.link.skp_interval = skp;
        sn.link.drop_limit = drop_limit;
        sn
    };
    let mut n = [mk(0), mk(1)];
    let mut last = [PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() }];
    let mut finished = false;
    let mut at = 0;
    for e in 1..=20_000u64 {
        let nr = e > 3;
        let o0 = n[0].clock(PinsIn { link_in: last[1].link_out, elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset: nr });
        let o1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: o0.elec_idle_out & 1, rx_detect: 0, not_reset: nr });
        last = [o0, o1];
        if last.iter().any(|o| o.control != Control::Run) {
            finished = true;
            at = e;
            break;
        }
    }
    let dropped = n.iter().map(|s| s.link.stats.dropped_idle_rows).sum();
    let viol = n.iter().map(|s| s.violations().len()).sum();
    (finished, at, dropped, viol)
}

#[test]
fn dense_skp_schedule_needs_no_idle_dropping() {
    let (fin_a, at_a, dropped_a, v_a) = run(4, Some(usize::MAX));
    assert!(fin_a, "the scenario finishes");
    assert_eq!((dropped_a, v_a), (0, 0), "nothing dropped, the lane checker is silent");
    // the default limit drops idle rows at this SKP density and the run ends earlier in edges (the engine saw a compressed idle time)
    let (fin_b, at_b, dropped_b, _) = run(4, None);
    assert!(fin_b && dropped_b > 100 && at_b < at_a, "default dropping: {dropped_b} rows, finish {at_b} vs {at_a}");
}
