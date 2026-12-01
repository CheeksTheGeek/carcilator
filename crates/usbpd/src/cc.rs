// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CC pin model: what a port drives on a CC pin (a termination and optionally a strong BMC driver, each four-state) and what the pin at the other end of the wire,
//! across the cable, resolves to. Analog levels are replaced by the digital events "defined here" (docs/ref/usbpd/README.md section 3): the voltage a Source measures on CC
//! becomes [`Src`] (Table 4-16 of USB Type-C R2.5), the voltage a Sink measures becomes [`Snk`] (Table 4-17), and the BMC signal is a line level.

pub use periph::{MS, NS, Ps, US};

/// The Rp current advertisement (USB Type-C R2.5 Table 4-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RpLevel {
    /// Default USB Power, 80 uA.
    Default,
    /// 1.5 A @ 5 V, 180 uA.
    A15,
    /// 3.0 A @ 5 V, 330 uA.
    A30,
}

impl RpLevel {
    /// The two-bit code of the pin interface (`rp[1:0]`): 1 Default, 2 1.5 A, 3 3.0 A; 0 is "no Rp".
    pub fn code(self) -> u8 {
        match self {
            RpLevel::Default => 1,
            RpLevel::A15 => 2,
            RpLevel::A30 => 3,
        }
    }
    pub fn from_code(c: u8) -> Option<RpLevel> {
        match c {
            1 => Some(RpLevel::Default),
            2 => Some(RpLevel::A15),
            3 => Some(RpLevel::A30),
            _ => None,
        }
    }
    /// Nominal current of the Rp current source in uA (Table 4-27).
    pub fn microamps(self) -> u32 {
        match self {
            RpLevel::Default => 80,
            RpLevel::A15 => 180,
            RpLevel::A30 => 330,
        }
    }
}

/// A termination on a CC pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Term {
    Open,
    Ra,
    Rd,
    Rp(RpLevel),
}

/// What one port drives on one CC pin: the pull (`rp` code, `rd`, `ra`) and the strong BMC driver (`oe`, `tx`). `x` is set when any of the control inputs was X or Z
/// (the four-state part of the model).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PinDrive {
    pub rp: u8,
    pub rd: bool,
    pub ra: bool,
    pub oe: bool,
    pub tx: bool,
    pub x: bool,
}

impl PinDrive {
    pub fn open() -> PinDrive {
        PinDrive::default()
    }
    pub fn of(t: Term) -> PinDrive {
        let mut d = PinDrive::default();
        match t {
            Term::Open => {}
            Term::Ra => d.ra = true,
            Term::Rd => d.rd = true,
            Term::Rp(l) => d.rp = l.code(),
        }
        d
    }
    /// More than one termination at once (a conflict) or an unknown control input.
    pub fn defined(&self) -> bool {
        !self.x && (u32::from(self.rp != 0) + u32::from(self.rd) + u32::from(self.ra)) <= 1
    }
    /// The termination (`None` when the control is undefined or conflicting).
    pub fn term(&self) -> Option<Term> {
        if !self.defined() {
            return None;
        }
        Some(if self.rp != 0 {
            RpLevel::from_code(self.rp).map(Term::Rp)?
        } else if self.rd {
            Term::Rd
        } else if self.ra {
            Term::Ra
        } else {
            Term::Open
        })
    }
    /// The strong driver level when it drives.
    pub fn strong(&self) -> Option<bool> {
        self.oe.then_some(self.tx)
    }
}

/// What a Source measures on a CC pin where it asserts Rp (Table 4-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Src {
    Open,
    Ra,
    Rd,
}

/// What a Sink measures on a CC pin where it asserts Rd (Table 4-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Snk {
    Open,
    Rp(RpLevel),
}

/// The wire level a receiver sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Nobody drives (the idle level of the BMC line, a low).
    Idle,
    Hi,
    Lo,
    /// Both ends drive.
    Conflict,
    /// A driver whose control is X.
    Unknown,
}

impl Line {
    /// The level as a bit for a receiver: Idle reads low.
    pub fn bit(self) -> bool {
        self == Line::Hi
    }
}

/// What one pin senses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sense {
    pub src: Src,
    pub snk: Snk,
    pub line: Line,
}

/// The sense of pin `me` whose far end across the wire is `other` (`None`: nothing connected, an open pin).
pub fn sense(me: &PinDrive, other: Option<&PinDrive>) -> Sense {
    let ot = other.and_then(|o| o.term()).unwrap_or(Term::Open);
    let src = if matches!(me.term(), Some(Term::Rp(_))) {
        match ot {
            Term::Rd => Src::Rd,
            Term::Ra => Src::Ra,
            _ => Src::Open,
        }
    } else {
        Src::Open
    };
    let snk = if me.term() == Some(Term::Rd) {
        match ot {
            Term::Rp(l) => Snk::Rp(l),
            _ => Snk::Open,
        }
    } else {
        Snk::Open
    };
    let line = if me.x || other.is_some_and(|o| o.x) {
        Line::Unknown
    } else {
        match (me.strong(), other.and_then(|o| o.strong())) {
            (Some(_), Some(_)) => Line::Conflict,
            (Some(v), None) | (None, Some(v)) => {
                if v {
                    Line::Hi
                } else {
                    Line::Lo
                }
            }
            (None, None) => Line::Idle,
        }
    };
    Sense { src, snk, line }
}

/// The cable between two ports: the CC conductor wires pin `a_pin` of port A to pin `b_pin` of port B (which pin that is depends on how each plug is turned: the
/// cable orientation of each end). The other pin of each receptacle is the VCONN pin of that plug; a cable whose plugs carry Ra (`plug_ra`) loads it with Ra, it is not
/// wired through to the other end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cable {
    pub a_pin: usize,
    pub b_pin: usize,
    pub plug_ra: bool,
}

impl Cable {
    /// The sense of every pin of both ports.
    pub fn sense(self, a: &[PinDrive; 2], b: &[PinDrive; 2]) -> ([Sense; 2], [Sense; 2]) {
        let ra = PinDrive::of(Term::Ra);
        let mut sa = [sense(&a[0], None), sense(&a[1], None)];
        let mut sb = [sense(&b[0], None), sense(&b[1], None)];
        for p in 0..2 {
            let far = if p == self.a_pin { Some(&b[self.b_pin]) } else { self.plug_ra.then_some(&ra) };
            sa[p] = sense(&a[p], far);
            let far = if p == self.b_pin { Some(&a[self.a_pin]) } else { self.plug_ra.then_some(&ra) };
            sb[p] = sense(&b[p], far);
        }
        (sa, sb)
    }
}
