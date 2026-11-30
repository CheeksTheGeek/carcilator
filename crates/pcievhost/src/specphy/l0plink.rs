// SPDX-License-Identifier: GPL-3.0-or-later
//! The receive side of the L0p up-size handshake (PCI Express Base 6.0 4.2.6.7 p.447), checked from both directions of a Link.
//!
//! The lane checker (`checker.rs`, `PHY6-L0P-01..06`) sees the pins of one direction: what a Port transmits on the lanes being activated. The steps of the
//! handshake that depend on what the *other* Port sent need both: the Port that did not request waits for the electrical idle exit on the lanes to be
//! activated before it starts (`PHY6-L0P-07`), a Port moves to TS2 only after eight consecutive TS1 or TS2 were received on the lane (`PHY6-L0P-08`), and
//! sends the SDS only after eight consecutive TS2 were received and at least sixteen TS2 were sent after it received the first (`PHY6-L0P-09`).
//! The input is each direction's `Checker128::act_log`: (lane, row, kind) of every block of a lane being activated, rows counted from the same clock.

/// One block of a lane being activated: lane, row of its first symbol, kind (E EIEOS, 1 TS1, 2 TS2, S SDS, K SKP OS, D Data Block).
pub type Ev = (usize, u64, char);

pub struct LinkRule {
    pub id: &'static str,
    pub cite: &'static str,
    pub text: &'static str,
}

pub const RULES: &[LinkRule] = &[
    LinkRule { id: "PHY6-L0P-07", cite: "4.2.6.7 p.447", text: "the Port that did not request the up-size starts a lane being activated only after the requester's lane left electrical idle" },
    LinkRule { id: "PHY6-L0P-08", cite: "4.2.6.7 p.447", text: "a lane being activated sends TS2 only after eight consecutive TS1 or TS2 were received on it" },
    LinkRule { id: "PHY6-L0P-09", cite: "4.2.6.7 p.447", text: "a lane being activated sends the SDS only after eight consecutive TS2 were received on it and sixteen TS2 were sent after the first TS2 was received" },
];

/// One block time in rows (16 symbols).
const BLOCK: u64 = 16;

