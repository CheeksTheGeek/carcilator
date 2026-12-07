// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TMDS character coding of HDMI 1.4 (section 5.4): control characters, TERC4, the transition-minimised video encoder with DC balance and its decoder,
//! the guard band characters. A character is a `u16` holding `q_out[9:0]` as written in the specification (bit 0 is serialised first).

use std::sync::OnceLock;

/// One 10-bit TMDS character, `q_out[9:0]` (bit 0 is the first bit on the wire).
pub type Ch = u16;

/// Control characters indexed by `(D1 << 1) | D0` (5.4.2).
pub const CONTROL: [Ch; 4] = [0b1101010100, 0b0010101011, 0b0101010100, 0b1010101011];

/// TERC4 characters indexed by the 4-bit value (5.4.3).
pub const TERC4: [Ch; 16] = [
    0b1010011100,
    0b1001100011,
    0b1011100100,
    0b1011100010,
    0b0101110001,
    0b0100011110,
    0b0110001110,
    0b0100111100,
    0b1011001100,
    0b0100111001,
    0b0110011100,
    0b1011000110,
    0b1010001110,
    0b1001110001,
    0b0101100011,
    0b1011000011,
];

/// Video leading guard band, per channel (Table 5-5).
pub const VIDEO_GUARD: [Ch; 3] = [0b1011001100, 0b0100110011, 0b1011001100];
/// Data island guard band on channels 1 and 2 (Table 5-6); channel 0 is a TERC4 character of `0xC | VSYNC << 1 | HSYNC`.
pub const ISLAND_GUARD: Ch = 0b0100110011;

/// CTL value (CTL0 in bit 0 .. CTL3 in bit 3) of the video data preamble (1000 as CTL0..CTL3, Table 5-2).
pub const CTL_VIDEO: u8 = 0b0001;
/// CTL value of the data island preamble (1010 as CTL0..CTL3).
pub const CTL_ISLAND: u8 = 0b0101;
/// CTL value of the HDCP ENC_EN code (1001 as CTL0..CTL3, 5.2.1).
pub const CTL_ENC_EN: u8 = 0b1001;

/// The control character of `(d1, d0)`.
pub fn control(d1: bool, d0: bool) -> Ch {
    CONTROL[((d1 as usize) << 1) | d0 as usize]
}

/// `(D1 << 1) | D0` of a control character, or `None`.
pub fn decode_control(c: Ch) -> Option<u8> {
    CONTROL.iter().position(|&x| x == c).map(|i| i as u8)
}

/// The three control characters of one clock for the signals `hs`, `vs` and `ctl` (CTL0..CTL3 in bits 0..3).
pub fn control_triple(hs: bool, vs: bool, ctl: u8) -> [Ch; 3] {
    [control(vs, hs), control(ctl & 2 != 0, ctl & 1 != 0), control(ctl & 8 != 0, ctl & 4 != 0)]
}

/// The CTL value (bits 0..3 = CTL0..CTL3) and `(hs, vs)` of a triple of control characters, or `None` when any character is not a control character.
pub fn decode_control_triple(t: [Ch; 3]) -> Option<(u8, bool, bool)> {
    let a = decode_control(t[0])?;
    let b = decode_control(t[1])?;
    let c = decode_control(t[2])?;
    Some((b | (c << 2), a & 1 != 0, a & 2 != 0))
}

/// The TERC4 character of a nibble.
pub fn terc4(d: u8) -> Ch {
    TERC4[(d & 15) as usize]
}

/// The nibble of a TERC4 character, or `None`.
pub fn decode_terc4(c: Ch) -> Option<u8> {
    TERC4.iter().position(|&x| x == c).map(|i| i as u8)
}

/// The leading / trailing guard band character of channel 0 for the sync levels.
pub fn island_guard_ch0(hs: bool, vs: bool) -> Ch {
    terc4(0xC | ((vs as u8) << 1) | hs as u8)
}

