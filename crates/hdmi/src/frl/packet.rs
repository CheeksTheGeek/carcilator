// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FRL packets (6.5.1): the Map Character (6 bit type in the MSbs, 10 bit length in the LSbs), Gap Characters, Active Video packets (video guard band bytes first,
//! then the Tri-Byte data, zero padding cases 1 .. 6) and Video Blanking packets (Table 6-37 character map, repeat count compression), and the multiplexer that fills
//! Super Block payloads (2008 characters) with packets so that no packet spans a Super Block.
//!
//! [`Tb`] is one TMDS character period of the Tri-Byte stream, i.e. the TMDS stream of HDMI 1.4 section 5 *before* TMDS encoding / scrambling.

use super::lanes::SB_PAYLOAD;
use crate::stream::Triple;
use crate::tmds::{self, VideoEnc};
use std::collections::VecDeque;

/// Map Type values (Table 6-35).
pub mod ty {
    pub const GAP: u8 = 1;
    pub const ACTIVE: u8 = 2;
    pub const BLANK: u8 = 3;
}

/// Largest Map Length (10 bit field).
pub const MAX_LEN: usize = 1023;

/// The Map Character: type in bits 15:10, length (the number of characters of the packet including the Map Character) in bits 9:0.
pub fn map(ty: u8, len: usize) -> u16 {
    u16::from(ty & 0x3F) << 10 | (len as u16 & 0x3FF)
}

pub fn map_parts(w: u16) -> (u8, usize) {
    ((w >> 10) as u8, (w & 0x3FF) as usize)
}

/// The Video Guard Band bytes of one line: ch0 0xAB, ch1 0x55, ch2 0xAB for two TMDS character periods (Table 6-36, Figure 6-27).
pub const GUARD_BYTES: [u8; 6] = [0xAB, 0x55, 0xAB, 0xAB, 0x55, 0xAB];

/// One TMDS character period of the Tri-Byte stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tb {
    /// Control period character: HSYNC, VSYNC and CTL3..CTL0 (bit 0 = CTL0, as `tmds::CTL_VIDEO`).
    Ctl { hs: bool, vs: bool, ctl: u8 },
    /// Video guard band character period (0xAB, 0x55, 0xAB).
    VGuard,
    /// Active pixel data bytes of channel 0, 1, 2.
    Video([u8; 3]),
    /// Data island guard band character period.
    IGuard { hs: bool, vs: bool },
    /// Data island data: `n[0]` bit 2 = T0_D2 (header bit), bit 3 = T0_D3; `n[1]`, `n[2]` = the 4 bit nibbles of channels 1 and 2.
    Island { hs: bool, vs: bool, n: [u8; 3] },
}

/// A video blanking character (Table 6-37) before repeat count expansion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blank {
    Ctl { hs: bool, vs: bool, ctl: u8, rc: u8 },
    IGuard { hs: bool, vs: bool },
    Island { hs: bool, vs: bool, n: [u8; 3] },
}

/// Table 6-37: the 16 bit unencoded FRL character of a blanking character.
pub fn blank_word(b: &Blank) -> u16 {
    match *b {
        Blank::Ctl { hs, vs, ctl, rc } => {
            u16::from(hs) | u16::from(vs) << 1 | u16::from(rc & 7) << 2 | u16::from(ctl & 3) << 5 | u16::from(ctl >> 2 & 3) << 10
        }
        Blank::IGuard { hs, vs } => u16::from(hs) | u16::from(vs) << 1 | 1 << 2 | 1 << 3 | 1 << 9 | 1 << 14 | 1 << 15,
        Blank::Island { hs, vs, n } => {
            u16::from(hs) | u16::from(vs) << 1 | u16::from(n[0] >> 2 & 3) << 2 | u16::from(n[1] & 15) << 5 | u16::from(n[2] & 15) << 10 | 1 << 15
        }
    }
}

