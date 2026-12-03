// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.cachemem 68B flit (CXL 4.0 4.2): header, slot formats, all-data flits, control flits, CRC-16, and the Flex Bus framing (Protocol ID) of 6.2.2.
//!
//! A 68B frame on the line is the 16-bit Protocol ID followed by the 528-bit flit: 4 slots of 16 B and the 2 B CRC.

use crate::msg::{Kind, Msg, Pack};

/// CRC-16 of the 512 flit bits, polynomial 1F053h (CXL 4.0 4.2.8.7): the bits are fed MSB first from flit bit 511 (bit 7 of byte 63) down to bit 0, initial value 0; the
/// result is flit bits [527:512] (CRC[15:0], little-endian in bytes 64 and 65). The data masks of 4.2.8.7.2 were checked against this at all 512 x 16 positions.
pub fn crc16(flit: &[u8]) -> u16 {
    let mut r: u16 = 0;
    for i in (0..64).rev() {
        for b in (0..8).rev() {
            let bit = (flit[i] >> b) & 1;
            let top = ((r >> 15) & 1) as u8 ^ bit;
            r <<= 1;
            if top != 0 {
                r ^= 0xF053;
            }
        }
    }
    r
}

/// Protocol IDs of 68B Flit mode (Table 6-2).
pub mod pid {
    pub const IO: u16 = 0xFFFF;
    pub const IO_EDS: u16 = 0xD2D2;
    pub const CACHEMEM: u16 = 0x5555;
    pub const CACHEMEM_EDS: u16 = 0x8787;
    pub const NULL: u16 = 0x9999;
    pub const NULL_EDS: u16 = 0x4B4B;
    pub const ALMP: u16 = 0xCCCC;
    pub const IMPLIED_EDS: u16 = 0x1E1E;
    pub const ALL: [u16; 8] = [IO, IO_EDS, CACHEMEM, CACHEMEM_EDS, NULL, NULL_EDS, ALMP, IMPLIED_EDS];
    /// Valid 8-bit encoding (either replicated half of a Protocol ID)?
    pub fn byte_valid(b: u8) -> bool {
        ALL.iter().any(|p| (*p & 0xFF) as u8 == b)
    }
}

/// Direction of a flit on the link (the message kinds follow it).
pub use crate::flex::Dir;

/// Slot format of a header slot or a generic slot: the message kinds, in order (`None`: not a message format).
pub fn h_format(dir: Dir, f: u8) -> Option<&'static [Kind]> {
    use Kind::*;
    Some(match (dir, f) {
        (Dir::Dn, 0) => &[H2dReq, H2dRsp],
        (Dir::Dn, 1) => &[H2dDh, H2dRsp, H2dRsp],
        (Dir::Dn, 2) => &[H2dReq, H2dDh],
        (Dir::Dn, 3) => &[H2dDh, H2dDh, H2dDh, H2dDh],
        (Dir::Dn, 4) => &[M2sRwd],
        (Dir::Dn, 5) => &[M2sReq],
        (Dir::Up, 0) => &[D2hDh, D2hRsp, D2hRsp, S2mNdr],
        (Dir::Up, 1) => &[D2hReq, D2hDh],
        (Dir::Up, 2) => &[D2hDh, D2hDh, D2hDh, D2hDh, D2hRsp],
        (Dir::Up, 3) => &[S2mDrs, S2mNdr],
        (Dir::Up, 4) => &[S2mNdr, S2mNdr],
        (Dir::Up, 5) => &[S2mDrs, S2mDrs],
        _ => return None,
    })
}

/// Generic slot formats G1.. (G0 is a data chunk).
pub fn g_format(dir: Dir, f: u8) -> Option<&'static [Kind]> {
    use Kind::*;
    Some(match (dir, f) {
        (Dir::Dn, 1) => &[H2dRsp, H2dRsp, H2dRsp, H2dRsp],
        (Dir::Dn, 2) => &[H2dReq, H2dDh, H2dRsp],
        (Dir::Dn, 3) => &[H2dDh, H2dDh, H2dDh, H2dDh, H2dRsp],
        (Dir::Dn, 4) => &[M2sReq, H2dDh],
        (Dir::Dn, 5) => &[M2sRwd, H2dRsp],
        (Dir::Up, 1) => &[D2hReq, D2hRsp, D2hRsp],
        (Dir::Up, 2) => &[D2hReq, D2hDh, D2hRsp],
        (Dir::Up, 3) => &[D2hDh, D2hDh, D2hDh, D2hDh],
        (Dir::Up, 4) => &[S2mDrs, S2mNdr, S2mNdr],
        (Dir::Up, 5) => &[S2mNdr, S2mNdr],
        (Dir::Up, 6) => &[S2mDrs, S2mDrs, S2mDrs],
        _ => return None,
    })
}

