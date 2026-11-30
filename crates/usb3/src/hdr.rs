// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Header packets (TP, DPH, ITP, LMP: USB 3.2 8.2..8.7), the Link Control Word (7.2.1.1.3, 8.3.1.4) and link commands (7.2.2, Table 7-4). Gen 1x1 field
//! widths (3-bit header sequence number, LCRD_A..D).

use crate::code::{crc5, crc16};

/// Type field (Table 8-1).
pub const TYPE_LMP: u32 = 0;
pub const TYPE_TP: u32 = 0b00100;
pub const TYPE_DP: u32 = 0b01000;
pub const TYPE_ITP: u32 = 0b01100;

/// TP sub-types (Table 8-12).
pub const SUB_ACK: u8 = 1;
pub const SUB_NRDY: u8 = 2;
pub const SUB_ERDY: u8 = 3;
pub const SUB_STATUS: u8 = 4;
pub const SUB_STALL: u8 = 5;
pub const SUB_DEVNOTIF: u8 = 6;
pub const SUB_PING: u8 = 7;
pub const SUB_PINGRESP: u8 = 8;

/// LMP sub-types (Table 8-3).
pub const LMP_SET_LINK_FUNCTION: u8 = 1;
pub const LMP_U2_TIMEOUT: u8 = 2;
pub const LMP_VENDOR: u8 = 3;
pub const LMP_PORT_CAP: u8 = 4;
pub const LMP_PORT_CFG: u8 = 5;
pub const LMP_PORT_CFG_RESP: u8 = 6;
pub const LMP_PTM: u8 = 7;

/// Link control word fields (Table 8-2, Gen 1x1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lcw {
    pub seq: u8,
    pub hub: u8,
    pub dl: bool,
    pub df: bool,
}

impl Lcw {
    /// The 11 information bits (CRC-5 field excluded).
    pub fn info(&self) -> u16 {
        (self.seq as u16 & 7) | ((self.hub as u16 & 7) << 6) | ((self.dl as u16) << 9) | ((self.df as u16) << 10)
    }
    /// The 16-bit word with a correct CRC-5.
    pub fn word(&self) -> u16 {
        self.info() | (crc5(self.info()) << 11)
    }
    /// SuperSpeedPlus (Gen 2) information bits: 4-bit header sequence number (bit 3 used), reserved bits 5:4.
    pub fn info_ssp(&self) -> u16 {
        (self.seq as u16 & 15) | ((self.hub as u16 & 7) << 6) | ((self.dl as u16) << 9) | ((self.df as u16) << 10)
    }
    pub fn word_ssp(&self) -> u16 {
        self.info_ssp() | (crc5(self.info_ssp()) << 11)
    }
    pub fn parse_ssp(w: u16) -> (Lcw, bool, bool) {
        let l = Lcw { seq: (w & 15) as u8, hub: ((w >> 6) & 7) as u8, dl: (w >> 9) & 1 == 1, df: (w >> 10) & 1 == 1 };
        (l, (w >> 11) == crc5(w & 0x7ff), (w >> 4) & 3 == 0)
    }
    /// Parse a word: the decoded fields, whether the CRC-5 is good, and whether reserved bits 5:3 are zero.
    pub fn parse(w: u16) -> (Lcw, bool, bool) {
        let l = Lcw { seq: (w & 7) as u8, hub: ((w >> 6) & 7) as u8, dl: (w >> 9) & 1 == 1, df: (w >> 10) & 1 == 1 };
        (l, (w >> 11) == crc5(w & 0x7ff), (w >> 3) & 7 == 0)
    }
}

/// A transaction packet (Tables 8-12..8-24).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tp {
    pub sub: u8,
    pub addr: u8,
    pub route: u32,
    pub rty: bool,
    pub dir_in: bool,
    pub ep: u8,
    pub he: bool,
    pub nump: u8,
    pub seq: u8,
    pub pp: bool,
    pub sid: u16,
    pub tpf: bool,
    /// Notification type (DEV_NOTIFICATION only).
    pub ntype: u8,
    /// Transfer type (SuperSpeedPlus, ACK only; zero in SuperSpeed): 100 control, 101 isochronous, 110 bulk, 111 interrupt (Table 8-13).
    pub tt: u8,
    /// Device notification payload, DW1[19:8]: the interface number of FUNCTION_WAKE (bits 7:0), the BELT of a latency tolerance message (12 bits) (Tables 8-19, 8-20).
    pub dnp: u16,
}

