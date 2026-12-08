// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The negative test of every rule: `case(rule)` builds a scenario with exactly that defect and returns what the checker reported; the gate requires exactly the rule's own ID.
//! The `match` over `Rule` is exhaustive, so a rule without a negative test cannot exist. Sideband and LTSM rules use a synthetic timeline (`Syn`), the mainband rules a defect of
//! the Transmitter model (`mb::MbFlt`) in a run of two modules, the lane rules a bare Transmitter in front of the checker.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::ckrepair::{self, ClockTrace};
use ucie::d2d::{self, Adapter, F2Flt};
use ucie::ifc::{self, IfcChecker, Kind, Sample};
use ucie::lane;
use ucie::link::Link;
use ucie::mb::{Idle, Job, MbTx};
use ucie::msg;
use ucie::pins::{Dir, Geometry, Level};
use ucie::rules::Rule;
use ucie::sb;
use ucie::seq_table::*;

fn ckr_runs() -> [[u32; 4]; 4] {
    let mut r = [[0u32; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        row[i] = ckrepair::ITERS;
    }
    r
}

fn oor() -> u64 {
    sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, 0x91, 0, 0, None)
}

fn req_hdr(name: &str, data: Option<u64>) -> (u64, Option<u64>) {
    let m = msg::by_name(name);
    (sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, if m.data { Some(data.unwrap_or(0)) } else { None }), if m.data { Some(data.unwrap_or(0)) } else { None })
}

/// One SBINIT packet defect.
fn one_packet(h: u64) -> Vec<&'static str> {
    let mut s = Syn::new();
    s.state(10, 0, S_SBINIT, false);
    s.pkt(100, 0, h, None);
    s.run(3000)
}

fn assumed(i: usize, st: u8) -> Syn {
    let mut s = Syn::new();
    s.state(5, i, st, true);
    s
}

fn link_with(g: Geometry, f: impl FnOnce(&mut Link), traffic: bool) -> Vec<&'static str> {
    let (a, b) = cfgs(g);
    let mut l = Link::new(a, b, false);
    f(&mut l);
    let r = run_checked_t(&mut l, 1_500_000, 30_000, traffic);
    if std::env::var_os("UCIE_NEG_DEBUG").is_some() {
        eprintln!("{}", r.text);
    }
    r.ids
}

fn tx_fault(f: impl Fn(&mut ucie::mb::MbFlt)) -> Vec<&'static str> {
    link_with(Geometry::STD16, |l| f(&mut l.a.mbtx.flt), false)
}

/// A bare Transmitter in REPAIRMB in front of the checker; `pre` tells the checker what the module announced, `tune` configures the Transmitter.
fn lane_case(g: Geometry, pre: impl Fn(&mut Checker), tune: impl Fn(&mut MbTx)) -> Vec<&'static str> {
    let mut chk = Checker::new(g, MS);
    chk.assume_state(0, S_MBINIT_REPAIRMB);
    pre(&mut chk);
    let mut tx = MbTx::new(g);
    tx.idle = Idle::Low;
    tune(&mut tx);
    tx.play(Job::Id);
    chk.arm_id(0);
    let idle = Dir::reset(g);
    for _ in 0..(128 * 16 * 2 + 400) {
        let d = tx.tick();
        chk.tick(&d, &idle, S_MBINIT_REPAIRMB, S_RESET);
    }
    chk.inject(0, "Tx Init D to C results req", 0, 0);
    chk.rule_ids()
}

/// Streaming Adapters with the mainband Management Transport (two VCs); `early` sets defects of the gateways before the run.
fn ad_case_mg(early: impl FnOnce(&mut Adapter, &mut Adapter)) -> Vec<&'static str> {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    let (mut aa, mut ab) = (Adapter::new(100).with_mgmt(ucie::mpg::MpgCfg::new(2)), Adapter::new(100).with_mgmt(ucie::mpg::MpgCfg::new(2)));
    early(&mut aa, &mut ab);
    l.ada = Some(aa);
    l.adb = Some(ab);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let mut first_v: Option<u64> = None;
    for _ in 0..1_500_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !chk.v.is_empty() && first_v.is_none() {
            first_v = Some(l.t);
        }
        if first_v.is_some_and(|t| l.t > t + 20_000) || (l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done())) {
            break;
        }
    }
    if std::env::var_os("UCIE_NEG_DEBUG").is_some() {
        eprintln!("{}", chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    }
    chk.rule_ids()
}

/// A CXL Adapter pair (module 0 is the Downstream Port): 256B and 68B Flit Mode, CXL.io and CXL.cachemem (CXL.cache and CXL.mem), so that all three kinds of flits occur.
fn ad_case_cxl(early: impl FnOnce(&mut Adapter, &mut Adapter)) -> Vec<&'static str> {
    let cfg = |dp| d2d::CxlCfg { mode256: true, mode68: true, lat5: false, lat6: false, io: true, cache: true, mem: true, dp };
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    let (mut aa, mut ab) = (Adapter::with_cxl(200, cfg(true)), Adapter::with_cxl(200, cfg(false)));
    early(&mut aa, &mut ab);
    l.ada = Some(aa);
    l.adb = Some(ab);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let mut first_v: Option<u64> = None;
    for _ in 0..1_500_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !chk.v.is_empty() && first_v.is_none() {
            first_v = Some(l.t);
        }
        if first_v.is_some_and(|t| l.t > t + 20_000) || (l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done())) {
            break;
        }
    }
    if std::env::var_os("UCIE_NEG_DEBUG").is_some() {
        eprintln!("{}", chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    }
    chk.rule_ids()
}

/// Two modules with adapters; `early` sets defects of the adapters before the run, `late` acts on the link once it carries flits (it gets the link).
fn ad_case_2(early: impl FnOnce(&mut Adapter, &mut Adapter), late: impl FnOnce(&mut Link)) -> Vec<&'static str> {
    ad_case_f(3, early, late)
}