/// Parse a blanking character; `None` when a bit that Table 6-37 fixes is wrong.
pub fn parse_blank(w: u16) -> Option<Blank> {
    let (hs, vs) = (w & 1 != 0, w & 2 != 0);
    if w >> 15 == 0 {
        // control: bits 7, 8, 9, 12, 13, 14, 15 are 0
        if w & (0b111 << 7 | 0b1111 << 12) != 0 {
            return None;
        }
        Some(Blank::Ctl { hs, vs, ctl: (w >> 5 & 3) as u8 | ((w >> 10 & 3) as u8) << 2, rc: (w >> 2 & 7) as u8 })
    } else if w >> 9 & 1 == 1 {
        // island guard band: bits 2, 3, 9, 14, 15 are 1, the rest 0
        if w & !0b11 == 1 << 2 | 1 << 3 | 1 << 9 | 1 << 14 | 1 << 15 { Some(Blank::IGuard { hs, vs }) } else { None }
    } else {
        // island data: bits 4, 9, 14 are 0
        if w & (1 << 4 | 1 << 9 | 1 << 14) != 0 {
            return None;
        }
        Some(Blank::Island { hs, vs, n: [((w >> 2 & 3) as u8) << 2, (w >> 5 & 15) as u8, (w >> 10 & 15) as u8] })
    }
}

/// The blanking characters of a run of Tri-Bytes, with repeat count compression: a run of K identical control character periods becomes FLOOR(K/8) characters with
/// RC = 7 and, if K mod 8 != 0, one character with RC = K mod 8 - 1 (6.5.1.5). `keep_out` (Tri-Byte indexes of this slice) forces RC = 0 (HDCP keep-out region: defined by HDCP
/// 2.2, not modelled; see the README).
pub fn blank_chars(tbs: &[Tb], keep_out: Option<std::ops::Range<usize>>) -> Vec<u16> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tbs.len() {
        match tbs[i] {
            Tb::Ctl { hs, vs, ctl } => {
                let mut k = 1;
                while i + k < tbs.len() && tbs[i + k] == tbs[i] && !keep_out.as_ref().is_some_and(|r| r.contains(&(i + k)) || r.contains(&i)) {
                    k += 1;
                }
                for _ in 0..k / 8 {
                    out.push(blank_word(&Blank::Ctl { hs, vs, ctl, rc: 7 }));
                }
                if k % 8 != 0 {
                    out.push(blank_word(&Blank::Ctl { hs, vs, ctl, rc: (k % 8 - 1) as u8 }));
                }
                i += k;
            }
            Tb::IGuard { hs, vs } => {
                out.push(blank_word(&Blank::IGuard { hs, vs }));
                i += 1;
            }
            Tb::Island { hs, vs, n } => {
                out.push(blank_word(&Blank::Island { hs, vs, n }));
                i += 1;
            }
            Tb::VGuard | Tb::Video(_) => panic!("video data does not belong in a Video Blanking packet"),
        }
    }
    out
}

/// Expand the characters of Video Blanking packets back to Tri-Bytes; `None` at the first character that breaks Table 6-37.
pub fn expand_blank(words: &[u16]) -> Option<Vec<Tb>> {
    let mut out = Vec::new();
    for &w in words {
        match parse_blank(w)? {
            Blank::Ctl { hs, vs, ctl, rc } => out.extend(std::iter::repeat_n(Tb::Ctl { hs, vs, ctl }, usize::from(rc) + 1)),
            Blank::IGuard { hs, vs } => out.push(Tb::IGuard { hs, vs }),
            Blank::Island { hs, vs, n } => out.push(Tb::Island { hs, vs, n }),
        }
    }
    Some(out)
}

/// The characters (without the Map Character) that carry one line of active video: the 6 guard band bytes, the data bytes, zero padding to whole Tri-Bytes, and one
/// more zero byte when the byte count is odd (the zero padding cases of 6.5.1.4: rule 1 pads the final Tri-Byte, rule 2 the final character). `data` is 3 bytes per
/// Tri-Byte for uncompressed video (cases 1 and 4) or HCactivebytes bytes of a Line of Chunks (all six cases).
pub fn active_chars(data: &[u8]) -> Vec<u16> {
    let mut bytes: Vec<u8> = GUARD_BYTES.to_vec();
    bytes.extend_from_slice(data);
    while !(bytes.len() - 6).is_multiple_of(3) {
        bytes.push(0);
    }
    if bytes.len() % 2 == 1 {
        bytes.push(0);
    }
    bytes.chunks(2).map(|c| u16::from(c[0]) | u16::from(c[1]) << 8).collect()
}

