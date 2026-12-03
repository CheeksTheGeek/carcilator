// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timed and counted limits as pairs: at the limit passes, one beyond reports the rule's own ID. Limits that the specification gives (1 us, 10 us, 1 ms, 24 ms, 8 flit
//! clocks, 8 Acks, 16 TS2, 8 echoes, 16 data slots) are cited in `rules.rs`; the ones marked "defined here" there (TIMEOUT, MAX_NUM_RETRY, force window) are tested at the
//! values this crate defines.

mod common;

use common::linkneg::*;
use common::*;
use cxl::armux::*;
use cxl::flex::*;
use cxl::flit68::*;
use cxl::llchk::*;
use cxl::Rule;

fn req(state: u8, inst: u8) -> [u8; 4] {
    Almp::Vlsm { req: true, state, inst }.bytes()
}

fn st(state: u8, inst: u8) -> [u8; 4] {
    Almp::Vlsm { req: false, state, inst }.bytes()
}

fn active_checker(f256: bool) -> ArbMuxChecker {
    let dn = Dir::Dn;
    let up = Dir::Up;
    let mut c = ArbMuxChecker::new(f256);
    for inst in [1u8, 2] {
        c.feed(AmEv::Tx(dn, req(enc::ACTIVE, inst), true));
        c.feed(AmEv::Rx(dn, req(enc::ACTIVE, inst), true));
        c.feed(AmEv::Tx(up, st(enc::ACTIVE, inst), true));
        c.feed(AmEv::Rx(up, st(enc::ACTIVE, inst), true));
        c.feed(AmEv::Tx(up, req(enc::ACTIVE, inst), true));
        c.feed(AmEv::Rx(up, req(enc::ACTIVE, inst), true));
        c.feed(AmEv::Tx(dn, st(enc::ACTIVE, inst), true));
        c.feed(AmEv::Rx(dn, st(enc::ACTIVE, inst), true));
    }
    assert!(c.r.is_clean(), "{:?}", c.r.v);
    c
}

#[test]
fn flex_bus_ts2_counts() {
    let ctx = Ctx::default();
    let dev = DEV_CAPS & !(bits::LOPT | bits::PBR);
    // 16 consecutive TS2 pass, 15 do not
    let (c, ..) = train(dev, dev, ctx, FlexFaults::default());
    assert!(c.r.is_clean());
    let (c, ..) = train(dev, dev, ctx, FlexFaults { dp_short_ts2: 15, ..FlexFaults::default() });
    assert_eq!(c.r.ids(), vec!["CXL-FB4"]);
    // 8 echoes pass, 7 do not
    for (n, want) in [(8usize, vec![]), (7, vec!["CXL-FB5"])] {
        let mut c = FlexChecker::new(ctx, dev);
        let en = dev & bits::ENABLES;
        c.feed(FlexEv::Ts(Dir::Dn, ModTs::new(false, APN_REQUEST, false, dev)));
        c.feed(FlexEv::Ts(Dir::Up, ModTs::new(false, APN_SUPPORTED, false, dev)));
        c.feed(FlexEv::Ts(Dir::Up, ModTs::new(false, APN_SUPPORTED, false, dev)));
        let o = resolve(dev, dev, true, &ctx);
        let want_en = phase2_bits(&o) & bits::ENABLES;
        let _ = en;
        for _ in 0..16 {
            c.feed(FlexEv::Ts(Dir::Dn, ModTs::new(true, APN_SUPPORTED, false, want_en)));
        }
        for _ in 0..n {
            c.feed(FlexEv::Ts(Dir::Up, ModTs::new(true, APN_SUPPORTED, false, want_en)));
        }
        c.feed(FlexEv::ConfigIdle(Dir::Dn));
        assert_eq!(c.r.ids(), want, "{n} echoes");
    }
}

