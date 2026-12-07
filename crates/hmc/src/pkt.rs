// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Packets: header, data, tail (HMC 2.1 Figures 14 .. 18, Tables 12 .. 15) in the revision 2.1 layout and, for the openHMC interoperability run, the revision 1.1 layout.
//! A packet keeps the raw 64-bit header and tail so reserved bits survive; the accessors read and write the fields. A FLIT is a `u128` (bit 0 = first bit on the wire).

use crate::cmd::{self, Kind};
use crate::crc::crc32k;

pub type Flit = u128;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Rev {
    /// protocol revision 1.x (openHMC layout: 6-bit CMD, 4-bit LNG / DLN, 9-bit TAG, 8-bit FRP / RRP, 5-bit RTC)
    V1_1,
    /// protocol revision 2.x (HMC 2.1)
    V2_1,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CrcState {
    Good,
    /// the inverted CRC: a poisoned packet (HMC 2.1 "Poisoned Packets")
    Poisoned,
    Bad,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Packet {
    pub rev: Rev,
    pub hdr: u64,
    pub data: Vec<u8>,
    pub tail: u64,
}

fn put(w: &mut u64, lo: u32, n: u32, v: u64) {
    let m = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
    *w = (*w & !(m << lo)) | ((v & m) << lo);
}

fn get(w: u64, lo: u32, n: u32) -> u64 {
    let m = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
    (w >> lo) & m
}

impl Packet {
    /// A packet of command `code` with zeroed fields and LNG set from the command table (data FLITs zero for writes).
    pub fn new(rev: Rev, code: u8) -> Packet {
        let info = cmd::by_code(code).unwrap_or_else(|| panic!("unknown command {code:#x}"));
        // the NULL FLIT is all zeros (LNG 0, Table 102); a read response starts as a header + tail and grows with its data
        let lng = if code == cmd::NULL { 0 } else if info.kind == Kind::Response && code == cmd::RD_RS { 1 } else { info.lng };
        let mut p = Packet { rev, hdr: 0, data: vec![0; 16 * (lng.max(1) as usize - 1)], tail: 0 };
        p.set_cmd(code);
        p.set_lng(lng);
        p
    }

    pub fn flits(&self) -> usize {
        1 + self.data.len() / 16
    }

    // ---- header ----
    pub fn cmd(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => get(self.hdr, 0, 7) as u8,
            Rev::V1_1 => get(self.hdr, 0, 6) as u8,
        }
    }
    pub fn set_cmd(&mut self, v: u8) {
        match self.rev {
            Rev::V2_1 => put(&mut self.hdr, 0, 7, v as u64),
            Rev::V1_1 => put(&mut self.hdr, 0, 6, v as u64),
        }
    }
    pub fn lng(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => get(self.hdr, 7, 5) as u8,
            Rev::V1_1 => get(self.hdr, 7, 4) as u8,
        }
    }
    pub fn set_lng(&mut self, v: u8) {
        match self.rev {
            Rev::V2_1 => put(&mut self.hdr, 7, 5, v as u64),
            Rev::V1_1 => {
                put(&mut self.hdr, 7, 4, v as u64);
                put(&mut self.hdr, 11, 4, v as u64); // DLN = LNG
            }
        }
    }
    pub fn dln(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => self.lng(),
            Rev::V1_1 => get(self.hdr, 11, 4) as u8,
        }
    }
    pub fn set_dln(&mut self, v: u8) {
        if self.rev == Rev::V1_1 {
            put(&mut self.hdr, 11, 4, v as u64);
        }
    }
    pub fn tag(&self) -> u16 {
        match self.rev {
            Rev::V2_1 => get(self.hdr, 12, 11) as u16,
            Rev::V1_1 => get(self.hdr, 15, 9) as u16,
        }
    }
    pub fn set_tag(&mut self, v: u16) {
        match self.rev {
            Rev::V2_1 => put(&mut self.hdr, 12, 11, v as u64),
            Rev::V1_1 => put(&mut self.hdr, 15, 9, v as u64),
        }
    }
    pub fn adrs(&self) -> u64 {
        get(self.hdr, 24, 34)
    }
    pub fn set_adrs(&mut self, v: u64) {
        put(&mut self.hdr, 24, 34, v);
    }
    pub fn cub(&self) -> u8 {
        get(self.hdr, 61, 3) as u8
    }
    pub fn set_cub(&mut self, v: u8) {
        put(&mut self.hdr, 61, 3, v as u64);
    }
    /// atomic flag of a response header (bit 33, 2.1)
    pub fn af(&self) -> bool {
        get(self.hdr, 33, 1) != 0
    }
    pub fn set_af(&mut self, v: bool) {
        put(&mut self.hdr, 33, 1, v as u64);
    }
    /// source link ID of a response header (bits 41:39, 2.1)
    pub fn rsp_slid(&self) -> u8 {
        get(self.hdr, 39, 3) as u8
    }
    pub fn set_rsp_slid(&mut self, v: u8) {
        put(&mut self.hdr, 39, 3, v as u64);
    }

    // ---- tail ----
    pub fn crc(&self) -> u32 {
        get(self.tail, 32, 32) as u32
    }
    pub fn set_crc(&mut self, v: u32) {
        put(&mut self.tail, 32, 32, v as u64);
    }
    pub fn rtc(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => get(self.tail, 29, 3) as u8,
            Rev::V1_1 => get(self.tail, 27, 5) as u8,
        }
    }
    pub fn set_rtc(&mut self, v: u8) {
        match self.rev {
            Rev::V2_1 => put(&mut self.tail, 29, 3, v as u64),
            Rev::V1_1 => put(&mut self.tail, 27, 5, v as u64),
        }
    }
    pub fn seq(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => get(self.tail, 18, 3) as u8,
            Rev::V1_1 => get(self.tail, 16, 3) as u8,
        }
    }
    pub fn set_seq(&mut self, v: u8) {
        match self.rev {
            Rev::V2_1 => put(&mut self.tail, 18, 3, v as u64),
            Rev::V1_1 => put(&mut self.tail, 16, 3, v as u64),
        }
    }
    pub fn frp(&self) -> u16 {
        match self.rev {
            Rev::V2_1 => get(self.tail, 9, 9) as u16,
            Rev::V1_1 => get(self.tail, 8, 8) as u16,
        }
    }
    pub fn set_frp(&mut self, v: u16) {
        match self.rev {
            Rev::V2_1 => put(&mut self.tail, 9, 9, v as u64),
            Rev::V1_1 => put(&mut self.tail, 8, 8, v as u64),
        }
    }
    pub fn rrp(&self) -> u16 {
        match self.rev {
            Rev::V2_1 => get(self.tail, 0, 9) as u16,
            Rev::V1_1 => get(self.tail, 0, 8) as u16,
        }
    }
    pub fn set_rrp(&mut self, v: u16) {
        match self.rev {
            Rev::V2_1 => put(&mut self.tail, 0, 9, v as u64),
            Rev::V1_1 => put(&mut self.tail, 0, 8, v as u64),
        }
    }
    /// ERRSTAT of a response tail
    pub fn errstat(&self) -> u8 {
        match self.rev {
            Rev::V2_1 => get(self.tail, 22, 7) as u8,
            Rev::V1_1 => get(self.tail, 20, 7) as u8,
        }
    }
    pub fn set_errstat(&mut self, v: u8) {
        match self.rev {
            Rev::V2_1 => put(&mut self.tail, 22, 7, v as u64),
            Rev::V1_1 => put(&mut self.tail, 20, 7, v as u64),
        }
    }
    /// DINV of a response tail (2.1 bit 21)
    pub fn dinv(&self) -> bool {
        get(self.tail, 21, 1) != 0
    }
    pub fn set_dinv(&mut self, v: bool) {
        put(&mut self.tail, 21, 1, v as u64);
    }
    /// poison bit of a request tail (2.1 bit 21)
    pub fn pb(&self) -> bool {
        get(self.tail, 21, 1) != 0
    }
    pub fn set_pb(&mut self, v: bool) {
        put(&mut self.tail, 21, 1, v as u64);
    }
    /// source link ID of a request tail (2.1 bits 28:26)
    pub fn req_slid(&self) -> u8 {
        get(self.tail, 26, 3) as u8
    }
    pub fn set_req_slid(&mut self, v: u8) {
        put(&mut self.tail, 26, 3, v as u64);
    }

    // ---- classification ----
    pub fn kind(&self) -> Option<Kind> {
        cmd::by_code(self.cmd()).map(|c| c.kind)
    }
    pub fn is_flow(&self) -> bool {
        self.kind() == Some(Kind::Flow)
    }
    pub fn is_response(&self) -> bool {
        self.kind() == Some(Kind::Response)
    }
    /// IRTRY flags: StartRetry = FRP[0], ClearErrorAbort = FRP[1]
    pub fn start_retry(&self) -> bool {
        self.frp() & 1 != 0
    }
    pub fn clear_error_abort(&self) -> bool {
        self.frp() & 2 != 0
    }

    // ---- wire form ----
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(16 + self.data.len());
        v.extend_from_slice(&self.hdr.to_le_bytes());
        v.extend_from_slice(&self.data);
        v.extend_from_slice(&self.tail.to_le_bytes());
        v
    }

    pub fn to_flits(&self) -> Vec<Flit> {
        self.bytes().chunks(16).map(|c| u128::from_le_bytes(c.try_into().unwrap())).collect()
    }

    pub fn from_flits(rev: Rev, f: &[Flit]) -> Packet {
        let mut b = Vec::new();
        for x in f {
            b.extend_from_slice(&x.to_le_bytes());
        }
        let n = b.len();
        Packet { rev, hdr: u64::from_le_bytes(b[..8].try_into().unwrap()), data: b[8..n - 8].to_vec(), tail: u64::from_le_bytes(b[n - 8..].try_into().unwrap()) }
    }

    /// The CRC of the packet with the CRC field replaced by zeros.
    pub fn compute_crc(&self) -> u32 {
        let mut b = self.bytes();
        let n = b.len();
        b[n - 4..].fill(0);
        crc32k(&b)
    }

    /// Insert the correct CRC (after every change of a field).
    pub fn seal(&mut self) {
        let c = self.compute_crc();
        self.set_crc(c);
    }

    /// Insert the inverted CRC: a poisoned packet.
    pub fn poison(&mut self) {
        let c = self.compute_crc();
        self.set_crc(!c);
    }

    pub fn crc_state(&self) -> CrcState {
        let c = self.compute_crc();
        if self.crc() == c {
            CrcState::Good
        } else if self.crc() == !c {
            CrcState::Poisoned
        } else {
            CrcState::Bad
        }
    }
}

