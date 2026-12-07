// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data island packets (5.2.3.4, 5.3): 3 header bytes + 4 subpackets of 7 bytes, BCH parity, the 32-character mapping onto the three TMDS channels,
//! and builders / parsers for the packet types the models use.

use crate::bch;

/// A packet before parity: header bytes HB0..HB2 and subpackets SB0..SB6 x 4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Packet {
    pub hb: [u8; 3],
    pub sb: [[u8; 7]; 4],
}

/// A packet as received, with the parity bytes that came with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub pkt: Packet,
    pub hdr_par: u8,
    pub sub_par: [u8; 4],
}

impl Raw {
    pub fn header_ok(&self) -> bool {
        bch::check(&self.pkt.hb, self.hdr_par)
    }
    pub fn sub_ok(&self, i: usize) -> bool {
        bch::check(&self.pkt.sb[i], self.sub_par[i])
    }
}

/// Packet type values of HB0 (Table 5-8).
pub mod ty {
    pub const NULL: u8 = 0x00;
    pub const ACR: u8 = 0x01;
    pub const AUDIO_SAMPLE: u8 = 0x02;
    pub const GCP: u8 = 0x03;
    pub const ACP: u8 = 0x04;
    pub const ISRC1: u8 = 0x05;
    pub const ISRC2: u8 = 0x06;
    pub const ONE_BIT_AUDIO: u8 = 0x07;
    pub const DST_AUDIO: u8 = 0x08;
    pub const HBR_AUDIO: u8 = 0x09;
    pub const GAMUT: u8 = 0x0A;
    /// HB0 of the InfoFrame types.
    pub const IF_VENDOR: u8 = 0x81;
    pub const IF_AVI: u8 = 0x82;
    pub const IF_SPD: u8 = 0x83;
    pub const IF_AUDIO: u8 = 0x84;
    pub const IF_MPEG: u8 = 0x85;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Null,
    Acr,
    AudioSample,
    Gcp,
    Acp,
    Isrc1,
    Isrc2,
    OneBitAudio,
    DstAudio,
    HbrAudio,
    Gamut,
    /// The InfoFrame type (HB0 without the top bit).
    InfoFrame(u8),
    Reserved(u8),
}

impl Packet {
    pub fn kind(&self) -> Kind {
        match self.hb[0] {
            ty::NULL => Kind::Null,
            ty::ACR => Kind::Acr,
            ty::AUDIO_SAMPLE => Kind::AudioSample,
            ty::GCP => Kind::Gcp,
            ty::ACP => Kind::Acp,
            ty::ISRC1 => Kind::Isrc1,
            ty::ISRC2 => Kind::Isrc2,
            ty::ONE_BIT_AUDIO => Kind::OneBitAudio,
            ty::DST_AUDIO => Kind::DstAudio,
            ty::HBR_AUDIO => Kind::HbrAudio,
            ty::GAMUT => Kind::Gamut,
            t if t & 0x80 != 0 => Kind::InfoFrame(t & 0x7F),
            t => Kind::Reserved(t),
        }
    }

    pub fn header_parity(&self) -> u8 {
        bch::parity(&self.hb)
    }

    pub fn sub_parity(&self, i: usize) -> u8 {
        bch::parity(&self.sb[i])
    }

    /// The 28 packet body bytes PB0..PB27.
    pub fn body(&self) -> [u8; 28] {
        let mut b = [0u8; 28];
        for (i, sp) in self.sb.iter().enumerate() {
            b[i * 7..i * 7 + 7].copy_from_slice(sp);
        }
        b
    }

    pub fn from_body(hb: [u8; 3], body: &[u8]) -> Packet {
        let mut p = Packet { hb, sb: [[0; 7]; 4] };
        for (i, &v) in body.iter().take(28).enumerate() {
            p.sb[i / 7][i % 7] = v;
        }
        p
    }

    /// The 32 characters of the packet as `[ch0, ch1, ch2]` nibbles. Channel 0 holds bit 2 = header bit, bit 3 = packet start (0 on the first character of a packet, 1 on the other 31: HDMI 1.4 Figure 5-3, README 1);
    /// bits 0 and 1 (HSYNC, VSYNC) are left clear for the caller.
    pub fn nibbles(&self) -> [[u8; 3]; 32] {
        self.nibbles_with(self.header_parity(), [0, 1, 2, 3].map(|i| self.sub_parity(i)))
    }

