// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link training (DL 2.0 section 2): PHY patterns A / B / sync, the DL training sets TS1 / TS2 / TS3 and the deskew marker (Table 2-2 .. 2-6), version numbers
//! (Table 8-1 / 8-2) and the beat abstraction both endpoints and the checker use.

use crate::flit::{Cat, Flit};
use periph::{MS, Ps, US};

/// One lane's worth of output in one slot (see `flit::SLOT_PS`): the model treats all lanes alike, so one beat stands for the whole x8 link.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Beat {
    /// transmitter disabled (all zeros)
    Zeros,
    /// pattern A, repeating x'FF00'
    A,
    /// one period of pattern B: x'FFFF0000' after `n` repeats of x'FF00' (30 .. 48, 2.1)
    B(u8),
    /// the sync pattern x'FF0000FF', sent once before the first training set
    Sync,
    /// one 64-bit control block (a training set or a deskew marker)
    Block(u64),
    /// one DL flit (64 or 16 bytes)
    Flit(Flit),
}

/// Number of identical deskew markers / TS2 / TS3 blocks a receiver needs (2.3, 2.4, Figure 2-2).
pub const N_BLOCKS: u32 = 8;
/// Deskew markers are sent every 32nd block (2.4, Table 2-2).
pub const DESKEW_PERIOD: u32 = 32;
/// Minimum number of replay flits of a sequence (2.3, 5.2, 9).
pub const N_REPLAY: u32 = 9;
/// Programmable time to receive A (and B) before moving on: 1 us .. 16 ms (2.1).
pub const T_PAT_MIN: Ps = US;
pub const T_PAT_MAX: Ps = 16 * MS;
/// Repeats of x'FF00' between two x'FFFF0000' of pattern B (2.1, Table 2-1).
pub const B_REPEAT_MIN: u8 = 30;
pub const B_REPEAT_MAX: u8 = 48;

pub const TS1: u64 = 0x4A4A_4A4A_4A4A_4A4B;

pub fn ts2(good: u16) -> u64 {
    (good as u64) << 48 | 0x0000_4545_4545_454B
}

pub fn ts3(good: u16) -> u64 {
    (good as u64) << 48 | 0x0000_4141_4141_414B
}

/// The configuration the three last bytes of a deskew marker carry (2.4, Tables 2-5 and 2-6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desk {
    pub lane: u8,
    pub version: u8,
    pub x8: bool,
    /// x4 outside lanes (DL 3.1 only)
    pub x4ol: bool,
    pub half: bool,
    pub swap: bool,
    /// DL 3.0 / 4.0: transmit lanes as FPGA
    pub fpga_order: bool,
    /// DL 3.1: power management capable
    pub pm_cap: bool,
}

impl Desk {
    pub fn bytes(&self, cat: Cat) -> [u8; 3] {
        let b0 = (self.x8 as u8) << 1 | if cat == Cat::Dl31 { self.x4ol as u8 } else { 0 };
        let b1 = (self.half as u8) << 7 | (self.version & 0x3F);
        let b2 = if cat == Cat::Dl31 { (self.swap as u8) << 6 | (self.pm_cap as u8) << 5 } else { (self.fpga_order as u8) << 7 | (self.swap as u8) << 6 } | (self.lane & 0x1F);
        [b0, b1, b2]
    }

    pub fn from_bytes(cat: Cat, b: [u8; 3]) -> Desk {
        Desk {
            lane: b[2] & 0x1F,
            version: b[1] & 0x3F,
            x8: b[0] >> 1 & 1 == 1,
            x4ol: cat == Cat::Dl31 && b[0] & 1 == 1,
            half: b[1] >> 7 == 1,
            swap: b[2] >> 6 & 1 == 1,
            fpga_order: cat != Cat::Dl31 && b[2] >> 7 == 1,
            pm_cap: cat == Cat::Dl31 && b[2] >> 5 & 1 == 1,
        }
    }

    pub fn block(&self, cat: Cat) -> u64 {
        let [b0, b1, b2] = self.bytes(cat);
        (b2 as u64) << 56 | (b1 as u64) << 48 | (b0 as u64) << 40 | 0x1E1E_1E1E << 8 | 0x4B
    }
}

/// A decoded control block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blk {
    Ts1,
    Ts2(u16),
    Ts3(u16),
    Deskew([u8; 3]),
    Bad,
}