/// The number of zero padding bytes the Source adds to the data of an active line: (in the final Tri-Byte, in the final FRL character).
pub fn padding(data_bytes: usize) -> (usize, usize) {
    let tri = (3 - data_bytes % 3) % 3;
    (tri, (6 + data_bytes + tri) % 2)
}

/// The Sink side: the data bytes of an active line from the characters of its Active Video packets (guard band checked by the caller): drops the 6 guard bytes, discards a
/// single remaining byte of the final Tri-Byte (Sink rule 1) and, if `hc_bytes` is known, everything beyond it (Sink rule 2). `None` when the guard band bytes are wrong
/// or fewer than 6 bytes arrived.
pub fn active_bytes(words: &[u16], hc_bytes: Option<usize>) -> Option<Vec<u8>> {
    let mut bytes: Vec<u8> = words.iter().flat_map(|w| [*w as u8, (*w >> 8) as u8]).collect();
    if bytes.len() < 6 || bytes[..6] != GUARD_BYTES {
        return None;
    }
    bytes.drain(..6);
    if bytes.len() % 3 == 1 {
        bytes.pop();
    }
    if let Some(n) = hc_bytes {
        bytes.truncate(n);
    }
    Some(bytes)
}

/// The Active Video characters of one line of Tri-Bytes (uncompressed video): guard band, pixels (case 1 for an even and case 4 for an odd number of Tri-Bytes).
pub fn active_line(px: &[[u8; 3]]) -> Vec<u16> {
    let data: Vec<u8> = px.iter().flatten().copied().collect();
    active_chars(&data)
}

/// Fills Super Block payloads (2008 characters) with packets. A packet that does not fit is cut at the end of the Super Block and continued by a new packet of the same
/// type in the next one (Figure 6-30: "less than maximum FRL packet length due to end of Super Block"); one free character is filled with a Gap Character.
#[derive(Clone, Debug, Default)]
pub struct Mux {
    sb: Vec<u16>,
    pub done: VecDeque<Vec<u16>>,
}

impl Mux {
    pub fn new() -> Mux {
        Mux::default()
    }
    pub fn room(&self) -> usize {
        SB_PAYLOAD - self.sb.len()
    }
    /// Characters waiting in the unfinished Super Block.
    pub fn pending(&self) -> usize {
        self.sb.len()
    }
    fn push(&mut self, w: u16) {
        self.sb.push(w);
        if self.sb.len() == SB_PAYLOAD {
            self.done.push_back(std::mem::take(&mut self.sb));
        }
    }
    /// One Gap Character (Map Type 1, Map Length 1).
    pub fn gap(&mut self) {
        self.push(map(ty::GAP, 1));
    }
    /// Gap Characters up to the end of the current Super Block.
    pub fn fill_gaps(&mut self) {
        while self.room() != SB_PAYLOAD {
            self.gap();
        }
    }
    /// A packet of type `ty` carrying `chars` (at least one); returns the number of packets it was cut into.
    pub fn packet(&mut self, ty: u8, chars: &[u16]) -> usize {
        assert!(!chars.is_empty());
        let mut rest = chars;
        let mut n = 0;
        while !rest.is_empty() {
            let room = self.room();
            if room == 1 {
                self.gap();
                continue;
            }
            let take = rest.len().min(MAX_LEN - 1).min(room - 1);
            self.push(map(ty, take + 1));
            for &w in &rest[..take] {
                self.push(w);
            }
            rest = &rest[take..];
            n += 1;
        }
        n
    }
}

/// One packet found in a Super Block payload (after RS decoding).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pkt {
    pub ty: u8,
    /// The Map Length field as sent.
    pub len: usize,
    /// Index of the Map Character in the payload.
    pub start: usize,
    /// The characters after the Map Character (at most `len - 1`, fewer when the packet runs over the end of the Super Block).
    pub data: Vec<u16>,
    /// The packet does not fit in the payload (it spans a Super Block boundary).
    pub spans: bool,
}

