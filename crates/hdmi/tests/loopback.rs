// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Source -> checker (clean) and source -> sink (bit exact) over every feature of the source model.
mod common;
use common::*;
use hdmi::checker::LinkMode;
use hdmi::deepcolor::Depth;
use hdmi::infoframe::{AudioIf, Avi, Vsi};
use hdmi::sink::Sink;
use hdmi::source::{Raster, Source, SourceCfg, default_pixel, default_sample};

fn sink_of(chars: &[hdmi::stream::Triple]) -> Sink {
    let mut s = Sink::new();
    for c in chars {
        s.step(*c);
    }
    s
}

fn expect_frames(cfg: &SourceCfg, sink: &Sink, n: usize) {
    expect_frames_from(cfg, sink, 0, n)
}

fn expect_frames_from(cfg: &SourceCfg, sink: &Sink, from: usize, n: usize) {
    assert!(sink.frames.len() >= n, "frames {}", sink.frames.len());
    let mask = (1u32 << cfg.depth.bpc()) - 1;
    let rep = cfg.pr as u32 + 1;
    for k in from..n {
        let f = &sink.frames[k];
        assert_eq!(f.lines.len(), cfg.raster.vactive as usize, "frame {k} lines");
        for (y, line) in f.lines.iter().enumerate() {
            assert_eq!(line.len(), cfg.raster.hactive as usize);
            for (x, p) in line.iter().enumerate() {
                let e = (cfg.pixel)(x as u32 / rep, y as u32, k as u32);
                let want = [(e[0] as u32 & mask) as u16, (e[1] as u32 & mask) as u16, (e[2] as u32 & mask) as u16];
                assert_eq!(*p, want, "frame {k} y {y} x {x}");
            }
        }
    }
}

#[test]
fn plain_hdmi_source_is_clean_and_bit_exact() {
    let cfg = SourceCfg::new(Raster::tiny());
    let chars = frames_of(cfg, 6);
    let c = check(&chars, hdmi_cfg());
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    let s = sink_of(&chars);
    assert!(s.hdmi_mode);
    expect_frames(&cfg, &s, 5);
    assert_eq!(s.counts.faults + s.counts.bch_errors, 0);
    assert_eq!(s.avi, Some(Avi::default()));
}

#[test]
fn audio_source_is_clean_and_samples_arrive_in_order() {
    let cfg = full_cfg();
    let chars = frames_of(cfg, 40);
    let c = check(&chars, full_check_cfg());
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    let s = sink_of(&chars);
    assert!(s.audio.len() > 20 && s.counts.acr >= 3, "samples {} acr {}", s.audio.len(), s.counts.acr);
    for (i, (l, r)) in s.audio.iter().enumerate() {
        assert_eq!((*l, *r), default_sample(i as u64), "sample {i}");
    }
    // ACR: N as configured and CTS the true count of clocks
    for (n, cts) in &s.acr {
        assert_eq!(*n, 4096);
        assert!((16_700..=16_900).contains(cts), "CTS {cts}: 25.2 MHz * 4096 / (128 * 48 kHz) = 16800");
    }
    assert_eq!(s.audio_if, Some(AudioIf { cc: 1, ..Default::default() }));
    assert_eq!(s.gcp_cd, 4);
}

#[test]
fn deep_colour_round_trips() {
    for d in [Depth::D30, Depth::D36, Depth::D48] {
        let mut cfg = SourceCfg::new(Raster { hactive: 32, hfront: 16, hsync: 16, hback: 48, ..Raster::tiny() });
        cfg.depth = d;
        cfg.gcp = true;
        let chars = frames_of(cfg, 5);
        let mut cc = hdmi_cfg();
        cc.sink_depths = Some([true, true, true]);
        let c = check(&chars, cc);
        assert!(c.violations.is_empty(), "{d:?}: {:?}", c.violations.iter().take(5).collect::<Vec<_>>());
        let s = sink_of(&chars);
        assert_eq!(s.depth(), d);
        // frame 0 precedes the first General Control packet: the sink still assumes 24 bit colour
        expect_frames_from(&cfg, &s, 1, 4);
    }
}

#[test]
fn pixel_repetition_and_avi_pr() {
    let mut cfg = SourceCfg::new(Raster::tiny());
    cfg.pr = 1;
    let chars = frames_of(cfg, 5);
    let c = check(&chars, hdmi_cfg());
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    let s = sink_of(&chars);
    assert_eq!(s.avi.map(|a| a.pr), Some(1));
    expect_frames(&cfg, &s, 3);
}

#[test]
fn dvi_source_has_no_guard_bands_or_islands() {
    let mut cfg = SourceCfg::new(Raster::tiny());
    cfg.hdmi = false;
    let chars = frames_of(cfg, 4);
    let mut cc = hdmi_cfg();
    cc.mode = LinkMode::Dvi;
    let c = check(&chars, cc);
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    let s = sink_of(&chars);
    assert!(!s.hdmi_mode, "a sink stays in DVI mode until it sees a guard band or island (C.3)");
    expect_frames(&cfg, &s, 3);
    // the same stream is an error towards an HDMI sink
    assert!(rules_of(&chars, hdmi_cfg()).contains(&hdmi::rules::Rule::HdmiNeedsGuard));
}

#[test]
fn vga_frame_with_many_packets_per_island() {
    let mut cfg = SourceCfg::new(Raster::vga());
    cfg.audio = Some(hdmi::source::AudioCfg { fs_hz: 48_000, n: 6144, sample: default_sample });
    cfg.audio_if = Some(AudioIf::default());
    cfg.vsi = Some(Vsi { format: 1, hdmi_vic: 3, ..Default::default() });
    let mut s = Source::new(cfg);
    let chars: Vec<_> = (0..3).flat_map(|_| s.next_frame()).collect();
    assert_eq!(chars.len(), 3 * 800 * 525 + 22);
    let mut cc = full_check_cfg();
    cc.nominal_n = Some(6144);
    let c = check(&chars, cc);
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    let sk = sink_of(&chars);
    assert_eq!(sk.vsi, Some(Vsi { format: 1, hdmi_vic: 3, ..Default::default() }));
    assert!(sk.counts.audio > 100);
    expect_frames(&cfg, &sk, 2);
    let _ = default_pixel;
}
