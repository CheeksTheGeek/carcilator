// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios of the V-series rules (128b/132b video mapping) and of the PHY mapping of the video stream (G4, G5, G6, G11).

#![allow(dead_code)]

use dp::Rule;
use dp::c128::{Fault128, Mode128};
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::sink::SinkCfg;
use dp::v128::*;
use std::collections::BTreeSet;

const MS: u64 = 1_000_000_000;

pub fn run(f: Fault, cfg: Cfg) -> BTreeSet<Rule> {
    let c = Cfg { fault: f, ..cfg };
    check_frame(&link_frame(&c, false), c.slots, cfg.pixel_rate_hz, cfg.audio_fs_hz).into_iter().map(|x| x.0).collect()
}

/// Train a `lanes` lane 128b/132b link, then send `nframes` Link Layer frames of video (with the video fault `vf`, the PHY fault `f`) through the PHY mapping (`Enc128`'s Video mode)
/// into the checker; returns the rules reported and the frames the receiver recovered.
pub fn phy(lanes: usize, f: Fault128, vf: Fault, nframes: usize) -> (BTreeSet<Rule>, Vec<Vec<C>>) {
    let cfg = Cfg { fault: vf, ..Default::default() };
    let mut l = Link::new128(SinkCfg { max_lanes: lanes as u8, ..Default::default() }, lanes);
    l.chk.v128 = Some(Cfg::default());
    l.plug(100 * MS);
    let _ = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    l.run_to(l.now + MS);
    l.enc128.fault = f;
    for _ in 0..nframes + 1 {
        l.enc128.video.extend(link_frame(&cfg, false));
    }
    l.enc128.set_mode(Mode128::Video);
    let mut guard = 0;
    while l.chk.v128_frames.len() < nframes && guard < 400 {
        l.run_to(l.now + 2 * MS);
        guard += 1;
    }
    l.finish();
    if !l.chk.rules().is_empty() {
        for v in &l.chk.viol {
            eprintln!("{} {:?} {}", v.rule.id(), v.rule, v.msg);
        }
    }
    (l.chk.rules(), l.chk.v128_frames.clone())
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    let f = match r {
        Rule::LinkFrame128 => Fault::LlcpReserved,
        Rule::UnallocatedZero128 => Fault::UnallocNonZero,
        Rule::PixelPacking128 => Fault::PadNonZero,
        Rule::VbidMapping128 => Fault::VbidHigh,
        Rule::SdpMapping128 => Fault::SdpParity,
        Rule::FreqAccuracy128 => Fault::AfreqOff,
        _ => unreachable!("not a V rule"),
    };
    run(f, Cfg::default())
}