/// Is `c` a channel 0 data island guard band character (TERC4 of 0xC..=0xF)?
pub fn is_island_guard_ch0(c: Ch) -> bool {
    decode_terc4(c).is_some_and(|d| d >= 0xC)
}

/// Number of transitions between adjacent bits of a character.
pub fn transitions(c: Ch) -> u32 {
    ((c ^ (c >> 1)) & 0x1FF).count_ones()
}

/// Ones minus zeros of a 10-bit character.
pub fn disparity(c: Ch) -> i32 {
    2 * (c & 0x3FF).count_ones() as i32 - 10
}

/// The transition-minimised video encoder with DC balance (Figure 5-7). `cnt` is the running disparity, zero on entering each video period.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoEnc {
    pub cnt: i32,
}

impl VideoEnc {
    pub fn new() -> VideoEnc {
        VideoEnc { cnt: 0 }
    }

    /// Encode one 8-bit value.
    pub fn encode(&mut self, d: u8) -> Ch {
        let n1d = d.count_ones();
        let xnor = n1d > 4 || (n1d == 4 && d & 1 == 0);
        let mut qm: u16 = (d & 1) as u16;
        for i in 1..8 {
            let prev = (qm >> (i - 1)) & 1;
            let di = ((d >> i) & 1) as u16;
            let b = if xnor { !(prev ^ di) & 1 } else { prev ^ di };
            qm |= b << i;
        }
        if !xnor {
            qm |= 1 << 8;
        }
        let q8 = (qm >> 8) & 1;
        let n1 = (qm & 0xFF).count_ones() as i32;
        let n0 = 8 - n1;
        let lo = qm & 0xFF;
        if self.cnt == 0 || n1 == n0 {
            let out = ((1 - q8) << 9) | (q8 << 8) | if q8 == 1 { lo } else { !lo & 0xFF };
            self.cnt += if q8 == 0 { n0 - n1 } else { n1 - n0 };
            out
        } else if (self.cnt > 0 && n1 > n0) || (self.cnt < 0 && n0 > n1) {
            self.cnt += 2 * q8 as i32 + (n0 - n1);
            (1 << 9) | (q8 << 8) | (!lo & 0xFF)
        } else {
            self.cnt += -2 * (1 - q8 as i32) + (n1 - n0);
            (q8 << 8) | lo
        }
    }
}

/// The video decoder of Figure 5-8. Any 10-bit value decodes to something; use [`is_video_char`] to find the 460 valid ones.
pub fn decode_video(c: Ch) -> u8 {
    let mut d = (c & 0xFF) as u8;
    if c & 0x200 != 0 {
        d = !d;
    }
    let xor = c & 0x100 != 0;
    let mut q = d & 1;
    for i in 1..8 {
        let cur = (d >> i) & 1;
        let prev = (d >> (i - 1)) & 1;
        let b = if xor { cur ^ prev } else { !(cur ^ prev) & 1 };
        q |= b << i;
    }
    q
}

fn video_set() -> &'static [bool; 1024] {
    static S: OnceLock<[bool; 1024]> = OnceLock::new();
    S.get_or_init(|| {
        let mut set = [false; 1024];
        for d in 0..=255u8 {
            for cnt in [-2, 0, 2] {
                let mut e = VideoEnc { cnt };
                set[e.encode(d) as usize] = true;
            }
        }
        set
    })
}

/// Is `c` one of the 460 characters the video encoder can emit (5.4.4.1)?
pub fn is_video_char(c: Ch) -> bool {
    c < 1024 && video_set()[c as usize]
}

