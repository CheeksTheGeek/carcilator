// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative and one clean twin per link rule: `build(rule, bad)` returns the stream that violates exactly `rule` (bad) or the minimally different compliant
//! stream. The exhaustive `match` makes a rule without a negative a compile error; the test asserts the bad stream yields exactly that rule.
mod common;
use common::*;
use hdmi::checker::{CheckCfg, LinkMode};
use hdmi::infoframe::{AudioIf, Avi, Vsi};
use hdmi::packet::{AudioSub, Packet};
use hdmi::rules::Rule;
use hdmi::source::{Raster, Source, SourceCfg};
use hdmi::stream::{Stream, Triple};
use hdmi::tmds::{self, VideoEnc};

fn nib_island(s: &mut Stream, pk: &[[[u8; 3]; 32]]) {
    s.control(4, 0, true, true);
    s.preamble(true, true, true);
    s.island_guard(true, true);
    for p in pk {
        s.packet_nibbles(p, true, true);
    }
    s.island_guard(true, true);
}

/// lead + one island with `p` + tail
fn one(p: Packet) -> Vec<Triple> {
    pk_stream(&[p])
}

fn avi_pkt() -> Packet {
    Avi::default().to_packet()
}

/// A GCP stream with an active VSYNC edge `k` characters before the packet's last character.
fn gcp_after_edge(p: Packet, x: usize) -> Vec<Triple> {
    let mut s = Stream::new();
    s.control(10, 0, true, true);
    s.control(1, 0, true, false); // VSYNC becomes active (negative polarity: level low)
    s.control(x, 0, true, false);
    s.preamble(true, true, false);
    s.island(&[p], true, false);
    tail(&mut s);
    s.v
}

fn frames_pattern(mut cfg: SourceCfg, per_frame: &[&dyn Fn(&mut SourceCfg)], n: usize) -> Vec<Triple> {
    let mut s = Source::new(cfg);
    let mut out = Vec::new();
    for i in 0..n {
        per_frame[i % per_frame.len()](s.cfg_mut());
        out.extend(s.next_frame());
    }
    cfg = *s.cfg();
    let _ = cfg;
    out
}

