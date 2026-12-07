// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Audio_Stream SDP payload and the CTA InfoFrame bodies of the INFOFRAME SDP (rules `DP-Q6` .. `DP-Q11`; DP2 2.2.5.2, Tables 2-106, 2-108, 2.2.5.12, Tables 2-125 .. 2-128).
//!
//! **Audio_Stream** (2.2.5.2): header HB1 = 02h, HB2 (3DChannelCount, OneBit_DST_Double_Rate, reserved bits 7:6), HB3 (ChannelCount, reserved bit 3, Coding Type); the payload of
//! the 2-channel layout is four audio samples of two channels, each channel of a sample one 4-byte sub-frame (Figure 2-23: sample 0 channel 1 on lane 0, channel 2 on lane 1,
//! sample 1 on lanes 2, 3 of a four lane link: payload bytes `8 s + 4 c + b`). With IEC 60958-like coding (coding types 0 and 1, Table 2-108) a sub-frame is the audio sample word in
//! bytes 0 .. 2 (the most significant bit in byte 2 bit 7, unused least significant bits zero), and byte 3: V (bit 0), U (1), C (2), P (3), PR preamble code (5:4: 00b sub-frame 1 and
//! the start of an audio block, 01b sub-frame 1, 10b sub-frame 2, 11b reserved), R (6, shall be 0) and SP (7, Sample Present: the same for all channels of one audio sample).
//!
//! **Defined here** (IEC 60958, CTA-861 and the other standards the tables refer to are not in hand): an audio block is 192 frames (the block start code 00b of channel 1 comes
//! every 192nd frame), the parity bit P is the even parity over the 24 audio bits, V, U and C, the test signal and the channel status bits of the generator.
//!
//! **INFOFRAME SDP** (2.2.5.12): an Audio InfoFrame uses the v1.2 header (HB1 = 80h + 04h, HB2 = 1Bh, HB3 = 12h << 2: 28 data bytes), every other CTA InfoFrame the v1.3 header
//! (HB1 = 80h + type, HB2 = 1Dh, HB3 = 13h << 2: 30 data bytes, HB0 = 00h); the CTA payload bytes 1 .. N are DB0 .. DB[N-1], unused bytes are zero. The bodies of the AVI (13 bytes), Audio
//! (10 bytes) and SPD (25 bytes) InfoFrames follow the bit layouts HDMI 1.4 prints (Tables 8-1 .. 8-9, 8.2.4: CTA-861-G itself is not in hand), so the reserved bits are those.

use crate::rules::Rule;
use crate::sdp::Sdp;

pub const BLOCK_FRAMES: usize = 192;

pub mod coding {
    /// IEC 60958-like L-PCM / IEC 61937 up to 6.144 Mbps, IEC 61937 above that, L-PCM 3D audio, One Bit audio, DST audio (HB3 bits 7:4).
    pub const LPCM: u8 = 0;
    pub const HBR: u8 = 1;
    pub const LPCM_3D: u8 = 2;
    pub const ONE_BIT: u8 = 3;
    pub const DST: u8 = 4;
}

/// The 24-bit sample of frame `k`, channel `ch` of the test signal (defined here).
pub fn sample(k: usize, ch: usize) -> u32 {
    ((k as u32).wrapping_mul(0x01_0203).wrapping_add((ch as u32) * 0x0f_0f0f).wrapping_add(0x12_3456)) & 0xff_ffff
}

/// The channel status bit C of frame `k`, channel `ch` (defined here).
pub fn cbit(k: usize, ch: usize) -> bool {
    (k + ch).is_multiple_of(7)
}

/// One IEC 60958-like sub-frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sub {
    pub sample: u32,
    pub v: bool,
    pub u: bool,
    pub c: bool,
    pub p: bool,
    pub pr: u8,
    pub r: bool,
    pub sp: bool,
}

impl Sub {
    /// The even parity of the audio bits, V, U and C.
    pub fn parity(sample: u32, v: bool, u: bool, c: bool) -> bool {
        ((sample & 0xff_ffff).count_ones() + u32::from(v) + u32::from(u) + u32::from(c)) % 2 == 1
    }