/// Device notification types (Table 8-18).
pub const NOTIF_FUNCTION_WAKE: u8 = 1;
pub const NOTIF_LTM: u8 = 2;
pub const NOTIF_BUS_INTERVAL_ADJUSTMENT: u8 = 3;
pub const NOTIF_HOST_ROLE_REQUEST: u8 = 4;
pub const NOTIF_SUBLINK_SPEED: u8 = 5;

/// A data packet header (Table 8-25).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dph {
    pub addr: u8,
    pub route: u32,
    pub seq: u8,
    pub eob: bool,
    pub dir_in: bool,
    pub ep: u8,
    pub setup: bool,
    pub len: u16,
    pub pp: bool,
    pub sid: u16,
    /// Transfer type (SuperSpeedPlus only; zero in SuperSpeed), as `Tp::tt`.
    pub tt: u8,
}

/// Stream IDs (8.12.1.4.1): NoStream, Prime, the last valid stream number.
pub const SID_NOSTREAM: u16 = 0xffff;
pub const SID_PRIME: u16 = 0xfffe;
pub const SID_MAX: u16 = 0xfffd;

/// Transfer type encodings (SuperSpeedPlus, Tables 8-13, 8-25).
pub const TT_CONTROL: u8 = 4;
pub const TT_ISO: u8 = 5;
pub const TT_BULK: u8 = 6;
pub const TT_INT: u8 = 7;

/// A link management packet: sub-type and the three payload words in raw form (`w0` holds bits 31:9 of DWORD 0 shifted down).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lmp {
    pub sub: u8,
    pub w0: u32,
    pub dw1: u32,
    pub dw2: u32,
}

impl Lmp {
    /// Port Capability LMP (Table 8-7): Gen 1 speed bit, 4 header buffers, direction bits (bit 0 can be downstream, bit 1 can be upstream), tiebreaker.
    pub fn port_cap(dir: u8, tiebreak: u8) -> Lmp {
        Lmp { sub: LMP_PORT_CAP, w0: 1, dw1: 4 | ((dir as u32 & 3) << 16) | ((tiebreak as u32 & 15) << 20), dw2: 0 }
    }
    /// Port Capability LMP of a port that is not operating at Gen 1x1: link speed and number of header buffers are reserved (zero) (Table 8-7).
    pub fn port_cap_ssp(dir: u8, tiebreak: u8) -> Lmp {
        Lmp { sub: LMP_PORT_CAP, w0: 0, dw1: ((dir as u32 & 3) << 16) | ((tiebreak as u32 & 15) << 20), dw2: 0 }
    }
    pub fn port_cap_gen(dir: u8, tiebreak: u8, gen2: bool) -> Lmp {
        if gen2 { Lmp::port_cap_ssp(dir, tiebreak) } else { Lmp::port_cap(dir, tiebreak) }
    }
    pub fn port_cfg() -> Lmp {
        Lmp { sub: LMP_PORT_CFG, w0: 1, dw1: 0, dw2: 0 }
    }
    /// Port Configuration LMP: the link speed field is reserved (zero) when not operating at Gen 1x1 (Table 8-9).
    pub fn port_cfg_gen(gen2: bool) -> Lmp {
        Lmp { sub: LMP_PORT_CFG, w0: if gen2 { 0 } else { 1 }, dw1: 0, dw2: 0 }
    }
    pub fn port_cfg_resp(accepted: bool) -> Lmp {
        Lmp { sub: LMP_PORT_CFG_RESP, w0: accepted as u32, dw1: 0, dw2: 0 }
    }
    pub fn u2_timeout(v: u8) -> Lmp {
        Lmp { sub: LMP_U2_TIMEOUT, w0: v as u32, dw1: 0, dw2: 0 }
    }
    /// Direction bits of a Port Capability LMP.
    pub fn dir(&self) -> u8 {
        ((self.dw1 >> 16) & 3) as u8
    }
    pub fn tiebreak(&self) -> u8 {
        ((self.dw1 >> 20) & 15) as u8
    }
}

/// Any header packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pkt {
    Lmp(Lmp),
    Tp(Tp),
    Dp(Dph),
    /// Isochronous timestamp (27 bits) and correction.
    Itp { ts: u32, corr: u16 },
}

/// Why a 12-byte header could not be decoded (the type or sub-type is a reserved value, 8.3.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadHdr {
    Type,
    Sub,
}