/// Length in bits the specification gives each format (Tables 4-7, 4-8): the capacity the canonical packing must fit.
pub fn h_len(dir: Dir, f: u8) -> u32 {
    match (dir, f) {
        (Dir::Dn, 0) => 96,
        (Dir::Dn, 1) | (Dir::Dn, 2) => 88,
        (Dir::Dn, 3) => 96,
        (Dir::Dn, 4) | (Dir::Dn, 5) => 87,
        (Dir::Up, 0) => 87,
        (Dir::Up, 1) => 96,
        (Dir::Up, 2) => 88,
        (Dir::Up, 3) => 70,
        (Dir::Up, 4) => 60,
        (Dir::Up, 5) => 80,
        _ => 96,
    }
}

pub fn g_len(dir: Dir, f: u8) -> u32 {
    match (dir, f) {
        (Dir::Dn, 1) | (Dir::Dn, 3) => 128,
        (Dir::Dn, 2) => 120,
        (Dir::Dn, 4) => 111,
        (Dir::Dn, 5) => 119,
        (Dir::Up, 1) => 119,
        (Dir::Up, 2) => 116,
        (Dir::Up, 3) => 68,
        (Dir::Up, 4) => 100,
        (Dir::Up, 5) => 60,
        (Dir::Up, 6) => 120,
        _ => 128,
    }
}

/// The flit header of Table 4-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hdr {
    /// 1: control flit.
    pub ctl: bool,
    pub ak: bool,
    pub be: bool,
    pub sz: bool,
    pub req_crd: u8,
    pub data_crd: u8,
    pub rsp_crd: u8,
    pub slot: [u8; 4],
    /// Reserved bits (RV and RSVD) as received; zero from a correct sender.
    pub rsvd: u8,
}

impl Hdr {
    pub fn pack(&self) -> [u8; 4] {
        let b0 = (self.ctl as u8) | (self.ak as u8) << 2 | (self.be as u8) << 3 | (self.sz as u8) << 4 | (self.slot[0] & 7) << 5 | (self.rsvd & 1) << 1;
        let b1 = (self.slot[1] & 7) | (self.slot[2] & 7) << 3 | (self.slot[3] & 3) << 6;
        let b2 = (self.slot[3] >> 2) & 1 | (self.rsvd & 0x0E) | (self.rsp_crd & 15) << 4;
        let b3 = (self.req_crd & 15) | (self.data_crd & 15) << 4;
        [b0, b1, b2, b3]
    }
    pub fn unpack(b: &[u8]) -> Hdr {
        Hdr {
            ctl: b[0] & 1 != 0,
            ak: b[0] & 4 != 0,
            be: b[0] & 8 != 0,
            sz: b[0] & 16 != 0,
            slot: [b[0] >> 5, b[1] & 7, (b[1] >> 3) & 7, (b[1] >> 6) | (b[2] & 1) << 2],
            rsp_crd: b[2] >> 4,
            req_crd: b[3] & 15,
            data_crd: b[3] >> 4,
            rsvd: (b[0] >> 1) & 1 | (b[2] & 0x0E),
        }
    }
}

/// One slot of a protocol flit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A message format: the format number and, per message position of the format, the message (or `None`: Val clear).
    Msgs(u8, Vec<Option<Msg>>),
    /// G0: a 16-byte data chunk.
    Data([u8; 16]),
    /// H6: MAC (96 bits).
    Mac([u8; 12]),
}

/// A decoded 68B flit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Flit {
    Protocol { hdr: Hdr, slots: [Slot; 4] },
    AllData([[u8; 16]; 4]),
    Control(Ctl),
}