#[test]
fn ack_granularity_and_buffer_room() {
    let dn = Dir::Dn;
    let up = Dir::Up;
    // Ak with exactly 8 Acks pending passes; with 7 it does not. init_checker leaves 3 pending at the host; five more flits make 8.
    for (extra, want) in [(5usize, vec![]), (4, vec!["CXL-LL8"])] {
        let (mut c, _) = init_checker(LlChkCfg::default(), 31);
        for _ in 0..extra {
            c.feed(LlEv::Rx(up, Some(proto(up, Hdr { sz: true, ..Hdr::default() }, empty_slots(up)))));
        }
        c.feed(LlEv::Tx(dn, proto(dn, Hdr { sz: true, ak: true, ..Hdr::default() }, empty_slots(dn))));
        assert_eq!(c.r.ids(), want, "{extra} extra flits");
    }
    // NumFreeBuf: wrap 21 = 22 entries, 3 used by initialisation: 18 flits leave 1 free (the 19th is sent with 1 free: reported), 17 leave 2: an Ack-less flit with 2 free is reported,
    // an LLCRD with Full_Ack >= 1 is not
    let (mut c, _) = init_checker(LlChkCfg::default(), 21);
    for _ in 0..17 {
        c.feed(LlEv::Tx(dn, proto(dn, Hdr { sz: true, ..Hdr::default() }, empty_slots(dn))));
    }
    assert!(c.r.is_clean(), "{:?}", c.r.v);
    c.feed(LlEv::Tx(dn, llcrd(1, false, 0, 0, 0)));
    assert!(c.r.is_clean(), "an LLCRD with Full_Ack 1 is allowed with NumFreeBuf = 2: {:?}", c.r.v);
    let (mut c, _) = init_checker(LlChkCfg::default(), 21);
    for _ in 0..18 {
        c.feed(LlEv::Tx(dn, proto(dn, Hdr { sz: true, ..Hdr::default() }, empty_slots(dn))));
    }
    assert_eq!(c.r.ids(), vec!["CXL-LL10"], "the 18th flit is sent with NumFreeBuf = 2 and returns no Ack");
}

#[test]
fn llr_wrap_value_and_force_window() {
    let dn = Dir::Dn;
    let up = Dir::Up;
    for (wrap, want) in [(21u8, vec![]), (20, vec!["CXL-LL5"])] {
        let mut c = LlChecker::new(LlChkCfg::default());
        c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryIdle))));
        c.feed(LlEv::Tx(dn, ctl(CtlKind::InitParam { version: 2, llr_wrap: wrap })));
        assert_eq!(c.r.ids(), want, "wrap {wrap}");
    }
    // forcing: 16 Acks pending and an Ack-carrying flit within 8 flit times passes, 9 flit times without does not
    for (n, want) in [(8usize, vec![]), (9, vec!["CXL-LL11"])] {
        let (mut c, _) = init_checker(LlChkCfg::default(), 31);
        for _ in 0..13 {
            c.feed(LlEv::Rx(up, Some(proto(up, Hdr { sz: true, ..Hdr::default() }, empty_slots(up)))));
        }
        for _ in 0..n {
            c.feed(LlEv::Tx(dn, proto(dn, Hdr { sz: true, ..Hdr::default() }, empty_slots(dn))));
        }
        assert_eq!(c.r.ids(), want, "{n} flits");
    }
}