    /// Like [`Packet::nibbles`] with explicit parity bytes (used by tests and by sources that inject a parity error).
    pub fn nibbles_with(&self, hdr_par: u8, sub_par: [u8; 4]) -> [[u8; 3]; 32] {
        let hdr = self.hb[0] as u32 | (self.hb[1] as u32) << 8 | (self.hb[2] as u32) << 16 | (hdr_par as u32) << 24;
        let blocks: [u64; 4] = std::array::from_fn(|j| {
            let mut v = sub_par[j] as u64;
            for k in (0..7).rev() {
                v = (v << 8) | self.sb[j][k] as u64;
            }
            v
        });
        let mut out = [[0u8; 3]; 32];
        for (k, o) in out.iter_mut().enumerate() {
            let c0 = (((hdr >> k) & 1) as u8) << 2 | u8::from(k != 0) << 3;
            let mut c1 = 0u8;
            let mut c2 = 0u8;
            for (j, blk) in blocks.iter().enumerate() {
                c1 |= (((blk >> (2 * k)) & 1) as u8) << j;
                c2 |= (((blk >> (2 * k + 1)) & 1) as u8) << j;
            }
            *o = [c0, c1, c2];
        }
        out
    }

    /// Inverse of [`Packet::nibbles`] (the HSYNC / VSYNC / start bits of channel 0 are ignored here).
    pub fn from_nibbles(n: &[[u8; 3]; 32]) -> Raw {
        let mut hdr = 0u32;
        let mut blocks = [0u64; 4];
        for (k, c) in n.iter().enumerate() {
            hdr |= (((c[0] >> 2) & 1) as u32) << k;
            for (j, blk) in blocks.iter_mut().enumerate() {
                *blk |= (((c[1] >> j) & 1) as u64) << (2 * k);
                *blk |= (((c[2] >> j) & 1) as u64) << (2 * k + 1);
            }
        }
        let mut pkt = Packet { hb: [hdr as u8, (hdr >> 8) as u8, (hdr >> 16) as u8], sb: [[0; 7]; 4] };
        let mut sub_par = [0u8; 4];
        for (j, blk) in blocks.iter().enumerate() {
            for k in 0..7 {
                pkt.sb[j][k] = (blk >> (8 * k)) as u8;
            }
            sub_par[j] = (blk >> 56) as u8;
        }
        Raw { pkt, hdr_par: (hdr >> 24) as u8, sub_par }
    }

    // ---- builders ----

    pub fn null() -> Packet {
        Packet::default()
    }

    /// Audio Clock Regeneration packet (5.3.3): four identical subpackets.
    pub fn acr(n: u32, cts: u32) -> Packet {
        let sp = [0, (cts >> 16) as u8 & 0xF, (cts >> 8) as u8, cts as u8, (n >> 16) as u8 & 0xF, (n >> 8) as u8, n as u8];
        Packet { hb: [ty::ACR, 0, 0], sb: [sp; 4] }
    }

    /// `(n, cts)` of an ACR packet's subpacket 0.
    pub fn acr_values(&self) -> (u32, u32) {
        let s = &self.sb[0];
        let cts = ((s[1] as u32 & 0xF) << 16) | (s[2] as u32) << 8 | s[3] as u32;
        let n = ((s[4] as u32 & 0xF) << 16) | (s[5] as u32) << 8 | s[6] as u32;
        (n, cts)
    }

    /// General Control packet (5.3.6): four identical subpackets.
    pub fn gcp(set_avmute: bool, clear_avmute: bool, cd: u8, pp: u8, default_phase: bool) -> Packet {
        let sp = [u8::from(set_avmute) | u8::from(clear_avmute) << 4, (pp & 0xF) << 4 | (cd & 0xF), u8::from(default_phase), 0, 0, 0, 0];
        Packet { hb: [ty::GCP, 0, 0], sb: [sp; 4] }
    }