/// LLCTRL types and sub-types (Tables 4-9, 4-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtlKind {
    /// LLCRD: credit return and Ack (retryable).
    Llcrd { ack: u8 },
    RetryIdle,
    RetryReq { eseq: u8, num_retry: u8, num_phy_reinit: u8 },
    RetryAck { empty: bool, viral: bool, num_retry: u8, wr_ptr: u8, eseq: u8, num_free_buf: u8 },
    RetryFrame,
    InitParam { version: u8, llr_wrap: u8 },
    /// An IDE control message of CTL_FMT 1: the sub-type (IDE.Idle 0, IDE.Start 1, IDE.TMAC 2) and the 96-bit payload (the MAC of IDE.TMAC), laid out as Figure 4-39: Payload[7:0]
    /// in byte 3, Payload[15:8] .. Payload[31:24] in bytes 5 .. 7, Payload[39:32] .. Payload[95:88] in bytes 8 .. 15.
    Ide(u8, [u8; 12]),
    Unknown { llctrl: u8, sub: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ctl {
    pub kind: CtlKind,
    /// Credit fields (LLCRD only).
    pub req_crd: u8,
    pub data_crd: u8,
    pub rsp_crd: u8,
    pub ak: bool,
    pub ctl_fmt: u8,
    /// Bits that must be zero (bytes 1, 5-7, RSVD fields) as received, nonzero if a static bit is set.
    pub static_bad: bool,
}

impl Ctl {
    pub fn new(kind: CtlKind) -> Ctl {
        Ctl { kind, req_crd: 0, data_crd: 0, rsp_crd: 0, ak: false, ctl_fmt: if matches!(kind, CtlKind::Ide(..)) { 1 } else { 0 }, static_bad: false }
    }
    pub fn llcrd(ack: u8, ak: bool, req: u8, data: u8, rsp: u8) -> Ctl {
        let mut c = Ctl::new(CtlKind::Llcrd { ack });
        c.ak = ak;
        c.req_crd = req;
        c.data_crd = data;
        c.rsp_crd = rsp;
        c
    }
    /// A control flit is retryable (enters the Link Layer Retry Buffer) unless it is a RETRY flit (Table 4-9).
    pub fn retryable(&self) -> bool {
        !matches!(self.kind, CtlKind::RetryIdle | CtlKind::RetryReq { .. } | CtlKind::RetryAck { .. } | CtlKind::RetryFrame)
    }
    pub fn is_retry(&self) -> bool {
        !self.retryable()
    }
    /// The 64 flit bytes (without CRC).
    pub fn pack(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0] = 1 | (self.ctl_fmt & 7) << 5;
        let (llctrl, sub, payload): (u8, u8, u128) = match self.kind {
            CtlKind::Llcrd { ack } => {
                b[0] |= (self.ak as u8) << 2;
                b[2] = (self.rsp_crd & 15) << 4;
                b[3] = (self.req_crd & 15) | (self.data_crd & 15) << 4;
                (0, 1, ((ack & 7) | (ack & 0xF0)) as u128)
            }
            CtlKind::RetryIdle => (1, 0, 0),
            CtlKind::RetryReq { eseq, num_retry, num_phy_reinit } => (1, 1, eseq as u128 | (num_retry as u128 & 31) << 16 | (num_phy_reinit as u128 & 31) << 21),
            CtlKind::RetryAck { empty, viral, num_retry, wr_ptr, eseq, num_free_buf } => {
                (1, 2, empty as u128 | (viral as u128) << 1 | (num_retry as u128 & 31) << 3 | (wr_ptr as u128) << 8 | (eseq as u128) << 16 | (num_free_buf as u128) << 24)
            }
            CtlKind::RetryFrame => (1, 3, 0),
            CtlKind::InitParam { version, llr_wrap } => (12, 8, (version & 15) as u128 | (llr_wrap as u128) << 24),
            CtlKind::Ide(s, pl) => {
                b[3] = pl[0];
                b[5..8].copy_from_slice(&pl[1..4]);
                b[8..16].copy_from_slice(&pl[4..12]);
                (2, s, 0)
            }
            CtlKind::Unknown { llctrl, sub } => (llctrl, sub, 0),
        };
        b[4] = (llctrl & 15) | (sub & 15) << 4;
        if llctrl != 2 {
            for i in 0..8 {
                b[8 + i] = (payload >> (8 * i)) as u8;
            }
        }
        b
    }
    pub fn unpack(b: &[u8]) -> Ctl {
        let ctl_fmt = b[0] >> 5;
        let ak = b[0] & 4 != 0;
        let llctrl = b[4] & 15;
        let sub = b[4] >> 4;
        let mut p: u64 = 0;
        for i in 0..8 {
            p |= (b[8 + i] as u64) << (8 * i);
        }
        let mut c = Ctl { kind: CtlKind::Unknown { llctrl, sub }, req_crd: 0, data_crd: 0, rsp_crd: 0, ak, ctl_fmt, static_bad: false };
        // static bits: byte 0 bits [4:1] (RSVD / RV), byte 1, bytes 5-7
        let mut bad = b[0] & 0x1A != 0 || b[1] != 0 || (llctrl != 2 && (b[5] != 0 || b[6] != 0 || b[7] != 0));
        match (llctrl, sub) {
            (0, 1) => {
                c.kind = CtlKind::Llcrd { ack: (p & 0xF7) as u8 };
                c.rsp_crd = b[2] >> 4;
                c.req_crd = b[3] & 15;
                c.data_crd = b[3] >> 4;
                bad |= b[2] & 15 != 0 || p & !0xF7 != 0;
            }
            (1, 0) => c.kind = CtlKind::RetryIdle,
            (1, 1) => {
                c.kind = CtlKind::RetryReq { eseq: p as u8, num_retry: ((p >> 16) & 31) as u8, num_phy_reinit: ((p >> 21) & 31) as u8 };
                bad |= p & 0xFF00 != 0 || p >> 26 != 0;
            }
            (1, 2) => {
                c.kind = CtlKind::RetryAck { empty: p & 1 != 0, viral: p & 2 != 0, num_retry: ((p >> 3) & 31) as u8, wr_ptr: (p >> 8) as u8, eseq: (p >> 16) as u8, num_free_buf: (p >> 24) as u8 };
                bad |= p & 4 != 0 || p >> 32 != 0;
            }
            (1, 3) => c.kind = CtlKind::RetryFrame,
            (12, 8) => {
                c.kind = CtlKind::InitParam { version: (p & 15) as u8, llr_wrap: (p >> 24) as u8 };
                bad |= (p >> 4) & 0xF_FFFF != 0 || p >> 32 != 0;
            }
            (2, s) => {
                let mut pl = [0u8; 12];
                pl[0] = b[3];
                pl[1..4].copy_from_slice(&b[5..8]);
                pl[4..12].copy_from_slice(&b[8..16]);
                c.kind = CtlKind::Ide(s, pl);
            }
            _ => {}
        }
        if llctrl != 0 {
            bad |= b[2] != 0 || (llctrl != 2 && b[3] != 0);
        }
        c.static_bad = bad || (ctl_fmt != 0 && llctrl != 2);
        c
    }
}