impl Pkt {
    pub fn to_dw(&self) -> [u32; 3] {
        match self {
            Pkt::Lmp(l) => [TYPE_LMP | ((l.sub as u32 & 15) << 5) | (l.w0 << 9), l.dw1, l.dw2],
            Pkt::Tp(t) => {
                let dw0 = TYPE_TP | ((t.route & 0xf_ffff) << 5) | ((t.addr as u32 & 0x7f) << 25);
                let mut dw1 = (t.sub as u32 & 15) | ((t.tpf as u32) << 31);
                match t.sub {
                    SUB_ACK => {
                        dw1 |= ((t.rty as u32) << 6) | ((t.dir_in as u32) << 7) | ((t.ep as u32 & 15) << 8) | ((t.tt as u32 & 7) << 12) | ((t.he as u32) << 15) | ((t.nump as u32 & 31) << 16) | ((t.seq as u32 & 31) << 21);
                    }
                    SUB_NRDY => dw1 |= ((t.dir_in as u32) << 7) | ((t.ep as u32 & 15) << 8),
                    SUB_ERDY => dw1 |= ((t.dir_in as u32) << 7) | ((t.ep as u32 & 15) << 8) | ((t.nump as u32 & 31) << 16),
                    SUB_STATUS | SUB_STALL | SUB_PING => dw1 |= ((t.dir_in as u32) << 7) | ((t.ep as u32 & 15) << 8),
                    SUB_PINGRESP => dw1 |= ((t.dir_in as u32) << 7) | ((t.ep as u32 & 15) << 8),
                    SUB_DEVNOTIF => dw1 |= ((t.ntype as u32 & 15) << 4) | ((t.dnp as u32 & 0xfff) << 8),
                    _ => {}
                }
                let dw2 = match t.sub {
                    SUB_ACK => t.sid as u32 | ((t.pp as u32) << 27),
                    SUB_NRDY | SUB_ERDY => t.sid as u32,
                    _ => 0,
                };
                [dw0, dw1, dw2]
            }
            Pkt::Dp(d) => {
                let dw0 = TYPE_DP | ((d.route & 0xf_ffff) << 5) | ((d.addr as u32 & 0x7f) << 25);
                let dw1 = (d.seq as u32 & 31) | ((d.eob as u32) << 6) | ((d.dir_in as u32) << 7) | ((d.ep as u32 & 15) << 8) | ((d.tt as u32 & 7) << 12) | ((d.setup as u32) << 15) | ((d.len as u32) << 16);
                let dw2 = d.sid as u32 | ((d.pp as u32) << 27);
                [dw0, dw1, dw2]
            }
            Pkt::Itp { ts, corr } => [TYPE_ITP | ((ts & 0x7ff_ffff) << 5), (*corr as u32 & 0x3fff) << 7, 0],
        }
    }

    pub fn from_dw(dw: [u32; 3]) -> Result<Pkt, BadHdr> {
        let ty = dw[0] & 31;
        let route = (dw[0] >> 5) & 0xf_ffff;
        let addr = (dw[0] >> 25) as u8;
        match ty {
            TYPE_LMP => {
                let sub = ((dw[0] >> 5) & 15) as u8;
                if sub == 0 || sub > 7 {
                    return Err(BadHdr::Sub);
                }
                Ok(Pkt::Lmp(Lmp { sub, w0: dw[0] >> 9, dw1: dw[1], dw2: dw[2] }))
            }
            TYPE_TP => {
                let sub = (dw[1] & 15) as u8;
                if sub == 0 || sub > SUB_PINGRESP {
                    return Err(BadHdr::Sub);
                }
                let mut t = Tp { sub, addr, route, tpf: dw[1] >> 31 == 1, ..Default::default() };
                match sub {
                    SUB_ACK => {
                        t.rty = (dw[1] >> 6) & 1 == 1;
                        t.dir_in = (dw[1] >> 7) & 1 == 1;
                        t.ep = ((dw[1] >> 8) & 15) as u8;
                        t.tt = ((dw[1] >> 12) & 7) as u8;
                        t.he = (dw[1] >> 15) & 1 == 1;
                        t.nump = ((dw[1] >> 16) & 31) as u8;
                        t.seq = ((dw[1] >> 21) & 31) as u8;
                        t.pp = (dw[2] >> 27) & 1 == 1;
                        t.sid = (dw[2] & 0xffff) as u16;
                    }
                    SUB_NRDY | SUB_ERDY => {
                        t.dir_in = (dw[1] >> 7) & 1 == 1;
                        t.ep = ((dw[1] >> 8) & 15) as u8;
                        t.nump = if sub == SUB_ERDY { ((dw[1] >> 16) & 31) as u8 } else { 0 };
                        t.sid = (dw[2] & 0xffff) as u16;
                    }
                    SUB_STATUS | SUB_STALL | SUB_PING | SUB_PINGRESP => {
                        t.dir_in = (dw[1] >> 7) & 1 == 1;
                        t.ep = ((dw[1] >> 8) & 15) as u8;
                    }
                    _ => {
                        t.ntype = ((dw[1] >> 4) & 15) as u8;
                        t.dnp = ((dw[1] >> 8) & 0xfff) as u16;
                    }
                }
                Ok(Pkt::Tp(t))
            }
            TYPE_DP => Ok(Pkt::Dp(Dph {
                addr,
                route,
                seq: (dw[1] & 31) as u8,
                eob: (dw[1] >> 6) & 1 == 1,
                dir_in: (dw[1] >> 7) & 1 == 1,
                ep: ((dw[1] >> 8) & 15) as u8,
                tt: ((dw[1] >> 12) & 7) as u8,
                setup: (dw[1] >> 15) & 1 == 1,
                len: (dw[1] >> 16) as u16,
                pp: (dw[2] >> 27) & 1 == 1,
                sid: (dw[2] & 0xffff) as u16,
            })),
            TYPE_ITP => Ok(Pkt::Itp { ts: (dw[0] >> 5) & 0x7ff_ffff, corr: ((dw[1] >> 7) & 0x3fff) as u16 }),
            _ => Err(BadHdr::Type),
        }
    }

