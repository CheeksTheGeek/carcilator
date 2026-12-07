// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Audio_Stream payload and InfoFrame scenarios (rules DP-Q6 .. DP-Q11) shared by the negative tests (`negatives.rs`) and the audio suite (`audio.rs`).

#![allow(dead_code)]

use dp::Rule;
use dp::audio::*;
use dp::chk::Checker;
use dp::sdp::Sdp;
use std::collections::BTreeSet;

pub fn run(sdps: &[Sdp]) -> BTreeSet<Rule> {
    let mut c = Checker::new(4);
    for (i, s) in sdps.iter().enumerate() {
        c.sdp(i as u64 * 1_000_000, s);
    }
    c.rules()
}

pub fn avi() -> Sdp {
    infoframe_sdp(0, iftype::AVI, &Avi { y: 1, a0: true, vic: 16, ..Default::default() }.data())
}

pub fn audio_if() -> Sdp {
    infoframe_sdp(0, iftype::AUDIO, &AudioIf { ct: 1, cc: 1, sf: 3, ..Default::default() }.data())
}

pub fn spd_sdp() -> Sdp {
    infoframe_sdp(0, iftype::SPD, &spd("carc", "DisplayPort source", 9))
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::AudioSubframe => run(&[stream_sdp_with(0, |s, c, x| if s == 1 && c == 0 { Sub { r: true, ..x } } else { x })]),
        Rule::AudioPreamble => run(&[stream_sdp_with(0, |s, c, x| if s == 0 && c == 0 { Sub { pr: 1, ..x } } else { x })]),
        Rule::AudioParity => run(&[stream_sdp_with(0, |s, c, x| if s == 2 && c == 1 { Sub { sample: x.sample ^ 0x100, ..x } } else { x })]),
        Rule::InfoFrameBody => {
            let mut p = avi();
            p.payload[20] = 0x55;
            run(&[Sdp::new(p.header, &p.payload)])
        }
        Rule::InfoFrameReserved => run(&[infoframe_sdp(0, iftype::AVI, &{
            let mut d = Avi { vic: 16, ..Default::default() }.data();
            d[0] |= 0x80;
            d
        })]),
        Rule::AudioInfoRef => {
            let one_bit = Sdp::new(stream_header(0, coding::ONE_BIT, 1), &[0u8; 32]);
            run(&[one_bit, audio_if()])
        }
        _ => unreachable!("not an audio rule"),
    }
}
