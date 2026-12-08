// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DL flits (DL 2.0 sections 3 .. 5): 64-byte TL control and data flits, DL idle flits (64 bytes, or 16 bytes when short idles are enabled) and DL replay flits,
//! with the DL content fields in the last 8 bytes (bytes 63:56; bytes 15:8 of a short idle).
//!
//! Field layout of the 64-bit DL content (bit 0 = LSB of the first of the 8 bytes): CRC 63:28, ACK count 27:23, Recal Info 22:21 (DL 3.1 only), NACK 20 (replay flits),
//! Data stalled 19, Short flit next 18, TL template 17:12 and Bad data flit 11:4 (control flits), Link errors 15:8 (replay), Power management message 11:8 (idle,
//! DL 3.1), Stalled data run length / Previous command run length 7:4 (idle / replay), Data run length 3:0 (0 .. 8 control flit, x'A' replay, x'F' idle).
//! A replay flit extends the same layout downwards: bytes 55:52 hold the starting and acknowledge sequence numbers, bytes 51:44 the DL link information.

use crate::crc::crc36;
use periph::Ps;

pub const FLIT: usize = 64;
pub const SHORT: usize = 16;
/// One 64/66 block of a x8 link: 66 UI at 25.78125 Gbps = 2560 ps exactly (defined here: the beat slot of the model).
pub const SLOT_PS: Ps = 2560;
/// A 16-byte short idle flit is a quarter of a slot (defined here).
pub const SHORT_PS: Ps = 640;

/// The data link layer category a link runs (DL 2.0 covers DL 3.0, 3.1 and 4.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cat {
    Dl30,
    Dl31,
    Dl40,
}

impl Cat {
    /// Width of the sequence numbers of the replay flit: 16 bits for DL 3.0 / 4.0 (Table 5-4), 12 bits for DL 3.1 (Table 5-5).
    pub fn seq_bits(self) -> u32 {
        if self == Cat::Dl31 { 12 } else { 16 }
    }
    pub fn seq_mask(self) -> u64 {
        (1u64 << self.seq_bits()) - 1
    }
    pub fn name(self) -> &'static str {
        match self {
            Cat::Dl30 => "DL 3.0",
            Cat::Dl31 => "DL 3.1",
            Cat::Dl40 => "DL 4.0",
        }
    }
}

/// A flit as it crosses the link: 64 bytes, or 16 bytes for a short idle flit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Flit {
    pub b: [u8; 64],
    pub len: u8,
}

/// What the data run length field says the flit is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// TL control flit announcing that many data flits (0 .. 8)
    Ctl(u8),
    Replay,
    Idle,
    /// x'9', x'B' .. x'E' (reserved, 5.3) or x'9' .. x'F' misused
    Reserved(u8),
}

pub fn kind_of(dlc: u64) -> Kind {
    match (dlc & 0xF) as u8 {
        n @ 0..=8 => Kind::Ctl(n),
        0xA => Kind::Replay,
        0xF => Kind::Idle,
        n => Kind::Reserved(n),
    }
}

/// The decoded DL content fields (all of them; which ones are meaningful depends on the kind and the category).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dlc {
    pub ack: u8,
    pub recal: u8,
    pub nack: bool,
    pub stalled: bool,
    pub sfn: bool,
    pub tmpl: u8,
    pub bad: u8,
    pub pm: u8,
    /// stalled data run length (idle) / previous command run length (replay)
    pub srl: u8,
    pub rl: u8,
    pub errs: u8,
}

impl Dlc {
    /// Pack the fields that exist for the kind given by `self.rl` (the CRC field stays zero).
    pub fn pack(&self, cat: Cat) -> u64 {
        let mut v = (self.ack as u64 & 0x1F) << 23 | (self.stalled as u64) << 19 | (self.sfn as u64) << 18 | (self.rl as u64 & 0xF);
        if cat == Cat::Dl31 {
            v |= (self.recal as u64 & 3) << 21;
        }
        match kind_of(v) {
            Kind::Ctl(_) => v |= (self.tmpl as u64 & 0x3F) << 12 | (self.bad as u64) << 4,
            Kind::Idle => {
                v |= (self.srl as u64 & 0xF) << 4;
                if cat == Cat::Dl31 {
                    v |= (self.pm as u64 & 0xF) << 8;
                }
            }
            Kind::Replay => v |= (self.nack as u64) << 20 | (self.errs as u64) << 8 | (self.srl as u64 & 0xF) << 4,
            Kind::Reserved(_) => {}
        }
        v
    }