    /// Reserved fields are not all zero: re-encoding the decoded packet does not reproduce the received words (8.3.1.1).
    pub fn reserved_set(dw: [u32; 3]) -> bool {
        match Pkt::from_dw(dw) {
            Ok(p) => p.to_dw() != dw,
            Err(_) => false,
        }
    }
}

/// The 16 wire bytes of a header packet: the 12 header bytes, CRC-16, link control word, each little-endian (7.1, Figure 7-3).
pub fn hp_bytes(dw: [u32; 3], lcw: Lcw) -> [u8; 16] {
    let mut b = [0u8; 16];
    for i in 0..3 {
        b[4 * i..4 * i + 4].copy_from_slice(&dw[i].to_le_bytes());
    }
    let c = crc16(&b[..12]);
    b[12..14].copy_from_slice(&c.to_le_bytes());
    b[14..16].copy_from_slice(&lcw.word().to_le_bytes());
    b
}

/// The 16 wire bytes of a SuperSpeedPlus header packet (4-bit sequence number in the link control word).
pub fn hp_bytes_ssp(dw: [u32; 3], lcw: Lcw) -> [u8; 16] {
    let mut b = [0u8; 16];
    for i in 0..3 {
        b[4 * i..4 * i + 4].copy_from_slice(&dw[i].to_le_bytes());
    }
    let c = crc16(&b[..12]);
    b[12..14].copy_from_slice(&c.to_le_bytes());
    b[14..16].copy_from_slice(&lcw.word_ssp().to_le_bytes());
    b
}

/// A header packet taken apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HpParse {
    pub dw: [u32; 3],
    pub crc16_ok: bool,
    pub lcw: Lcw,
    pub crc5_ok: bool,
    pub lcw_rsvd_ok: bool,
}

pub fn parse_hp(b: &[u8; 16]) -> HpParse {
    let dw = [u32::from_le_bytes(b[0..4].try_into().unwrap()), u32::from_le_bytes(b[4..8].try_into().unwrap()), u32::from_le_bytes(b[8..12].try_into().unwrap())];
    let c = u16::from_le_bytes([b[12], b[13]]);
    let (lcw, crc5_ok, lcw_rsvd_ok) = Lcw::parse(u16::from_le_bytes([b[14], b[15]]));
    HpParse { dw, crc16_ok: c == crc16(&b[..12]), lcw, crc5_ok, lcw_rsvd_ok }
}

pub fn parse_hp_ssp(b: &[u8; 16]) -> HpParse {
    let mut p = parse_hp(b);
    let (lcw, crc5_ok, rsvd) = Lcw::parse_ssp(u16::from_le_bytes([b[14], b[15]]));
    p.lcw = lcw;
    p.crc5_ok = crc5_ok;
    p.lcw_rsvd_ok = rsvd;
    p
}

/// Link commands (Table 7-4): `Lcrd(x)` with x = 0..3 for A..D (LCRD_x in SuperSpeed, LCRD1_x = Type 1 in SuperSpeedPlus), `Lcrd2(x)` LCRD2_x (Type 2, SuperSpeedPlus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lc {
    Good(u8),
    Lcrd(u8),
    Lcrd2(u8),
    Lrty,
    Lbad,
    GoU1,
    GoU2,
    GoU3,
    Lau,
    Lxu,
    Lpma,
    Lup,
    Ldn,
}