#[test]
fn retry_timeout_and_escalation() {
    let dn = Dir::Dn;
    let up = Dir::Up;
    let cfg = LlChkCfg { timeout: 50, max_num_retry: 3, ..LlChkCfg::default() };
    // a repeated Req after exactly TIMEOUT flits passes, one flit sooner does not
    for (gap, want) in [(44usize, vec![]), (43, vec!["CXL-RT7"])] {
        let (mut c, es) = init_checker(cfg, 31);
        c.feed(LlEv::Rx(up, None));
        for _ in 0..5 {
            c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryFrame)));
        }
        c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 })));
        for _ in 0..gap {
            c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryIdle)));
        }
        for _ in 0..5 {
            c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryFrame)));
        }
        c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 1, num_phy_reinit: 0 })));
        assert_eq!(c.r.ids(), want, "gap {gap}");
    }
    // no repeat although TIMEOUT + 16 flits passed
    let (mut c, es) = init_checker(cfg, 31);
    c.feed(LlEv::Rx(up, None));
    for _ in 0..5 {
        c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryFrame)));
    }
    c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 })));
    for _ in 0..50 + 16 {
        c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryIdle)));
    }
    assert!(c.r.is_clean());
    c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryIdle)));
    assert_eq!(c.r.ids(), vec!["CXL-RT7"]);
    // MAX_NUM_RETRY = 3: Reqs numbered 0..=3 pass (the fourth is the last), the fifth (NUM_RETRY 4) without a retrain request does not
    for (last, want) in [(3u8, vec![]), (4, vec!["CXL-RT8"])] {
        let (mut c, es) = init_checker(cfg, 31);
        c.feed(LlEv::Rx(up, None));
        for k in 0..=last {
            for _ in 0..5 {
                c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryFrame)));
            }
            c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: k, num_phy_reinit: 0 })));
            for _ in 0..45 {
                c.feed(LlEv::Tx(dn, ctl(CtlKind::RetryIdle)));
            }
        }
        assert_eq!(c.r.ids(), want, "Req {last}");
    }
}

#[test]
fn almp_times() {
    let dn = Dir::Dn;
    let up = Dir::Up;
    // PMNAK: at least 1 us after the request, at most 10 us (256B)
    for (age, want) in [(1_000_000u64, vec![]), (999_999, vec!["CXL-AM9"]), (10_000_000, vec![]), (10_000_001, vec!["CXL-AM10"])] {
        let mut c = active_checker(true);
        c.r.now = 100_000_000;
        c.feed(AmEv::Tx(up, req(enc::L1_0, 1), true));
        c.feed(AmEv::Rx(up, req(enc::L1_0, 1), true));
        c.r.now = 100_000_000 + age;
        c.feed(AmEv::Tx(dn, st(enc::PMNAK, 1), true));
        assert_eq!(c.r.ids(), want, "PMNAK after {age} ps");
    }
    // 68B PM retry: after exactly 1 ms, not sooner
    for (age, want) in [(1_000_000_000u64, vec![]), (999_999_999, vec!["CXL-AM11"])] {
        let mut c = active_checker(false);
        c.r.now = 10_000_000;
        c.feed(AmEv::Tx(up, req(enc::L1_0, 1), true));
        c.r.now = 10_000_000 + age;
        c.feed(AmEv::Tx(up, req(enc::L1_0, 1), true));
        assert_eq!(c.r.ids(), want, "retry after {age} ps");
    }
    // L0p: response within 1 us, ACK reached within 24 ms
    let l0p = Almp::L0p { req: true, prio: false, width: 2 }.bytes();
    let ack = Almp::L0p { req: false, prio: false, width: 2 }.bytes();
    for (t, want) in [(1_000_000u64, vec![]), (1_000_001, vec!["CXL-AM20"])] {
        let mut c = ArbMuxChecker::new(true);
        c.feed(AmEv::Tx(dn, l0p, true));
        c.feed(AmEv::Rx(dn, l0p, true));
        c.r.now = t;
        c.feed(AmEv::Tick);
        assert_eq!(c.r.ids(), want, "L0p response at {t}");
    }
    for (t, want) in [(24_000_000_000u64, vec![]), (24_000_000_001, vec!["CXL-AM22"])] {
        let mut c = ArbMuxChecker::new(true);
        c.feed(AmEv::Tx(dn, l0p, true));
        c.feed(AmEv::Rx(dn, l0p, true));
        c.feed(AmEv::Tx(up, ack, true));
        c.r.now = t;
        c.feed(AmEv::Tick);
        assert_eq!(c.r.ids(), want, "L0p reach at {t}");
    }
}

#[test]
fn data_header_in_h_slot_limit() {
    // exactly 16 data slots owed at an H-slot data header passes, 17 does not: an H-slot header after owed counts 12, 14, 16 / 18 (see the XF6 negative); here the boundary
    // 16 -> pass is the F4 flit of the negative (owed 16 at the start), the 18 -> fail is its F5
    let ids = linkneg::x2_neg(Rule::DhInHSlot);
    assert_eq!(ids, vec!["CXL-XF6"]);
}