    pub fn bytes(&self) -> [u8; 4] {
        [self.sample as u8, (self.sample >> 8) as u8, (self.sample >> 16) as u8, u8::from(self.v) | u8::from(self.u) << 1 | u8::from(self.c) << 2 | u8::from(self.p) << 3 | (self.pr & 3) << 4 | u8::from(self.r) << 6 | u8::from(self.sp) << 7]
    }

    pub fn from_bytes(b: [u8; 4]) -> Sub {
        Sub { sample: u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16, v: b[3] & 1 != 0, u: b[3] & 2 != 0, c: b[3] & 4 != 0, p: b[3] & 8 != 0, pr: (b[3] >> 4) & 3, r: b[3] & 0x40 != 0, sp: b[3] & 0x80 != 0 }
    }
}

/// Stereo frame `k` of the generator: channel 1 is sub-frame 1 (PR 00b at the start of a block, else 01b), channel 2 sub-frame 2 (10b).
pub fn frame(k: usize) -> [Sub; 2] {
    let mk = |ch: usize| {
        let (s, c) = (sample(k, ch), cbit(k, ch));
        Sub { sample: s, v: false, u: false, c, p: Sub::parity(s, false, false, c), pr: if ch == 1 { 2 } else if k.is_multiple_of(BLOCK_FRAMES) { 0 } else { 1 }, r: false, sp: true }
    };
    [mk(0), mk(1)]
}

/// An Audio_Stream SDP header: packet id, 02h, HB2 (3DChannelCount | OneBit_DST_Double_Rate << 5 | reserved), HB3 (ChannelCount | reserved << 3 | coding << 4).
pub fn stream_header(id: u8, coding: u8, channel_count: u8) -> [u8; 4] {
    [id, 0x02, 0, (channel_count & 7) | (coding & 15) << 4]
}

/// The Audio_Stream SDP carrying the four stereo frames `4 n .. 4 n + 3` (`fault` hooks for the negative tests).
pub fn stream_sdp(n: usize) -> Sdp {
    stream_sdp_with(n, |_, _, s| s)
}

/// The same with a per-sub-frame edit `f(frame in the packet, channel, sub-frame)`.
pub fn stream_sdp_with(n: usize, f: impl Fn(usize, usize, Sub) -> Sub) -> Sdp {
    let mut p = vec![];
    for s in 0..4 {
        let fr = frame(4 * n + s);
        for (c, sub) in fr.iter().enumerate() {
            p.extend_from_slice(&f(s, c, *sub).bytes());
        }
    }
    Sdp::new(stream_header(0, coding::LPCM, 1), &p)
}

/// The state of the Audio_Stream rules across packets: the frame counter of the block structure.
#[derive(Default)]
pub struct AudioChk {
    pub viol: Vec<(Rule, String)>,
    /// Frames seen since the first packet (the position in the 192-frame block).
    frames: usize,
    pub packets: u64,
    /// The Audio_Stream coding type of the last packet (for the InfoFrame cross check).
    pub last_coding: Option<u8>,
}

impl AudioChk {
    pub fn new() -> AudioChk {
        AudioChk::default()
    }

    fn v(&mut self, r: Rule, m: String) {
        if !crate::mutation::off(r.id()) {
            self.viol.push((r, m));
        }
    }