impl Lc {
    /// The 11 information bits: class b10:9, type b8:7, b6:4 reserved, sub-type b3:0.
    pub fn info(&self) -> u16 {
        self.info_x(false)
    }
    /// The information bits; `x22`: Gen 2x2, where LCRD1_x / LCRD2_x have seven letters: b3 the series, b2:0 the letter A..G (Table 7-5).
    pub fn info_x(&self, x22: bool) -> u16 {
        match *self {
            Lc::Good(n) => n as u16 & 15,
            Lc::Lcrd(x) if x22 => (1 << 7) | (x as u16 & 7),
            Lc::Lcrd2(x) if x22 => (1 << 7) | 8 | (x as u16 & 7),
            Lc::Lcrd(x) => (1 << 7) | (x as u16 & 3),
            Lc::Lcrd2(x) => (1 << 7) | 4 | (x as u16 & 3),
            Lc::Lrty => 2 << 7,
            Lc::Lbad => 3 << 7,
            Lc::GoU1 => (1 << 9) | 1,
            Lc::GoU2 => (1 << 9) | 2,
            Lc::GoU3 => (1 << 9) | 3,
            Lc::Lau => (1 << 9) | (1 << 7),
            Lc::Lxu => (1 << 9) | (2 << 7),
            Lc::Lpma => (1 << 9) | (3 << 7),
            Lc::Lup => 2 << 9,
            Lc::Ldn => (2 << 9) | (3 << 7),
        }
    }
    pub fn word(&self) -> u16 {
        self.word_x(false)
    }
    pub fn word_x(&self, x22: bool) -> u16 {
        self.info_x(x22) | (crc5(self.info_x(x22)) << 11)
    }
    /// Decode an 11-bit information field (Gen 1x1); `None` = reserved / invalid (b3 of LGOOD and LCRD reserved, b6:4 zero).
    pub fn from_info(i: u16) -> Option<Lc> {
        Lc::from_info_gen(i, false)
    }
    /// Decode an 11-bit information field; `ssp`: SuperSpeedPlus (4-bit LGOOD_n, LCRD1_x / LCRD2_x).
    pub fn from_info_gen(i: u16, ssp: bool) -> Option<Lc> {
        Lc::from_info_x(i, ssp, false)
    }
    /// As `from_info_gen`; `x22`: Gen 2x2 (LCRD1_x: b3 = 0, LCRD2_x: b3 = 1, letter b2:0 = 0..6).
    pub fn from_info_x(i: u16, ssp: bool, x22: bool) -> Option<Lc> {
        if (i >> 4) & 7 != 0 {
            return None;
        }
        let (class, ty, sub) = (i >> 9, (i >> 7) & 3, i & 15);
        match (class, ty) {
            (0, 0) if sub < 8 || ssp => Some(Lc::Good(sub as u8)),
            (0, 1) if x22 && ssp => match sub {
                0..=6 => Some(Lc::Lcrd(sub as u8)),
                8..=14 => Some(Lc::Lcrd2((sub & 7) as u8)),
                _ => None,
            },
            (0, 1) if sub < 4 => Some(Lc::Lcrd(sub as u8)),
            (0, 1) if ssp && (4..8).contains(&sub) => Some(Lc::Lcrd2((sub & 3) as u8)),
            (0, 2) if sub == 0 => Some(Lc::Lrty),
            (0, 3) if sub == 0 => Some(Lc::Lbad),
            (1, 0) => match sub {
                1 => Some(Lc::GoU1),
                2 => Some(Lc::GoU2),
                3 => Some(Lc::GoU3),
                _ => None,
            },
            (1, 1) if sub == 0 => Some(Lc::Lau),
            (1, 2) if sub == 0 => Some(Lc::Lxu),
            (1, 3) if sub == 0 => Some(Lc::Lpma),
            (2, 0) if sub == 0 => Some(Lc::Lup),
            (2, 3) if sub == 0 => Some(Lc::Ldn),
            _ => None,
        }
    }
    /// Decode a word: `Ok` = valid command with a good CRC-5; `Err(true)` = good CRC-5 but reserved content, `Err(false)` = bad CRC-5.
    pub fn from_word(w: u16) -> Result<Lc, bool> {
        Lc::from_word_gen(w, false)
    }
    pub fn from_word_gen(w: u16, ssp: bool) -> Result<Lc, bool> {
        Lc::from_word_x(w, ssp, false)
    }
    pub fn from_word_x(w: u16, ssp: bool, x22: bool) -> Result<Lc, bool> {
        if (w >> 11) != crc5(w & 0x7ff) {
            return Err(false);
        }
        Lc::from_info_x(w & 0x7ff, ssp, x22).ok_or(true)
    }
}