/// The same for the flit format `fmt` (1 Raw, 2 68B, 3 Standard 256B End Header).
fn ad_case_f(fmt: u8, early: impl FnOnce(&mut Adapter, &mut Adapter), late: impl FnOnce(&mut Link)) -> Vec<&'static str> {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    let (mut aa, mut ab) = (Adapter::with_format(200, fmt), Adapter::with_format(200, fmt));
    early(&mut aa, &mut ab);
    l.ada = Some(aa);
    l.adb = Some(ab);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let mut late = Some(late);
    let mut first_v: Option<u64> = None;
    for _ in 0..1_500_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        // a defect that stalls the link (the partner never gets an Ack) ends the run shortly after the first report
        if !chk.v.is_empty() && first_v.is_none() {
            first_v = Some(l.t);
        }
        if first_v.is_some_and(|t| l.t > t + 20_000) {
            break;
        }
        if late.is_some() && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 20) {
            (late.take().unwrap())(&mut l);
        }
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            break;
        }
    }
    if std::env::var_os("UCIE_NEG_DEBUG").is_some() {
        eprintln!("{}", chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    }
    chk.rule_ids()
}

fn ad_case(early: impl FnOnce(&mut Adapter, &mut Adapter)) -> Vec<&'static str> {
    ad_case_2(early, |_| {})
}

/// Two Adapters in a compliance mode (`mode`), die A with the compliance defect `flt`; `go` programs the registers once the Link is back; what the checker reported after 30000 ticks.
fn comp_case(mode: u32, flt: Option<d2d::CompFlt>, total: u64, go: impl FnOnce(&mut Link, &mut Checker)) -> Vec<&'static str> {
    let (mut l, mut chk) = comp_start(total, 2_000);
    l.ada.as_mut().unwrap().flt_comp = flt;
    comp_enter(&mut l, &mut chk, mode, mode);
    go(&mut l, &mut chk);
    comp_steps(&mut l, &mut chk, 30_000);
    chk.rule_ids()
}

fn ifc_run(kind: Kind, seq: &[Sample]) -> Vec<&'static str> {
    let mut c = IfcChecker::new(kind);
    for s in seq {
        c.sample(*s);
    }
    c.rule_ids()
}

/// A register access request of module 0 (the requester) to module 1.
fn reg_req(op: u8, tag: u8, addr: u32, data: Option<u32>) -> (u64, Option<u64>) {
    let d = data.map(u64::from);
    (sb::reg_req_hdr(op, sb::SRC_ADAPTER, tag, 0xf, addr, d), d)
}

fn reg_syn() -> Syn {
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true);
    s.state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    s
}

/// Module 0 reads `addr` and module 1 completes with `data`.
fn reg_read_case(cfg: bool, addr: u32, data: u32) -> Vec<&'static str> {
    let (r, rd) = reg_req(if cfg { sb::OP_CFG_RD32 } else { sb::OP_MEM_RD32 }, 1, addr, None);
    let c = sb::cpl_hdr(sb::OP_CPL32, 1, 0xf, sb::ST_SC, Some(u64::from(data)));
    let mut s = reg_syn();
    s.pkt(100, 0, r, rd).pkt(1000, 1, c, Some(u64::from(data)));
    s.run(3000)
}

fn s(req: u8, sts: u8) -> Sample {
    Sample { req, sts, ..Sample::default() }
}

/// The sideband Management Port Gateway timing rules on injected messages; both modules sit in L1 (tri-stated mainband, the sideband stays up, 4.5.3.9) so no state rule interferes.
fn mg_timing_case(r: Rule) -> Vec<&'static str> {
    use ucie::mpg::{Mpm, Ret};
    let g = Geometry::STD16;
    let idle = Dir::reset(g);
    let mut c = Checker::new(g, MS);
    c.sb_mgmt = true;
    c.assume_state(0, S_L1);
    c.assume_state(1, S_L1);
    let rets = Mpm::Credit { rxq: 0, a: Some(Ret { vc: 0, resp: false, cr: 12 }), b: Some(Ret { vc: 0, resp: true, cr: 12 }) };
    let run = |c: &mut Checker, n: u64| {
        for _ in 0..n {
            c.tick(&idle, &idle, S_L1, S_L1);
        }
    };
    for i in 0..2 {
        c.inject_mpm(i, &Mpm::Cap { num_vc: 0, port_id: 1 });
    }
    match r {
        Rule::MpgHeartbeat => {
            for i in 0..2 {
                c.inject_mpm(i, &rets);
                c.inject_mpm(i, &Mpm::InitDone { rxq: 0 });
            }
            run(&mut c, 4 * MS + 2);
        }
        Rule::MpgDown => {
            for i in 0..2 {
                c.inject_mpm(i, &rets);
                c.inject_mpm(i, &Mpm::InitDone { rxq: 0 });
            }
            c.declare_line_error(1);
            c.inject_mpm_cp_error(1);
            run(&mut c, 3500);
            c.inject_mpm(0, &Mpm::Credit { rxq: 0, a: None, b: None });
        }
        _ => {
            c.inject_mpm(0, &rets);
            c.inject_mpm(0, &Mpm::InitDone { rxq: 0 });
            c.inject_mpm(1, &rets);
            // module 0 keeps its heartbeat while it waits for the partner's Init Done (it is not down before the 16 ms are over)
            for _ in 0..5 {
                run(&mut c, 3 * MS);
                c.inject_mpm(0, &Mpm::Credit { rxq: 0, a: None, b: None });
            }
            run(&mut c, MS + 4000);
            c.inject_mpm(0, &Mpm::Credit { rxq: 0, a: None, b: None });
        }
    }
    c.rule_ids()
}

