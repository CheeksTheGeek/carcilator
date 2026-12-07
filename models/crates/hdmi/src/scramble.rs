// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 2.0 TMDS scrambling (HDMI Specification 2.0, section 6.1.2): the LFSR (Table 6-10), the scrambled video / guard band / data island
//! symbols (Tables 6-11 .. 6-14), the scrambled control periods (Tables 6-15 .. 6-17) and the Scrambler Synchronization Control Period (6.1.2.4),
//! as a transmit side ([`ScrTx`]) and a streaming receive side ([`Descr`]) that turns a scrambled character stream back into the canonical
//! 1.4 character stream the existing link tracker and checker are built on.
//!
//! Facts the text gives only by figure or not at all, recorded here ("defined here"):
//! * Figure 6-7 (the LFSR diagram) is not in the extracted text. The generator polynomial G(x) = 1 + x^11 + x^12 + x^13 + x^16 is realised as a Galois
//!   register shifting towards bit 15, feedback LQ[15] into bits 0, 11, 12, 13; seeds 0xFFFF, 0xFFFE, 0xFFFD; eight shifts per character. All 32 x 3
//!   values of Table 6-10 are reproduced by this form (unit test `lfsr_matches_table_6_10`).
//! * The disparity count `Cnt` of the video encoder: the guard bands are TMDS encoded after scrambling, so the encoder of each channel is reset
//!   in every control period and runs from the leading guard band through the video data (channels 1 and 2 of a data island: leading to trailing guard
//!   band; the TERC4 characters between leave `Cnt` unchanged).
//! * The 8 unscrambled control characters of the SSCP are placed by the sources of this library at the first 8 characters of the VSYNC line.

use crate::stream::Triple;
use crate::tmds::{self, Ch, VideoEnc};

/// Seed values of the three data channels (Table 6-10).
pub const SEEDS: [u16; 3] = [0xFFFF, 0xFFFE, 0xFFFD];

/// One LFSR state: G(x) = 1 + x^11 + x^12 + x^13 + x^16, Galois form (see the module text).
pub fn lfsr1(s: u16) -> u16 {
    let n = s << 1;
    if s & 0x8000 != 0 { n ^ 0x3801 } else { n }
}

/// Eight states per character period (6.1.2.2).
pub fn lfsr8(mut s: u16) -> u16 {
    for _ in 0..8 {
        s = lfsr1(s);
    }
    s
}

/// The XOR mask of 8-bit data: bit k of the mask is LQ[15 - k] (Table 6-11).
pub fn mask8(s: u16) -> u8 {
    ((s >> 8) as u8).reverse_bits()
}

/// The XOR mask of 4-bit data: bit k is LQ[15 - k] for k = 0..3 (Table 6-12).
pub fn mask4(s: u16) -> u8 {
    mask8(s) & 0xF
}

/// The XOR mask of the controlVector: bit k is LQ[14 - k] (Table 6-16, SCV[k + 1]).
pub fn mask_cv(s: u16) -> u8 {
    (((s >> 11) & 0xF) as u8).reverse_bits() >> 4
}

/// 8-bit values that map to the video guard band codes (Table 6-13) and the data island guard band codes of channels 1 and 2 (Table 6-14).
pub const VIDEO_GUARD8: [u8; 3] = [0xAB, 0x55, 0xAB];
pub const ISLAND_GUARD8: u8 = 0x55;

/// Table 6-17: the 10-bit code of each Scrambled Control Vector (SCV 0 .. 31).
pub const SCV_CODE: [Ch; 32] = [
    0b0000010111, 0b1111101000, 0b0000011011, 0b1111100100, 0b0000011101, 0b1111100010, 0b0000011110, 0b1111100001, 0b0000100111, 0b1111011000, 0b0000110011,
    0b1111001100, 0b0000111001, 0b1111000110, 0b0000111100, 0b1111000011, 0b0001000111, 0b1110111000, 0b0001100011, 0b1110011100, 0b0001110001, 0b1110001110,
    0b0001111000, 0b1110000111, 0b0010000111, 0b1101111000, 0b0011000011, 0b1100111100, 0b0011100001, 0b1100011110, 0b0011110000, 0b1100001111,
];

/// The SCV of a scrambled control code.
pub fn scv_of(c: Ch) -> Option<u8> {
    SCV_CODE.iter().position(|&x| x == c).map(|i| i as u8)
}

/// Is `c` one of the 4 unscrambled control characters (5.4.2)?
pub fn is_plain_control(c: Ch) -> bool {
    tmds::decode_control(c).is_some()
}

/// IToggle generation (Table 6-15): returns `(IToggle, new ScrmblrCnt)` from the previous count and LQ[15].
pub fn itoggle(cnt: i8, lq15: bool) -> (bool, i8) {
    match cnt {
        2 => (false, 0),
        -2 => (true, 0),
        _ => (lq15, if lq15 { 2 } else { -2 }),
    }
}

/// What a channel carries in one clock before scrambling and encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    /// `(D1 << 1) | D0` of a control character.
    Ctl(u8),
    /// A guard band 8-bit value (Tables 6-13, 6-14), scrambled then TMDS encoded.
    Guard8(u8),
    /// A video data byte, scrambled then TMDS encoded.
    Video(u8),
    /// The 4-bit ch0 data island guard band value, scrambled then TERC4 encoded.
    Guard4(u8),
    /// A data island nibble, scrambled then TERC4 encoded.
    Terc(u8),
}

