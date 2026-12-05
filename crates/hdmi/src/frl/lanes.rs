// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mapping of the Super Block onto the FRL lanes (6.5.5, Figures 6-47 .. 6-51), the SSB / SR schedule (6.5.8, Figure 6-59) and per-lane lock detection (6.5.9).
//!
//! The Super Block is 4 Character Blocks of 510 characters = 2040 characters, numbered k = 0 .. 2039 in Super Block order (Figures 6-42 .. 6-46 give the contents of a
//! character; the Character Blocks follow each other without gaps, so on 4 lanes Character Block 1 starts on lane 2). Character k travels on lane `k mod lanes` in Super
//! Block Character Period `k / lanes`; an SSB or SR character (the same on every lane) is sent in the period before period 0.

use super::c16b18b::Sym;

/// 3 or 4 active lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lanes {
    L3,
    L4,
}

pub const SB_CHARS: usize = 2040;
pub const SB_PAYLOAD: usize = 2008;
pub const BLOCK_CHARS: usize = 510;
pub const BLOCK_PAYLOAD: usize = 502;

impl Lanes {
    pub fn n(self) -> usize {
        match self {
            Lanes::L3 => 3,
            Lanes::L4 => 4,
        }
    }
    pub fn from_n(n: usize) -> Lanes {
        if n == 3 { Lanes::L3 } else { Lanes::L4 }
    }
    /// Character periods of one Super Block per lane, the SSB / SR character not counted (680 on 3 lanes, 510 on 4, 6.5.9).
    pub fn periods(self) -> usize {
        SB_CHARS / self.n()
    }
}

/// (lane, Super Block Character Period) of character `k`.
pub fn lane_period(lanes: Lanes, k: usize) -> (usize, usize) {
    (k % lanes.n(), k / lanes.n())
}

/// The streams of every lane for one Super Block: the marker (SSB or SR) first, then the data periods.
pub fn to_lanes(lanes: Lanes, marker: Sym, chars: &[u16]) -> Vec<Vec<Sym>> {
    assert_eq!(chars.len(), SB_CHARS);
    let mut v: Vec<Vec<Sym>> = (0..lanes.n()).map(|_| vec![marker]).collect();
    for (k, &c) in chars.iter().enumerate() {
        v[lane_period(lanes, k).0].push(Sym::Data(c));
    }
    v
}

/// Back from the lane streams (marker + data) to the 2040 characters in Super Block order; `None` if the shape is wrong or a lane has no data in a position.
pub fn from_lanes(lanes: Lanes, lane_syms: &[Vec<Sym>]) -> Option<Vec<u16>> {
    if lane_syms.len() != lanes.n() || lane_syms.iter().any(|l| l.len() != 1 + lanes.periods()) {
        return None;
    }
    let mut out = Vec::with_capacity(SB_CHARS);
    for k in 0..SB_CHARS {
        let (l, p) = lane_period(lanes, k);
        match lane_syms[l][1 + p] {
            Sym::Data(d) => out.push(d),
            _ => return None,
        }
    }
    Some(out)
}

/// 32 SSB then 1 SR, repeating (Figure 6-59): the marker that precedes Super Block number `idx` (the first Super Block of an FRL transmission carries SR).
pub fn marker(idx: u64) -> Sym {
    if idx.is_multiple_of(33) { Sym::Sr } else { Sym::Ssb }
}

/// Per lane lock detection (6.5.9): locked after the repeating pattern "SSB or SR, then P character periods" has been seen 3 times (P = 680 on 3 lanes, 510 on 4),
/// cleared when the marker is missing at the required period in 2 sequential Super Blocks.
///
/// Defined here: "repeating 3 times" is read as three complete units (marker + P periods), so the lock is set at the end of the third unit, the period before the fourth
/// marker is due; the markers of the units 2 and 3 have to be at the required place. A marker anywhere else while hunting restarts the count with that marker as the first.
#[derive(Clone, Copy, Debug)]
pub struct LaneLock {
    p: u64,
    /// Periods since the last marker (the marker period is 0); `None` while hunting for the first marker.
    dist: Option<u64>,
    /// Consecutive markers seen at the required place, the first (the anchor) included.
    units: u32,
    misses: u32,
    pub locked: bool,
}

impl LaneLock {
    pub fn new(lanes: Lanes) -> LaneLock {
        LaneLock { p: lanes.periods() as u64, dist: None, units: 0, misses: 0, locked: false }
    }