    /// An InfoFrame packet (5.3.5): `ty` is HB0 (0x81..), `data` the InfoFrame data bytes (PB1..); the checksum PB0 is computed.
    pub fn infoframe(hb0: u8, version: u8, data: &[u8]) -> Packet {
        assert!(data.len() <= 27);
        let hb = [hb0, version, data.len() as u8];
        let mut body = vec![0u8; 1];
        body.extend_from_slice(data);
        let sum = hb.iter().fold(0u8, |a, b| a.wrapping_add(*b)).wrapping_add(data.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        body[0] = 0u8.wrapping_sub(sum);
        Packet::from_body(hb, &body)
    }

    /// Audio Content Protection packet (5.3.7, Tables 5-18 / 5-19): HB1 = ACP_Type, HB2 = 0, PB0..PB27 = the ACP_Type_Dependent bytes.
    pub fn acp(acp_type: u8, body: &[u8]) -> Packet {
        Packet::from_body([ty::ACP, acp_type, 0], body)
    }

    /// ISRC1 packet (5.3.8, Tables 5-20 / 5-21): HB1 = ISRC_Cont (bit 7), ISRC_Valid (bit 6), ISRC_Status (bits 2:0); PB0..PB15 = UPC_EAN_ISRC_0..15.
    pub fn isrc1(cont: bool, valid: bool, status: u8, data: &[u8; 16]) -> Packet {
        Packet::from_body([ty::ISRC1, u8::from(cont) << 7 | u8::from(valid) << 6 | (status & 7), 0], data)
    }

    /// ISRC2 packet (5.3.8, Tables 5-22 / 5-23): PB0..PB15 = UPC_EAN_ISRC_16..31.
    pub fn isrc2(data: &[u8; 16]) -> Packet {
        Packet::from_body([ty::ISRC2, 0, 0], data)
    }

    /// For an InfoFrame packet: `(version, length, bytes PB0..=PB(length))` (PB0 is the checksum).
    pub fn infoframe_bytes(&self) -> (u8, usize, Vec<u8>) {
        let len = (self.hb[2] & 0x1F) as usize;
        let body = self.body();
        (self.hb[1], len, body[..=len.min(27)].to_vec())
    }

    /// Does the byte sum of the header and PB0..=PB(length) equal zero (5.3.5)?
    pub fn infoframe_checksum_ok(&self) -> bool {
        let (_, len, b) = self.infoframe_bytes();
        let _ = len;
        let sum = self.hb.iter().chain(b.iter()).fold(0u8, |a, x| a.wrapping_add(*x));
        sum == 0
    }

    /// Audio Sample packet (5.3.4).
    pub fn audio_sample(layout1: bool, present: u8, flat: u8, b: u8, subs: &[AudioSub; 4]) -> Packet {
        let hb = [ty::AUDIO_SAMPLE, u8::from(layout1) << 4 | (present & 0xF), (b & 0xF) << 4 | (flat & 0xF)];
        Packet { hb, sb: [subs[0].bytes(), subs[1].bytes(), subs[2].bytes(), subs[3].bytes()] }
    }

    /// Gamut Metadata packet (5.3.12, Table 5-30): `body` is PB0..PB27.
    pub fn gamut(next_field: bool, no_current: bool, profile: u8, affected: u8, packet_seq: u8, current: u8, body: &[u8]) -> Packet {
        let hb = [ty::GAMUT, u8::from(next_field) << 7 | (profile & 7) << 4 | (affected & 0xF), u8::from(no_current) << 7 | (packet_seq & 3) << 4 | (current & 0xF)];
        Packet::from_body(hb, body)
    }
}

/// One audio sample subpacket (Table 5-13): the 24-bit left and right words and the validity / user / channel-status bits of the two sub-frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioSub {
    pub l: u32,
    pub r: u32,
    pub vl: bool,
    pub vr: bool,
    pub ul: bool,
    pub ur: bool,
    pub cl: bool,
    pub cr: bool,
}

/// IEC 60958 even parity bit of a sub-frame (the bits of time slots 4..=30 plus the parity bit have an even number of ones): time slots 4..=27 are the sample.
pub fn iec_parity(sample: u32, v: bool, u: bool, c: bool) -> bool {
    ((sample & 0xFF_FFFF).count_ones() + u32::from(v) + u32::from(u) + u32::from(c)) % 2 == 1
}

impl AudioSub {
    pub fn bytes(&self) -> [u8; 7] {
        let pl = iec_parity(self.l, self.vl, self.ul, self.cl);
        let pr = iec_parity(self.r, self.vr, self.ur, self.cr);
        [
            self.l as u8,
            (self.l >> 8) as u8,
            (self.l >> 16) as u8,
            self.r as u8,
            (self.r >> 8) as u8,
            (self.r >> 16) as u8,
            u8::from(pr) << 7 | u8::from(self.cr) << 6 | u8::from(self.ur) << 5 | u8::from(self.vr) << 4 | u8::from(pl) << 3 | u8::from(self.cl) << 2 | u8::from(self.ul) << 1 | u8::from(self.vl),
        ]
    }