    pub fn unpack(v: u64, cat: Cat) -> Dlc {
        Dlc {
            ack: (v >> 23 & 0x1F) as u8,
            recal: if cat == Cat::Dl31 { (v >> 21 & 3) as u8 } else { 0 },
            nack: v >> 20 & 1 == 1,
            stalled: v >> 19 & 1 == 1,
            sfn: v >> 18 & 1 == 1,
            tmpl: (v >> 12 & 0x3F) as u8,
            bad: (v >> 4 & 0xFF) as u8,
            pm: if cat == Cat::Dl31 { (v >> 8 & 0xF) as u8 } else { 0 },
            srl: (v >> 4 & 0xF) as u8,
            rl: (v & 0xF) as u8,
            errs: (v >> 8 & 0xFF) as u8,
        }
    }
}

impl Flit {
    pub fn zero(len: usize) -> Flit {
        Flit { b: [0; 64], len: len as u8 }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }

    /// The 8 bytes of DL content (the last 8 bytes of the flit) as a little-endian number.
    pub fn dlc(&self) -> u64 {
        let n = self.len as usize;
        u64::from_le_bytes(self.b[n - 8..n].try_into().unwrap())
    }

    pub fn set_dlc(&mut self, v: u64) {
        let n = self.len as usize;
        self.b[n - 8..n].copy_from_slice(&v.to_le_bytes());
    }

    pub fn kind(&self) -> Kind {
        kind_of(self.dlc())
    }

    pub fn fields(&self, cat: Cat) -> Dlc {
        Dlc::unpack(self.dlc(), cat)
    }

    /// Insert the CRC (CRC(35:0) at DL content bits 63:28): it covers the data flits `prior` since the last control flit (control flits only) and this flit.
    pub fn seal(&mut self, prior: &[Flit]) {
        self.set_dlc(self.dlc() & ((1 << 28) - 1));
        let c = self.compute(prior);
        self.set_dlc(self.dlc() | c << 28);
    }

    fn compute(&self, prior: &[Flit]) -> u64 {
        let mut ch: Vec<&[u8]> = prior.iter().map(|f| f.bytes()).collect();
        ch.push(self.bytes());
        crc36(&ch)
    }

    /// True when the register ends at zero over `prior` and this flit (Figure 4-1).
    pub fn crc_ok(&self, prior: &[Flit]) -> bool {
        self.compute(prior) == 0
    }

    pub fn crc_field(&self) -> u64 {
        self.dlc() >> 28
    }

    /// A TL control flit: 56 bytes of TL command / response content and the DL content.
    pub fn ctl(cat: Cat, tl: &[u8; 56], d: &Dlc, prior: &[Flit]) -> Flit {
        let mut f = Flit::zero(FLIT);
        f.b[..56].copy_from_slice(tl);
        f.set_dlc(d.pack(cat));
        f.seal(prior);
        f
    }

    /// A DL idle flit (run length x'F'); `short` makes it 16 bytes.
    pub fn idle(cat: Cat, d: &Dlc, short: bool) -> Flit {
        let mut f = Flit::zero(if short { SHORT } else { FLIT });
        let mut d = *d;
        d.rl = 0xF;
        f.set_dlc(d.pack(cat));
        f.seal(&[]);
        f
    }

    /// A DL replay flit (run length x'A'): starting and acknowledge sequence number, power management message (DL 3.1), DL link information.
    pub fn replay(cat: Cat, d: &Dlc, start: u64, ack_seq: u64, info: u64) -> Flit {
        let mut f = Flit::zero(FLIT);
        let mut d = *d;
        d.rl = 0xA;
        f.set_dlc(d.pack(cat));
        let m = cat.seq_mask() as u16;
        let top = if cat == Cat::Dl31 { (d.pm as u16 & 0xF) << 12 } else { 0 };
        f.b[54..56].copy_from_slice(&(top | (start as u16 & m)).to_le_bytes());
        f.b[52..54].copy_from_slice(&(ack_seq as u16 & m).to_le_bytes());
        f.b[44..52].copy_from_slice(&info.to_le_bytes());
        f.seal(&[]);
        f
    }