pub fn classify(w: u64) -> Blk {
    let by = |i: u32| (w >> (8 * i)) as u8;
    if by(0) != 0x4B {
        return Blk::Bad;
    }
    let run = |lo: u32, hi: u32, v: u8| (lo..=hi).all(|i| by(i) == v);
    if run(1, 7, 0x4A) {
        Blk::Ts1
    } else if run(1, 5, 0x45) {
        Blk::Ts2((w >> 48) as u16)
    } else if run(1, 5, 0x41) {
        Blk::Ts3((w >> 48) as u16)
    } else if run(1, 4, 0x1E) {
        Blk::Deskew([by(5), by(6), by(7)])
    } else {
        Blk::Bad
    }
}

/// The bit sequence on a lane (bytes 0 .. 7, the right most bit of each byte first) without the sync header: the Engineering note under Table 2-2.
pub fn wire_bits(w: u64) -> String {
    let mut s = String::new();
    for i in 0..8 {
        let b = (w >> (8 * i)) as u8;
        for k in 0..8 {
            s.push(if b >> k & 1 == 1 { '1' } else { '0' });
        }
        if i < 7 {
            s.push('_');
        }
    }
    s
}

/// The "good lanes" word (bytes 7 and 6 of TS2 / TS3, Tables 2-3 and 2-4) of a link trained as x8 on all lanes.
pub fn good_x8(cat: Cat) -> u16 {
    if cat == Cat::Dl30 { 0x2F00 } else { 0x2C00 }
}

/// Bits 5 and 4 of TS byte 1 (x8 and x4 OL capable width) are mutually exclusive and one of them is set; x4 OL exists only from DL 3.1 (Table 2-3, 2-4).
pub fn good_lane_ok(cat: Cat, good: u16) -> bool {
    let b1 = (good >> 8) as u8;
    let (w8, w4) = (b1 >> 5 & 1, b1 >> 4 & 1);
    w8 + w4 == 1 && (cat != Cat::Dl30 || w4 == 0)
}

/// Version numbers that exist (Table 8-1).
pub fn version_valid(v: u8) -> bool {
    matches!(v, 0..=6 | 8..=10)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interop {
    Full,
    /// full width only, degraded lane ability lost (Table 8-2 note 2)
    Limited,
    No,
}

/// Table 8-2: host version (rows) against endpoint version (columns).
pub fn interop(host: u8, ep: u8) -> Interop {
    use Interop::{Full as X, Limited as L, No as N};
    let col = match ep {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        8 => 7,
        9 => 8,
        10 => 9,
        _ => return N,
    };
    let row: [Interop; 10] = match host {
        0 => [X, L, L, N, L, L, L, N, N, N],
        4 | 5 => [L, L, X, X, X, X, X, N, X, X],
        6 => [L, L, X, X, X, X, X, X, X, X],
        9 => [N, N, N, X, X, X, X, X, X, X],
        _ => return N,
    };
    row[col]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_codecs_and_wire_order() {
        // Engineering note under Table 2-2: TS1 on the wire
        assert_eq!(wire_bits(TS1), "11010010_01010010_01010010_01010010_01010010_01010010_01010010_01010010");
        assert_eq!(classify(TS1), Blk::Ts1);
        assert_eq!(classify(ts2(0x2C00)), Blk::Ts2(0x2C00));
        assert_eq!(classify(ts3(0x2F00)), Blk::Ts3(0x2F00));
        let d = Desk { lane: 5, version: 4, x8: true, half: true, ..Default::default() };
        let w = d.block(Cat::Dl40);
        assert_eq!(classify(w), Blk::Deskew(d.bytes(Cat::Dl40)));
        assert_eq!(Desk::from_bytes(Cat::Dl40, d.bytes(Cat::Dl40)), d);
        let e = Desk { lane: 7, version: 9, x8: true, x4ol: true, swap: true, pm_cap: true, ..Default::default() };
        assert_eq!(Desk::from_bytes(Cat::Dl31, e.bytes(Cat::Dl31)), e);
        assert_eq!(classify(0), Blk::Bad);
    }

    #[test]
    fn table_8_2_spot_checks() {
        assert_eq!(interop(0, 0), Interop::Full);
        assert_eq!(interop(0, 3), Interop::No);
        assert_eq!(interop(4, 1), Interop::Limited);
        assert_eq!(interop(6, 8), Interop::Full);
        assert_eq!(interop(4, 8), Interop::No);
        assert_eq!(interop(9, 2), Interop::No);
        assert_eq!(interop(9, 10), Interop::Full);
        assert!(good_lane_ok(Cat::Dl30, 0x2F00) && !good_lane_ok(Cat::Dl30, 0x1C00) && good_lane_ok(Cat::Dl31, 0x1C00) && !good_lane_ok(Cat::Dl40, 0x3C00));
    }
}