/// Cut a Super Block payload into packets: the first character is a Map Character, every Map Length says where the next one is. A Map Length of 0 advances by one.
pub fn parse_payload(p: &[u16]) -> Vec<Pkt> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let (ty, len) = map_parts(p[i]);
        let step = len.max(1);
        let end = (i + step).min(p.len());
        out.push(Pkt { ty, len, start: i, data: p[i + 1..end].to_vec(), spans: i + step > p.len() });
        i += step;
    }
    out
}

// ---- TMDS <-> Tri-Byte adaptors (the Tri-Byte stream is the TMDS stream before encoding) -----------------------------------------------------------------------------

/// Classify a TMDS character stream (a rendered frame of `hdmi::source::Source`) into Tri-Bytes. `None` at a triple that is no character of the 1.4 stream.
pub fn tmds_to_tb(frame: &[Triple]) -> Option<Vec<Tb>> {
    #[derive(Clone, Copy, PartialEq)]
    enum S {
        Ctl,
        Video,
        Island,
    }
    let mut s = S::Ctl;
    let mut out = Vec::with_capacity(frame.len());
    for &t in frame {
        let is_island_guard = t[1] == tmds::ISLAND_GUARD && t[2] == tmds::ISLAND_GUARD && tmds::is_island_guard_ch0(t[0]);
        match s {
            S::Ctl => {
                if t == tmds::VIDEO_GUARD {
                    out.push(Tb::VGuard);
                    s = S::Video;
                } else if is_island_guard {
                    let d = tmds::decode_terc4(t[0])?;
                    out.push(Tb::IGuard { hs: d & 1 != 0, vs: d & 2 != 0 });
                    s = S::Island;
                } else {
                    let (ctl, hs, vs) = tmds::decode_control_triple(t)?;
                    out.push(Tb::Ctl { hs, vs, ctl });
                }
            }
            S::Video => {
                if t == tmds::VIDEO_GUARD {
                    out.push(Tb::VGuard);
                } else if let Some((ctl, hs, vs)) = tmds::decode_control_triple(t) {
                    out.push(Tb::Ctl { hs, vs, ctl });
                    s = S::Ctl;
                } else {
                    out.push(Tb::Video([tmds::decode_video(t[0]), tmds::decode_video(t[1]), tmds::decode_video(t[2])]));
                }
            }
            S::Island => {
                if is_island_guard {
                    let d = tmds::decode_terc4(t[0])?;
                    out.push(Tb::IGuard { hs: d & 1 != 0, vs: d & 2 != 0 });
                } else if let Some((ctl, hs, vs)) = tmds::decode_control_triple(t) {
                    out.push(Tb::Ctl { hs, vs, ctl });
                    s = S::Ctl;
                } else {
                    let d0 = tmds::decode_terc4(t[0])?;
                    out.push(Tb::Island { hs: d0 & 1 != 0, vs: d0 & 2 != 0, n: [d0 & 0xC, tmds::decode_terc4(t[1])?, tmds::decode_terc4(t[2])?] });
                }
            }
        }
    }
    Some(out)
}