    /// Starting sequence number of a replay flit (Table 5-4 bits 95:80, Table 5-5 bits 91:80).
    pub fn replay_start(&self, cat: Cat) -> u64 {
        u16::from_le_bytes([self.b[54], self.b[55]]) as u64 & cat.seq_mask()
    }

    /// Acknowledge sequence number of a replay flit (Table 5-4 bits 79:64, Table 5-5 bits 75:64).
    pub fn replay_ack(&self, cat: Cat) -> u64 {
        u16::from_le_bytes([self.b[52], self.b[53]]) as u64 & cat.seq_mask()
    }

    /// Power management message of a replay flit (DL 3.1, bits 95:92).
    pub fn replay_pm(&self) -> u8 {
        self.b[55] >> 4
    }
}

/// The signature of a TL flit: what a replay must reproduce (the TL part of a control flit and its TL template, bad data flit bits and run length; all of a data flit).
pub fn tl_sig(f: &Flit) -> Vec<u8> {
    match f.kind() {
        Kind::Ctl(_) => {
            let mut v = f.b[..56].to_vec();
            v.extend_from_slice(&((f.dlc() & 0x3FFFF) as u32).to_le_bytes());
            v
        }
        _ => f.b[..64].to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_residue_is_zero_and_detects_a_flip() {
        let mut tl = [0u8; 56];
        for (i, b) in tl.iter_mut().enumerate() {
            *b = (i * 7 + 3) as u8;
        }
        let mut data = vec![];
        for k in 0..3u8 {
            let mut d = Flit::zero(FLIT);
            for (i, b) in d.b.iter_mut().enumerate() {
                *b = (i as u8).wrapping_mul(k + 5);
            }
            data.push(d);
        }
        let d = Dlc { rl: 2, tmpl: 5, ack: 9, ..Default::default() };
        let f = Flit::ctl(Cat::Dl40, &tl, &d, &data);
        assert!(f.crc_ok(&data));
        assert!(!f.crc_ok(&data[..2]));
        let mut g = f;
        g.b[3] ^= 0x10;
        assert!(!g.crc_ok(&data));
        let mut h = data.clone();
        h[1].b[63] ^= 0x80;
        assert!(!f.crc_ok(&h));
        assert_eq!(f.fields(Cat::Dl40).ack, 9);
        assert_eq!(f.kind(), Kind::Ctl(2));
    }

    #[test]
    fn replay_fields_round_trip() {
        let d = Dlc { nack: true, srl: 3, pm: 0x5, recal: 2, ..Default::default() };
        let f = Flit::replay(Cat::Dl31, &d, 0xABC, 0x123, 0xDEAD_BEEF);
        assert!(f.crc_ok(&[]));
        assert_eq!(f.kind(), Kind::Replay);
        assert_eq!(f.replay_start(Cat::Dl31), 0xABC);
        assert_eq!(f.replay_ack(Cat::Dl31), 0x123);
        assert_eq!(f.replay_pm(), 5);
        let x = f.fields(Cat::Dl31);
        assert!(x.nack && x.srl == 3 && x.recal == 2);
        let g = Flit::replay(Cat::Dl30, &Dlc::default(), 0xFFFE, 0x8001, 1);
        assert_eq!((g.replay_start(Cat::Dl30), g.replay_ack(Cat::Dl30)), (0xFFFE, 0x8001));
    }

    #[test]
    fn short_idle_dlc_is_in_bytes_15_8() {
        let d = Dlc { sfn: true, ..Default::default() };
        let f = Flit::idle(Cat::Dl31, &d, true);
        assert_eq!(f.len, 16);
        assert!(f.crc_ok(&[]));
        // bit 82 of the 16-byte beat is the short flit next bit (4.7.1)
        assert_eq!(u128::from_le_bytes(f.b[..16].try_into().unwrap()) >> 82 & 1, 1);
    }
}
