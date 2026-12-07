// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The FEC scenarios shared by the negative tests (`negatives.rs`) and the FEC suite (`fecchk.rs`): a defective FEC stream or AUX behaviour that must be reported by exactly the
//! rule under test.

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::c8b10b::{self, Rd};
use dp::chk::Checker;
use dp::fec::*;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::SstCfg;
use dp::sink::{SinkCfg, SinkFault};
use std::collections::BTreeSet;

pub const MS: u64 = 1_000_000_000;

/// Pseudo-random LL symbols (data bytes and a few control symbols, never K28.1) for `blocks` interleaved FEC blocks on `lanes` lanes.
pub fn gen_ll(lanes: usize, blocks: usize, seed: u32) -> Vec<Vec<(u8, bool)>> {
    let n = ll_per_block(lanes) * blocks;
    let mut s = seed;
    (0..lanes)
        .map(|_| {
            (0..n)
                .map(|_| {
                    s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                    if (s >> 8) & 63 == 0 { (K23_7, true) } else { ((s >> 16) as u8, false) }
                })
                .collect()
        })
        .collect()
}

/// `n` unprotected link symbol cycles (D0.0 on every lane) before the FEC_DECODE_EN sequence.
pub fn pad(lanes: usize, n: usize, rd: &mut [Rd]) -> Vec<Vec<u16>> {
    (0..lanes)
        .map(|l| {
            (0..n)
                .map(|_| {
                    let (g, nr) = c8b10b::encode(0, false, rd[l]).expect("D0.0");
                    rd[l] = nr;
                    g
                })
                .collect()
        })
        .collect()
}

pub fn concat(a: Vec<Vec<u16>>, b: Vec<Vec<u16>>) -> Vec<Vec<u16>> {
    a.into_iter().zip(b).map(|(mut x, y)| {
        x.extend(y);
        x
    }).collect()
}

/// Push a stream into a checker (one cycle at a time, 1 us apart from `t0`); returns the time after the last cycle.
pub fn push(c: &mut Checker, s: &[Vec<u16>], t0: u64) -> u64 {
    let mut t = t0;
    for i in 0..s[0].len() {
        let col: Vec<u16> = s.iter().map(|l| l[i]).collect();
        c.fec_cycle(t, &col);
        t += 1_000_000;
    }
    t
}

pub fn finish(mut c: Checker) -> BTreeSet<Rule> {
    c.end(0);
    c.rules()
}

/// An FEC stream with `blocks` blocks, `pad_n` unprotected cycles in front (after link training: `trained`), the generator fault `fault`; the checker is set up by `setup`.
pub fn stream_run(lanes: usize, blocks: usize, en: bool, dis: bool, fault: FecFault, pad_n: usize, setup: impl FnOnce(&mut Checker)) -> BTreeSet<Rule> {
    let mut c = Checker::new(lanes);
    setup(&mut c);
    let mut rd = vec![Rd::Minus; lanes];
    let p = pad(lanes, pad_n, &mut rd);
    let ll = gen_ll(lanes, blocks, 11 + lanes as u32);
    let s = build_stream(lanes, &ll, en, dis, &mut rd, fault);
    let all = concat(p, s);
    push(&mut c, &all, 1_000_000);
    finish(c)
}

/// Clean setup: FEC_READY set, training done before the stream.
pub fn trained(c: &mut Checker) {
    c.fec.aux_write(0x120, &[1]);
    c.fec.train_start();
    c.fec.train_end();
}

fn link_with(fault: SinkFault, lanes: usize) -> Link {
    let sink = SinkCfg { max_lanes: lanes as u8, ..Default::default() };
    let mut l = Link::new(sink, SstCfg { lanes, ..Default::default() });
    l.sink.fault = fault;
    l.sink.init_caps();
    l.plug(100 * MS);
    l
}

/// A trained link (FEC_READY written first, 2 lanes) with an FEC stream enabled; returns the link and the time of the FEC_DECODE_EN sequence end.
fn link_fec(fault: SinkFault) -> Link {
    let lanes = 2;
    let mut l = link_with(fault, lanes);
    l.aux(&Req::native_read(0, 16));
    l.aux(&Req::native_write(0x120, &[1]));
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    assert!(r.ok, "training failed: {:?}", r.log);
    let mut rd = vec![Rd::Minus; lanes];
    let p = pad(lanes, 1200, &mut rd);
    let ll = gen_ll(lanes, 3, 5);
    let s = build_stream(lanes, &ll, true, false, &mut rd, FecFault::None);
    let all = concat(p, s);
    l.fec_stream(&all, Some(1200 + sequence_len(lanes)), None);
    l
}