fn build(r: Rule, bad: bool) -> (Vec<Triple>, CheckCfg) {
    let mut cc = hdmi_cfg();
    let v: Vec<Triple> = match r {
        Rule::ControlChar => {
            let mut s = lead();
            if bad {
                s.v.push([junk(); 3]);
            } else {
                s.ctl1(0, true, true);
            }
            isl(&mut s, &[Packet::null()]);
            tail(&mut s);
            s.v
        }
        Rule::VideoChar => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            vid(&mut s, 8);
            let n = s.len();
            if bad {
                s.v[n - 5][0] = junk();
            }
            tail(&mut s);
            s.v
        }
        Rule::VideoBalance => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            s.control(4, 0, true, true);
            s.preamble(false, true, true);
            s.video_guard();
            let at = s.len();
            s.video(&[[0, 0, 0], [0, 0, 0]]);
            if bad {
                s.v[at][0] = VideoEnc { cnt: -3 }.encode(0);
            }
            tail(&mut s);
            s.v
        }
        Rule::Terc4Char => {
            let mut s = lead();
            s.control(4, 0, true, true);
            s.preamble(true, true, true);
            let at = s.len();
            s.island(&[Packet::null()], true, true);
            if bad {
                s.v[at + 2 + 5][1] = junk();
            }
            tail(&mut s);
            s.v
        }
        Rule::MinControl => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            s.control(if bad { 3 } else { 4 }, 0, true, true);
            s.preamble(false, true, true);
            s.video_guard();
            s.video(&[[1, 2, 3]; 4]);
            tail(&mut s);
            s.v
        }
        Rule::Preamble => {
            let mut s = lead();
            s.control(if bad { 5 } else { 4 }, 0, true, true);
            s.control(if bad { 7 } else { 8 }, tmds::CTL_ISLAND, true, true);
            s.island(&[Packet::null()], true, true);
            tail(&mut s);
            s.v
        }
        Rule::StrayIslandPreamble => {
            let mut s = lead();
            s.control(4, 0, true, true);
            s.control(8, if bad { tmds::CTL_ISLAND } else { 0 }, true, true);
            tail(&mut s);
            s.v
        }
        Rule::ExtendedControl => {
            cc.ext_gap_chars = 200;
            let mut s = Stream::new();
            s.control(10, 0, true, true);
            for _ in 0..10 {
                s.control(if bad { 23 } else { 24 }, 0, true, true);
                s.preamble(true, true, true);
                s.island(&[Packet::null()], true, true);
            }
            s.v
        }
        Rule::EncEn => {
            let mut s = lead();
            s.control(4, if bad { tmds::CTL_ENC_EN } else { 0 }, true, true);
            tail(&mut s);
            s.v
        }
        Rule::VideoGuard => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            s.control(4, 0, true, true);
            s.preamble(false, true, true);
            s.v.push(tmds::VIDEO_GUARD);
            if !bad {
                s.v.push(tmds::VIDEO_GUARD);
            }
            s.video(&[[1, 2, 3]; 4]);
            tail(&mut s);
            s.v
        }
        Rule::IslandLeadGuard => {
            let mut s = lead();
            s.control(4, 0, true, true);
            s.preamble(true, true, true);
            let g = [tmds::island_guard_ch0(true, true), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
            s.v.push(g);
            if !bad {
                s.v.push(g);
            }
            s.packet(&Packet::null(), true, true);
            s.island_guard(true, true);
            tail(&mut s);
            s.v
        }
        Rule::IslandTrailGuard => {
            let mut s = lead();
            s.control(4, 0, true, true);
            s.preamble(true, true, true);
            s.island_guard(true, true);
            s.packet(&Packet::null(), true, true);
            let g = [tmds::island_guard_ch0(true, true), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
            s.v.push(g);
            if !bad {
                s.v.push(g);
            }
            tail(&mut s);
            s.v
        }
        Rule::IslandPackets => {
            let mut s = lead();
            isl(&mut s, &vec![Packet::null(); if bad { 19 } else { 18 }]);
            tail(&mut s);
            s.v
        }
        Rule::IslandWhole => {
            let mut s = lead();
            s.control(4, 0, true, true);
            s.preamble(true, true, true);
            s.island_guard(true, true);
            s.packet(&Packet::null(), true, true);
            if bad {
                let mut p2 = Stream::new();
                p2.packet(&Packet::null(), true, true);
                s.v.extend(&p2.v[..8]);
            }
            s.island_guard(true, true);
            tail(&mut s);
            s.v
        }
        Rule::PacketStart => {
            let mut s = lead();
            let mut n = Packet::null().nibbles();
            if bad {
                n[5][0] &= !8;
            }
            nib_island(&mut s, &[n]);
            tail(&mut s);
            s.v
        }
        Rule::IslandPerFields => {
            cc.avi_required = false;
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.avi = None;
            let on = |c: &mut SourceCfg| c.gcp = true;
            let off = |c: &mut SourceCfg| c.gcp = false;
            // islands in every other field are enough; two empty fields in a row are not
            if bad { frames_pattern(cfg, &[&on, &off, &off], 9) } else { frames_pattern(cfg, &[&on, &off], 9) }
        }
        Rule::DviNoIsland => {
            cc.mode = LinkMode::Dvi;
            let mut s = lead();
            if bad {
                isl(&mut s, &[Packet::null()]);
            }
            s.control(4, 0, true, true);
            s.video(&[[1, 2, 3]; 4]);
            tail(&mut s);
            s.v
        }
        Rule::DviNoGuard => {
            cc.mode = LinkMode::Dvi;
            let mut s = lead();
            s.control(4, 0, true, true);
            if bad {
                s.preamble(false, true, true);
                s.video_guard();
            }
            s.video(&[[1, 2, 3]; 4]);
            tail(&mut s);
            s.v
        }
        Rule::HdmiNeedsGuard => {
            let mut s = lead();
            s.control(4, 0, true, true);
            if !bad {
                s.preamble(false, true, true);
                s.video_guard();
            }
            s.video(&[[1, 2, 3]; 4]);
            tail(&mut s);
            s.v
        }
        Rule::HeaderParity => {
            let mut s = lead();
            let p = Packet::null();
            nib_island(&mut s, &[p.nibbles_with(p.header_parity() ^ if bad { 0x10 } else { 0 }, [0; 4])]);
            tail(&mut s);
            s.v
        }
        Rule::SubpacketParity => {
            let mut s = lead();
            let p = Packet::null();
            nib_island(&mut s, &[p.nibbles_with(0, [0, 0, if bad { 0x04 } else { 0 }, 0])]);
            tail(&mut s);
            s.v
        }
        Rule::NullPacket => {
            let mut p = Packet::null();
            if bad {
                p.sb[1][3] = 1;
            }
            one(p)
        }
        Rule::InfoFrameType => one(if bad { Packet::infoframe(0x87, 1, &[1, 2, 3]) } else { Packet::infoframe(0x83, 1, &[1, 2, 3]) }),
        Rule::InfoFrameChecksum => {
            let mut p = avi_pkt();
            if bad {
                p.sb[0][2] ^= 1;
            }
            one(p)
        }
        Rule::InfoFrameLength => {
            let mut p = Packet::infoframe(0x83, 1, &[7; 27]);
            if bad {
                p.hb[2] = 28;
            }
            one(p)
        }
        Rule::AviFormat => one(Packet::infoframe(0x82, if bad { 1 } else { 2 }, &Avi::default().data())),
        Rule::AudioIfFormat => one(AudioIf { ct: u8::from(bad), ..Default::default() }.to_packet()),
        Rule::VsiFormat => one(Vsi { format: 1, hdmi_vic: if bad { 9 } else { 3 }, ..Default::default() }.to_packet()),
        Rule::AcrFormat => {
            let mut p = Packet::acr(6144, 25200);
            if bad {
                p.sb[0][0] = 1;
            }
            one(p)
        }
        Rule::AudioSampleFormat => one(audio_pkt(false, [false; 4], 2).with_present(if bad { 0b0101 } else { 0b0011 })),
        Rule::GcpFormat => {
            let mut p = Packet::gcp(false, false, 0, 0, false);
            if bad {
                p.sb[2][3] = 1;
            }
            one(p)
        }
        Rule::GamutFormat => one(Packet::gamut(false, true, if bad { 5 } else { 0 }, 3, 3, 3, &[1; 28])),
        Rule::MpegIfFormat => one(if bad { Packet::infoframe(hdmi::packet::ty::IF_MPEG, 2, &[0, 0, 0, 0, 0x11, 0, 0, 0, 0, 0]) } else { hdmi::source::default_mpeg() }),
        Rule::AcpFormat => one(if bad { Packet::acp(1, &[0, 7, 0]) } else { hdmi::source::default_acp() }),
        Rule::IsrcFormat => {
            let (a, b) = hdmi::source::default_isrc();
            let a = if bad { Packet::isrc1(true, true, 3, &[0; 16]) } else { a };
            pk_stream(&[a, b])
        }
        Rule::IsrcSequence => {
            let (a, b) = hdmi::source::default_isrc();
            if bad { pk_stream(&[a, avi_pkt()]) } else { pk_stream(&[a, b]) }
        }
        Rule::AiRequired => {
            cc.supports_ai = Some(!bad);
            one(hdmi::source::default_acp())
        }
        Rule::AudioParity => {
            let mut p = audio_pkt(false, [false; 4], 2);
            if bad {
                p.sb[0][6] ^= 8;
            }
            one(p)
        }
        Rule::AcrN => {
            cc.fs_hz = Some(48_000);
            if bad { one(Packet::acr(4095, 16797)) } else { one(Packet::acr(4096, 16800)) }
        }
        Rule::AcrCts => {
            cc.fs_hz = Some(48_000);
            one(Packet::acr(4096, if bad { 16803 } else { 16802 }))
        }
        Rule::AcrRate => {
            cc.fs_hz = Some(48_000);
            cc.nominal_n = Some(4096);
            let mut s = lead();
            isl(&mut s, &[audio_pkt(false, [false; 4], 1)]);
            if bad {
                s.control(34_000, 0, true, true);
            } else {
                s.control(20_000, 0, true, true);
                isl(&mut s, &[Packet::acr(4096, 16800)]);
                s.control(33_000, 0, true, true);
            }
            s.v
        }
        Rule::ChannelStatusFs => {
            cc.fs_hz = Some(48_000);
            let code: [bool; 4] = if bad { [true; 4] } else { [false, true, false, false] };
            let mut pk = Vec::new();
            for k in 0..7 {
                let mut cl = [false; 4];
                for (i, c) in cl.iter_mut().enumerate() {
                    let f = k * 4 + i;
                    if (24..28).contains(&f) {
                        *c = code[f - 24];
                    }
                }
                pk.push(audio_pkt(k == 0, cl, 4));
            }
            let mut s = lead();
            for p in pk {
                isl(&mut s, &[p]);
            }
            tail(&mut s);
            s.v
        }
        Rule::GcpAvmuteWindow => gcp_after_edge(Packet::gcp(true, false, 0, 0, false), if bad { 343 } else { 342 }),
        Rule::GcpDepthFields => one(Packet::gcp(false, false, if bad { 3 } else { 4 }, 0, false)),
        Rule::GcpPhase => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            vid(&mut s, 40);
            isl(&mut s, &[Packet::gcp(false, false, 5, if bad { 2 } else { 0 }, false)]);
            tail(&mut s);
            s.v
        }
        Rule::GcpDefaultPhase => {
            let mut s = lead();
            isl(&mut s, &[Packet::null()]);
            vid(&mut s, if bad { 41 } else { 40 });
            isl(&mut s, &[Packet::gcp(false, false, 5, 0, true)]);
            tail(&mut s);
            s.v
        }
        Rule::GcpCadence => {
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.gcp = true;
            cfg.gcp_cd24 = true;
            let on = |c: &mut SourceCfg| c.gcp = true;
            let off = |c: &mut SourceCfg| c.gcp = false;
            if bad { frames_pattern(cfg, &[&on, &on, &off, &off], 8) } else { frames_pattern(cfg, &[&on], 8) }
        }
        Rule::DeepColorSupported => {
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.depth = hdmi::deepcolor::Depth::D30;
            cfg.gcp = true;
            cc.sink_depths = Some(if bad { [false, true, false] } else { [true, false, false] });
            frames_of(cfg, 5)
        }
        Rule::AviCadence => {
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.gcp = true;
            let on = |c: &mut SourceCfg| c.avi = Some(Avi::default());
            let off = |c: &mut SourceCfg| c.avi = None;
            if bad { frames_pattern(cfg, &[&on, &off, &off], 9) } else { frames_pattern(cfg, &[&on, &off], 9) }
        }
        Rule::AudioIfCadence => {
            cc = full_check_cfg();
            let cfg = full_cfg();
            let on = |c: &mut SourceCfg| c.audio_if = Some(AudioIf { cc: 1, ..Default::default() });
            let off = |c: &mut SourceCfg| c.audio_if = None;
            if bad { frames_pattern(cfg, &[&on, &off, &off], 36) } else { frames_pattern(cfg, &[&on, &off], 36) }
        }
        Rule::VsiCadence => {
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.vsi = Some(Vsi { format: 1, hdmi_vic: 1, ..Default::default() });
            let on = |c: &mut SourceCfg| c.vsi = Some(Vsi { format: 1, hdmi_vic: 1, ..Default::default() });
            let off = |c: &mut SourceCfg| c.vsi = None;
            if bad { frames_pattern(cfg, &[&on, &off, &off], 9) } else { frames_pattern(cfg, &[&on, &off], 9) }
        }
        Rule::PixelRepetition => {
            let mut cfg = SourceCfg::new(Raster::tiny());
            cfg.pr = 1;
            cfg.avi_pr = if bad { Some(2) } else { None };
            frames_of(cfg, 5)
        }
    };
    (v, cc)
}