/// One flit as a 66-byte image (64 B and CRC).
pub fn with_crc(b: &[u8; 64]) -> [u8; 66] {
    let mut f = [0u8; 66];
    f[..64].copy_from_slice(b);
    let c = crc16(b);
    f[64] = c as u8;
    f[65] = (c >> 8) as u8;
    f
}

pub fn crc_ok(f: &[u8; 66]) -> bool {
    crc16(&f[..64]) == (f[64] as u16 | (f[65] as u16) << 8)
}

/// Number of payload bits in a header slot / generic slot.
pub const H_BITS: u32 = 96;
pub const G_BITS: u32 = 128;

impl Flit {
    /// Encode to the 66-byte image with CRC.
    pub fn encode(&self, dir: Dir) -> [u8; 66] {
        let mut b = [0u8; 64];
        match self {
            Flit::Control(c) => b = c.pack(),
            Flit::AllData(d) => {
                for i in 0..4 {
                    b[16 * i..16 * i + 16].copy_from_slice(&d[i]);
                }
            }
            Flit::Protocol { hdr, slots } => {
                let mut h = *hdr;
                for i in 0..4 {
                    h.slot[i] = match &slots[i] {
                        Slot::Msgs(f, _) => *f,
                        Slot::Data(_) => 0,
                        Slot::Mac(_) => 6,
                    };
                }
                b[..4].copy_from_slice(&h.pack());
                for (i, s) in slots.iter().enumerate() {
                    let start = 16 * i;
                    match s {
                        Slot::Msgs(f, ms) => {
                            let fmt = crate::slots::fmt68(dir == Dir::Dn, i == 0, *f).expect("slot format");
                            let mut sl = [0u8; 16];
                            crate::slots::pack(fmt, Pack::F68, ms, &mut sl);
                            for (j, x) in sl.iter().enumerate() {
                                if i != 0 || j >= 4 {
                                    b[start + j] |= x;
                                }
                            }
                        }
                        Slot::Data(d) => b[start..start + 16].copy_from_slice(d),
                        Slot::Mac(m) => b[start + 4..start + 16].copy_from_slice(m),
                    }
                }
            }
        }
        with_crc(&b)
    }