/// RTC encoding (Table 16): the number of tokens a 3-bit code returns.
pub fn rtc_tokens(code: u8) -> u16 {
    match code & 7 {
        0 => 0,
        c => 1 << (c - 1),
    }
}

/// The largest RTC code that does not return more than `n` tokens (0 when n = 0).
pub fn rtc_code_for(n: u16) -> u8 {
    let mut best = 0;
    for c in 1..8u8 {
        if rtc_tokens(c) <= n {
            best = c;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtc_encoding_matches_table_16() {
        let want = [0u16, 1, 2, 4, 8, 16, 32, 64];
        for (c, w) in want.iter().enumerate() {
            assert_eq!(rtc_tokens(c as u8), *w);
        }
        assert_eq!(rtc_code_for(63), 6);
        assert_eq!(rtc_code_for(64), 7);
        assert_eq!(rtc_code_for(0), 0);
    }

    #[test]
    fn field_positions_21() {
        let mut p = Packet::new(Rev::V2_1, cmd::by_name("WR64").code);
        p.set_cub(5);
        p.set_adrs(0x3_1234_5670);
        p.set_tag(0x7FF);
        p.set_rtc(7);
        p.set_seq(5);
        p.set_frp(0x1FF);
        p.set_rrp(0x155);
        assert_eq!(p.lng(), 5);
        assert_eq!(p.hdr >> 61, 5);
        assert_eq!((p.hdr >> 24) & ((1 << 34) - 1), 0x3_1234_5670);
        assert_eq!((p.hdr >> 12) & 0x7FF, 0x7FF);
        assert_eq!((p.hdr >> 7) & 0x1F, 5);
        assert_eq!(p.hdr & 0x7F, 0x0B);
        assert_eq!((p.tail >> 29) & 7, 7);
        assert_eq!((p.tail >> 18) & 7, 5);
        assert_eq!((p.tail >> 9) & 0x1FF, 0x1FF);
        assert_eq!(p.tail & 0x1FF, 0x155);
        assert_eq!(p.flits(), 5);
    }

    #[test]
    fn field_positions_11_follow_openhmc() {
        let mut p = Packet::new(Rev::V1_1, cmd::by_name("WR32").code);
        p.set_tag(0x1FF);
        p.set_rtc(0x1F);
        p.set_seq(3);
        p.set_frp(0xAB);
        p.set_rrp(0xCD);
        p.set_errstat(0x7F);
        assert_eq!((p.hdr >> 15) & 0x1FF, 0x1FF);
        assert_eq!((p.hdr >> 7) & 0xF, 3);
        assert_eq!((p.hdr >> 11) & 0xF, 3);
        assert_eq!((p.tail >> 27) & 0x1F, 0x1F);
        assert_eq!((p.tail >> 16) & 7, 3);
        assert_eq!((p.tail >> 8) & 0xFF, 0xAB);
        assert_eq!(p.tail & 0xFF, 0xCD);
        assert_eq!((p.tail >> 20) & 0x7F, 0x7F);
    }

    #[test]
    fn crc_roundtrip_poison_and_flits() {
        let mut p = Packet::new(Rev::V2_1, cmd::by_name("WR32").code);
        p.data = (0..32).collect();
        p.set_tag(9);
        p.seal();
        assert_eq!(p.crc_state(), CrcState::Good);
        let q = Packet::from_flits(Rev::V2_1, &p.to_flits());
        assert_eq!(q, p);
        let mut r = p.clone();
        r.poison();
        assert_eq!(r.crc_state(), CrcState::Poisoned);
        let mut b = p.clone();
        b.data[3] ^= 1;
        assert_eq!(b.crc_state(), CrcState::Bad);
        // the NULL FLIT is all zeros and has a correct CRC
        let n = Packet::new(Rev::V2_1, cmd::NULL);
        assert_eq!(n.to_flits(), vec![0u128]);
        assert_eq!(n.crc_state(), CrcState::Good);
    }
}
