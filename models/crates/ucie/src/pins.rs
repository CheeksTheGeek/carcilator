// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The four-state pin model of a UCIe module interface (UCIe 4.0 chapters 4, 5 and 7: sideband pair, forwarded clock, valid, track, data and redundant lanes).
//!
//! `Level` is one wire: `Lo`, `Hi`, `Z` (not driven: the tri-state of a Transmitter the specification requires in RESET, SBINIT, MBINIT.PARAM / CAL, TRAINERROR, L1 / L2, or the
//! Hi-Z of a terminated Link in idle) or `X` (unknown). `Lv` is a vector of up to 128 wires in the Carcilator / LRM plane encoding (value plane `v`, unknown plane `u`: X = (0, 1),
//! Z = (1, 1)). `Dir` is every pin one module drives, sampled once per simulation tick (`TICK_PS`).
//!
//! Time grid (defined here, README section 2): one tick is 125 ps. The sideband is 800 MT/s single data rate (UCIe 5.13): one sideband UI is 1250 ps = 10 ticks, the clock is high for
//! the first 5 ticks of the UI of a bit, data changes with the rising edge and is sampled on the falling edge. The mainband runs at 4 GT/s (UI 250 ps = 2 ticks, the speed of MBINIT,
//! UCIe 4.5.3.3) or at 8 GT/s (UI 125 ps = 1 tick); the forwarded clock changes level at the start of every UI that carries a clock edge and a receiver samples the data lanes and Valid
//! in the tick of such an edge (the 90 degree offset of a quadrature clock is abstracted, defined here).

/// One simulation tick in picoseconds (defined here: the grid of all models; the UI of 8 GT/s is one tick, UCIe 4.0 5.1.1).
pub const TICK_PS: u64 = 125;
/// Ticks of one sideband UI (1250 ps at 800 MT/s, UCIe 5.13).
pub const SB_UI_TICKS: u64 = 10;

/// One wire.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    #[default]
    Lo,
    Hi,
    Z,
    X,
}

impl Level {
    pub fn from_bool(b: bool) -> Level {
        if b { Level::Hi } else { Level::Lo }
    }

    pub fn is_hi(self) -> bool {
        self == Level::Hi
    }

    /// A driven, known level.
    pub fn known(self) -> bool {
        matches!(self, Level::Lo | Level::Hi)
    }
}

/// A vector of up to 128 wires, four-state (plane encoding of the simulator).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Lv {
    pub v: u128,
    pub u: u128,
}

impl Lv {
    pub const fn mask(n: usize) -> u128 {
        if n >= 128 { u128::MAX } else { (1u128 << n) - 1 }
    }

    /// Known two-state value.
    pub fn bits(v: u128) -> Lv {
        Lv { v, u: 0 }
    }

    /// All `n` wires `Z`.
    pub fn all_z(n: usize) -> Lv {
        let m = Lv::mask(n);
        Lv { v: m, u: m }
    }

    pub fn all_x(n: usize) -> Lv {
        Lv { v: 0, u: Lv::mask(n) }
    }

    pub fn bit(&self, i: usize) -> Level {
        if i >= 128 {
            return Level::X;
        }
        let (v, u) = ((self.v >> i) & 1, (self.u >> i) & 1);
        match (v, u) {
            (0, 0) => Level::Lo,
            (1, 0) => Level::Hi,
            (1, 1) => Level::Z,
            _ => Level::X,
        }
    }

    pub fn set(&mut self, i: usize, l: Level) {
        if i >= 128 {
            return;
        }
        let b = 1u128 << i;
        self.v &= !b;
        self.u &= !b;
        match l {
            Level::Lo => {}
            Level::Hi => self.v |= b,
            Level::Z => {
                self.v |= b;
                self.u |= b;
            }
            Level::X => self.u |= b,
        }
    }

    /// Wires of `m` that are X.
    pub fn x_in(&self, m: u128) -> u128 {
        self.u & !self.v & m
    }

    /// Wires of `m` that are Z.
    pub fn z_in(&self, m: u128) -> u128 {
        self.u & self.v & m
    }

    /// Wires of `m` that are driven to a known level.
    pub fn known_in(&self, m: u128) -> u128 {
        !self.u & m
    }

    /// Value of the known wires (unknown read as 0).
    pub fn val(&self) -> u128 {
        self.v & !self.u
    }
}

/// Number of lanes of a module and which package it is (UCIe 4.2.1, 4.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geometry {
    /// Data lanes: 16 or 8 (Standard Package), 64 or 32 (Advanced Package).
    pub n: usize,
    /// Redundant data lanes: 0 (Standard), 4 (x64 Advanced), 2 (x32 Advanced).
    pub r: usize,
}

impl Geometry {
    pub const STD16: Geometry = Geometry { n: 16, r: 0 };
    pub const STD8: Geometry = Geometry { n: 8, r: 0 };
    pub const ADV64: Geometry = Geometry { n: 64, r: 4 };
    pub const ADV32: Geometry = Geometry { n: 32, r: 2 };

    pub fn adv(&self) -> bool {
        self.r > 0
    }

    /// All lanes of the data bus, data first and redundant lanes after.
    pub fn lanes(&self) -> usize {
        self.n + self.r
    }

    pub fn mask(&self) -> u128 {
        Lv::mask(self.lanes())
    }
}

/// Every pin one module drives, in one tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dir {
    pub sb_d: Level,
    pub sb_ck: Level,
    /// Redundant sideband pair (Advanced Package).
    pub sb_drd: Level,
    pub sb_ckrd: Level,
    pub data: Lv,
    pub vld: Level,
    pub rdvld: Level,
    pub ckp: Level,
    pub ckn: Level,
    pub trk: Level,
    pub rdck: Level,
}

impl Dir {
    /// Reset state of a module's transmitters (UCIe 4.5.3.1): mainband tri-stated, sideband held low.
    pub fn reset(g: Geometry) -> Dir {
        Dir {
            sb_d: Level::Lo,
            sb_ck: Level::Lo,
            sb_drd: if g.adv() { Level::Lo } else { Level::Z },
            sb_ckrd: if g.adv() { Level::Lo } else { Level::Z },
            data: Lv::all_z(g.lanes()),
            vld: Level::Z,
            rdvld: Level::Z,
            ckp: Level::Z,
            ckn: Level::Z,
            trk: Level::Z,
            rdck: Level::Z,
        }
    }
}
