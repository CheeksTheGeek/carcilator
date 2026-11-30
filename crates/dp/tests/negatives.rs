// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a deliberately defective stream must be reported by exactly that rule's ID and by nothing else. `neg` is an exhaustive `match` over `Rule`, so a rule
//! without a negative test cannot exist.

use dp::Rule;
use dp::aux::{self, Burst, Req, Side, UI_PS};
use dp::chk::Checker;
use dp::link::Link;
use dp::lt::{Io, LtFault, SrcCfg};
use dp::ml::{MlFault, Mode, SstCfg};
use dp::sdp::{self, Sdp};
use dp::sink::{Channel, SinkCfg, SinkFault};
use std::collections::BTreeSet;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

fn show(c: &Checker) -> String {
    c.viol.iter().map(|v| format!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg)).collect::<Vec<_>>().join("\n")
}

fn plugged(sink: SinkCfg, sst: SstCfg) -> Link {
    let mut l = Link::new(sink, sst);
    l.plug(100 * MS);
    l
}

fn caps(l: &mut Link) {
    l.aux(&Req::native_read(0, 16));
}

fn fin(mut l: Link) -> BTreeSet<Rule> {
    l.finish();
    let r = l.chk.rules();
    if r.is_empty() {
        return r;
    }
    eprintln!("{}", show(&l.chk));
    r
}

/// Plug, train with `f`, run the main link for a while.
fn lt(f: LtFault, sink: SinkCfg, sst: SstCfg) -> BTreeSet<Rule> {
    let lanes = sst.lanes;
    let mut l = plugged(sink, sst);
    let _ = l.train(SrcCfg { fault: f, max_lanes: lanes, ..Default::default() });
    l.run_to(l.now + 3 * MS);
    fin(l)
}

fn sinkf(f: SinkFault) -> SinkCfg {
    let _ = f;
    SinkCfg::default()
}

fn with_sink_fault(f: SinkFault) -> Link {
    let mut l = plugged(sinkf(f), SstCfg::default());
    l.sink.fault = f;
    l.sink.init_caps();
    l
}

/// Plug, train properly, then send video; the encoder fault `f` strikes in the stream.
fn ml(f: MlFault, lanes: usize, sink: SinkCfg) -> BTreeSet<Rule> {
    let mut l = plugged(sink, SstCfg { lanes, fault: f, ..Default::default() });
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    assert!(r.ok, "training failed: {:?}", r.log);
    l.enc.set_mode(Mode::Video);
    l.run_to(l.now + 40 * MS);
    fin(l)
}

fn mk(side: Side, start: u64, halves: &[bool]) -> Burst {
    let runs = aux::runs_of(halves, UI_PS / 2);
    let end = start + runs.iter().map(|r| r.1).sum::<u64>();
    Burst { side, start, end, runs }
}

fn aux_line(f: impl Fn(&mut Vec<bool>)) -> BTreeSet<Rule> {
    let mut c = Checker::new(4);
    c.hpd(0, false);
    c.hpd(100 * MS, true);
    let mut h = aux::encode_halves(&Req::native_read(0, 1).to_bytes(), 28);
    f(&mut h);
    c.burst(&mk(Side::Source, 200 * MS, &h));
    c.end(300 * MS);
    let r = c.rules();
    if !r.is_empty() {
        eprintln!("{}", show(&c));
    }
    r
}

fn irq(c: &mut Checker, t: u64, w: u64) {
    c.hpd(t, false);
    c.hpd(t + w, true);
}

fn hpd_chk() -> Checker {
    let mut c = Checker::new(4);
    c.hpd(0, false);
    c.hpd(100 * MS, true);
    c
}

fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        // ---- A
        Rule::UiBounds => {
            let mut c = hpd_chk();
            c.burst(&Burst::new(Side::Source, 200 * MS, &Req::native_read(0, 1).to_bytes(), 28, 1_400_000));
            c.end(300 * MS);
            c.rules()
        }
        Rule::PreSync => aux_line(|h| {
            h.drain(0..16);
        }),
        Rule::SyncEnd => aux_line(|h| {
            h.drain(56..64);
        }),
        Rule::StopPattern => aux_line(|h| {
            let n = h.len();
            h.truncate(n - 8);
        }),
        Rule::ByteAligned => aux_line(|h| {
            let n = h.len();
            h.drain(n - 10..n - 8);
        }),
        Rule::BusPark => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.reply_delay = 5_000;
            caps(&mut l);
            fin(l)
        }
        Rule::ReplyLatency => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.reply_delay = 400 * US;
            caps(&mut l);
            fin(l)
        }
        Rule::RequestSpacing => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.drop_reply = true;
            caps(&mut l);
            l.wait_us(100);
            caps(&mut l);
            fin(l)
        }
        // ---- X
        Rule::RequestCommand => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.aux(&Req { comm: 0b1010, addr: 0x200, len: Some(0), data: vec![] });
            fin(l)
        }
        Rule::RequestLength => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.aux(&Req { comm: 0b1000, addr: 0x300, len: Some(16), data: vec![0; 17] });
            fin(l)
        }
        Rule::AddressOnly => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.drop_reply = true;
            l.aux(&Req { comm: 0b1001, addr: 0x200, len: None, data: vec![] });
            fin(l)
        }
        Rule::RequestBody => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.aux(&Req { comm: 0b1000, addr: 0x300, len: Some(3), data: vec![1, 2] });
            fin(l)
        }
        Rule::ReplyCommand => {
            let mut l = with_sink_fault(SinkFault::ReservedReply);
            l.aux(&Req::native_read(0x200, 1));
            fin(l)
        }
        Rule::ReplyKind => {
            let mut l = with_sink_fault(SinkFault::WriteAckData);
            l.aux(&Req::native_write(0x300, &[1]));
            fin(l)
        }
        Rule::ReadReplyLength => {
            let mut l = with_sink_fault(SinkFault::LongReadReply);
            l.aux(&Req::native_read(0x200, 1));
            fin(l)
        }
        Rule::UnsupportedAccess => {
            let mut l = with_sink_fault(SinkFault::NackUnsupportedRead);
            l.aux(&Req::native_read(0x3100, 1));
            fin(l)
        }
        Rule::I2cReply => {
            let mut l = with_sink_fault(SinkFault::I2cDeferData);
            l.aux(&Req::i2c_write(0x50, true, &[0]));
            fin(l)
        }
        Rule::StatusUpdate => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.aux(&Req::i2c_status(0x50, true));
            fin(l)
        }
        Rule::MalformedRequest => {
            let mut l = with_sink_fault(SinkFault::ReplyToMalformed);
            l.chk.dut_is_sink = true;
            l.bad_stop = true;
            l.aux(&Req::native_read(0x200, 1));
            fin(l)
        }
        Rule::DeferLimit => {
            let mut l = with_sink_fault(SinkFault::DeferTooMuch);
            let _ = l.train(SrcCfg::default());
            fin(l)
        }
        // ---- D
        Rule::ReadOnlyWrite => {
            let mut l = with_sink_fault(SinkFault::WriteRo);
            l.aux(&Req::native_write(0x001, &[0x06]));
            fin(l)
        }
        Rule::ReservedBits => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.sink.fault = SinkFault::ReservedStatusBit;
            let _ = l.train(SrcCfg::default());
            fin(l)
        }
        Rule::CapabilityValues => {
            let mut l = with_sink_fault(SinkFault::BadLaneCap);
            caps(&mut l);
            fin(l)
        }
        Rule::LinkConfigValues => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            caps(&mut l);
            l.aux(&Req::native_write(0x100, &[0x0b, 0x84]));
            fin(l)
        }
        Rule::EnhancedFraming => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            caps(&mut l);
            l.aux(&Req::native_write(0x100, &[0x0a, 0x04]));
            fin(l)
        }
        Rule::StatusConsistency => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.sink.fault = SinkFault::EqWithoutCr;
            let _ = l.train(SrcCfg::default());
            fin(l)
        }
        Rule::AdjustRequestLimits => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.sink.fault = SinkFault::BadAdjustRequest;
            let _ = l.train(SrcCfg::default());
            fin(l)
        }
        // ---- L
        Rule::LaneSetWithPattern => lt(LtFault::NoLaneSet, SinkCfg::default(), SstCfg::default()),
        Rule::ConfigBeforeTraining => lt(LtFault::ConfigDuring, SinkCfg::default(), SstCfg::default()),
        Rule::StartLevel => lt(LtFault::StartNonZero, SinkCfg::default(), SstCfg::default()),
        Rule::CrWait => lt(LtFault::SkipCrWait, SinkCfg::default(), SstCfg::default()),
        Rule::EqWait => lt(LtFault::SkipEqWait, SinkCfg::default(), SstCfg::default()),
        Rule::HonourAdjust => lt(LtFault::IgnoreAdjust, SinkCfg::default(), SstCfg::default()),
        Rule::DriveCombination => lt(LtFault::BadCombo, SinkCfg::default(), SstCfg::default()),
        Rule::CrLoopLimit => lt(LtFault::EndlessCr, SinkCfg { ch: Channel { cr_max_rate: 0x06, ..Default::default() }, ..Default::default() }, SstCfg::default()),
        Rule::EqLoopLimit => lt(LtFault::EndlessEq, SinkCfg { ch: Channel { eq_max_lanes: 0, ..Default::default() }, ..Default::default() }, SstCfg::default()),
        Rule::FallbackOrder => lt(LtFault::WrongFallback, SinkCfg { ch: Channel { cr_max_rate: 0x0a, ..Default::default() }, ..Default::default() }, SstCfg::default()),
        Rule::PatternSelect => lt(LtFault::Tps2Only, SinkCfg::default(), SstCfg::default()),
        Rule::ScramblingBit => lt(LtFault::BadScramBit, SinkCfg::default(), SstCfg::default()),
        Rule::EndOfTraining => lt(LtFault::NoClear, SinkCfg::default(), SstCfg::default()),
        Rule::MainLinkPattern => lt(LtFault::None, SinkCfg { tps4: false, ..Default::default() }, SstCfg { fault: MlFault::WrongPattern, ..Default::default() }),
        Rule::LaneSkew => lt(LtFault::None, SinkCfg::default(), SstCfg { skew: 1, ..Default::default() }),
        Rule::SinkCrDone => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            l.sink.fault = SinkFault::CrDoneEarly;
            caps(&mut l);
            l.aux(&Req::native_read(0x202, 6));
            fin(l)
        }
        // ---- H
        Rule::HpdPulse => {
            let mut c = hpd_chk();
            irq(&mut c, 200 * MS, 300 * US);
            c.rules()
        }
        Rule::IrqSpacing => {
            let mut c = hpd_chk();
            irq(&mut c, 200 * MS, 600 * US);
            irq(&mut c, 200 * MS + 600 * US + MS, 600 * US);
            c.rules()
        }
        Rule::CapsAfterPlug => lt(LtFault::NoCaps, SinkCfg::default(), SstCfg::default()),
        Rule::StatusAfterIrq => {
            let mut l = plugged(SinkCfg::default(), SstCfg::default());
            caps(&mut l);
            l.irq(150 * MS, 600 * US);
            l.aux(&Req::native_write(0x100, &[0x0a, 0x84]));
            fin(l)
        }
        // ---- M
        Rule::SymbolSet => ml(MlFault::ReservedK, 4, SinkCfg::default()),
        Rule::BsSequence => ml(MlFault::BsSeq, 4, SinkCfg::default()),
        Rule::LaneAlign => ml(MlFault::LaneMismatch, 4, SinkCfg::default()),
        Rule::VbidTriplet => ml(MlFault::VbidOnce, 1, SinkCfg { max_lanes: 1, ..Default::default() }),
        Rule::VbidBits => ml(MlFault::VbidReserved, 4, SinkCfg::default()),
        Rule::ScramblerReset => ml(MlFault::NoFirstSr, 4, SinkCfg::default()),
        Rule::DummyData => ml(MlFault::DummyNonZero, 4, SinkCfg::default()),
        Rule::TuStuffing => ml(MlFault::BigTu, 4, SinkCfg::default()),
        Rule::LineFraming => ml(MlFault::BlankBe, 4, SinkCfg::default()),
        Rule::LineLength => ml(MlFault::MsaWrongWidth, 4, SinkCfg::default()),
        Rule::MsaPacket => ml(MlFault::MsaShort, 4, SinkCfg::default()),
        Rule::IdlePattern => {
            let mut l = plugged(SinkCfg::default(), SstCfg { fault: MlFault::IdleSpacing, ..Default::default() });
            let _ = l.train(SrcCfg::default());
            l.run_to(l.now + 20 * MS);
            fin(l)
        }
        Rule::SdpFraming => ml(MlFault::SsNoSe, 4, SinkCfg::default()),
        // ---- S
        Rule::EccHeader => {
            let mut p = sdp::infoframe(0x82, 2, &[1, 2, 3, 4, 5, 6, 7, 8]);
            p.hpar[2] ^= 0x01;
            let mut c = hpd_chk();
            c.sdp(0, &p);
            c.rules()
        }
        Rule::EccPayload => {
            let mut p: Sdp = sdp::infoframe(0x82, 2, &[1, 2, 3, 4, 5, 6, 7, 8]);
            p.ppar[1] ^= 0x10;
            let mut c = hpd_chk();
            c.sdp(0, &p);
            c.rules()
        }
    }
}

#[test]
fn every_rule_is_caught_by_itself_alone() {
    let mut bad = vec![];
    for r in Rule::ALL {
        let got = neg(*r);
        if got != set(&[*r]) {
            bad.push(format!("{} {:?}: got {:?}", r.id(), r, got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
