// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Panel Replay scenarios (rules DP-P1 .. DP-P8) shared by the negative tests (`negatives.rs`) and the exact-limit suite (`pr.rs`): a link with a Panel Replay capable sink, the
//! capability read, the enable write, the training, and VSC SDP / BE events at chosen times.

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::{SstCfg, Video};
use dp::pr::{Vsc, build};
use dp::rx::PrEv;
use dp::sink::{SinkCfg, SinkFault};
use std::collections::BTreeSet;

pub const US: u64 = 1_000_000;
pub const NS: u64 = 1_000;
pub const MS: u64 = 1_000_000_000;

#[derive(Clone)]
pub struct Sc {
    pub su: bool,
    pub gran: Option<(u16, u8)>,
    pub fault: SinkFault,
    /// The capability is read, the enable written before / after the training / not at all.
    pub read_caps: bool,
    pub enable: Option<bool>,
    pub fec: bool,
}

impl Default for Sc {
    fn default() -> Self {
        Sc { su: true, gran: None, fault: SinkFault::None, read_caps: true, enable: Some(false), fec: true }
    }
}

/// A link up to the point where the stream could carry Panel Replay: caps read, PR enabled (before the training), trained, FEC on (set in the checker), the frame 32 x 6.
pub fn up(s: &Sc) -> Link {
    let mut l = Link::new(SinkCfg { pr: true, pr_su: s.su, pr_gran: s.gran, ..Default::default() }, SstCfg::default());
    l.sink.fault = s.fault;
    l.sink.init_caps();
    l.plug(100 * MS);
    l.aux(&Req::native_read(0, 16));
    if s.read_caps {
        l.aux(&Req::native_read(0xb0, 5));
    }
    if s.enable == Some(false) {
        l.aux(&Req::native_write(0x1b0, &[1]));
    }
    let r = l.train(SrcCfg::default());
    assert!(r.ok, "training failed: {:?}", r.log);
    if s.enable == Some(true) {
        l.aux(&Req::native_write(0x1b0, &[1]));
    }
    if s.fec {
        l.chk.fec.enables = 1;
    }
    l.chk.rx.msa = Some(Video::default());
    l.run_to(l.now + MS);
    l
}

pub fn vsc(l: &mut Link, t: u64, vblank: bool, v: &Vsc) {
    l.chk.pr_event(&PrEv::Vsc { t, vblank, sdp: build(v) });
}

pub fn be(l: &mut Link, t: u64, line: u32) {
    l.chk.pr_event(&PrEv::Be { t, line });
}

pub fn full(rev: u8) -> Vsc {
    Vsc { rev, pr_state: true, su_valid: true, w: 32, h: 6, ..Default::default() }
}

pub fn fin(mut l: Link) -> BTreeSet<Rule> {
    l.finish();
    let r = l.chk.rules();
    if !r.is_empty() {
        eprintln!("{}", l.chk.viol.iter().map(|v| format!("{} t={} {}", v.rule.id(), v.t, v.msg)).collect::<Vec<_>>().join("\n"));
    }
    r
}

/// A complete Panel Replay cycle: entry, a CRC VSC, a selective update, the exit.
pub fn cycle(l: &mut Link) {
    let t = l.now + MS;
    vsc(l, t, true, &full(6));
    be(l, t + 60 * US, 0);
    vsc(l, t + 80 * US, true, &Vsc { rev: 6, pr_state: true, crc_valid: true, crc: [1, 2, 3], ..Default::default() });
    vsc(l, t + 100 * US, true, &Vsc { rev: 7, pr_state: true, su_valid: true, x: 16, w: 8, y: 1, h: 2, ..Default::default() });
    be(l, t + 200 * US, 0);
    be(l, t + 200 * US + 300 * NS, 1);
    vsc(l, t + 300 * US, true, &Vsc { rev: 6, ..Default::default() });
    be(l, t + 400 * US, 0);
}

/// The rules reported for the scenario of a Panel Replay rule.
pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::PrVscPayload => {
            let mut l = up(&Sc::default());
            let t = l.now + MS;
            vsc(&mut l, t, true, &full(6));
            be(&mut l, t + 60 * US, 0);
            // a selective update whose width is not a multiple of 4
            vsc(&mut l, t + 100 * US, true, &Vsc { rev: 6, pr_state: true, su_valid: true, x: 16, w: 6, y: 1, h: 2, ..Default::default() });
            be(&mut l, t + 200 * US, 0);
            be(&mut l, t + 200 * US + 300 * NS, 1);
            fin(l)
        }
        Rule::PrConfig => fin(up(&Sc { enable: Some(true), ..Default::default() })),
        Rule::PrEntry => {
            let mut l = up(&Sc { enable: None, ..Default::default() });
            let t = l.now + MS;
            vsc(&mut l, t, true, &full(6));
            be(&mut l, t + 60 * US, 0);
            fin(l)
        }
        Rule::PrVscTiming => {
            let mut l = up(&Sc::default());
            let t = l.now + MS;
            vsc(&mut l, t, true, &full(6));
            be(&mut l, t + 10 * US, 0);
            fin(l)
        }
        Rule::PrFullFrame => {
            let mut l = up(&Sc::default());
            let t = l.now + MS;
            vsc(&mut l, t, true, &Vsc { rev: 6, pr_state: true, su_valid: true, x: 16, w: 8, y: 1, h: 2, ..Default::default() });
            be(&mut l, t + 60 * US, 0);
            be(&mut l, t + 60 * US + 300 * NS, 1);
            fin(l)
        }
        Rule::PrSuTiming => {
            let mut l = up(&Sc::default());
            let t = l.now + MS;
            vsc(&mut l, t, true, &full(6));
            be(&mut l, t + 60 * US, 0);
            // the region's first line starts 50 ns after its VSC SDP ended
            vsc(&mut l, t + 100 * US, false, &Vsc { rev: 6, pr_state: true, su_valid: true, x: 16, w: 8, y: 1, h: 2, ..Default::default() });
            be(&mut l, t + 100 * US + 50 * NS, 1);
            fin(l)
        }
        Rule::PrCrc => {
            let mut l = up(&Sc::default());
            let t = l.now + MS;
            vsc(&mut l, t, true, &full(6));
            // a CRC before an active frame was transmitted
            vsc(&mut l, t + 10 * US, true, &Vsc { rev: 6, pr_state: true, crc_valid: true, ..Default::default() });
            be(&mut l, t + 60 * US, 0);
            fin(l)
        }
        Rule::PrSinkRegs => {
            let mut l = up(&Sc { fault: SinkFault::PrReserved, ..Default::default() });
            l.aux(&Req::native_read(0x2020, 3));
            fin(l)
        }
        _ => unreachable!("not a Panel Replay rule"),
    }
}
