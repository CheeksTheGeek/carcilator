// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CA encodings of JESD209-4E Table 175 (written from docs/ref/lpddr4/commands.toml). A command is a sequence of CK cycles `(cs, ca[5:0])`: CS is HIGH in the first
//! cycle of every two-cycle group and LOW in the second (the second cycle of a command is never a new command).

pub type Seq = Vec<(bool, u8)>;

fn ca(b: [u32; 6]) -> u8 {
    (0..6).map(|i| (b[i] as u8 & 1) << i).sum()
}

fn bit(v: u32, i: u32) -> u32 {
    (v >> i) & 1
}

/// ACT-1 + ACT-2 (four cycles; the row is R0..R16, the bank BA0..BA2).
pub fn act(bank: u32, row: u32) -> Seq {
    let b = |i| bit(bank, i);
    let r = |i| bit(row, i);
    vec![
        (true, ca([1, 0, r(12), r(13), r(14), r(15)])),
        (false, ca([b(0), b(1), b(2), r(16), r(10), r(11)])),
        (true, ca([1, 1, r(6), r(7), r(8), r(9)])),
        (false, ca([r(0), r(1), r(2), r(3), r(4), r(5)])),
    ]
}

pub fn pre(bank: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 0, 1, 0])), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, 0, 0]))]
}

pub fn prea() -> Seq {
    vec![(true, ca([0, 0, 0, 0, 1, 1])), (false, 0)]
}

pub fn refpb(bank: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 0])), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, 0, 0]))]
}

pub fn refab() -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 1])), (false, 0)]
}

fn cas2(col: u32) -> Seq {
    vec![(true, ca([0, 1, 0, 0, 1, bit(col, 8)])), (false, ((col >> 2) & 0x3F) as u8)]
}

fn col1(c1: [u32; 6], bank: u32, col: u32, ap: bool) -> Seq {
    let mut s = vec![(true, ca(c1)), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, bit(col, 9), ap as u32]))];
    s.extend(cas2(col));
    s
}

/// WRITE-1 + CAS-2 (BL16 or BL32; `col` is C0..C9).
pub fn wr(bank: u32, col: u32, bl32: bool, ap: bool) -> Seq {
    col1([0, 0, 1, 0, 0, bl32 as u32], bank, col, ap)
}

pub fn rd(bank: u32, col: u32, bl32: bool, ap: bool) -> Seq {
    col1([0, 1, 0, 0, 0, bl32 as u32], bank, col, ap)
}

pub fn mrw(ma: u32, op: u32) -> Seq {
    vec![
        (true, ca([0, 1, 1, 0, 0, bit(op, 7)])),
        (false, ma as u8 & 0x3F),
        (true, ca([0, 1, 1, 0, 1, bit(op, 6)])),
        (false, (op & 0x3F) as u8),
    ]
}

/// MPC with operand OP[6:0].
pub fn mpc(op: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 0, 0, bit(op, 6)])), (false, (op & 0x3F) as u8)]
}

pub const MPC_ZQ_START: u32 = 0b1001111;
pub const MPC_ZQ_LATCH: u32 = 0b1010001;

/// A reserved (RFU) command: CA[4:1] all HIGH on the first cycle (Table 175 RFU row, CS high).
pub fn rfu() -> Seq {
    vec![(true, ca([0, 1, 1, 1, 1, 0])), (false, 0)]
}
