// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a deliberately defective stream must be reported by exactly that rule's ID and by nothing else. `neg` is an exhaustive `match` over `Rule`, so a rule
//! without a negative test cannot exist.

mod audio_neg;
mod branch_neg;
mod fec_neg;
mod ilace_neg;
mod lttpr_neg;
mod maint_neg;
mod new_neg;
mod pr_neg;
mod pwr_neg;
mod sb_neg;
mod sdps_neg;
mod v128neg;

use dp::Rule;
use dp::aux::{self, Burst, Req, Side, UI_PS};
use dp::c128::Fault128;
use dp::branch::BranchFault;
use dp::chk::Checker;
use dp::link::Link;
use dp::lt::{Io, LtFault, SrcCfg};
use dp::ml::{MlFault, Mode, SstCfg};
use dp::mst::{self, MstEnc, MstFault, Slot};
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

/// A 128b/132b training and idle stream with the encoder fault `f` and the source fault `lf`.
fn g128(f: Fault128, lf: LtFault, lanes: usize) -> BTreeSet<Rule> {
    let mut l = Link::new128(SinkCfg { max_lanes: lanes as u8, ..Default::default() }, lanes);
    l.enc128.fault = f;
    l.plug(100 * MS);
    let _ = l.train(SrcCfg { fault: lf, max_lanes: lanes, ..Default::default() });
    l.run_to(l.now + 30 * MS);
    fin(l)
}

/// An MST MTP stream: two VC payloads, an ACT, two SR intervals.
fn mstf(f: MstFault, program: bool) -> BTreeSet<Rule> {
    let mut c = hpd_chk();
    let mut e = MstEnc::new();
    e.fault = f;
    e.ecf = Some(0x1122_3344_5566_7788);
    e.stage(&[(1, 1, 10), (2, 11, 5)]);
    if program {
        for a in e.programmed.clone() {
            c.mst.table_write(a.0, a.1, a.2);
        }
    }
    e.request_act();
    let mut src = |id: u8, k: usize| if k % 7 == 3 { Slot::Idx(id) } else { Slot::Data(0x40 + id) };
    for n in 0..2200 {
        let m = e.next_mtp(&mut src);
        c.mtp(n, &m);
    }
    if !c.rules().is_empty() {
        eprintln!("{}", show(&c));
    }
    c.rules()
}