    pub fn from_bytes(b: &[u8; 7]) -> AudioSub {
        AudioSub {
            l: b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16,
            r: b[3] as u32 | (b[4] as u32) << 8 | (b[5] as u32) << 16,
            vl: b[6] & 1 != 0,
            ul: b[6] & 2 != 0,
            cl: b[6] & 4 != 0,
            vr: b[6] & 0x10 != 0,
            ur: b[6] & 0x20 != 0,
            cr: b[6] & 0x40 != 0,
        }
    }

    /// Do the PL / PR bits of the raw subpacket bytes agree with the data?
    pub fn parity_ok(b: &[u8; 7]) -> bool {
        let s = AudioSub::from_bytes(b);
        let pl = b[6] & 8 != 0;
        let pr = b[6] & 0x80 != 0;
        pl == iec_parity(s.l, s.vl, s.ul, s.cl) && pr == iec_parity(s.r, s.vr, s.ur, s.cr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_packets() -> Vec<Packet> {
        let subs = [AudioSub { l: 0x123456, r: 0xABCDEF, cl: true, ..Default::default() }; 4];
        vec![
            Packet::null(),
            Packet::acr(6144, 25200),
            Packet::gcp(true, false, 5, 1, false),
            Packet::infoframe(ty::IF_AVI, 2, &[0x12, 0x34, 0x56, 0x78, 0x9A, 0, 0, 0, 0, 0, 0, 0, 0]),
            Packet::audio_sample(false, 0xF, 0, 1, &subs),
            Packet::gamut(false, true, 0, 0, 3, 5, &[7; 28]),
        ]
    }

    #[test]
    fn nibble_mapping_round_trips() {
        for p in sample_packets() {
            let n = p.nibbles();
            let r = Packet::from_nibbles(&n);
            assert_eq!(r.pkt, p);
            assert!(r.header_ok());
            for i in 0..4 {
                assert!(r.sub_ok(i));
            }
            assert_eq!(n[0][0] & 8, 0, "bit 3 of channel 0 is low on the first character");
            for c in &n[1..] {
                assert_eq!(c[0] & 8, 8);
            }
        }
    }

    #[test]
    fn bit_positions_follow_figure_5_4() {
        // header bit k on channel 0 bit 2; subpacket 0 bit 0 on channel 1 bit 0 of character 0, bit 1 on channel 2 bit 0
        let mut p = Packet::null();
        p.hb[0] = 0b0000_0100; // HB0 bit 2 -> character 2
        p.sb[0][0] = 0b0000_0010; // SB0 bit 1 -> channel 2, character 0, bit position 0
        p.sb[3][1] = 0x80; // SB1 bit 7 = block bit 15 -> channel 2 character 7, bit position 3
        let n = p.nibbles();
        assert_eq!(n[2][0] & 4, 4);
        assert_eq!(n[0][2] & 1, 1);
        assert_eq!(n[7][2] & 8, 8);
    }

    #[test]
    fn acr_and_gcp_fields() {
        let p = Packet::acr(0xFFFFF, 0x12345);
        assert_eq!(p.acr_values(), (0xFFFFF, 0x12345));
        assert!(p.sb.iter().all(|s| *s == p.sb[0]));
        let g = Packet::gcp(false, true, 6, 2, true);
        assert_eq!(g.sb[0][0], 0x10);
        assert_eq!(g.sb[2][1], 0x26);
        assert_eq!(g.sb[1][2], 1);
    }

    #[test]
    fn infoframe_checksum() {
        let p = Packet::infoframe(ty::IF_AVI, 2, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
        assert!(p.infoframe_checksum_ok());
        assert_eq!(p.hb, [0x82, 2, 13]);
        let mut q = p;
        q.sb[0][3] ^= 1;
        assert!(!q.infoframe_checksum_ok());
        assert_eq!(p.kind(), Kind::InfoFrame(2));
    }

    #[test]
    fn audio_subpacket_parity_is_even_over_slots_4_to_31() {
        let s = AudioSub { l: 0x000001, r: 0, vl: false, ..Default::default() };
        assert_eq!(s.bytes()[6] & 8, 8, "one set bit: parity bit makes the count even");
        assert!(AudioSub::parity_ok(&s.bytes()));
        let mut b = s.bytes();
        b[6] ^= 8;
        assert!(!AudioSub::parity_ok(&b));
        let s2 = AudioSub::from_bytes(&AudioSub { l: 0xFFFFFF, r: 0x555555, vl: true, ur: true, cl: true, ..Default::default() }.bytes());
        assert_eq!((s2.l, s2.r, s2.vl, s2.ur, s2.cl), (0xFFFFFF, 0x555555, true, true, true));
    }
}