pub type Found = Vec<(&'static str, String)>;

fn on_lane(log: &[Ev], lane: usize) -> impl Iterator<Item = &Ev> {
    log.iter().filter(move |e| e.0 == lane)
}

/// Check one up-size episode. `requester` is the log of the Port that requested the up-size (the direction in which the lanes started first), `responder`
/// the other Port's. Both logs contain only this episode (slice them at the request).
pub fn check_up_size(requester: &[Ev], responder: &[Ev]) -> Found {
    let mut f = Found::new();
    let lanes: std::collections::BTreeSet<usize> = requester.iter().chain(responder).map(|e| e.0).collect();
    for &l in &lanes {
        // 07: the responder's first block on the lane is after the requester's
        if let (Some(q), Some(r)) = (on_lane(requester, l).map(|e| e.1).min(), on_lane(responder, l).map(|e| e.1).min()) {
            if r <= q {
                f.push(("PHY6-L0P-07", format!("lane {l}: the responder started at row {r}, the requester at row {q}")));
            }
        }
        for (me, other, name) in [(requester, responder, "requester"), (responder, requester, "responder")] {
            // the blocks the other Port's receiver has fully seen by row t
            let rx_at = |t: u64| -> Vec<(u64, char)> { on_lane(other, l).filter(|e| matches!(e.2, '1' | '2') && e.1 + BLOCK <= t).map(|e| (e.1, e.2)).collect() };
            if let Some(t2) = on_lane(me, l).find(|e| e.2 == '2').map(|e| e.1) {
                // 08: eight consecutive TS1 / TS2 received before the first TS2
                if rx_at(t2).len() < 8 {
                    f.push(("PHY6-L0P-08", format!("lane {l}: the {name} sent TS2 at row {t2} after {} TS1 / TS2 received", rx_at(t2).len())));
                }
            }
            if let Some(ts) = on_lane(me, l).find(|e| e.2 == 'S').map(|e| e.1) {
                // 09: eight consecutive TS2 received, and sixteen sent after the first TS2 was received
                let rx2: Vec<u64> = rx_at(ts).into_iter().filter(|x| x.1 == '2').map(|x| x.0).collect();
                let first_rx2 = on_lane(other, l).find(|e| e.2 == '2').map(|e| e.1);
                let sent_after = first_rx2.map_or(0, |t| on_lane(me, l).filter(|e| e.2 == '2' && e.1 + BLOCK > t && e.1 < ts).count());
                if rx2.len() < 8 || sent_after < 16 {
                    f.push(("PHY6-L0P-09", format!("lane {l}: the {name} sent the SDS at row {ts} after {} TS2 received and {sent_after} sent after the first", rx2.len())));
                }
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clean episode on lane `l`: the requester starts at `q`, the responder one block later; both send 12 TS1, then 20 TS2, then the SDS.
    fn episode(l: usize, q: u64, delay: u64) -> (Vec<Ev>, Vec<Ev>) {
        let mk = |t0: u64| -> Vec<Ev> {
            let mut v = vec![(l, t0, 'E')];
            let mut t = t0 + BLOCK;
            for _ in 0..12 {
                v.push((l, t, '1'));
                t += BLOCK;
            }
            for _ in 0..40 {
                v.push((l, t, '2'));
                t += BLOCK;
            }
            v.push((l, t, 'S'));
            v
        };
        (mk(q), mk(q + delay))
    }

    fn ids(f: &Found) -> Vec<&'static str> {
        let mut v: Vec<_> = f.iter().map(|x| x.0).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    #[test]
    fn a_clean_episode_raises_nothing() {
        let (a, b) = episode(2, 1000, BLOCK);
        assert!(check_up_size(&a, &b).is_empty(), "{:?}", check_up_size(&a, &b));
        let (a, b) = episode(3, 5000, 4 * BLOCK);
        assert!(check_up_size(&a, &b).is_empty());
    }

    #[test]
    fn negative_phy6_l0p_07() {
        // the responder starts before the requester's lane left idle
        let (a, b) = episode(2, 1000, BLOCK);
        assert_eq!(ids(&check_up_size(&b, &a)), vec!["PHY6-L0P-07"]);
        let (a, _) = episode(2, 1000, BLOCK);
        let (_, c) = episode(2, 1000, 0);
        assert_eq!(ids(&check_up_size(&a, &c)), vec!["PHY6-L0P-07"], "at the same row is not 'after'");
    }

    #[test]
    fn negative_phy6_l0p_08() {
        // the requester sends TS2 after only three TS1 received
        let (mut a, b) = episode(2, 1000, BLOCK);
        let first1 = a.iter().position(|e| e.2 == '1').unwrap();
        let first2 = a.iter().position(|e| e.2 == '2').unwrap();
        a.drain(first1 + 3..first2);
        let f = check_up_size(&a, &b);
        // the requester's TS2 moved earlier than the responder's eighth TS1 / TS2 block ended
        assert!(ids(&f).contains(&"PHY6-L0P-08"), "{f:?}");
    }

    #[test]
    fn negative_phy6_l0p_09() {
        // the SDS follows the first received TS2 by less than sixteen sent TS2
        let (a, mut b) = episode(2, 1000, BLOCK);
        let s = b.iter().position(|e| e.2 == 'S').unwrap();
        let t2: Vec<usize> = b.iter().enumerate().filter(|(_, e)| e.2 == '2').map(|(i, _)| i).collect();
        let keep = t2[..10].to_vec();
        let sds_t = b[t2[9]].1 + BLOCK;
        let mut nb: Vec<Ev> = b.iter().enumerate().filter(|(i, e)| (e.2 != '2' && e.2 != 'S') || keep.contains(i)).map(|(_, e)| *e).collect();
        nb.push((2, sds_t, 'S'));
        let _ = s;
        b = nb;
        let f = check_up_size(&a, &b);
        assert!(ids(&f).contains(&"PHY6-L0P-09"), "{f:?}");
    }

    #[test]
    fn every_rule_has_a_named_negative_test() {
        let src = include_str!("l0plink.rs");
        let md = include_str!("../../../../docs/ref/pcie-phy/rules.md");
        for r in RULES {
            let f = format!("fn negative_{}()", r.id.to_lowercase().replace('-', "_"));
            assert!(src.contains(&f), "{}: no test {f}", r.id);
            assert!(md.contains(r.id), "{} missing from rules.md", r.id);
        }
    }
}
