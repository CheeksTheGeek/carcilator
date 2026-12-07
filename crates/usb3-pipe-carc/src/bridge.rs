// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bridge between the `usb3` line type (`usb3::checker::LineItem`, `usb3::sym::Sym`) and the GPL `usb3-pipe` crate's own (`usb3_pipe::line`): the PHY model and the PIPE checker are
//! the GPL crate's, this crate drives them with `usb3` line items. Each wrapper derefs to the GPL type (every field and method), and shadows only the calls that carry a line item.

use std::ops::{Deref, DerefMut};
use usb3::checker::LineItem as U;
use usb3::sym::Sym as US;
use usb3_pipe::line::{LineItem as P, Sym as PS};
use usb3_pipe::phy::PhyTiming;
use usb3_pipe::pipe::{MacSigs, PhySigs};

fn ps(s: US) -> PS {
    PS { d: s.d, k: s.k }
}
fn us(s: PS) -> US {
    US { d: s.d, k: s.k }
}

/// `usb3` line item -> `usb3-pipe` line item (one-to-one).
pub fn to_pipe(li: U) -> P {
    match li {
        U::Idle => P::Idle,
        U::Lfps => P::Lfps,
        U::Code(g) => P::Code(g),
        U::Sym2(s) => P::Sym2(ps(s)),
        U::Code2(g) => P::Code2(g),
        U::Lfps1 => P::Lfps1,
        U::LfpsBoth => P::LfpsBoth,
        U::Sym22(a, b) => P::Sym22(ps(a), ps(b)),
        U::Sym22One(l, s) => P::Sym22One(l, ps(s)),
        U::Pat(n) => P::Pat(n),
        U::PatBits(n, b, l) => P::PatBits(n, b, l),
        U::PatBits22(a) => P::PatBits22(a),
    }
}

/// `usb3-pipe` line item -> `usb3` line item (one-to-one).
pub fn from_pipe(li: P) -> U {
    match li {
        P::Idle => U::Idle,
        P::Lfps => U::Lfps,
        P::Code(g) => U::Code(g),
        P::Sym2(s) => U::Sym2(us(s)),
        P::Code2(g) => U::Code2(g),
        P::Lfps1 => U::Lfps1,
        P::LfpsBoth => U::LfpsBoth,
        P::Sym22(a, b) => U::Sym22(us(a), us(b)),
        P::Sym22One(l, s) => U::Sym22One(l, us(s)),
        P::Pat(n) => U::Pat(n),
        P::PatBits(n, b, l) => U::PatBits(n, b, l),
        P::PatBits22(a) => U::PatBits22(a),
    }
}

/// [`usb3_pipe::phy::split_lanes`] on `usb3` line items.
pub fn split_lanes(li: U) -> [U; 2] {
    let [a, b] = usb3_pipe::phy::split_lanes(to_pipe(li));
    [from_pipe(a), from_pipe(b)]
}

/// [`usb3_pipe::phy::Phy`] driven with `usb3` line items.
pub struct Phy(usb3_pipe::phy::Phy);

impl Phy {
    pub fn new(t: PhyTiming) -> Phy {
        Phy(usb3_pipe::phy::Phy::new(t))
    }
    pub fn tick(&mut self, m: &MacSigs, line_in: U, far_term: bool) -> (PhySigs, U) {
        let (o, l) = self.0.tick(m, to_pipe(line_in), far_term);
        (o, from_pipe(l))
    }
}

impl Deref for Phy {
    type Target = usb3_pipe::phy::Phy;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Phy {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// [`usb3_pipe::phy::Phy2`] driven with `usb3` line items.
pub struct Phy2(usb3_pipe::phy::Phy2);

impl Phy2 {
    pub fn new(t: PhyTiming) -> Phy2 {
        Phy2(usb3_pipe::phy::Phy2::new(t))
    }
    pub fn tick(&mut self, m: &[MacSigs; 2], line_in: U, far_term: bool) -> ([PhySigs; 2], U) {
        let (o, l) = self.0.tick(m, to_pipe(line_in), far_term);
        (o, from_pipe(l))
    }
}

impl Deref for Phy2 {
    type Target = usb3_pipe::phy::Phy2;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Phy2 {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// [`usb3_pipe::checker::PipeChecker`] watching `usb3` line items.
#[derive(Default)]
pub struct PipeChecker(usb3_pipe::checker::PipeChecker);

impl PipeChecker {
    pub fn with_bh_assoc(assoc: bool) -> Self {
        PipeChecker(usb3_pipe::checker::PipeChecker::with_bh_assoc(assoc))
    }
    pub fn cycle(&mut self, m: &MacSigs, p: &PhySigs, line_in: U, line_out: U, far_term: bool) {
        self.0.cycle(m, p, to_pipe(line_in), to_pipe(line_out), far_term);
    }
}

impl Deref for PipeChecker {
    type Target = usb3_pipe::checker::PipeChecker;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for PipeChecker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