/// The transmit side: one LFSR and one video encoder per data channel.
#[derive(Clone, Debug)]
pub struct ScrTx {
    pub lfsr: [u16; 3],
    cnt: [i8; 3],
    enc: [VideoEnc; 3],
}

impl Default for ScrTx {
    fn default() -> ScrTx {
        ScrTx::new()
    }
}

impl ScrTx {
    pub fn new() -> ScrTx {
        ScrTx { lfsr: SEEDS, cnt: [0; 3], enc: [VideoEnc::new(); 3] }
    }

    /// One clock. `sscp`: this clock is one of the 8 unscrambled control characters of an SSCP (all three symbols must be `Ctl`); the LFSRs are loaded
    /// with the seeds and the first scrambled character after the run uses them.
    pub fn step(&mut self, s: [Sym; 3], sscp: bool) -> [Ch; 3] {
        let mut out = [0; 3];
        if sscp {
            for (ch, sym) in s.iter().enumerate() {
                let Sym::Ctl(d) = *sym else { panic!("an SSCP clock carries control symbols only") };
                out[ch] = tmds::control(d & 2 != 0, d & 1 != 0);
            }
            self.lfsr = SEEDS;
            self.cnt = [0; 3];
            self.enc = [VideoEnc::new(); 3];
            return out;
        }
        for (ch, sym) in s.iter().enumerate() {
            let l = self.lfsr[ch];
            out[ch] = match *sym {
                Sym::Ctl(d) => {
                    self.enc[ch] = VideoEnc::new();
                    let cv = (d & 3) << 2 | ch as u8;
                    let (tog, cnt) = itoggle(self.cnt[ch], l & 0x8000 != 0);
                    self.cnt[ch] = cnt;
                    let scv = ((cv ^ mask_cv(l)) << 1) | u8::from(tog);
                    SCV_CODE[scv as usize]
                }
                Sym::Guard8(g) => self.enc[ch].encode(g ^ mask8(l)),
                Sym::Video(b) => self.enc[ch].encode(b ^ mask8(l)),
                Sym::Guard4(n) | Sym::Terc(n) => tmds::terc4((n ^ mask4(l)) & 0xF),
            };
        }
        for l in &mut self.lfsr {
            *l = lfsr8(*l);
        }
        out
    }
}

/// The period a canonical (unscrambled, 1.4) character belongs to, found with lookahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Control,
    VideoGuard,
    Video,
    IslandGuardLead,
    IslandData,
    IslandGuardTrail,
}

/// Label every character triple of a canonical stream (a control triple ends a video period or a data island; the last two characters of an island are
/// its trailing guard band; two guard characters after control characters open a period, a video guard band when channel 2 carries `0b1011001100`).
pub fn classify(canon: &[Triple]) -> Vec<Kind> {
    let is_ctl = |t: &Triple| t.iter().all(|&c| is_plain_control(c));
    let mut k = vec![Kind::Control; canon.len()];
    let mut i = 0;
    while i < canon.len() {
        if is_ctl(&canon[i]) {
            i += 1;
            continue;
        }
        let video = canon[i][2] == tmds::VIDEO_GUARD[2];
        let mut j = i;
        while j < canon.len() && !is_ctl(&canon[j]) {
            j += 1;
        }
        if video {
            for (n, kk) in k[i..j].iter_mut().enumerate() {
                *kk = if n < 2 { Kind::VideoGuard } else { Kind::Video };
            }
        } else {
            for (n, kk) in k[i..j].iter_mut().enumerate() {
                *kk = if n < 2 { Kind::IslandGuardLead } else if i + n + 2 >= j { Kind::IslandGuardTrail } else { Kind::IslandData };
            }
        }
        i = j;
    }
    k
}

/// Scramble a canonical stream. `sscp_at(i)` says clock `i` is one of the 8 unscrambled characters (the caller places runs of 8 inside control periods).
pub fn scramble_stream(tx: &mut ScrTx, canon: &[Triple], sscp_at: impl Fn(usize) -> bool) -> Vec<Triple> {
    let kinds = classify(canon);
    let mut out = Vec::with_capacity(canon.len());
    for (i, (t, kind)) in canon.iter().zip(&kinds).enumerate() {
        let syms: [Sym; 3] = match kind {
            Kind::Control => {
                [Sym::Ctl(tmds::decode_control(t[0]).unwrap()), Sym::Ctl(tmds::decode_control(t[1]).unwrap()), Sym::Ctl(tmds::decode_control(t[2]).unwrap())]
            }
            Kind::VideoGuard => [Sym::Guard8(VIDEO_GUARD8[0]), Sym::Guard8(VIDEO_GUARD8[1]), Sym::Guard8(VIDEO_GUARD8[2])],
            Kind::Video => [Sym::Video(tmds::decode_video(t[0])), Sym::Video(tmds::decode_video(t[1])), Sym::Video(tmds::decode_video(t[2]))],
            Kind::IslandGuardLead | Kind::IslandGuardTrail => [Sym::Guard4(tmds::decode_terc4(t[0]).expect("island guard nibble")), Sym::Guard8(ISLAND_GUARD8), Sym::Guard8(ISLAND_GUARD8)],
            Kind::IslandData => [Sym::Terc(tmds::decode_terc4(t[0]).expect("terc4")), Sym::Terc(tmds::decode_terc4(t[1]).expect("terc4")), Sym::Terc(tmds::decode_terc4(t[2]).expect("terc4"))],
        };
        out.push(tx.step(syms, sscp_at(i) && *kind == Kind::Control));
    }
    out
}