    /// Judge an Audio_Stream SDP (header and, for the 2-channel layout with IEC 60958-like coding, the sub-frames).
    pub fn stream(&mut self, s: &Sdp) {
        let h = s.header;
        if h[1] != 0x02 {
            return;
        }
        self.packets += 1;
        let coding = h[3] >> 4;
        self.last_coding = Some(coding);
        // the header fields are the SDP header rule's (DP-Q1)
        // the payload of the 2-channel layout: IEC 60958-like coding only
        if !matches!(coding, coding::LPCM | coding::HBR) || (h[3] & 7) > 1 || s.payload.len() < 32 {
            // the packet still carries its four frames' worth of time: the block position keeps counting
            self.frames += 4;
            return;
        }
        let subs: Vec<Sub> = (0..8).map(|i| Sub::from_bytes([s.payload[4 * i], s.payload[4 * i + 1], s.payload[4 * i + 2], s.payload[4 * i + 3]])).collect();
        for fr in 0..4 {
            let k = self.frames + fr;
            let (a, b) = (subs[2 * fr], subs[2 * fr + 1]);
            for (ch, x) in [a, b].iter().enumerate() {
                if x.r || x.pr == 3 {
                    self.v(Rule::AudioSubframe, format!("frame {k} channel {}: byte 3 {:02x}: {}", ch + 1, x.bytes()[3], if x.r { "reserved bit 6 set" } else { "preamble code 11b is reserved" }));
                }
                if x.p != Sub::parity(x.sample, x.v, x.u, x.c) {
                    self.v(Rule::AudioParity, format!("frame {k} channel {}: parity bit {} for the sample {:06x} V {} U {} C {}", ch + 1, u8::from(x.p), x.sample, u8::from(x.v), u8::from(x.u), u8::from(x.c)));
                }
            }
            if a.sp != b.sp {
                self.v(Rule::AudioSubframe, format!("frame {k}: Sample Present differs between the channels"));
            }
            // PR: channel 1 starts a block every BLOCK_FRAMES frames (00b) and is sub-frame 1 (01b) otherwise, channel 2 is sub-frame 2 (10b)
            let want1 = if k.is_multiple_of(crate::mutation::limu("Q_block", BLOCK_FRAMES as u64) as usize) { 0 } else { 1 };
            if a.pr != want1 || b.pr != 2 {
                self.v(Rule::AudioPreamble, format!("frame {k}: preamble codes {}b / {}b, {}b / 10b expected", a.pr, b.pr, want1));
            }
        }
        self.frames += 4;
    }
}

// ---- InfoFrames -------------------------------------------------------------------------------------------------------------------------

/// CTA InfoFrame types.
pub mod iftype {
    pub const VSI: u8 = 1;
    pub const AVI: u8 = 2;
    pub const SPD: u8 = 3;
    pub const AUDIO: u8 = 4;
}

/// The CTA payload length of the InfoFrames whose body the models know (AVI v2 13, Audio 10, SPD 25).
pub fn body_len(ty: u8) -> Option<usize> {
    match ty {
        iftype::AVI => Some(13),
        iftype::AUDIO => Some(10),
        iftype::SPD => Some(25),
        _ => None,
    }
}

/// The AVI InfoFrame body, PB1 .. PB13 (HDMI 1.4 Tables 8-1 .. 8-6): Y, A0, B, S, C, M, R, ITC, EC, Q, SC, VIC, YQ, CN, PR and the bar information.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Avi {
    pub y: u8,
    pub a0: bool,
    pub b: u8,
    pub s: u8,
    pub c: u8,
    pub m: u8,
    pub r: u8,
    pub itc: bool,
    pub ec: u8,
    pub q: u8,
    pub sc: u8,
    pub vic: u8,
    pub yq: u8,
    pub cn: u8,
    pub pr: u8,
    pub bars: [u16; 4],
}

impl Avi {
    pub fn data(&self) -> [u8; 13] {
        let b = self.bars;
        [
            (self.y & 3) << 5 | u8::from(self.a0) << 4 | (self.b & 3) << 2 | (self.s & 3),
            (self.c & 3) << 6 | (self.m & 3) << 4 | (self.r & 15),
            u8::from(self.itc) << 7 | (self.ec & 7) << 4 | (self.q & 3) << 2 | (self.sc & 3),
            self.vic & 0x7f,
            (self.yq & 3) << 6 | (self.cn & 3) << 4 | (self.pr & 15),
            b[0] as u8,
            (b[0] >> 8) as u8,
            b[1] as u8,
            (b[1] >> 8) as u8,
            b[2] as u8,
            (b[2] >> 8) as u8,
            b[3] as u8,
            (b[3] >> 8) as u8,
        ]
    }
}

/// The Audio InfoFrame body, PB1 .. PB10 (HDMI 1.4 Tables 8-7 .. 8-9): CT, CC, SS, SF, CA, DM_INH, LSV, LFEPBL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioIf {
    pub ct: u8,
    pub cc: u8,
    pub ss: u8,
    pub sf: u8,
    pub ca: u8,
    pub dm_inh: bool,
    pub lsv: u8,
    pub lfepbl: u8,
}

impl AudioIf {
    pub fn data(&self) -> [u8; 10] {
        [(self.ct & 15) << 4 | (self.cc & 7), (self.sf & 7) << 2 | (self.ss & 3), 0, self.ca, u8::from(self.dm_inh) << 7 | (self.lsv & 15) << 3 | (self.lfepbl & 3), 0, 0, 0, 0, 0]
    }
}