fn case(r: Rule) -> Vec<&'static str> {
    match r {
        Rule::SbWordLen => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            s.word(100, 0, sb::PATTERN, 32).word(1060, 0, sb::PATTERN, 32);
            // the last UI of the second word has no clock pulse
            s.tweak(|t, i, d| {
                if i == 0 && (1060 + 630..1060 + 640).contains(&t) {
                    d.sb_ck = Level::Lo;
                }
            });
            s.run(3000)
        }
        Rule::SbGap => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            s.word(100, 0, sb::PATTERN, 10).word(100 + 740, 0, sb::PATTERN, 32);
            s.run(3000)
        }
        Rule::SbIdle => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            s.word(100, 0, sb::PATTERN, 32);
            s.tweak(|t, i, d| {
                if i == 0 && (900..905).contains(&t) {
                    d.sb_d = Level::Hi;
                }
            });
            s.run(3000)
        }
        Rule::SbClock => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            s.word(100, 0, sb::PATTERN, 32);
            s.tweak(|t, i, d| {
                if i == 0 && t == 205 {
                    d.sb_ck = Level::Hi;
                }
            });
            s.run(3000)
        }
        Rule::SbCp => one_packet(oor() ^ (1 << 62)),
        Rule::SbDp => one_packet(oor() | 1 << 63),
        Rule::SbUie => {
            // a packet with a wrong Control Parity arrives (a line error) at module 1, which is in SBINIT and never goes to TRAINERROR
            let mut s = Syn::new();
            s.state(5, 0, S_SBINIT, true).state(5, 1, S_SBINIT, true).line_error(0);
            s.pkt(100, 0, oor() ^ (1 << 62), None);
            s.run(8 * MS + 2000)
        }
        Rule::SbOpcode => one_packet(sb::seal((oor() & !0x1f) | 0b01110, None)),
        Rule::SbReserved => one_packet(sb::seal(oor() | 1 << 27, None)),
        Rule::SbIds => one_packet(sb::seal((oor() & !(7 << 56)) | 1 << 56, None)),
        Rule::SbMsgCode => one_packet(sb::seal((oor() & !(0xff << 32)) | 0x55 << 32, None)),
        Rule::SbTag => {
            let mut s = Syn::new();
            let h = sb::reg_req_hdr(sb::OP_CFG_RD32, sb::SRC_ADAPTER, 3, 0xf, 0x10, None);
            s.pkt(100, 0, h, None).pkt(1500, 0, h, None);
            s.run(4000)
        }
        Rule::SbCpl => {
            let mut s = Syn::new();
            s.pkt(100, 1, sb::cpl_hdr(sb::OP_CPL, 9, 0xf, sb::ST_SC, None), None);
            s.run(3000)
        }
        Rule::SbOrphan => {
            let mut s = Syn::new();
            let (h, _) = req_hdr("MBINIT.CAL Done resp", None);
            s.pkt(100, 1, h, None);
            s.run(3000)
        }
        Rule::SbTimeout => {
            let mut s = Syn::new();
            let h = sb::reg_req_hdr(sb::OP_CFG_RD32, sb::SRC_ADAPTER, 3, 0xf, 0x10, None);
            s.pkt(100, 0, h, None);
            s.run(8 * MS * 3 / 2 + 5000)
        }
        Rule::SbPriority => one_packet(sb::seal((oor() & !0x1f) | 0b11111, None)),
        Rule::LtGraph => {
            let mut s = Syn::new();
            s.state(100, 0, S_MBINIT_CAL, false);
            s.run(400)
        }
        Rule::LtResetDwell => {
            let mut s = Syn::new();
            s.state(100, 0, S_SBINIT, false).state(200, 0, S_TRAINERROR, false).state(300, 0, S_RESET, false).state(2000, 0, S_SBINIT, false);
            s.run(3000)
        }
        Rule::LtTimeout => {
            let mut s = Syn::new();
            s.state(100, 0, S_SBINIT, false);
            s.run(8 * MS * 3 / 2 + 400)
        }
        Rule::LtPattern => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            for k in 0..44 {
                s.word(100 + k * 960, 0, sb::PATTERN, 32);
            }
            s.run(100 + 44 * 960 + 100)
        }
        Rule::LtTrainerror => {
            let mut s = assumed(0, S_MBINIT_CAL);
            s.state(2000, 0, S_TRAINERROR, false);
            s.run(3000)
        }
        Rule::LtOwner => {
            let mut s = assumed(0, S_MBINIT_CAL);
            let (h, _) = req_hdr("MBINIT.REPAIRCLK done req", None);
            s.pkt(100, 0, h, None);
            s.run(3000)
        }
        Rule::LtOrder => {
            let mut s = assumed(0, S_MBINIT_CAL);
            let (h, _) = req_hdr("MBINIT.CAL Done req", None);
            s.pkt(100, 0, h, None).pkt(1500, 0, h, None);
            s.run(4000)
        }
        Rule::LtExit => {
            let mut s = assumed(0, S_MBINIT_PARAM);
            s.state(2000, 0, S_MBINIT_CAL, false);
            s.run(3000)
        }
        Rule::LtParam => {
            let mut s = assumed(0, S_MBINIT_PARAM);
            s.state(5, 1, S_MBINIT_PARAM, true);
            let (h0, d0) = req_hdr("MBINIT.PARAM configuration req", Some(1));
            s.pkt(100, 0, h0, d0).pkt(100, 1, h0, d0);
            // module 1 answers module 0 with 4 GT/s although both support 8 GT/s; module 0 answers correctly
            let (r1, rd1) = req_hdr("MBINIT.PARAM configuration resp", Some(0));
            let (r0, rd0) = req_hdr("MBINIT.PARAM configuration resp", Some(1));
            s.pkt(3000, 1, r1, rd1).pkt(3000, 0, r0, rd0);
            s.state(8000, 0, S_MBINIT_CAL, false).state(8000, 1, S_MBINIT_CAL, false);
            s.run(9000)
        }
        Rule::RtResolve => {
            let mut s = assumed(0, S_PHYRETRAIN);
            s.state(5, 1, S_PHYRETRAIN, true);
            let (rq, rs) = (msg::by_name("PHYRETRAIN.retrain start req"), msg::by_name("PHYRETRAIN.retrain start resp"));
            let hdr = |m: &msg::Msg, info: u16| sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, info, None);
            // module 0 requests Tx self calibration, module 1 speed idle; module 0 answers with the resolution (speed idle), module 1 answers with Tx self calibration
            s.pkt(100, 0, hdr(rq, 1), None).pkt(100, 1, hdr(rq, 2), None);
            s.pkt(2000, 0, hdr(rs, 2), None).pkt(2000, 1, hdr(rs, 1), None);
            s.tweak(|_, _, d| d.trk = Level::Lo);
            s.run(4000)
        }
        Rule::SfesNeg => {
            let mut s = assumed(0, S_MBINIT_PARAM);
            s.state(5, 1, S_MBINIT_PARAM, true);
            // module 0 advertises SFES, module 1 does not; module 1 answers without it (right), module 0 answers with it (wrong: its own request had it but the partner's did not)
            let (h0, d0) = req_hdr("MBINIT.PARAM configuration req", Some(1 | 1 << 14));
            let (h1, d1) = req_hdr("MBINIT.PARAM configuration req", Some(1));
            s.pkt(100, 0, h0, d0).pkt(100, 1, h1, d1);
            let (r0, rd0) = req_hdr("MBINIT.PARAM configuration resp", Some(1 | 1 << 14));
            let (r1, rd1) = req_hdr("MBINIT.PARAM configuration resp", Some(1));
            s.pkt(3000, 0, r0, rd0).pkt(3000, 1, r1, rd1);
            s.state(8000, 0, S_MBINIT_CAL, false).state(8000, 1, S_MBINIT_CAL, false);
            s.run(9000)
        }
        Rule::MtpBit => {
            let mut s = assumed(0, S_MBINIT_PARAM);
            s.state(5, 1, S_MBINIT_PARAM, true);
            let (h, d) = req_hdr("MBINIT.PARAM configuration req", Some(1 | 1 << 14));
            let (r, rd) = req_hdr("MBINIT.PARAM configuration resp", Some(1 | 1 << 14));
            s.pkt(100, 0, h, d).pkt(100, 1, h, d).pkt(3000, 0, r, rd).pkt(3000, 1, r, rd);
            // module 0 requests SBFE without the MTP bit, module 1 answers with it
            let (q, qd) = req_hdr("MBINIT.PARAM SBFE req", Some(0));
            let (a, ad) = req_hdr("MBINIT.PARAM SBFE resp", Some(1));
            s.pkt(6000, 0, q, qd).pkt(9000, 1, a, ad);
            s.run(12000)
        }
        Rule::PnTri => tx_fault(|f| f.tri_leak = true),
        Rule::PnX => tx_fault(|f| f.x_lane = true),
        Rule::PnTrack => tx_fault(|f| f.trk_high = true),
        Rule::PnClock => tx_fault(|f| f.park_high = true),
        Rule::MbValid => tx_fault(|f| f.valid_hi = 5),
        Rule::MbClkDiff => tx_fault(|f| f.ckn_same = true),
        Rule::MbUi => tx_fault(|f| f.ui_override = 3),
        Rule::MbPostamble => tx_fault(|f| f.post_ui = 8),
        Rule::MbPark => link_with(Geometry::STD16, |l| l.a.mbtx.flt.no_alt_park = true, true),
        Rule::MbDataClock => tx_fault(|f| f.data_glitch = true),
        Rule::MbContinuous => link_with(Geometry::STD16, |l| {
            l.a.cfg.cont = true;
            l.b.cfg.cont = true;
            l.a.cfg.no_cont = true;
        }, false),
        Rule::MbStrobe => link_with(Geometry::STD16, |l| l.a.cfg.force_cont = true, false),
        Rule::TrClock => tx_fault(|f| f.clk_edges = 30),
        Rule::TrValid => tx_fault(|f| f.val_iters = 127),
        Rule::TrLaneId => tx_fault(|f| f.id_corrupt = true),
        Rule::TrLfsr => tx_fault(|f| f.lfsr_flip = true),
        Rule::LnReversal => lane_case(Geometry::ADV32, |_| {}, |tx| tx.map.bad = vec![3]),
        Rule::LnRepair => lane_case(
            Geometry::ADV32,
            |c| {
                c.inject(0, "MBINIT.REPAIRMB Apply repair req", 0, 0xFFFF_FFFF_FFFF_FF03);
                c.inject(1, "MBINIT.REPAIRMB Apply repair resp", 0, 0);
            },
            |_| {},
        ),
        Rule::AdCrc => ad_case(|a, _| a.flt_crc_at = Some(60)),
        Rule::AdHeader => ad_case(|a, _| a.flt_rsvd_at = Some(60)),
        Rule::AdSeq => ad_case(|a, _| a.flt_seq_at = Some(60)),
        Rule::AdAckNak => ad_case(|a, _| a.flt_badack = true),
        Rule::AdReplay => ad_case_2(
            |a, _| a.flt_replay_skip = true,
            |l| {
                // bit errors of the channel from A to B make B send a Nak
                let t0 = l.t;
                l.a_to_b.flips = (1..6).map(|k| (t0 + 40 * k, 3)).collect();
            },
        ),
        Rule::AdNop => ad_case(|a, _| a.flt_nop_payload = true),
        Rule::AdParam => ad_case(|a, _| a.flt_fin = Some(d2d::ADV_PCIE | d2d::FIN_STD_END)),
        Rule::AdCrc2 => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::Crc(60)), |_| {}),
        Rule::AdHdr2 => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::Hdr(60)), |_| {}),
        Rule::PdsHdr => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::PdsHdr(3)), |_| {}),
        Rule::PdsSeq => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::PdsSeq(3)), |_| {}),
        Rule::PdsLen => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::PdsShort(3)), |_| {}),
        Rule::PdsZero => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::PdsZero(3)), |_| {}),
        Rule::PdsReplay => ad_case_f(
            2,
            |a, _| a.flt2 = Some(F2Flt::NoPdsReplay),
            |l| {
                let t0 = l.t;
                l.a_to_b.flips = (1..40).map(|k| (t0 + 97 * k, 3)).collect();
            },
        ),
        Rule::PdsIdle => ad_case_f(2, |a, _| a.flt2 = Some(F2Flt::NoPds(3, 200)), |_| {}),
        Rule::RawData => ad_case_f(1, |a, _| a.flt2 = Some(F2Flt::RawByte(10)), |_| {}),
        Rule::NrHdr => ad_case_f(
            3,
            |a, _| {
                a.adv &= !d2d::ADV_RETRY;
                a.flt_nr_hdr = Some((0, 1));
            },
            |_| {},
        ),
        Rule::NrCrc => nr_crc_run(3, true, 2_000_000).0,
        Rule::RlParity => {
            let (mut a, b) = pair(0x30, 0x30, 700);
            a.flt_rlt = Some(d2d::RltFlt::BadByte);
            run_with(a, b, (0x30, 0x30), false).ids
        }
        Rule::RlOrder => {
            let (mut a, mut b) = pair(0x30, 0x30, 300);
            a.flt_rlt = Some(d2d::RltFlt::EarlyExit);
            b.flt_rlt = Some(d2d::RltFlt::Mute);
            run_with(a, b, (0x30, 0x30), false).ids
        }
        Rule::RlLog => {
            let (mut a, mut b) = pair(0x30, 0x30, 700);
            a.rlt_inject_bad = true;
            b.flt_rlt = Some(d2d::RltFlt::NoLog);
            run_with(a, b, (0x30, 0x30), true).ids
        }
        Rule::CrPattern => {
            let mut t = ClockTrace::conforming(ckr_runs());
            t.driven[2].0 = vec![ckrepair::Pin::Rdck, ckrepair::Pin::Ckn];
            ckrepair::check_clock(&t).iter().map(|r| r.id()).collect()
        }
        Rule::CrDetect => {
            let r = ckr_runs();
            let mut logged = ClockTrace::conforming(r).logged;
            logged[0].0[3] = true;
            ckrepair::check_clock(&ClockTrace::acting_on(r, logged)).iter().map(|r| r.id()).collect()
        }
        Rule::CrPlan => {
            let mut t = ClockTrace::conforming(ckr_runs());
            t.trainerror = true;
            ckrepair::check_clock(&t).iter().map(|r| r.id()).collect()
        }
        Rule::CrRemap => {
            let mut t = ClockTrace::conforming(ckr_runs());
            t.remap = ckrepair::derive_remap(Some(ckrepair::Pin::Ckp));
            ckrepair::check_clock(&t).iter().map(|r| r.id()).collect()
        }
        Rule::CrCheck => {
            let mut r = ckr_runs();
            r[1] = [0; 4];
            let mut t = ClockTrace::conforming(r);
            t.checks[1].2 = false;
            ckrepair::check_clock(&t).iter().map(|r| r.id()).collect()
        }
        Rule::CrValPattern => {
            let mut t = ckrepair::ValidTrace::conforming((ckrepair::ITERS, 0), (0, ckrepair::ITERS));
            t.tvld_round = (true, true, ckrepair::ITERS);
            ckrepair::check_valid(&t).iter().map(|r| r.id()).collect()
        }
        Rule::CrValDecide => {
            let mut t = ckrepair::ValidTrace::conforming((0, 0), (0, ckrepair::ITERS));
            t.check = None;
            ckrepair::check_valid(&t).iter().map(|r| r.id()).collect()
        }
        Rule::NoFormat => nofmt_run(2, 3, true, 6 * 8 * MS).0,
        Rule::PrFormat => ad_case(|a, _| a.flt_pid_at = Some(60)),
        Rule::PrStack => ad_case(|a, _| a.flt_stack_at = Some(60)),
        Rule::MtFlit => ad_case(|a, _| a.flt_mgmt_at = Some(60)),
        Rule::MpmFormat => ad_case_mg(|a, _| a.flt_mpg = Some(ucie::mpg::MpgFlt::Reserved)),
        Rule::MpgInit => ad_case_mg(|a, _| a.flt_mpg = Some(ucie::mpg::MpgFlt::InitFirst)),
        Rule::MpgCredit => ad_case_mg(|a, _| a.flt_mpg = Some(ucie::mpg::MpgFlt::Overdraw)),
        Rule::MpgVc => ad_case_mg(|a, _| a.flt_mpg = Some(ucie::mpg::MpgFlt::BadVc)),
        Rule::CxlOrder => ad_case_cxl(|_, b| b.flt_cxl = Some(d2d::CxlFlt::UpEarly)),
        Rule::CxlFin => ad_case_cxl(|a, _| a.flt_cxl = Some(d2d::CxlFlt::FinBad)),
        Rule::CxlDlp => ad_case_cxl(|a, _| a.flt_cxl = Some(d2d::CxlFlt::DlpBad)),
        Rule::CxlRoute => ad_case_cxl(|a, _| a.flt_cxl = Some(d2d::CxlFlt::Kind)),
        Rule::StackAlternate => ad_case(|a, b| {
            a.adv |= d2d::ADV_MULTI | d2d::ADV_STACK1;
            b.adv |= d2d::ADV_MULTI | d2d::ADV_STACK1;
            a.flt_stack = Some(d2d::StackFlt::NoNop);
        }),
        Rule::StackMsg => ad_case(|a, _| a.flt_stack = Some(d2d::StackFlt::Stack1Msg)),
        Rule::StackRoute => ad_case(|a, b| {
            a.adv |= d2d::ADV_MULTI | d2d::ADV_STACK1;
            b.adv |= d2d::ADV_MULTI | d2d::ADV_STACK1;
            a.flt_stack = Some(d2d::StackFlt::Misroute);
        }),
        Rule::ShpAlternate => ad_case(|a, _| a.flt_shp = Some(d2d::ShpFlt::Double)),
        Rule::ShpNopSeq => ad_case(|a, _| a.flt_shp = Some(d2d::ShpFlt::NopSeq)),
        Rule::ShpTimeout => ad_case(|a, _| a.flt_shp = Some(d2d::ShpFlt::ZeroAck)),
        Rule::MtOpcode => {
            let mut s = Syn::new();
            s.state(10, 0, S_SBINIT, false);
            s.pkt(100, 0, sb::seal((oor() & !0x1f) | sb::OP_MPM as u64, None), None);
            s.run(3000)
        }
        Rule::RdState => ifc_run(Kind::Rdi, &[s(ifc::RESET, ifc::RESET), s(ifc::L1, ifc::L1)]),
        Rule::RdEntry => ifc_run(Kind::Rdi, &[s(ifc::ACTIVE, ifc::RESET), s(ifc::ACTIVE, ifc::ACTIVE)]),
        Rule::RdIrdy => ifc_run(Kind::Rdi, &[Sample { irdy: true, ..s(ifc::RESET, ifc::RESET) }]),
        Rule::RdTrdy => ifc_run(Kind::Rdi, &[Sample { trdy: true, ..s(ifc::RESET, ifc::RESET) }]),
        Rule::RecalTrack => link_with(
            Geometry::STD16,
            |l| {
                l.a.recal_plan = 1;
                l.b.mbtx.flt_recal_no_pattern = true;
            },
            false,
        ),
        Rule::RecalIdle => link_with(
            Geometry::STD16,
            |l| {
                l.a.recal_plan = 1;
                l.b.mbtx.flt_recal_no_flip = true;
            },
            false,
        ),
        Rule::MpgHeartbeat | Rule::MpgDown | Rule::MpgInitTimeout => mg_timing_case(r),
        // a read of the Uncorrectable Error Status returns the Internal Error bit although no LinkError was seen
        Rule::RgHw => {
            // module 1 is in ACTIVE with Format 3 and answers a read of its Link Status with 0 (not up)
            let (r, rd) = reg_req(sb::OP_CFG_RD32, 1, 0x14, None);
            let c = sb::cpl_hdr(sb::OP_CPL32, 1, 0xf, sb::ST_SC, Some(0));
            let mut s = reg_syn();
            s.fin(1, d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::FIN_STD_END);
            s.pkt(100, 0, r, rd).pkt(1000, 1, c, Some(0));
            s.run(3000)
        }
        Rule::RgLink => {
            let mut c = Checker::new(Geometry::STD16, MS);
            c.set_link_control(0, 0x0000_2000);
            c.inject(0, "AdvCap.Adapter", 0, 0x0100_00b0);
            c.rule_ids()
        }
        Rule::PmAdapter => {
            // the RDI PM request without the Adapter LSM handshake
            let mut c = Checker::new(Geometry::STD16, MS);
            c.assume_state(0, S_ACTIVE);
            c.assume_state(1, S_ACTIVE);
            c.inject(0, "LinkMgmt.RDI.Req.L1", 0, 0);
            c.rule_ids()
        }
        Rule::PmAdapterUp => {
            let (h, d) = req_hdr("LinkMgmt.Adapter0.Req.Active", None);
            let mut s = assumed(0, S_MBTRAIN_SPEEDIDLE);
            s.state(5, 1, S_MBTRAIN_SPEEDIDLE, true);
            s.tweak(|_, _, d| d.trk = Level::Lo);
            s.pkt(100, 0, h, d);
            s.run(3000)
        }
        Rule::RdStall => ifc_run(Kind::Rdi, &[s(ifc::RESET, ifc::RESET), Sample { stallack: true, ..s(ifc::RESET, ifc::RESET) }]),
        Rule::RdStallUse => ifc_run(Kind::Rdi, &[s(ifc::RESET, ifc::RESET), s(ifc::ACTIVE, ifc::RESET), s(ifc::ACTIVE, ifc::ACTIVE), s(ifc::ACTIVE, ifc::RETRAIN)]),
        Rule::FdStall => ifc_run(Kind::Fdi, &[s(ifc::RESET, ifc::RESET), Sample { stallack: true, ..s(ifc::RESET, ifc::RESET) }]),
        Rule::FdStallUse => {
            let rx = |q: u8, st: u8| Sample { rx_req: true, rx_sts: true, ..s(q, st) };
            ifc_run(Kind::Fdi, &[s(ifc::RESET, ifc::RESET), Sample { rx_req: true, ..s(ifc::RESET, ifc::RESET) }, rx(ifc::RESET, ifc::RESET), rx(ifc::ACTIVE, ifc::ACTIVE), rx(ifc::L1, ifc::L1)])
        }
        Rule::RdPm => ifc_run(
            Kind::Rdi,
            &[
                s(ifc::RESET, ifc::RESET),
                s(ifc::ACTIVE, ifc::RESET),
                s(ifc::ACTIVE, ifc::ACTIVE),
                Sample { stallreq: true, ..s(ifc::ACTIVE, ifc::ACTIVE) },
                Sample { stallreq: true, stallack: true, ..s(ifc::ACTIVE, ifc::ACTIVE) },
                Sample { stallreq: true, stallack: true, ..s(ifc::ACTIVE, ifc::L1) },
                Sample { stallack: true, ..s(ifc::ACTIVE, ifc::L1) },
                s(ifc::ACTIVE, ifc::L1),
            ],
        ),
        Rule::PmRequest => {
            let (h, d) = req_hdr("LinkMgmt.RDI.Req.L1", None);
            let mut s = assumed(0, S_LINKINIT);
            s.pm_adapter(0, ucie::phy::RDI_L1);
            s.tweak(|_, i, d| {
                if i == 0 {
                    d.trk = Level::Lo;
                }
            });
            s.pkt(100, 0, h, d);
            s.run(3000)
        }
        Rule::PmResponse => {
            let (h, d) = req_hdr("LinkMgmt.RDI.Req.L1", None);
            let mut s = assumed(0, S_ACTIVE);
            s.pm_adapter(0, ucie::phy::RDI_L1);
            s.state(5, 1, S_ACTIVE, true);
            s.tweak(|_, _, d| d.trk = Level::Lo);
            s.pkt(100, 0, h, d);
            s.run(20_000)
        }
        Rule::PmEntry => {
            let mut s = assumed(0, S_ACTIVE);
            s.state(100, 0, S_L1, false);
            s.tweak(|t, i, d| {
                if t < 100 && i == 0 {
                    d.trk = Level::Lo;
                }
            });
            s.run(3000)
        }
        Rule::PmExit => {
            let (rq, rd) = req_hdr("LinkMgmt.RDI.Req.Active", None);
            let (h, d) = req_hdr("LinkMgmt.RDI.Rsp.Active", None);
            let mut s = assumed(0, S_MBTRAIN_SPEEDIDLE);
            s.state(5, 1, S_ACTIVE, true);
            s.tweak(|_, _, d| d.trk = Level::Lo);
            s.pkt(100, 1, rq, rd);
            s.pkt(900, 0, h, d);
            s.run(3000)
        }
        Rule::PmRetry => {
            let (rq, rd) = req_hdr("LinkMgmt.RDI.Req.L1", None);
            let (nk, nd) = req_hdr("LinkMgmt.RDI.Rsp.PMNAK", None);
            let mut s = assumed(0, S_ACTIVE);
            s.pm_adapter(0, ucie::phy::RDI_L1);
            s.state(5, 1, S_ACTIVE, true);
            s.tweak(|_, _, d| d.trk = Level::Lo);
            s.pkt(100, 0, rq, rd);
            s.pkt(900, 1, nk, nd);
            s.pkt(1700, 0, rq, rd);
            s.run(6000)
        }
        Rule::RgRead => reg_read_case(false, 0x30, 0x0000_0001),
        Rule::RgRo => reg_read_case(false, 0x00, 0),
        Rule::RgW1c => {
            // write 1 to the write-1-to-clear bit 2 (Correctable Internal Error) of the Correctable Error Status register, then a read that still shows it set
            let (w, wd) = reg_req(sb::OP_MEM_WR32, 1, 0x1c, Some(0x4));
            let (c, cd) = (sb::cpl_hdr(sb::OP_CPL, 1, 0xf, sb::ST_SC, None), None);
            let (r, rd) = reg_req(sb::OP_MEM_RD32, 2, 0x1c, None);
            let (rc, rcd) = (sb::cpl_hdr(sb::OP_CPL32, 2, 0xf, sb::ST_SC, Some(0x0000_0004)), Some(0x0000_0004));
            let mut s = reg_syn();
            s.pkt(100, 0, w, wd).pkt(2200, 1, c, cd).pkt(3200, 0, r, rd).pkt(4400, 1, rc, rcd);
            s.run(7000)
        }
        Rule::RgUndef => reg_read_case(false, 0x800, 0xdead_beef),
        Rule::MbxAccess => {
            // an access with a Sideband Mailbox tag (24) although no write of 1 to the mailbox trigger was seen
            let (r, rd) = reg_req(sb::OP_MEM_RD32, 24, 0x0, None);
            let mut s = reg_syn();
            s.pkt(100, 0, r, rd);
            s.run(1500)
        }
        Rule::CpPayload => comp_case(2, Some(d2d::CompFlt::PayloadInCompliance), 5000, |_, _| {}),
        Rule::CpParam => comp_case(2, Some(d2d::CompFlt::CapInCompliance), 600, |_, _| {}),
        Rule::CpReq => comp_case(2, Some(d2d::CompFlt::WrongRequest), 600, |l, c| {
            creg(l, c, 0, LSI[0], lsi_val(true, 0, 1, 0));
        }),
        Rule::CpRsp => comp_case(2, None, 600, |l, c| {
            l.adb.as_mut().unwrap().flt_comp = Some(d2d::CompFlt::WrongResponse);
            creg(l, c, 1, LSI[0], lsi_val(true, 1, 1, 1));
            creg(l, c, 0, LSI[0], lsi_val(true, 0, 1, 0));
        }),
        Rule::CpMode => comp_case(1, Some(d2d::CompFlt::InjectInPhyOnly), 3000, |l, c| {
            creg(l, c, 0, d2d::CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 10 << 6);
        }),
        Rule::CpFlr => comp_case(2, Some(d2d::CompFlt::IgnoreFlr), 3000, |l, c| {
            creg(l, c, 0, d2d::CI_ACM, 2 | 4);
            comp_steps(l, c, 8 * MS + 100);
        }),
        Rule::LdOrder => {
            let g = Geometry::STD16;
            let mut c = Checker::new(g, MS);
            c.assume_state(0, S_ACTIVE);
            c.inject(0, "LinkMgmt.RDI.Req.LinkReset", 0, 0);
            c.rule_ids()
        }
        Rule::LdDown => {
            // die A asks for Disabled, the RDI handshake completes and A's Link stays in ACTIVE (and ignores the partner's TRAINERROR request)
            let (a, b) = cfgs(Geometry::STD16);
            let mut l = Link::new(a, b, false);
            l.ada = Some(Adapter::new(100).with_link_down(ucie::phy::RDI_DISABLED));
            l.adb = Some(Adapter::new(100));
            l.a.rdi_req = ucie::phy::RDI_ACTIVE;
            l.b.rdi_req = ucie::phy::RDI_ACTIVE;
            l.a.flt_ld_stay = true;
            let mut chk = Checker::new(l.g, MS);
            for _ in 0..2_400_000u64 {
                l.step();
                chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            }
            chk.rule_ids()
        }
        Rule::FdState => ifc_run(Kind::Fdi, &[s(ifc::RESET, ifc::RESET), s(ifc::L1, ifc::L1)]),
        Rule::FdRxActive => ifc_run(Kind::Fdi, &[s(ifc::RESET, ifc::RESET), Sample { rx_sts: true, ..s(ifc::RESET, ifc::RESET) }]),
        Rule::FdEntry => ifc_run(Kind::Fdi, &[s(ifc::RESET, ifc::RESET), s(ifc::ACTIVE, ifc::ACTIVE)]),
        Rule::LnApply => lane_case(
            Geometry::ADV32,
            |c| {
                // lane 3 failed in the partner's results, the repair names lane 5 (the pins follow the announcement, so UC-LN2 stays quiet)
                c.inject(0, "Tx Init D to C results req", 0, 0);
                c.inject(1, "Tx Init D to C results resp", 0, 0xFFFF_FFFF & !(1 << 3));
                c.inject(0, "MBINIT.REPAIRMB Apply repair req", 0, 0xFFFF_FFFF_FFFF_FF05);
                c.inject(1, "MBINIT.REPAIRMB Apply repair resp", 0, 0);
            },
            |tx| tx.map.bad = vec![5],
        ),
        Rule::SbMirror => {
            let g = Geometry::ADV64;
            let mut c = Checker::new(g, MS);
            let mut a = Dir::reset(g);
            a.sb_drd = Level::Hi;
            c.tick(&a, &Dir::reset(g), S_SBINIT, S_SBINIT);
            c.rule_ids()
        }
        Rule::SbResult => {
            let mut c = Checker::new(Geometry::ADV64, MS);
            c.inject(0, "SBINIT out of Reset", 0b0001, 0);
            c.rule_ids()
        }
        Rule::SbFunctional => {
            let g = Geometry::ADV64;
            let mut c = Checker::new(g, MS);
            c.tick(&Dir::reset(g), &Dir::reset(g), S_SBINIT, S_SBINIT);
            c.inject(0, "SBINIT out of Reset", 0b1111, 0);
            c.inject(1, "SBINIT out of Reset", 0b1111, 0);
            for _ in 0..30 {
                c.tick(&Dir::reset(g), &Dir::reset(g), S_SBINIT, S_SBINIT);
            }
            let mut a = Dir::reset(g);
            a.sb_drd = Level::Hi;
            c.tick(&a, &Dir::reset(g), S_SBINIT, S_SBINIT);
            c.rule_ids()
        }
        Rule::LnRetest => {
            let mut c = Checker::new(Geometry::ADV32, MS);
            c.assume_state(0, S_MBINIT_REPAIRMB);
            c.inject(0, "MBINIT.REPAIRMB Apply repair req", 0, 0xFFFF_FFFF_FFFF_FF05);
            c.inject(1, "MBINIT.REPAIRMB Apply repair resp", 0, 0);
            c.inject(0, "MBINIT.REPAIRMB end req", 0, 0);
            c.rule_ids()
        }
        Rule::LnDegrade => lane_case(
            Geometry::STD16,
            |c| {
                c.inject(0, "MBINIT.REPAIRMB apply degrade req", u16::from(lane::LM_HI8), 0);
                c.inject(1, "MBINIT.REPAIRMB apply degrade resp", 0, 0);
            },
            |_| {},
        ),
    }
}