trait WithPresent {
    fn with_present(self, present: u8) -> Packet;
}
impl WithPresent for Packet {
    fn with_present(mut self, present: u8) -> Packet {
        self.hb[1] = (self.hb[1] & !0xF) | present;
        self
    }
}

#[test]
fn every_rule_has_a_negative_caught_by_exactly_that_rule_and_a_clean_twin() {
    let mut n = 0;
    for r in Rule::ALL {
        let (bad, cc) = build(*r, true);
        let got = rules_of(&bad, cc);
        assert_eq!(got, vec![*r], "{}: the negative must be caught by exactly its rule", r.id());
        let (good, cc) = build(*r, false);
        let c = check(&good, cc);
        assert!(c.violations.is_empty(), "{}: the clean twin raised {:?}", r.id(), c.violations.iter().take(4).collect::<Vec<_>>());
        n += 1;
    }
    println!("link rules with a negative and a clean twin: {n}");
    assert_eq!(n, Rule::ALL.len());
}

#[test]
fn island_with_no_packet_is_also_i1() {
    let mut s = lead();
    s.control(4, 0, true, true);
    s.preamble(true, true, true);
    s.island(&[], true, true);
    tail(&mut s);
    assert_eq!(rules_of(&s.v, hdmi_cfg()), vec![Rule::IslandPackets]);
}

#[test]
fn channel_status_code_valid_but_wrong_rate_is_a5() {
    let mut s = lead();
    for k in 0..7 {
        let mut cl = [false; 4];
        for (i, c) in cl.iter_mut().enumerate() {
            let f = k * 4 + i;
            if (24..28).contains(&f) {
                *c = [false, false, false, false][f - 24]; // 44.1 kHz
            }
        }
        isl(&mut s, &[audio_pkt(k == 0, cl, 4)]);
    }
    tail(&mut s);
    let mut cc = hdmi_cfg();
    cc.fs_hz = Some(48_000);
    assert_eq!(rules_of(&s.v, cc), vec![Rule::ChannelStatusFs]);
    let _ = AudioSub::default();
}