/// The SPD InfoFrame body: vendor name (8), product description (16), source device information (1), PB1 .. PB25.
pub fn spd(vendor: &str, product: &str, sdi: u8) -> [u8; 25] {
    let mut d = [0u8; 25];
    for (i, b) in vendor.bytes().take(8).enumerate() {
        d[i] = b;
    }
    for (i, b) in product.bytes().take(16).enumerate() {
        d[8 + i] = b;
    }
    d[24] = sdi;
    d
}

/// The INFOFRAME SDP carrying the CTA InfoFrame of `ty` with payload bytes `body` (the Audio InfoFrame as SDP v1.2 with packet id `pid`, every other InfoFrame as v1.3 with id 0).
pub fn infoframe_sdp(pid: u8, ty: u8, body: &[u8]) -> Sdp {
    if ty == iftype::AUDIO {
        let mut p = body.to_vec();
        p.resize(28, 0);
        Sdp::new([pid, 0x80 + ty, 0x1b, 0x12 << 2], &p)
    } else {
        let mut p = body.to_vec();
        p.resize(30, 0);
        Sdp::new([0, 0x80 + ty, 0x1d, 0x13 << 2], &p)
    }
}

/// The InfoFrame rules over an INFOFRAME SDP (HB1 >= 80h): the header of its version, the zero padding behind the CTA payload and the reserved bits of the bodies that are known.
pub fn check_infoframe(s: &Sdp) -> Vec<(Rule, String)> {
    let mut v = vec![];
    let h = s.header;
    if h[1] < 0x80 {
        return v;
    }
    let ty = h[1] - 0x80;
    let n = if ty == iftype::AUDIO { 28usize } else { 30usize };
    let p = &s.payload;
    if let Some(l) = body_len(ty) {
        if p.len() < n || p[l..n.min(p.len())].iter().any(|&b| b != 0) || p[n.min(p.len())..].iter().any(|&b| b != 0) {
            v.push((Rule::InfoFrameBody, format!("type {ty:02x}: the bytes behind the {l} byte CTA payload (up to the {n} data bytes) are not zero")));
        }
    } else if p.len() < n || p[n.min(p.len())..].iter().any(|&b| b != 0) {
        v.push((Rule::InfoFrameBody, format!("type {ty:02x}: the bytes behind the {n} data bytes are not zero")));
    }
    // reserved bits of the known bodies (HDMI 1.4 Tables 8-2 .. 8-9)
    let bit = |i: usize, m: u8| p.get(i).is_some_and(|b| b & m != 0);
    match ty {
        iftype::AVI if bit(0, 0x80) || bit(3, 0x80) => v.push((Rule::InfoFrameReserved, "AVI InfoFrame: reserved bit 7 of PB1 or PB4 is set".into())),
        iftype::AUDIO if bit(0, 0x08) || bit(1, 0xe0) || bit(2, 0xff) || bit(4, 0x04) => v.push((Rule::InfoFrameReserved, "Audio InfoFrame: a reserved bit (PB1 bit 3, PB2 bits 7:5, PB3, PB5 bit 2) is set".into())),
        iftype::SPD if p.iter().take(24).any(|b| *b >= 0x80) => v.push((Rule::InfoFrameReserved, "SPD InfoFrame: a vendor name or product description byte is not 7-bit ASCII".into())),
        _ => {}
    }
    v
}

/// The Audio InfoFrame against the Audio_Stream SDP it describes (DP2 2.2.5.12.1): for One Bit and DST audio the Channel Count and Coding Type of the InfoFrame are cleared ("Refer to
/// Stream Header"), and the Audio InfoFrame is all zeros when the stream header carries the control information instead.
pub fn check_audio_pair(stream_coding: u8, info: &Sdp) -> Vec<(Rule, String)> {
    if info.header[1] != 0x80 + iftype::AUDIO || info.payload.len() < 2 {
        return vec![];
    }
    let (cc, ct) = (info.payload[0] & 7, info.payload[0] >> 4);
    if matches!(stream_coding, coding::ONE_BIT | coding::DST) && (cc != 0 || ct != 0) {
        return vec![(Rule::AudioInfoRef, format!("Audio InfoFrame CC {cc} CT {ct:x} for coding type {stream_coding:x} audio: both are cleared to refer to the Audio_Stream header"))];
    }
    vec![]
}
