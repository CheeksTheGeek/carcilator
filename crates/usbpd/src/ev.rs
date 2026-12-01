// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level events the rule checker consumes: what each side drives on its two CC pins, the voltage each side supplies on VBUS, VCONN supplied on a CC pin.

use crate::cc::{PinDrive, Ps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// The device under test.
    Dut,
    /// The link partner.
    Lp,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Dut => Side::Lp,
            Side::Lp => Side::Dut,
        }
    }
    pub fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// `side` drives `d` on its CC pin `pin` from `t` on.
    Pin { t: Ps, side: Side, pin: usize, d: PinDrive },
    /// `side` supplies `mv` millivolts on VBUS (0: not driving VBUS) from `t` on.
    Vbus { t: Ps, side: Side, mv: u32 },
    /// `side` supplies VCONN on its CC pin `pin`.
    Vconn { t: Ps, side: Side, pin: usize, on: bool },
}

impl Event {
    pub fn t(&self) -> Ps {
        match *self {
            Event::Pin { t, .. } | Event::Vbus { t, .. } | Event::Vconn { t, .. } => t,
        }
    }
}

/// Turns the per-evaluation outputs of one side into events, only when something changed.
#[derive(Default)]
pub struct Tracker {
    pins: [Option<PinDrive>; 2],
    vbus: Option<u32>,
    vconn: [Option<bool>; 2],
}

impl Tracker {
    pub fn push(&mut self, out: &mut Vec<Event>, t: Ps, side: Side, drive: &[PinDrive; 2], vbus_mv: u32, vconn: &[bool; 2]) {
        for p in 0..2 {
            if self.pins[p] != Some(drive[p]) {
                self.pins[p] = Some(drive[p]);
                out.push(Event::Pin { t, side, pin: p, d: drive[p] });
            }
            if self.vconn[p] != Some(vconn[p]) {
                self.vconn[p] = Some(vconn[p]);
                out.push(Event::Vconn { t, side, pin: p, on: vconn[p] });
            }
        }
        if self.vbus != Some(vbus_mv) {
            self.vbus = Some(vbus_mv);
            out.push(Event::Vbus { t, side, mv: vbus_mv });
        }
    }
}
