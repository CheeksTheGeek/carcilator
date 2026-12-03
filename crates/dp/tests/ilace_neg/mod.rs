// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The interlaced-video scenarios (rules DP-I1 .. DP-I4) shared by the negative tests (`negatives.rs`) and the exact-limit suite (`interlace.rs`).

#![allow(dead_code)]

use dp::Rule;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::{MlFault, Mode, SstCfg, Video};
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

pub const MS: u64 = 1_000_000_000;

/// The timing of the top field of a frame of `frame_lines` lines with `vh` active lines per field (the example of DP2 2.2.4.2: 25 lines -> Vertical Total 12, 26 -> 13; VHeight 9).
pub fn video(frame_lines: u16, vh: u16) -> Video {
    Video { vh, vstart: 2, ..Default::default() }.interlaced(frame_lines)
}

/// Train and run `ms` of video; the link for inspection.
pub fn run(interlace: u8, v: Video, fault: MlFault, ms: u64) -> Link {
    run_x(interlace, v, fault, [0, 0], ms)
}

/// The same with `extra` lines added to the top and the bottom field.
pub fn run_x(interlace: u8, v: Video, fault: MlFault, extra: [i32; 2], ms: u64) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg { video: v, interlace, fault, field_extra: extra, ..Default::default() });
    l.plug(100 * MS);
    let r = l.train(SrcCfg { max_lanes: 4, ..Default::default() });
    assert!(r.ok, "{:?}", r.log);
    l.enc.set_mode(Mode::Video);
    l.run_to(l.now + ms * MS);
    l.finish();
    l
}

pub fn rules(interlace: u8, v: Video, fault: MlFault) -> BTreeSet<Rule> {
    run(interlace, v, fault, 6).chk.rules()
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::InterlaceFlag => rules(1, video(25, 9), MlFault::IlaceFlagDrop),
        Rule::FieldId => rules(1, video(25, 9), MlFault::FieldIdStuck),
        Rule::FieldLines => rules(1, video(25, 9), MlFault::FieldLinesLong),
        Rule::InterlaceMsa => rules(1, Video { misc1: video(25, 9).misc1 | 2, ..video(25, 9) }, MlFault::None),
        _ => unreachable!("not an interlace rule"),
    }
}