/// The inverse of [`tmds_to_tb`]: TMDS encode the Tri-Byte stream (the video encoder disparity counts restart at every video data period).
pub fn tb_to_tmds(tbs: &[Tb]) -> Vec<Triple> {
    let mut enc = [VideoEnc::new(); 3];
    let mut prev_video = false;
    let mut out = Vec::with_capacity(tbs.len());
    for tb in tbs {
        let t = match *tb {
            Tb::Ctl { hs, vs, ctl } => tmds::control_triple(hs, vs, ctl),
            Tb::VGuard => tmds::VIDEO_GUARD,
            Tb::Video(b) => {
                if !prev_video {
                    enc = [VideoEnc::new(); 3];
                }
                [enc[0].encode(b[0]), enc[1].encode(b[1]), enc[2].encode(b[2])]
            }
            Tb::IGuard { hs, vs } => [tmds::island_guard_ch0(hs, vs), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD],
            Tb::Island { hs, vs, n } => [tmds::terc4(n[0] & 0xC | u8::from(hs) | u8::from(vs) << 1), tmds::terc4(n[1]), tmds::terc4(n[2])],
        };
        prev_video = matches!(tb, Tb::Video(_));
        out.push(t);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_character_has_the_type_in_the_six_msbs_and_the_length_in_the_ten_lsbs() {
        assert_eq!(map(2, 1023), 0b000010_1111111111);
        assert_eq!(map(1, 1), 0b000001_0000000001);
        assert_eq!(map_parts(map(3, 985)), (3, 985));
    }

    #[test]
    fn guard_band_bytes_load_as_figure_6_27() {
        // Figure 6-27: the first three characters after the Map Character are 0x55AB, 0xABAB... the bytes (low first) are AB 55 | AB AB | 55 AB
        let c = active_chars(&[0x11, 0x22, 0x33]);
        assert_eq!(&c[..3], &[0x55AB, 0xABAB, 0xAB55]);
        // Table 6-36: the guard band bytes are the TMDS decoded video guard band characters
        let g: Vec<u8> = tmds::VIDEO_GUARD.iter().map(|&c| tmds::decode_video(c)).collect();
        assert_eq!(g, vec![0xAB, 0x55, 0xAB]);
        assert_eq!(&GUARD_BYTES[..3], &g[..]);
    }

    /// Figures 6-31 .. 6-36: HCactivebytes -> Map Length of the single Active Video packet.
    #[test]
    fn zero_padding_cases_1_to_6_give_the_map_lengths_of_figures_6_31_to_6_36() {
        for (bytes, case, len, tri_pad, frl_pad) in [(18, 1, 13, 0, 0), (19, 2, 15, 2, 1), (20, 3, 15, 1, 1), (21, 4, 15, 0, 1), (22, 5, 16, 2, 0), (17, 6, 13, 1, 0)] {
            let data: Vec<u8> = (0..bytes).map(|i| i as u8 + 1).collect();
            let c = active_chars(&data);
            assert_eq!(c.len() + 1, len, "case {case}: Map Length of the figure");
            assert_eq!(padding(bytes), (tri_pad, frl_pad), "case {case}");
            // the case number is MOD(bytes, 6) + 1 (case 1: 0, 2: 1, 3: 2, 4: 3, 5: 4, 6: 5)
            assert_eq!(bytes % 6 + 1, case);
            // the sink gets the bytes back (rule 1: a single remaining byte is discarded; rule 2: HCactivebytes tells the rest)
            assert_eq!(active_bytes(&c, Some(bytes)).unwrap(), data, "case {case}");
        }
    }

    #[test]
    fn uncompressed_lines_are_case_1_for_an_even_and_case_4_for_an_odd_number_of_tri_bytes() {
        for n in [1usize, 2, 3, 31, 32, 33] {
            let px: Vec<[u8; 3]> = (0..n).map(|i| [i as u8, 0x80 + i as u8, 0xF0]).collect();
            let c = active_line(&px);
            assert_eq!(c.len(), (6 + 3 * n + (n % 2)) / 2, "n = {n}");
            let back = active_bytes(&c, None).unwrap();
            assert_eq!(back.len(), 3 * n, "the Sink discards the single zero byte of the odd case without HCactivebytes");
            assert_eq!(back, px.iter().flatten().copied().collect::<Vec<u8>>());
        }
    }

    /// Figure 6-38: runs of identical control periods are compressed as much as possible.
    #[test]
    fn repeat_count_runs_match_figure_6_38() {
        let run = |k: usize| -> Vec<u8> {
            let t = vec![Tb::Ctl { hs: false, vs: false, ctl: 0 }; k];
            blank_chars(&t, None).iter().map(|&w| ((w >> 2) & 7) as u8).collect()
        };
        let mut r = vec![7u8; 66];
        assert_eq!(run(528), r);
        assert_eq!(run(8), vec![7]);
        r = vec![7u8; 19];
        r.push(3);
        assert_eq!(run(156), r);
        r = vec![7u8; 66];
        r.push(4);
        assert_eq!(run(533), r);
        assert_eq!(run(5), vec![4]);
        assert_eq!(run(1), vec![0]);
        assert_eq!(run(2), vec![1]);
        assert_eq!(run(9), vec![7, 0]);
        // and back
        for k in [1usize, 2, 7, 8, 9, 15, 16, 17, 156] {
            let t = vec![Tb::Ctl { hs: true, vs: false, ctl: 5 }; k];
            assert_eq!(expand_blank(&blank_chars(&t, None)).unwrap(), t);
        }
    }

    #[test]
    fn table_6_37_bit_positions() {
        // control: HSYNC bit 0, VSYNC bit 1, RC bits 2..4, CTL0 bit 5, CTL1 bit 6, CTL2 bit 10, CTL3 bit 11
        let w = blank_word(&Blank::Ctl { hs: true, vs: false, ctl: 0b1010, rc: 5 });
        assert_eq!(w, 1 | 5 << 2 | 1 << 6 | 1 << 11);
        // island guard band: bits 2, 3, 9, 14, 15 set
        assert_eq!(blank_word(&Blank::IGuard { hs: false, vs: true }), 0b1100_0010_0000_1110);
        // island data: HSYNC, VSYNC, T0_D2, T0_D3 in bits 0..3, T1_D0..3 in 5..8, T2_D0..3 in 10..13, bit 15 set, bits 4, 9, 14 clear
        let w = blank_word(&Blank::Island { hs: true, vs: true, n: [0b1100, 0b1001, 0b0110] });
        assert_eq!(w, 0b1 | 0b10 | 0b1100 | 0b1001 << 5 | 0b0110 << 10 | 1 << 15);
        for w in [0u16, 0x8000, 0xFFFF, 0x1234] {
            if let Some(b) = parse_blank(w) {
                assert_eq!(blank_word(&b), w);
            }
        }
        // reserved bits of a control character
        assert!(parse_blank(1 << 7).is_none() && parse_blank(1 << 12).is_none());
        assert!(parse_blank(1 << 15 | 1 << 4).is_none(), "bit 4 of island data is 0");
    }

    /// Figure 6-30: 8520 compressed bytes of one Line of Chunks start on the first character of a Super Block and are cut into packets of 1023, 985, 1023, 985 and 252.
    #[test]
    fn figure_6_30_packet_lengths_with_the_super_block_ends() {
        let data = vec![0x5Au8; 8520];
        let chars = active_chars(&data);
        assert_eq!(chars.len(), 4263);
        let mut m = Mux::new();
        assert_eq!(m.packet(ty::ACTIVE, &chars), 5);
        let lens: Vec<usize> = {
            let mut v = Vec::new();
            for sb in m.done.iter() {
                let mut p = 0;
                while p < sb.len() {
                    let (_, l) = map_parts(sb[p]);
                    v.push(l);
                    p += l;
                }
                assert_eq!(p, SB_PAYLOAD, "the sum of the Map Lengths in a Super Block is 2008");
            }
            v
        };
        assert_eq!(lens, vec![1023, 985, 1023, 985]);
        assert_eq!(m.pending(), 252);
    }

    #[test]
    fn a_free_character_at_the_end_of_a_super_block_is_a_gap_and_gaps_have_length_one() {
        let mut m = Mux::new();
        let chars = vec![0x1234u16; 2005];
        m.packet(ty::BLANK, &chars); // cut at 1023 and 985: 2008 characters minus the 3 free ones...
        assert_eq!(m.room(), 1, "2005 characters and two Map Characters");
        // fill the Super Block up to one free character and send a packet: the free character becomes a gap, the packet goes into the next Super Block
        let mut m = Mux::new();
        while m.room() != 1 {
            m.gap();
        }
        m.packet(ty::ACTIVE, &[7, 8]);
        let sb = m.done.front().unwrap();
        assert_eq!(map_parts(sb[2007]), (ty::GAP, 1));
        assert_eq!(m.pending(), 3, "the packet (Map + 2) starts the next Super Block");
    }

    #[test]
    fn tmds_to_tb_round_trips_a_rendered_frame() {
        use crate::source::{Raster, Source, SourceCfg};
        let mut cfg = SourceCfg::new(Raster::tiny());
        cfg.audio = None;
        let mut s = Source::new(cfg);
        let f = s.next_frame();
        let tb = tmds_to_tb(&f).expect("every character classifies");
        assert_eq!(tb.len(), f.len());
        assert_eq!(tb_to_tmds(&tb), f, "TMDS -> Tri-Bytes -> TMDS is the identity");
        assert!(tb.iter().any(|t| matches!(t, Tb::Island { .. })) && tb.iter().any(|t| matches!(t, Tb::Video(_))));
    }
}
