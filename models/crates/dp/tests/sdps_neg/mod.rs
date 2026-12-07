// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios of the Q-series rules (SDP headers, Audio_TimeStamp ratio, per-frame schedule, DSC enable and capabilities).

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::chk::Checker;
use dp::link::Link;
use dp::ml::SstCfg;
use dp::sdps::{self, ty};
use dp::sink::{SinkCfg, SinkFault};
use std::collections::BTreeSet;

pub const MS: u64 = 1_000_000_000;

fn set(v: Vec<(Rule, String)>) -> BTreeSet<Rule> {
    v.into_iter().map(|x| x.0).collect()
}

pub fn dsc_link(fault: SinkFault) -> Link {
    let cfg = SinkCfg { dsc: true, ..Default::default() };
    let mut l = Link::new(cfg, SstCfg { lanes: 4, ..Default::default() });
    l.sink.fault = fault;
    l.sink.init_caps();
    l.plug(100 * MS);
    l.aux(&Req::native_read(0, 16));
    l
}

fn fin(mut l: Link) -> BTreeSet<Rule> {
    l.finish();
    l.chk.rules()
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::SdpHeader => {
            // a PPS SDP with a wrong data byte count
            let mut c = Checker::new(4);
            let mut p = sdps::pps(&[0; 128]);
            p.header[2] = 0x3f;
            // the ECC is of the damaged header so only the header rule applies
            let p = dp::sdp::Sdp::new(p.header, &p.payload);
            c.sdp(0, &p);
            c.rules()
        }
        Rule::AudioTimestampRatio => {
            // 48 kHz at 270 MHz is 512 / 5625; 520 / 5625 is 1.6 % off
            set(sdps::check_audio_ts(&sdps::audio_timestamp(0, 520, 5625), 48_000, 270_000_000))
        }
        Rule::SdpSchedule => {
            // DSC enabled, no PPS in the frame
            set(sdps::check_frame(10, &[(3, sdps::audio_timestamp(0, 512, 5625))], true, false))
        }
        Rule::DscEnable => {
            // DSC_ENABLE written with FEC_READY clear
            let mut l = dsc_link(SinkFault::None);
            l.aux(&Req::native_read(0x60, 16));
            l.aux(&Req::native_write(0x160, &[1]));
            fin(l)
        }
        Rule::DscCaps => {
            let mut l = dsc_link(SinkFault::DscNoRgb);
            l.aux(&Req::native_read(0x60, 16));
            fin(l)
        }
        _ => unreachable!("not a Q rule"),
    }
}

pub fn clean() -> BTreeSet<Rule> {
    let mut v = vec![];
    for fs in [32_000u64, 44_100, 48_000, 96_000, 192_000] {
        for ls in [162_000_000u64, 270_000_000, 540_000_000, 810_000_000] {
            let (m, n) = sdps::audio_ts_values(fs, ls);
            v.extend(sdps::check_audio_ts(&sdps::audio_timestamp(0, m, n), fs, ls));
        }
    }
    let ts = sdps::audio_timestamp(7, 512, 5625);
    let info = sdps::infoframe_v12(7, 4, &[0; 28]);
    v.extend(sdps::check_frame(10, &[(2, ts), (3, info), (4, sdps::pps(&[0; 128]))], true, true));
    let mut l = dsc_link(SinkFault::None);
    l.aux(&Req::native_read(0x60, 16));
    l.aux(&Req::native_write(0x120, &[1]));
    l.aux(&Req::native_write(0x160, &[1]));
    let mut r = set(v);
    r.extend(fin(l));
    r
}

pub fn headers_clean() -> Vec<[u8; 4]> {
    vec![
        sdps::audio_timestamp(0, 1, 2).header,
        sdps::audio_stream(0, 0, 1, 0, false, &[0; 32]).header,
        sdps::audio_copy_mgmt(0, 1, &[0; 16]).header,
        sdps::isrc(0, true, true, true, 1, &[0; 16]).header,
        sdps::vsc(5, 0x13, &[0; 32]).header,
        sdps::pps(&[0; 128]).header,
        sdps::vsc_ext(true, true, false, 3, &[0; 32]).header,
        sdps::infoframe_v12(0, 4, &[0; 28]).header,
        [0, ty::EXTENSION, 0x55, 0xaa],
    ]
}