    /// Decode a 66-byte image (CRC already checked by the caller). `all_data`: the flit is an all-data flit by the rollover count.
    pub fn decode(f: &[u8; 66], dir: Dir, all_data: bool) -> Flit {
        if all_data {
            let mut d = [[0u8; 16]; 4];
            for i in 0..4 {
                d[i].copy_from_slice(&f[16 * i..16 * i + 16]);
            }
            return Flit::AllData(d);
        }
        if f[0] & 1 != 0 {
            return Flit::Control(Ctl::unpack(&f[..64]));
        }
        let hdr = Hdr::unpack(&f[..4]);
        let mut slots: Vec<Slot> = vec![];
        let mut buf = [0u8; 64];
        buf.copy_from_slice(&f[..64]);
        for i in 0..4 {
            let start = 16 * i;
            let fm = hdr.slot[i];
            let s = if i == 0 {
                if fm == 6 {
                    let mut m = [0u8; 12];
                    m.copy_from_slice(&buf[4..16]);
                    Slot::Mac(m)
                } else {
                    Self::dec_msgs(&mut buf[start..start + 16], 32, dir, fm, true)
                }
            } else if fm == 0 {
                let mut d = [0u8; 16];
                d.copy_from_slice(&buf[start..start + 16]);
                Slot::Data(d)
            } else {
                Self::dec_msgs(&mut buf[start..start + 16], 0, dir, fm, false)
            };
            slots.push(s);
        }
        Flit::Protocol { hdr, slots: slots.try_into().expect("4 slots") }
    }

    fn dec_msgs(b: &mut [u8], _base: usize, dir: Dir, f: u8, header: bool) -> Slot {
        let Some(fmt) = crate::slots::fmt68(dir == Dir::Dn, header, f) else { return Slot::Msgs(f, vec![]) };
        let mut sl = [0u8; 16];
        sl.copy_from_slice(&b[..16]);
        if header {
            sl[..4].fill(0);
        }
        Slot::Msgs(f, crate::slots::unpack(fmt, Pack::F68, &sl))
    }
}

/// Credit-return encoding of Table 4-4: number of credits and the protocol bit.
pub fn crd_decode(c: u8) -> (bool, u32) {
    let n = match c & 7 {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        5 => 16,
        6 => 32,
        _ => 64,
    };
    (c & 8 != 0, n)
}

/// Encode a credit count (one of 0, 1, 2, 4, 8, 16, 32, 64) for a protocol (`mem`: bit 3).
pub fn crd_encode(mem: bool, n: u32) -> Option<u8> {
    let e = match n {
        0 => 0,
        1 => 1,
        2 => 2,
        4 => 3,
        8 => 4,
        16 => 5,
        32 => 6,
        64 => 7,
        _ => return None,
    };
    Some(e | (mem as u8) << 3)
}

/// The Protocol ID (16 bits) of a frame: the same 8-bit encoding twice.
pub fn frame(pid: u16, flit: &[u8; 66]) -> [u8; 68] {
    let mut f = [0u8; 68];
    f[0] = pid as u8;
    f[1] = (pid >> 8) as u8;
    f[2..].copy_from_slice(flit);
    f
}

/// Words (32-bit little endian) of a 68-byte frame, as the Flex Bus link interface carries it.
pub fn words(f: &[u8; 68]) -> [u32; 17] {
    let mut w = [0u32; 17];
    for i in 0..17 {
        w[i] = u32::from_le_bytes([f[4 * i], f[4 * i + 1], f[4 * i + 2], f[4 * i + 3]]);
    }
    w
}

pub fn from_words(w: &[u32]) -> [u8; 68] {
    let mut f = [0u8; 68];
    for i in 0..17 {
        f[4 * i..4 * i + 4].copy_from_slice(&w[i].to_le_bytes());
    }
    f
}