/// The CRC and reserved-byte rules in every 256B format: a CRC0 defect and a reserved byte set are reported by UC-AD1 / UC-AD2 and by nothing else; the Format 5 / 6 CRC1 that
/// covers 128..241 instead of 128..253 is a CRC error (UC-AD1).
#[test]
fn the_256b_formats_report_crc_and_reserved_byte_defects_by_their_own_rule() {
    for fmt in [3u8, 4, 5, 6] {
        assert_eq!(ad_case_f(fmt, |a, _| a.flt_crc_at = Some(60), |_| {}), vec!["UC-AD1"], "Format {fmt} CRC0");
        if fmt != 6 {
            assert_eq!(ad_case_f(fmt, |a, _| a.flt_rsvd_at = Some(60), |_| {}), vec!["UC-AD2"], "Format {fmt} reserved byte");
        }
        if fmt >= 5 {
            assert_eq!(ad_case_f(fmt, |a, _| a.flt_crc_short = Some(60), |_| {}), vec!["UC-AD1"], "Format {fmt} CRC1 span");
        }
    }
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_that_rule() {
    let mut bad = Vec::new();
    for r in Rule::ALL {
        let got = case(*r);
        if got != vec![r.id()] {
            bad.push(format!("{} {:?}: reported {:?}", r.id(), r, got));
        }
    }
    assert!(bad.is_empty(), "negative tests that did not report exactly their rule:\n{}", bad.join("\n"));
}