    /// One character period of this lane; `marker` says whether it was an SSB or SR character. Returns the lock state after the period.
    pub fn step(&mut self, marker: bool) -> bool {
        let Some(prev) = self.dist else {
            if marker {
                self.dist = Some(0);
                self.units = 1;
            }
            return self.locked;
        };
        let d = prev + 1;
        if d == self.p + 1 {
            // the marker is due in this period
            if marker {
                self.units = (self.units + 1).min(3);
                self.misses = 0;
                self.dist = Some(0);
            } else if self.locked {
                self.misses += 1;
                if self.misses >= 2 {
                    self.locked = false;
                    self.units = 0;
                    self.dist = None;
                } else {
                    self.dist = Some(0);
                }
            } else {
                self.units = 0;
                self.dist = None;
            }
        } else if marker {
            if !self.locked {
                self.dist = Some(0);
                self.units = 1;
            } else {
                self.dist = Some(d);
            }
        } else {
            self.dist = Some(d);
            if d == self.p && self.units >= 3 && !self.locked {
                self.locked = true;
                self.misses = 0;
            }
        }
        self.locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(lock: &mut LaneLock, pattern: &[bool]) -> Vec<bool> {
        pattern.iter().map(|&m| lock.step(m)).collect()
    }

    /// `units` repetitions of one marker followed by `p` data periods.
    fn units(p: usize, n: usize) -> Vec<bool> {
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(true);
            v.extend(std::iter::repeat_n(false, p));
        }
        v
    }

    #[test]
    fn mapping_follows_the_period_ranges_of_6_5_5() {
        // 3 lanes: Character Block 0 in periods 0..169, Block 1 in 170..339, ... 680 periods per Super Block
        assert_eq!(Lanes::L3.periods(), 680);
        assert_eq!(lane_period(Lanes::L3, 0), (0, 0));
        assert_eq!(lane_period(Lanes::L3, 509), (2, 169));
        assert_eq!(lane_period(Lanes::L3, 510), (0, 170));
        assert_eq!(lane_period(Lanes::L3, 1530), (0, 510));
        assert_eq!(lane_period(Lanes::L3, 2039), (2, 679));
        // 4 lanes: 510 periods; Character Block 0 ends on lanes 0 and 1 of period 127, Character Block 1 starts on lane 2 of period 127 (6.5.5.2)
        assert_eq!(Lanes::L4.periods(), 510);
        assert_eq!(lane_period(Lanes::L4, 508), (0, 127));
        assert_eq!(lane_period(Lanes::L4, 509), (1, 127));
        assert_eq!(lane_period(Lanes::L4, 510), (2, 127));
        assert_eq!(lane_period(Lanes::L4, 1020), (0, 255));
        assert_eq!(lane_period(Lanes::L4, 1530), (2, 382));
        assert_eq!(lane_period(Lanes::L4, 2039), (3, 509));
    }

    #[test]
    fn lanes_round_trip_and_carry_the_marker_first() {
        for lanes in [Lanes::L3, Lanes::L4] {
            let chars: Vec<u16> = (0..SB_CHARS as u16).collect();
            let v = to_lanes(lanes, Sym::Sr, &chars);
            assert!(v.iter().all(|l| l[0] == Sym::Sr && l.len() == 1 + lanes.periods()));
            assert_eq!(from_lanes(lanes, &v).unwrap(), chars);
        }
    }

    #[test]
    fn the_marker_schedule_is_32_ssb_then_one_sr() {
        assert_eq!(marker(0), Sym::Sr);
        for i in 1..=32 {
            assert_eq!(marker(i), Sym::Ssb);
        }
        assert_eq!(marker(33), Sym::Sr);
        assert_eq!(marker(34), Sym::Ssb);
    }

    #[test]
    fn lock_is_set_after_three_units_and_not_before() {
        for lanes in [Lanes::L3, Lanes::L4] {
            let p = lanes.periods();
            let mut l = LaneLock::new(lanes);
            let r = run(&mut l, &units(p, 3));
            assert!(r.iter().take(r.len() - 1).all(|x| !x), "no lock before the third unit completes");
            assert!(*r.last().unwrap(), "locked at the end of the third unit");
            let mut l2 = LaneLock::new(lanes);
            let r2 = run(&mut l2, &units(p, 2));
            assert!(r2.iter().all(|x| !x), "two units are not enough");
        }
    }

    #[test]
    fn lock_clears_after_two_missing_markers_in_sequence_and_not_after_one() {
        let lanes = Lanes::L4;
        let p = lanes.periods();
        let mut l = LaneLock::new(lanes);
        run(&mut l, &units(p, 3));
        assert!(l.locked);
        // one missing marker: still locked after the period where it was due
        let mut one = l;
        let mut pat = vec![false; p + 1]; // no marker at all for one super block period
        pat.extend(units(p, 2));
        let r = run(&mut one, &pat);
        assert!(r.iter().all(|x| *x), "one missing marker keeps the lock");
        // two sequential missing markers clear it
        let mut two = l;
        let r = run(&mut two, &vec![false; 2 * (p + 1)]);
        assert!(!*r.last().unwrap());
    }

    #[test]
    fn a_marker_at_the_wrong_place_restarts_the_count() {
        let lanes = Lanes::L3;
        let p = lanes.periods();
        let mut l = LaneLock::new(lanes);
        let mut pat = units(p, 2);
        pat.extend(vec![false; 5]);
        pat.push(true); // a stray marker 5 periods into the third unit
        pat.extend(vec![false; p]);
        let r = run(&mut l, &pat);
        assert!(!*r.last().unwrap(), "the stray marker restarted the count");
    }
}
