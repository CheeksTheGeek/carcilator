// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sideband packets (UCIe 4.0 chapter 7.1 and 4.1.5): header layout, parity, builders, the serial transmitter and receiver at the pins.
//!
//! A sideband packet is a 64-bit header (Phase 0 = bits 31:0, Phase 1 = bits 63:32 of the serial word) and, for requests with data, completions with data and messages with data, a
//! second 64-bit word; 32-bit data is zero-padded (4.1.5). Bit 0 of the word is sent first. Two serial words are separated by at least 32 UI of low data and low clock (Figure 4-8).
//! Layout of the header (Figures 7-1 .. 7-4; the bit positions were read from the rendered figures):
//! `opcode[4:0]`, register access `ep[5]`, `be[7:0]` at 21:14, `tag[4:0]` at 26:22; messages `msgcode[7:0]` at 21:14; `srcid[2:0]` at 31:29; Phase 1: `addr[23:0]` or
//! `msginfo[15:0]` at 23:8 with `msgsubcode[7:0]` at 7:0 (bits 55:48 / 47:40 / 39:32 of the word), completion `status[2:0]` at 2:0, `dstid[2:0]` at 26:24, `cr` bit 29, `cp` bit 30, `dp` bit 31.

use crate::pins::{Level, SB_UI_TICKS};
use std::collections::VecDeque;

/// The SBINIT clock pattern word: 64 UI starting with 1 and toggling every UI (4.5.3.2 step 1).
pub const PATTERN: u64 = 0x5555_5555_5555_5555;
/// Minimum gap between two serial words, UI (4.1.5, Figure 4-8).
pub const MIN_GAP_UI: u32 = 32;

pub const SRC_ADAPTER: u8 = 1;
pub const SRC_PHY: u8 = 2;
pub const SRC_MPG: u8 = 3;
pub const DST_REMOTE: u8 = 4;

pub const OP_MEM_RD32: u8 = 0b00000;
pub const OP_MEM_WR32: u8 = 0b00001;
pub const OP_CFG_RD32: u8 = 0b00100;
pub const OP_CFG_WR32: u8 = 0b00101;
pub const OP_MEM_RD64: u8 = 0b01000;
pub const OP_MEM_WR64: u8 = 0b01001;
pub const OP_CFG_RD64: u8 = 0b01100;
pub const OP_CFG_WR64: u8 = 0b01101;
pub const OP_CPL: u8 = 0b10000;
pub const OP_CPL32: u8 = 0b10001;
pub const OP_MSG: u8 = 0b10010;
pub const OP_MPM: u8 = 0b10111;
pub const OP_MPM_DATA: u8 = 0b11000;
pub const OP_CPL64: u8 = 0b11001;
pub const OP_MSG_DATA: u8 = 0b11011;

/// Completion status (Table 7-7).
pub const ST_SC: u8 = 0;
pub const ST_UR: u8 = 1;
pub const ST_CA: u8 = 4;
pub const ST_STALL: u8 = 7;

pub fn parity(x: u64) -> u64 {
    u64::from(x.count_ones() & 1)
}

const DP: u64 = 1 << 63;
const CP: u64 = 1 << 62;
const CR: u64 = 1 << 61;

pub fn opcode(h: u64) -> u8 {
    (h & 0x1f) as u8
}
pub fn srcid(h: u64) -> u8 {
    ((h >> 29) & 7) as u8
}
pub fn dstid(h: u64) -> u8 {
    ((h >> 56) & 7) as u8
}
pub fn tag(h: u64) -> u8 {
    ((h >> 22) & 0x1f) as u8
}
pub fn be(h: u64) -> u8 {
    ((h >> 14) & 0xff) as u8
}
pub fn addr(h: u64) -> u32 {
    ((h >> 32) & 0xff_ffff) as u32
}
pub fn status(h: u64) -> u8 {
    ((h >> 32) & 7) as u8
}
pub fn msgcode(h: u64) -> u8 {
    ((h >> 14) & 0xff) as u8
}
pub fn msgsub(h: u64) -> u8 {
    ((h >> 32) & 0xff) as u8
}
pub fn msginfo(h: u64) -> u16 {
    ((h >> 40) & 0xffff) as u16
}
pub fn dp(h: u64) -> bool {
    h & DP != 0
}
pub fn cp(h: u64) -> bool {
    h & CP != 0
}
pub fn cr(h: u64) -> bool {
    h & CR != 0
}

/// Does a packet with this opcode carry a data word (`Some`) or is the opcode reserved (`None`)? Priority packets (11110b / 11111b) are of another format and not modelled.
pub fn has_data(op: u8) -> Option<bool> {
    match op {
        OP_MEM_RD32 | 0b00010 | OP_CFG_RD32 | OP_MEM_RD64 | 0b01010 | OP_CFG_RD64 | OP_CPL | OP_MSG | OP_MPM => Some(false),
        OP_MEM_WR32 | 0b00011 | OP_CFG_WR32 | OP_MEM_WR64 | 0b01011 | OP_CFG_WR64 | OP_CPL32 | OP_CPL64 | OP_MSG_DATA | OP_MPM_DATA => Some(true),
        _ => None,
    }
}