/// Number of distinct video characters (460 by the specification).
pub fn video_char_count() -> usize {
    video_set().iter().filter(|&&b| b).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_460_video_characters() {
        assert_eq!(video_char_count(), 460, "5.4.4.1: the encoder produces one of 460 unique characters");
    }

    #[test]
    fn known_answers() {
        // first character after cnt = 0 (DVI 1.0 table values)
        assert_eq!(VideoEnc::new().encode(0x00), 0b0100000000);
        assert_eq!(VideoEnc::new().encode(0xFF), 0b1000000000);
        // 0x55: N1 = 4 and D0 = 1 -> XOR, q_m = 0b1_0011_0011 (hand derived); balanced 8 bits -> not inverted, q9 = ~q8 = 0
        assert_eq!(VideoEnc::new().encode(0x55), 0b01_0011_0011);
    }

    #[test]
    fn control_and_terc4_are_not_video() {
        for c in CONTROL.iter().chain(TERC4.iter()) {
            assert!(!is_video_char(*c) || TERC4.contains(c), "{c:010b}");
        }
        for c in CONTROL {
            assert!(!is_video_char(c));
            assert!(transitions(c) >= 7, "control characters have 7 or more transitions (5.2.1.2)");
        }
        // the guard band characters are themselves characters the video encoder can produce (and 1011001100 is TERC4 value 8): a guard band is only recognised
        // by its position after the preamble, which is why the tracker classifies by context
        assert!(is_video_char(VIDEO_GUARD[0]) && is_video_char(VIDEO_GUARD[1]) && is_video_char(ISLAND_GUARD));
        for c in 0..1024u16 {
            if is_video_char(c) {
                assert!(transitions(c) <= 5, "video characters have 5 or fewer transitions: {c:010b}");
            }
        }
        for c in TERC4 {
            assert!(transitions(c) <= 5, "TERC4 characters have 5 or fewer transitions");
        }
    }

    #[test]
    fn decoder_round_trips_every_value_at_every_balance() {
        for d in 0..=255u8 {
            for cnt in -20..=20 {
                let mut e = VideoEnc { cnt };
                let c = e.encode(d);
                assert_eq!(decode_video(c), d, "d={d:#x} cnt={cnt}");
                assert!(is_video_char(c));
            }
        }
    }

    #[test]
    fn running_count_is_the_stream_disparity() {
        // cnt (Table 5-35) is the excess of ones transmitted: it must equal the sum of the 10-bit disparities
        let mut e = VideoEnc::new();
        let mut sum = 0;
        let mut x = 12345u32;
        for _ in 0..5000 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let c = e.encode((x >> 16) as u8);
            sum += disparity(c);
            assert_eq!(e.cnt, sum);
            assert!(sum.abs() <= 10 + 8, "DC balance keeps the disparity bounded: {sum}");
        }
    }

    #[test]
    fn terc4_and_control_are_distinct_and_invertible() {
        for d in 0..16u8 {
            assert_eq!(decode_terc4(terc4(d)), Some(d));
        }
        for v in 0..4u8 {
            assert_eq!(decode_control(CONTROL[v as usize]), Some(v));
        }
        let mut all: Vec<Ch> = CONTROL.iter().chain(TERC4.iter()).chain(VIDEO_GUARD.iter()).copied().collect();
        all.push(ISLAND_GUARD);
        all.sort_unstable();
        all.dedup();
        // TERC4 0x8 is the video guard of channels 0 and 2 (5.2.2.1): 4 + 16 + {0100110011} = 21 distinct values
        assert_eq!(all.len(), 21);
        assert_eq!(VIDEO_GUARD[0], TERC4[8]);
    }

    #[test]
    fn control_triples() {
        for hs in [false, true] {
            for vs in [false, true] {
                for ctl in 0..16u8 {
                    assert_eq!(decode_control_triple(control_triple(hs, vs, ctl)), Some((ctl, hs, vs)));
                }
            }
        }
        // 5.2.1.1 Table 5-2: CTL0..CTL3 = 1000 video, 1010 island
        assert_eq!(CTL_VIDEO & 1, 1);
        assert_eq!(CTL_ISLAND, 0b0101);
        assert_eq!(island_guard_ch0(false, false), TERC4[0xC]);
        assert_eq!(island_guard_ch0(true, true), TERC4[0xF]);
    }
}
