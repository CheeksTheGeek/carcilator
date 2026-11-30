// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
use hdmi::checker::{CheckCfg, Checker, LinkMode};
use hdmi::infoframe::{AudioIf, Avi};
use hdmi::packet::{AudioSub, Packet};
use hdmi::rules::Rule;
use hdmi::source::{AudioCfg, Raster, Source, SourceCfg, default_sample};
use hdmi::stream::{Stream, Triple};

/// One TMDS clock at 25.2 MHz in ps.
pub const CLK_PS: u64 = 39_683;

pub fn frames_of(cfg: SourceCfg, frames: usize) -> Vec<Triple> {
    let mut s = Source::new(cfg);
    (0..frames).flat_map(|_| s.next_frame()).collect()
}

pub fn check(chars: &[Triple], cc: CheckCfg) -> Checker {
    let mut c = Checker::new(cc);
    for (i, t) in chars.iter().enumerate() {
        c.step(i as u64 * CLK_PS, *t);
    }
    c
}

pub fn rules_of(chars: &[Triple], cc: CheckCfg) -> Vec<Rule> {
    check(chars, cc).rules()
}

pub fn hdmi_cfg() -> CheckCfg {
    let mut c = CheckCfg::new(25_200_000);
    c.mode = LinkMode::Hdmi;
    c
}

pub fn audio_cfg() -> AudioCfg {
    AudioCfg { fs_hz: 48_000, n: 6144, sample: default_sample }
}

/// A source with every feature of the checker switched on: AVI, Audio InfoFrame, GCP, audio.
pub fn full_cfg() -> SourceCfg {
    let mut c = SourceCfg::new(Raster::tiny());
    c.audio = Some(AudioCfg { fs_hz: 48_000, n: 4096, sample: default_sample });
    c.audio_if = Some(AudioIf { cc: 1, ..Default::default() });
    c.gcp = true;
    c.gcp_cd24 = true;
    c.avi = Some(Avi::default());
    c
}

pub fn full_check_cfg() -> CheckCfg {
    let mut c = hdmi_cfg();
    c.fs_hz = Some(48_000);
    c.nominal_n = Some(4096);
    c
}

// ---- hand-built streams for the structure rules ----

/// A 10-bit value that is not a control, TERC4, video or guard character.
pub fn junk() -> u16 {
    use hdmi::tmds;
    (0..1024u16)
        .find(|&c| !tmds::is_video_char(c) && tmds::decode_control(c).is_none() && tmds::decode_terc4(c).is_none() && c != tmds::ISLAND_GUARD && !tmds::VIDEO_GUARD.contains(&c))
        .expect("a junk character")
}

/// A long first control period (not judged: the tracker has not seen a period boundary yet).
pub fn lead() -> Stream {
    let mut s = Stream::new();
    s.control(30, 0, true, true);
    s
}

pub fn isl(s: &mut Stream, pk: &[Packet]) {
    s.control(4, 0, true, true);
    s.preamble(true, true, true);
    s.island(pk, true, true);
}

pub fn vid(s: &mut Stream, n: usize) {
    s.control(4, 0, true, true);
    s.preamble(false, true, true);
    s.video_guard();
    let px: Vec<[u8; 3]> = (0..n).map(|i| [i as u8 * 3, i as u8 * 5 + 1, 255 - i as u8]).collect();
    s.video(&px);
}

pub fn tail(s: &mut Stream) {
    s.control(40, 0, true, true);
}

/// A clean stream: island with a Null packet, video, control.
pub fn clean() -> Stream {
    let mut s = lead();
    isl(&mut s, &[Packet::null()]);
    vid(&mut s, 8);
    tail(&mut s);
    s
}

pub fn pk_stream(pk: &[Packet]) -> Vec<Triple> {
    let mut s = lead();
    isl(&mut s, pk);
    tail(&mut s);
    s.v
}

pub fn audio_pkt(first: bool, cl: [bool; 4], n: usize) -> Packet {
    let mut subs = [AudioSub::default(); 4];
    for i in 0..4 {
        subs[i] = AudioSub { l: 0x1000 + i as u32, r: 0x2000 + i as u32, cl: cl[i], cr: cl[i], ..Default::default() };
    }
    let present = ((1u16 << n) - 1) as u8;
    Packet::audio_sample(false, present, 0, if first { 1 } else { 0 }, &subs)
}
