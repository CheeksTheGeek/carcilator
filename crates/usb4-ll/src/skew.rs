// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Lane-to-lane skew of the line model (README section 1, "defined here"): every lane of one direction can be delayed by a whole number of line units, so the lanes of a
//! Link arrive at the receiver offset against each other. The sideband and the SSC event are not delayed. One unit is 6600 ps at Gen 2 / Gen 3 and 1094 ps at Gen 4.
//!
//! The limits are in ps and cannot be met exactly on a grid: `max_ticks` gives the largest number of whole units that stays within a skew limit.

use crate::line::{Pins, Word};
use std::collections::VecDeque;

/// A fixed per-lane delay (in line units) of one direction.
#[derive(Clone, Debug)]
pub struct SkewLine {
    dly: [usize; 3],
    q: [VecDeque<Word>; 3],
}

impl SkewLine {
    pub fn new(dly: [usize; 3]) -> SkewLine {
        let mut s = SkewLine { dly, q: [VecDeque::new(), VecDeque::new(), VecDeque::new()] };
        s.set(dly);
        s
    }

    /// No skew.
    pub fn none() -> SkewLine {
        SkewLine::new([0; 3])
    }

    /// Change the delays; a lane that gets longer repeats electrical idle at its start, a lane that gets shorter drops the oldest units.
    pub fn set(&mut self, dly: [usize; 3]) {
        self.dly = dly;
        for l in 0..3 {
            while self.q[l].len() < dly[l] {
                self.q[l].push_front(Word::EI);
            }
            while self.q[l].len() > dly[l] {
                self.q[l].pop_front();
            }
        }
    }

    pub fn delays(&self) -> [usize; 3] {
        self.dly
    }

    /// Push the pins of this unit, get the pins that arrive at the receiver in it.
    pub fn push(&mut self, p: &Pins) -> Pins {
        let mut o = *p;
        for l in 0..3 {
            if self.dly[l] == 0 {
                o.lane[l] = p.lane[l];
            } else {
                self.q[l].push_back(p.lane[l]);
                o.lane[l] = self.q[l].pop_front().unwrap_or(Word::EI);
            }
        }
        o
    }
}

/// The largest number of whole line units of `tick_ps` whose duration does not exceed `limit_ps`.
pub fn max_ticks(limit_ps: u64, tick_ps: u64) -> usize {
    (limit_ps / tick_ps) as usize
}
