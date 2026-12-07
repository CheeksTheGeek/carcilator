// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The inverse of [`crate::command::decode`]: the (R1, F1) CA values of a command in a bank architecture (JESD209-5C §7.1.1 Table 201).
//! Used by the Rust tests and by the E2E stimulus generators; `tests/kat_decode.rs` checks encode / decode round trips.

use crate::command::{Ca, Cmd};
use crate::timing::Org;

pub fn encode(c: &Cmd, org: Org) -> (Ca, Ca) {
    let col = |bank: u8, c: u8, ap: bool, low3: u8, bl32wr: bool, b4: bool| -> (Ca, Ca) {
        let mut r1 = low3 | ((c >> 3) & 7) << 4;
        if !bl32wr {
            r1 |= (c & 1) << 3;
        }
        let mut f1 = bank | ((c >> 1) & 3) << 4 | (ap as u8) << 6;
        if org == Org::B8 && b4 {
            f1 |= 1 << 3;
        }
        (r1, f1)
    };
    match *c {
        Cmd::Des | Cmd::Nop => (0, 0),
        Cmd::Pde => (0x40, 0),
        Cmd::Act1 { bank, row_hi } => (0b111 | ((row_hi >> 3) & 0xf) << 3, bank | (row_hi & 7) << 4),
        Cmd::Act2 { row_lo } => (0b011 | (((row_lo >> 7) & 0xf) as u8) << 3, (row_lo & 0x7f) as u8),
        Cmd::Pre { bank } => (0x78, bank.unwrap_or(0) | (bank.is_none() as u8) << 6),
        Cmd::Ref { bank } => (0x38, bank.unwrap_or(0) & 7 | (bank.is_none() as u8) << 6),
        Cmd::Rfm { bank, sb0 } => (0x38, bank.unwrap_or(0) & 7 | 1 << 3 | (sb0 as u8) << 4 | (bank.is_none() as u8) << 6),
        Cmd::Drfm { bank } => (0x38, (bank & 7) | 1 << 3 | ((bank >> 3) & 1) << 4 | 1 << 5),
        Cmd::Mwr { bank, c, ap } => col(bank, c, ap, 0b010, false, false),
        Cmd::Wr { bank, c, ap, bl32: false } => col(bank, c, ap, 0b110, false, false),
        Cmd::Wr { bank, c, ap, bl32: true } => col(bank, c, ap, 0b100, true, false),
        Cmd::Rd { bank, c, ap, bl32, b4 } => col(bank, c, ap, if bl32 { 0b101 } else { 0b001 }, false, b4),
        Cmd::Cas(o) => (
            0b1100 | (o.ws_wr as u8) << 4 | (o.ws_rd as u8) << 5 | (o.ws_fs as u8) << 6,
            o.dc | (o.wrx as u8) << 4 | (o.wxsa as u8) << 5 | (o.wxsb_b3 as u8) << 6,
        ),
        Cmd::Mpc(op) => (0b0110000 | (op >> 7) << 6, op & 0x7f),
        Cmd::Sre { pd, dsm } => (0b1101000, (pd as u8) << 6 | (dsm as u8) << 5),
        Cmd::Srx => (0b0101000, 0),
        Cmd::Mrw1(ma) => (0x58, ma & 0x7f),
        Cmd::Mrw2(op) => (0b0001000 | (op >> 7) << 6, op & 0x7f),
        Cmd::Mrr(ma) => (0x18, ma & 0x7f),
        Cmd::Wff => (0x60, 0),
        Cmd::Rff => (0x20, 0),
        Cmd::Rdc => (0x50, 0),
    }
}