/// Register access request opcodes (reads and writes of the three address spaces).
pub fn is_reg_req(op: u8) -> bool {
    matches!(op, 0b00000..=0b00101 | 0b01000..=0b01101)
}
pub fn is_cpl(op: u8) -> bool {
    matches!(op, OP_CPL | OP_CPL32 | OP_CPL64)
}
pub fn is_msg(op: u8) -> bool {
    matches!(op, OP_MSG | OP_MSG_DATA)
}
/// 64-bit register access (addr[2:0] reserved), else 32-bit (addr[1:0] reserved, BE[7:4] reserved).
pub fn is_64(op: u8) -> bool {
    op & 0b01000 != 0 && is_reg_req(op)
}

/// Set the parity bits of a header for its data word (if any).
pub fn seal(mut h: u64, data: Option<u64>) -> u64 {
    h &= !(DP | CP);
    if let Some(d) = data {
        h |= parity(d) << 63;
    }
    h |= parity(h & !(DP | CP)) << 62;
    h
}

pub fn msg_hdr(src: u8, dst: u8, code: u8, sub: u8, info: u16, data: Option<u64>) -> u64 {
    let op = if data.is_some() { OP_MSG_DATA } else { OP_MSG };
    let h = u64::from(op) | u64::from(src & 7) << 29 | u64::from(code) << 14 | u64::from(sub) << 32 | u64::from(info) << 40 | u64::from(dst & 7) << 56;
    seal(h, data)
}

pub fn reg_req_hdr(op: u8, src: u8, tag: u8, be: u8, addr: u32, data: Option<u64>) -> u64 {
    let h = u64::from(op) | u64::from(src & 7) << 29 | u64::from(tag & 0x1f) << 22 | u64::from(be) << 14 | u64::from(addr & 0xff_ffff) << 32 | u64::from(DST_REMOTE) << 56;
    seal(h, data)
}

pub fn cpl_hdr(op: u8, tag: u8, be: u8, status: u8, data: Option<u64>) -> u64 {
    let h = u64::from(op) | u64::from(tag & 0x1f) << 22 | u64::from(be) << 14 | u64::from(status & 7) << 32 | u64::from(DST_REMOTE | 1) << 56;
    seal(h, data)
}

/// A fault in the header or data word of one received packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    ControlParity,
    DataParity,
    ReservedOpcode,
    ReservedBits,
    Ids,
}

/// Header and data word fields the format check sees; `data` is the data word if the opcode carries one.
pub fn faults(h: u64, data: Option<u64>) -> Vec<Fault> {
    let mut f = Vec::new();
    let op = opcode(h);
    let Some(wants) = has_data(op) else {
        if parity(h & !(DP | CP)) != u64::from(cp(h)) {
            f.push(Fault::ControlParity);
        }
        f.push(Fault::ReservedOpcode);
        return f;
    };
    if parity(h & !(DP | CP)) != u64::from(cp(h)) {
        f.push(Fault::ControlParity);
    }
    let want_dp = if wants { parity(data.unwrap_or(0)) } else { 0 };
    if want_dp != u64::from(dp(h)) {
        f.push(Fault::DataParity);
    }
    // reserved bits: Phase 0 [28:27] and [13:6] (messages also [26:22] and [5]), Phase 1 [28:27]; completions Phase 1 [23:3]; 32-bit requests BE[7:4] and addr[1:0]
    let mut rsvd: u64 = 3 << 27 | 3 << 59;
    if is_msg(op) {
        rsvd |= 0x1f << 22 | 0x1ff << 5;
    } else if op == OP_MPM || op == OP_MPM_DATA {
        // Management Port Messages (Figures 7-5, 7-8): bits 28:26 and 61:59 are reserved in both; the other reserved bits are message specific (`mpg::sb_decode`)
        rsvd |= 1 << 26 | 1 << 61;
    } else if is_reg_req(op) {
        rsvd |= 0xff << 6;
        if is_64(op) {
            rsvd |= 7 << 32;
        } else {
            rsvd |= 3 << 32 | 0xf << 18;
        }
    } else if is_cpl(op) {
        rsvd |= 0xff << 6 | 0x1f_ffff << 35;
        if op != OP_CPL64 && op != OP_CPL {
            rsvd |= 0xf << 18;
        }
    }
    if h & rsvd != 0 {
        f.push(Fault::ReservedBits);
    }
    let (s, d) = (srcid(h), dstid(h));
    let ok_src = if is_cpl(op) { true } else { matches!(s, SRC_ADAPTER | SRC_PHY | SRC_MPG) };
    let ok_dst = d & DST_REMOTE != 0 && (is_reg_req(op) || (d & 3) != 0 || is_cpl(op));
    let ok_dst = if is_msg(op) { d & DST_REMOTE != 0 && matches!(d & 3, 1..=3) } else { ok_dst };
    if !ok_src || !ok_dst {
        f.push(Fault::Ids);
    }
    f
}