pub fn finish_link(mut l: Link) -> BTreeSet<Rule> {
    l.finish();
    l.chk.rules()
}

/// The scenario of a rule of the F series: the set of rules reported.
pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::FecParity => stream_run(2, 4, true, false, FecFault::BadParity, 1200, trained),
        Rule::FecPm => stream_run(2, blocks_per_pm(2), true, false, FecFault::NoPm, 1200, trained),
        Rule::FecCdAdj => stream_run(2, 4, true, false, FecFault::BadCdAdj, 1200, trained),
        Rule::FecEnableSeq => stream_run(2, 2, true, false, FecFault::BadEnSeq, 1200, trained),
        Rule::FecDisableSeq => stream_run(2, blocks_per_pm(2), true, true, FecFault::BadDisSeq, 1200, trained),
        Rule::FecEnableGuard => stream_run(2, 2, true, false, FecFault::None, 500, trained),
        Rule::FecReady => stream_run(2, 2, true, false, FecFault::None, 1200, |c| {
            c.fec.train_start();
            c.fec.train_end();
        }),
        Rule::FecDuringTraining => stream_run(2, 2, true, false, FecFault::None, 1200, |c| {
            c.fec.aux_write(0x120, &[1]);
            c.fec.train_start();
        }),
        Rule::FecRunning => {
            let mut l = link_fec(SinkFault::FecNoRunning);
            l.run_to(l.now + 6 * MS);
            l.aux(&Req::native_read(0x280, 1));
            finish_link(l)
        }
        Rule::FecCapability => {
            let mut l = link_with(SinkFault::FecCapPartial, 2);
            l.aux(&Req::native_read(0, 16));
            l.aux(&Req::native_read(0x90, 1));
            finish_link(l)
        }
        Rule::FecCountRead => {
            let mut l = link_with(SinkFault::None, 2);
            l.aux(&Req::native_read(0, 16));
            l.aux(&Req::native_read(0x281, 1));
            finish_link(l)
        }
        Rule::FecBandwidth => cap_run(32, true, 99),
        _ => unreachable!("not an FEC rule"),
    }
}

/// A video of `vh` active lines of 512 pixels and one blanking line at `valid` of 32 symbols per transfer unit, after a training, with FEC_READY written when `ready`:
/// the rules the checker reports (the 97.6 % cap, DP-F14).
pub fn cap_run(valid: usize, ready: bool, vh: u16) -> BTreeSet<Rule> {
    use dp::ml::{Mode, Video};
    let v = Video { hw: 512, vh, htotal: 560, vtotal: vh + 1, hstart: 20, vstart: 1, ..Default::default() };
    let mut l = Link::new(SinkCfg::default(), SstCfg { video: v, valid, hblank: 0, ..Default::default() });
    l.plug(100 * MS);
    if ready {
        assert!(l.aux(&Req::native_write(0x120, &[1])).is_some());
    }
    let r = l.train(SrcCfg { max_lanes: 4, ..Default::default() });
    assert!(r.ok, "{:?}", r.log);
    l.enc.set_mode(Mode::Video);
    l.run_to(l.now + 90 * MS);
    l.finish();
    assert!(l.chk.rx.bw.windows >= 3, "windows judged: {}", l.chk.rx.bw.windows);
    l.chk.rules()
}

/// The clean runs of the same scenarios (must report nothing).
pub fn clean_link() -> BTreeSet<Rule> {
    let mut l = link_fec(SinkFault::None);
    l.run_to(l.now + 6 * MS);
    let r = l.aux(&Req::native_read(0x280, 1)).expect("reply");
    assert_eq!(r.data[0] & 4, 4, "FEC_RUNNING_INDICATOR after 6 ms");
    l.aux(&Req::native_read(0x90, 1));
    l.aux(&Req::native_read(0x281, 2));
    finish_link(l)
}
