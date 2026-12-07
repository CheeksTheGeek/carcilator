// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Advanced Package sideband repair (UCIe 4.0 4.5.3.2 steps 1 .. 9, register 9.5.3.39 bits 23:16): the decisions as pure functions, shared by the Physical Layer model, the checker and
//! the tests.
//!
//! An Advanced Package module has a redundant sideband pair (DATASBRD, CKSBRD) next to DATASB / CKSB. Each Receiver samples the incoming data patterns with both incoming clocks:
//! four combinations (step 2), numbered as the pseudo code of step 6: `Result[0]` CKSB sampling DATASB, `Result[1]` CKSBRD sampling DATASB, `Result[2]` CKSB sampling DATASBRD,
//! `Result[3]` CKSBRD sampling DATASBRD. A combination is detected when the clock pattern is seen (128 UI, two words). The lowest detected combination is the functional sideband of
//! the Receiver; its `Result[3:0]` goes to the partner in MsgInfo[3:0] of {SBINIT Out of Reset} (Table 7-9), and the partner's Transmitter drives that combination from the apply of
//! step 8 on (data pin and clock pin of the combination, the other two pins held low, defined here).
//!
//! Register 9.5.3.39 (defined here, the text only says "Result[3:0]"): bits 19:16 (Sideband Transmitter) = the Result received from the partner (the combination this Transmitter
//! drives), bits 23:20 (Sideband Receiver) = the Result this Receiver sent (the combination it listens to). A healthy Link reads Fh in both.

use crate::pindef::{PinDefects, PinId};

/// Combinations of the Receiver: data pin redundant (`.0`), clock pin redundant (`.1`).
pub fn combo_pins(k: usize) -> (bool, bool) {
    (k & 2 != 0, k & 1 != 0)
}

/// Step 6: the combination of a `Result[3:0]` (the lowest detected one); `None`: "Sideband is not functional".
pub fn select(result: u8) -> Option<usize> {
    (0..4).find(|k| result >> k & 1 != 0)
}

/// `Result[3:0]` of a Receiver whose four pins work as `ok` = [DATASB, CKSB, DATASBRD, CKSBRD]: a combination is detected when its data pin and its clock pin work.
pub fn result_of(ok: [bool; 4]) -> u8 {
    let mut r = 0;
    for k in 0..4 {
        let (rd, rk) = combo_pins(k);
        if ok[if rd { 2 } else { 0 }] && ok[if rk { 3 } else { 1 }] {
            r |= 1 << k;
        }
    }
    r
}

/// `Result[3:0]` the Receiver of a channel with the declared defects must send: a pin stuck at a level never shows the pattern.
pub fn expected_result(def: &PinDefects) -> u8 {
    let stuck = |p: PinId| def.stuck.iter().any(|(q, _)| *q == p);
    result_of([!stuck(PinId::Sbd), !stuck(PinId::Sbck), !stuck(PinId::Sbdrd), !stuck(PinId::Sbckrd)])
}

/// The pins (data redundant, clock redundant) a Transmitter drives its words on once the partner's `Result` is applied.
pub fn tx_pair(peer_result: u8) -> Option<(bool, bool)> {
    select(peer_result).map(combo_pins)
}

/// What the register 9.5.3.39 bits 23:16 read: (Transmitter field 19:16, Receiver field 23:20) -> `u32`.
pub fn reg_bits(tx_field: u8, rx_field: u8) -> u32 {
    u32::from(tx_field & 0xf) << 16 | u32::from(rx_field & 0xf) << 20
}