/// The serial transmitter of one sideband pair: queues whole serial words and plays them out one UI (10 ticks) per bit with the clock high in the first half; idle is data low and
/// clock low.
#[derive(Debug, Default)]
pub struct SbTx {
    ui: VecDeque<(bool, bool)>,
    tick: u64,
    /// Packets (header word counts as one) completely handed to the line.
    pub sent_words: u64,
    /// UI played out so far (a running count: the point at which a queued word is through is `popped() + backlog()` at its queuing, less the gap behind it).
    popped: u64,
}

impl SbTx {
    pub fn new() -> SbTx {
        SbTx::default()
    }

    /// Queue a serial word followed by `gap` UI of low data and clock (at least `MIN_GAP_UI`).
    pub fn push_word(&mut self, w: u64, gap: u32) {
        for i in 0..64 {
            self.ui.push_back(((w >> i) & 1 != 0, true));
        }
        for _ in 0..gap {
            self.ui.push_back((false, false));
        }
    }

    /// Queue a packet (header, then the data word if any) with the minimum gaps.
    pub fn push(&mut self, h: u64, data: Option<u64>) {
        self.push_word(h, MIN_GAP_UI);
        if let Some(d) = data {
            self.push_word(d, MIN_GAP_UI);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.ui.is_empty()
    }

    /// UI played out so far.
    pub fn popped(&self) -> u64 {
        self.popped
    }

    /// UI still queued.
    pub fn backlog(&self) -> usize {
        self.ui.len()
    }

    /// One tick: the (data, clock) levels to drive.
    pub fn tick(&mut self) -> (Level, Level) {
        let pos = self.tick % SB_UI_TICKS;
        let out = match self.ui.front() {
            Some(&(b, clk)) => (Level::from_bool(b), Level::from_bool(clk && pos < SB_UI_TICKS / 2)),
            None => (Level::Lo, Level::Lo),
        };
        if self.ui.is_empty() {
            self.tick = 0;
        } else {
            self.tick += 1;
            if self.tick.is_multiple_of(SB_UI_TICKS) {
                self.ui.pop_front();
                self.popped += 1;
                self.sent_words += 0;
            }
        }
        out
    }
}

/// The serial receiver of one sideband pair: samples the data on every falling edge of the clock and assembles 64-bit words; a clock-low run of 20 UI or more (shorter than the
/// 32 UI gap) resynchronises the bit count.
#[derive(Debug, Default)]
pub struct SbRx {
    prev_ck: bool,
    bits: u32,
    word: u64,
    low_ticks: u64,
}

impl SbRx {
    pub fn new() -> SbRx {
        SbRx::default()
    }

    /// One tick of the pins; the word completed on this falling edge, if any. An unknown clock or data level reads as low.
    pub fn tick(&mut self, d: Level, ck: Level) -> Option<u64> {
        let (d, ck) = (d.is_hi(), ck.is_hi());
        let mut out = None;
        if self.prev_ck && !ck {
            self.word |= u64::from(d) << self.bits;
            self.bits += 1;
            if self.bits == 64 {
                out = Some(self.word);
                self.bits = 0;
                self.word = 0;
            }
        }
        if ck {
            self.low_ticks = 0;
        } else {
            self.low_ticks += 1;
            if self.low_ticks >= 20 * SB_UI_TICKS {
                self.bits = 0;
                self.word = 0;
            }
        }
        self.prev_ck = ck;
        out
    }
}

/// Receiver of whole packets on top of `SbRx`: a header word, and a second word when the opcode says so.
#[derive(Debug, Default)]
pub struct PktRx {
    pub rx: SbRx,
    hdr: Option<u64>,
}

impl PktRx {
    pub fn new() -> PktRx {
        PktRx::default()
    }

    /// One tick; a finished packet (header, data) when its last word arrives. A reserved opcode is delivered at once as a header-only packet.
    pub fn tick(&mut self, d: Level, ck: Level) -> Option<(u64, Option<u64>)> {
        let w = self.rx.tick(d, ck)?;
        if let Some(h) = self.hdr.take() {
            return Some((h, Some(w)));
        }
        if has_data(opcode(w)) == Some(true) {
            self.hdr = Some(w);
            None
        } else {
            Some((w, None))
        }
    }

    /// Drop a header that waits for its data word (after a long idle).
    pub fn flush(&mut self) {
        self.hdr = None;
    }
}