fn sb(f: u8) -> BTreeSet<Rule> {
    let h = mst::SbHeader { lct: 3, lcr: 3, rad: vec![1, 2], broadcast: false, path: false, smt: true, emt: true, msn: false };
    let mut c = hpd_chk();
    let p = mst::encode(&h, &[0x10, 1, 2, 3, 4], f);
    c.sideband(0, &p);
    c.rules()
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
            let mut p = sdp::infoframe(0x84, 2, &[0x11, 0x0d, 0, 0, 0, 0, 0, 0]);
            p.hpar[2] ^= 0x01;
            let mut c = hpd_chk();
            c.sdp(0, &p);
            c.rules()
        }
        Rule::EccPayload => {
            let mut p: Sdp = sdp::infoframe(0x84, 2, &[0x11, 0x0d, 0, 0, 0, 0, 0, 0]);
            p.ppar[1] ^= 0x10;
            let mut c = hpd_chk();
            c.sdp(0, &p);
            c.rules()
        }
        // ---- G
        Rule::SyncSymbol => g128(Fault128::BadSync, LtFault::None, 4),
        Rule::SyncInterval => g128(Fault128::ShortFrame, LtFault::None, 4),
        Rule::LtScramblerReset => g128(Fault128::ResetEarly, LtFault::None, 4),
        Rule::CdiField => g128(Fault128::BadCdi, LtFault::None, 4),
        Rule::ControlSymbolFormat => g128(Fault128::BadCtl, LtFault::None, 4),
        Rule::SymbolTypeVector => g128(Fault128::BadXy, LtFault::None, 4),
        Rule::LtDataZero => g128(Fault128::DataNonZero, LtFault::None, 4),
        Rule::CodingSelect => g128(Fault128::None, LtFault::ConfigDuring, 4),
        Rule::NoSkew128 => g128(Fault128::Skew, LtFault::None, 4),
        Rule::Tps1Pattern => g128(Fault128::BadTps1, LtFault::None, 4),
        // ---- T
        Rule::MtpStructure => mstf(MstFault::DataInMtph, true),
        Rule::SrInterval => mstf(MstFault::SrEarly, true),
        Rule::ActSequence => mstf(MstFault::ActBadSeq, true),
        Rule::ActKeepout => mstf(MstFault::ActInKeepout, true),
        Rule::ActAfterUpdate => mstf(MstFault::EarlyApply, true),
        Rule::PayloadCompact => mstf(MstFault::Gap, true),
        Rule::UnallocatedFill => mstf(MstFault::Unalloc, true),
        Rule::SidebandCrc4 => sb(1),
        Rule::SidebandCrc8 => sb(2),
        Rule::SidebandFraming => sb(3),
        Rule::RsParity128 | Rule::RsBlockLayout => {
            use dp::fec128::{Cfg, Fec128Fault, Item, check_frame, encode_frame};
            let f = if r == Rule::RsParity128 { Fec128Fault::BadParity } else { Fec128Fault::BadPad };
            let cfg = Cfg { fault: f, ..Default::default() };
            let mut syms: Vec<u32> = (0..384u32).map(|i| i.wrapping_mul(0x9e37_79b9)).collect();
            syms[380] = 0x5444_4444;
            let items: Vec<Item> = encode_frame(&cfg, &[false; 96], &syms);
            check_frame(&cfg, &items, &|w| w == 0x5444_4444).0.into_iter().map(|x| x.0).collect()
        }
        Rule::EcfFraming => mstf(MstFault::EcfCopy, true),
        Rule::MstVideo => {
            let mut f = dp::mstvid::frame(1);
            f[40] = Slot::Data(0xff);
            let v = dp::mstvid::check_frame(1, &f);
            v.into_iter().map(|x| x.0).collect()
        }
        Rule::BranchPayload => branch_neg::run(BranchFault::WrongPort).0,
        Rule::BranchRad => branch_neg::run(BranchFault::RadNotShifted).0,
        Rule::PbnSlots => {
            let mut c = hpd_chk();
            c.alloc(0, 2000, 10, 5400, 4);
            c.rules()
        }
        Rule::FecParity
        | Rule::FecPm
        | Rule::FecCdAdj
        | Rule::FecEnableSeq
        | Rule::FecDisableSeq
        | Rule::FecEnableGuard
        | Rule::FecReady
        | Rule::FecDuringTraining
        | Rule::FecRunning
        | Rule::FecCapability
        | Rule::FecCountRead
        | Rule::FecBandwidth => fec_neg::neg(r),
        Rule::LttprRecognition
        | Rule::LttprMode
        | Rule::LttprTransparent
        | Rule::LttprHopOrder
        | Rule::LttprDprxWait
        | Rule::LttprPatterns
        | Rule::LttprCapsFirst
        | Rule::LttprRdInterval
        | Rule::LttprCapValues
        | Rule::LttprAck
        | Rule::LttprHpdDelay => lttpr_neg::neg(r),
        Rule::StatusReadTime | Rule::LinkMaintenance => maint_neg::neg(r),
        Rule::PowerStateValue | Rule::WakeRetry | Rule::WakeLatency | Rule::WakeGrant | Rule::LinkAfterWake | Rule::LttprWakeRequest => pwr_neg::neg(r),
        Rule::ConnectedOff => {
            let mut c = dp::connoff::ConnOff::new();
            // an IRQ_HPD pulse, the upstream device clears the request over the AUX_CH, then HPD is de-asserted although the sink is in CONNECTED_OFF
            c.hpd(0, false);
            c.hpd(750_000_000, true);
            c.aux(500_000_000_000, &dp::aux::Req::native_write(dp::connoff::ESI0, &[dp::connoff::ENTRY_REQUESTED]), &dp::aux::Rep::ack(&[]));
            c.hpd(1_000_000_000_000, false);
            c.finish(1_010_000_000_000);
            c.viol.iter().map(|v| v.0).collect()
        }
        Rule::PrVscPayload | Rule::PrConfig | Rule::PrEntry | Rule::PrVscTiming | Rule::PrFullFrame | Rule::PrSuTiming | Rule::PrCrc | Rule::PrSinkRegs => pr_neg::neg(r),
        Rule::LinkFrame128
        | Rule::UnallocatedZero128
        | Rule::PixelPacking128
        | Rule::VbidMapping128
        | Rule::SdpMapping128
        | Rule::FreqAccuracy128 => v128neg::neg(r),
        Rule::LinkCycleTypes128 => v128neg::phy(4, Fault128::VidLaneMix, dp::v128::Fault::None, 1).0,
        Rule::SbRequestFormat
        | Rule::SbReserved
        | Rule::SbParameters
        | Rule::SbReplyFormat
        | Rule::SbPairing
        | Rule::SbNakReason
        | Rule::SbAckContent
        | Rule::SbVersion
        | Rule::SbRouting
        | Rule::SbOutstanding
        | Rule::SbBufferStart
        | Rule::SbReadyClear => sb_neg::neg(r),
        Rule::AllocTable128 | Rule::ActLlcp128 | Rule::VcpfFill128 | Rule::PbnSlots128 | Rule::DmAdaptorId | Rule::DmRouting | Rule::DmSinkHpd | Rule::DmHdmiId | Rule::DmSupply | Rule::DmPinMap | Rule::DmPwrUser | Rule::DmTmdsClock | Rule::FeatureNotInRevision => new_neg::neg(r),
        Rule::InterlaceFlag | Rule::FieldId | Rule::FieldLines | Rule::InterlaceMsa => ilace_neg::neg(r),
        Rule::AudioSubframe | Rule::AudioPreamble | Rule::AudioParity | Rule::InfoFrameBody | Rule::InfoFrameReserved | Rule::AudioInfoRef => audio_neg::neg(r),
        Rule::SdpHeader | Rule::AudioTimestampRatio | Rule::SdpSchedule | Rule::DscEnable | Rule::DscCaps => sdps_neg::neg(r),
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
