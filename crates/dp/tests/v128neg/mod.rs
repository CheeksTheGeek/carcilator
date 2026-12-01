// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios of the V-series rules (128b/132b video mapping).

#![allow(dead_code)]

use dp::Rule;
use dp::v128::*;
use std::collections::BTreeSet;

pub fn run(f: Fault, cfg: Cfg) -> BTreeSet<Rule> {
    let c = Cfg { fault: f, ..cfg };
    check_frame(&link_frame(&c, false), c.slots, cfg.pixel_rate_hz, cfg.audio_fs_hz).into_iter().map(|x| x.0).collect()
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
