// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The same stimulus under the revisions that accept it and the ones that do not: for every rule whose text or limit differs between USB 3.2 Revision 1.0, Revision 1.1 as printed
//! and the latest text (`usb3::rev`, `docs/ref/usb3/versions.md`), a stimulus that one revision flags with exactly that rule's ID and another accepts. Every row of `HISTORY` has a
//! test here (`every_history_row_has_a_version_test` lists them).

mod common;
mod gen2neg;
mod loopneg;

use common::W;
use gen2neg::{dph, tsx_stream, W2};
use usb3::hdr::*;
use usb3::rev::{Ecn, Rev, HISTORY};
use usb3::Rule;

/// The revisions every difference is shown on.
pub const REVS: [(&str, Rev); 3] = [("r1.0", Rev::BASE), ("r1.1", Rev::R1_1), ("latest", Rev::LATEST)];

/// The IDs a stream is flagged with, without U3-C6: the writers' and models' SKP ordered sets follow link commands and ITPs (right from the ECN on, flagged by R1.0 and R1.1 as printed).
fn without_c6(ids: Vec<&'static str>) -> Vec<&'static str> {
    ids.into_iter().filter(|i| *i != Rule::SkpPlacement.id()).collect()
}

fn count(c: &usb3::checker::Checker, r: Rule) -> usize {
    c.v.iter().filter(|x| x.rule == r).count()
}

/// Gen 2 Polling.RxEQ with `k` TSEQ ordered sets between SKP ordered sets (or none at all), `n` intervals.
fn rxeq(rev: Rev, k: u32, skps: u32, tail: u32) -> usize {
    let mut w = W2::with_rev(rev);
    w.tx[0].sync();
    for _ in 0..skps {
        for _ in 0..k {
            w.tx[0].tseq();
        }
        w.tx[0].skp();
    }
    for _ in 0..tail {
        w.tx[0].tseq();
    }
    w.flush();
    count(&w.c, Rule::SkpRxEq)
}

/// U3-G9. R1.0: a SKP OS once every 128 TSEQ OS; the ECN: no more often than once every 128, none is fine.
#[test]
fn g9_skp_in_rxeq_by_revision() {
    // no SKP OS at all in 130 TSEQ OS: late at R1.0 only
    assert_eq!([rxeq(Rev::BASE, 0, 0, 130), rxeq(Rev::R1_1, 0, 0, 130), rxeq(Rev::LATEST, 0, 0, 130)], [1, 0, 0]);
    // 127 TSEQ OS and no SKP OS yet: nothing is due
    assert_eq!(rxeq(Rev::BASE, 0, 0, 128), 0);
    // exactly every 128: every revision accepts it
    for (n, r) in REVS {
        assert_eq!(rxeq(r, 128, 3, 5), 0, "{n}: SKP OS exactly every 128 TSEQ OS");
    }
    // every 256: the ECN allows it, R1.0 finds each SKP OS (and the missing one before it) wrong
    assert!(rxeq(Rev::BASE, 256, 2, 0) > 0);
    assert_eq!([rxeq(Rev::R1_1, 256, 2, 0), rxeq(Rev::LATEST, 256, 2, 0)], [0, 0]);
    // every 64 and 127: too often in every revision; at R1.0 also because it is not 128
    for (n, r) in REVS {
        assert!(rxeq(r, 64, 2, 0) > 0, "{n}: SKP OS every 64 TSEQ OS");
        assert!(rxeq(r, 127, 2, 0) > 0, "{n}: SKP OS every 127 TSEQ OS");
    }
    // the first SKP OS of the phase: R1.0 wants it after 128 TSEQ OS, the ECN lets it come at any time
    assert_eq!([rxeq(Rev::BASE, 5, 1, 0), rxeq(Rev::R1_1, 5, 1, 0), rxeq(Rev::LATEST, 5, 1, 0)], [1, 0, 0]);
}

/// U3-G7. R1.0: a partially nullified DPP may keep a valid CRC-32; the ECN: the CRC-32 shall be invalidated.
fn nullified(rev: Rev, crc_ok: bool) -> Vec<&'static str> {
    let mut w = W2::with_rev(rev);
    w.to_u0();
    let d = Dph { tt: TT_BULK, ..dph(1, 0, 4) };
    let b = hp_bytes_ssp(Pkt::Dp(d).to_dw(), Lcw::default());
    w.tx[0].dph(&b, 4);
    let crc = usb3::code::crc32(&[1, 2, 3, 4]);
    w.tx[0].dpp(&[1, 2, 3, 4], if crc_ok { crc } else { crc ^ 0x5555_5555 }, true);
    w.ack(0, 0, 1);
    w.end()
}

#[test]
fn g7_partially_nullified_dpp_crc_by_revision() {
    assert_eq!(nullified(Rev::BASE, true), Vec::<&str>::new(), "R1.0 allows a valid CRC-32");
    assert_eq!(nullified(Rev::R1_1, true), vec![Rule::NullCrc.id()]);
    assert_eq!(nullified(Rev::LATEST, true), vec![Rule::NullCrc.id()]);
    // an invalidated CRC-32 is right in every revision
    for (n, r) in REVS {
        assert_eq!(nullified(r, false), Vec::<&str>::new(), "{n}: invalidated CRC-32");
    }
    // the document alone (R1.0 plus the ECN) holds the link to the rule
    assert_eq!(nullified(Rev::BASE.with(Ecn::SspNullDpp), true), vec![Rule::NullCrc.id()]);
}

/// U3-X10. Only the NRDY / ERDY ECN (not in R1.1) forbids the Retry bit after an NRDY.
fn retry_after_nrdy(rev: Rev) -> Vec<&'static str> {
    let mut w = W::with_rev(rev);
    w.to_u0();
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 1, dir_in: true, ..Default::default() }));
    w.ack(1, s);
    w.flush();
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, rty: true, ..Default::default() }));
    w.ack(0, s);
    without_c6(w.end())
}

#[test]
fn x10_retry_after_nrdy_by_revision() {
    assert_eq!(retry_after_nrdy(Rev::BASE), Vec::<&str>::new());
    assert_eq!(retry_after_nrdy(Rev::R1_1), Vec::<&str>::new(), "R1.1 as printed has no such rule");
    assert_eq!(retry_after_nrdy(Rev::LATEST), vec![Rule::RetryAfterNrdy.id()]);
    assert_eq!(retry_after_nrdy(Rev::BASE.with(Ecn::NrdyErdy)), vec![Rule::RetryAfterNrdy.id()]);
}

/// U3-T7. R1.0: receivers may check symbols 14 / 15; the ECN: they shall not, so a port goes on to TS2 whatever those symbols are.
fn tsx(rev: Rev, odd: bool, ts2_after: Option<u32>) -> Vec<&'static str> {
    let mut w = W2::with_rev(rev);
    w.tx[0].odd_dc = odd;
    tsx_stream(&mut w, 40, ts2_after);
    w.end()
}

#[test]
fn t7_symbols_14_15_are_not_checked_by_revision() {
    let t7 = vec![Rule::TsxIgnore.id()];
    // the port that receives the odd TS1 ordered sets keeps sending TS1: wrong from the ECN on, allowed at R1.0
    assert_eq!(tsx(Rev::BASE, true, None), Vec::<&str>::new());
    assert_eq!(tsx(Rev::R1_1, true, None), t7);
    assert_eq!(tsx(Rev::LATEST, true, None), t7);
    assert_eq!(tsx(Rev::BASE.with(Ecn::TsxNoCheck), true, None), t7);
    // it goes on to TS2 (after 12 of them): right in every revision
    for (n, r) in REVS {
        assert_eq!(tsx(r, true, Some(12)), Vec::<&str>::new(), "{n}: the odd TS1 are accepted");
        // the same silence towards well-formed TS1 is no T7 violation (the timers decide, not this rule)
        assert_eq!(tsx(r, false, None), Vec::<&str>::new(), "{n}: well-formed TS1");
    }
}

/// U3-C6. 6.4.3.1 as printed (R1.0, R1.1) lists the units a SKP OS may follow: TS1, TS2, LMP, TP, data packet payload, logical idle; the ECN adds ITP, the other header packets and link commands.
fn skp_after(rev: Rev, what: &str) -> Vec<&'static str> {
    let mut w = W::with_rev(rev);
    w.auto_skp = false;
    w.to_u0();
    match what {
        "itp" => {
            let s = w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
            w.tx[0].skp();
            w.ack(0, s);
        }
        "tp" => {
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_STATUS, addr: 1, ep: 0, ..Default::default() }));
            w.tx[0].skp();
            w.ack(0, s);
        }
        "lc" => {
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_STATUS, addr: 1, ep: 0, ..Default::default() }));
            // the device's LGOOD and LCRD, and a SKP ordered set right behind them
            w.ack(0, s);
            w.tx[1].skp();
        }
        _ => unreachable!(),
    }
    w.end()
}

#[test]
fn c6_skp_placement_by_revision() {
    let c6 = vec![Rule::SkpPlacement.id()];
    for (n, r) in REVS {
        assert_eq!(skp_after(r, "tp"), Vec::<&str>::new(), "{n}: SKP after a TP");
    }
    assert_eq!(skp_after(Rev::BASE, "itp"), c6);
    assert_eq!(skp_after(Rev::R1_1, "itp"), c6);
    assert_eq!(skp_after(Rev::LATEST, "itp"), Vec::<&str>::new());
    assert_eq!(skp_after(Rev::BASE.with(Ecn::Skp1x2Placement), "itp"), Vec::<&str>::new());
    // a link command followed by a SKP ordered set
    assert_eq!(skp_after(Rev::BASE, "lc"), c6);
    assert_eq!(skp_after(Rev::R1_1, "lc"), c6);
    assert_eq!(skp_after(Rev::LATEST, "lc"), Vec::<&str>::new());
}

/// U3-C7. Gen 1x2: a group of SKP OS is a multiple of one plus the re-timers (R1.0 as printed: of the number of re-timers).
#[test]
fn c7_skp_count_at_x2_by_revision() {
    let x2skp = |r: Rev, a: u8, b: u8| without_c6(common::x2skp(r, a, b));
    let c7 = vec![Rule::SkpCountX2.id()];
    let none = Vec::<&str>::new();
    // no re-timer anywhere: one SKP OS per scheduled insertion, every revision (R1.0 as printed has a factor of zero: nothing to check)
    for (n, r) in REVS {
        assert_eq!(x2skp(r, 0, 0), none, "{n}: no re-timers");
    }
    // one re-timer announced and the sender inserts Y/354 x (1 + 1): right from the ECN on
    assert_eq!(x2skp(Rev::R1_1, 1, 1), none);
    assert_eq!(x2skp(Rev::LATEST, 1, 1), none);
    // the sender that follows the printed R1.0 text (Y/354 x 1 with one re-timer) is wrong from R1.1 on
    assert_eq!(x2skp(Rev::R1_1, 0, 1), c7);
    assert_eq!(x2skp(Rev::LATEST, 0, 1), c7);
    assert_eq!(x2skp(Rev::BASE, 0, 1), none);
    assert_eq!(x2skp(Rev::BASE.with(Ecn::Skp1x2Count), 0, 1), c7);
    // two re-timers: Y/354 x 3 is a multiple of 3, not of the printed 2
    assert_eq!(x2skp(Rev::LATEST, 2, 2), none);
    assert_eq!(x2skp(Rev::BASE, 2, 2), c7);
}

/// U3-B8. R1.0: a Gen 1 loopback slave retransmits the received symbols unmodified; the ECN lets it loop back in the 8b domain, an invalid group coming back as K28.4.
fn lb_sub(rev: Rev, declared: u32) -> Vec<&'static str> {
    use usb3::mac::Fault;
    loopneg::run_rev(&[], &[100], Fault::None, Fault::None, declared, None, rev).chk.rule_set()
}

#[test]
fn b8_gen1_loopback_domain_by_revision() {
    let b8 = vec![Rule::LoopbackDomain.id()];
    assert_eq!(lb_sub(Rev::BASE, 1), b8);
    assert_eq!(lb_sub(Rev::R1_1, 1), Vec::<&str>::new());
    assert_eq!(lb_sub(Rev::LATEST, 1), Vec::<&str>::new());
    assert_eq!(lb_sub(Rev::BASE.with(Ecn::Gen1Passthrough), 1), Vec::<&str>::new());
    // the K28.4 is a corrupted BDAT symbol like any other: more of them than the channel corrupted is U3-B4 from the ECN on
    assert_eq!(lb_sub(Rev::LATEST, 0), vec![Rule::BertLoop.id()]);
    // a clean loopback is clean in every revision
    for (n, r) in REVS {
        let c = loopneg::run_rev(&[], &[], usb3::mac::Fault::None, usb3::mac::Fault::None, 0, None, r);
        assert_eq!(c.chk.rule_set(), Vec::<&str>::new(), "{n}: clean loopback");
    }
}

/// U3-P16. The exit table of eSS.Disabled by revision (7.5.1.1.2, 7.5.1.2.3, ECN UFP Exit Condition Clarification).
#[test]
fn p16_disabled_exit_by_revision() {
    use usb3::ess::{Ev, Kind};
    let p16 = vec![Rule::DisabledExit.id()];
    let none = Vec::<&str>::new();
    let run = |k: Kind, m: Rev, c: Rev, ev: Ev| common::ess_run(k, m, c, &[(100, ev)]);
    // a hub's upstream port: VBUS valid takes it out in every revision
    for (n, r) in REVS {
        assert_eq!(run(Kind::HubUfp, r, r, Ev::VbusValid), none, "{n}: VBUS valid");
        assert_eq!(run(Kind::Dfp, r, r, Ev::Directed), none, "{n}: a downstream port when directed");
        // events that take no port of that kind out leave it in and are not violations
        assert_eq!(run(Kind::Dfp, r, r, Ev::Usb2BusReset), none, "{n}");
    }
    // 'when directed': a hub's upstream port that follows R1.0 stays; one that follows R1.1 leaves
    assert_eq!(run(Kind::HubUfp, Rev::LATEST, Rev::LATEST, Ev::Directed), none);
    assert_eq!(run(Kind::HubUfp, Rev::BASE, Rev::LATEST, Ev::Directed), p16, "R1.0 behaviour held to R1.1: it did not leave when directed");
    assert_eq!(run(Kind::HubUfp, Rev::BASE, Rev::BASE, Ev::Directed), none);
    assert_eq!(run(Kind::HubUfp, Rev::LATEST, Rev::BASE, Ev::Directed), p16, "R1.1 behaviour held to R1.0: it left without an event that takes it out");
    // the USB 2.0 bus reset takes a hub's upstream port out at R1.0 only
    assert_eq!(run(Kind::HubUfp, Rev::BASE, Rev::BASE, Ev::Usb2BusReset), none);
    assert_eq!(run(Kind::HubUfp, Rev::BASE, Rev::LATEST, Ev::Usb2BusReset), p16);
    assert_eq!(run(Kind::HubUfp, Rev::LATEST, Rev::LATEST, Ev::Usb2BusReset), none);
    assert_eq!(run(Kind::HubUfp, Rev::LATEST, Rev::BASE, Ev::Usb2BusReset), p16);
    // a peripheral's upstream port: a bus reset takes it out (tDisabledCount below 3) in every revision, 'directed' from the ECN on
    for (n, r) in REVS {
        assert_eq!(run(Kind::PeriphUfp, r, r, Ev::Usb2BusReset), none, "{n}");
    }
    assert_eq!(run(Kind::PeriphUfp, Rev::LATEST, Rev::LATEST, Ev::Directed), none);
    assert_eq!(run(Kind::PeriphUfp, Rev::BASE, Rev::LATEST, Ev::Directed), p16);
    assert_eq!(run(Kind::PeriphUfp, Rev::LATEST, Rev::BASE, Ev::Directed), p16);
    // tDisabledCount: the third entry without a configuration is eSS.Disabled.Error, a bus reset no longer takes the port out
    let mut c = usb3::ess::EssChecker::new(Kind::PeriphUfp, Rev::LATEST);
    for _ in 0..3 {
        c.enter(0);
        c.rx_detect(10);
        c.enter(0);
    }
    // (two entries per loop: the count is 6 here, well past 3)
    c.ev(100, Ev::Usb2BusReset);
    c.rx_detect(200);
    assert_eq!(c.rule_set(), p16, "a bus reset in eSS.Disabled.Error does not take the port out");
}

/// U3-R1. The re-timer's Polling.SpeedDetect exit by revision (the two tPollingSCDLFPSTimeout ECNs).
#[test]
fn r1_retimer_speed_detect_exit_by_revision() {
    use usb3::retimer::{RetimerChecker, SpeedDetect};
    let us = |n: u64| n * 1_000_000;
    let r1 = vec![Rule::RetimerExit.id()];
    let none = Vec::<&str>::new();
    // the handshake completes at port 0 at 0 us and at port 1 at 20 us; both ports have their four bursts by 5 us
    let log = SpeedDetect { hs: [Some(0), Some(us(20))], scd2: [None; 2], bursts: [Some(us(5)); 2] };
    assert_eq!([log.due(Rev::BASE), log.due(Rev::R1_1), log.due(Rev::LATEST)], [Some(us(80)), Some(us(60)), Some(us(60))]);
    let seen = |dut: Rev, chk: Rev, log: &SpeedDetect| {
        let mut c = RetimerChecker::new(chk);
        c.observe(log, log.due(dut), us(300));
        c.rule_set()
    };
    for (n, r) in REVS {
        assert_eq!(seen(r, r, &log), none, "{n}: a re-timer that follows its own revision");
    }
    assert_eq!(seen(Rev::BASE, Rev::LATEST, &log), r1, "R1.0 behaviour (80 us) held to the ECN (60 us): late");
    assert_eq!(seen(Rev::LATEST, Rev::BASE, &log), r1, "ECN behaviour (60 us) held to R1.0 (80 us): early");
    assert_eq!(seen(Rev::BASE, Rev::BASE.with(Ecn::RetimerPollTimer), &log), r1);
    // a successful SCD2 handshake at port 0 disables its timer (the update ECN, not the older one)
    let scd = SpeedDetect { scd2: [Some(us(30)), None], ..log };
    assert_eq!([scd.due(Rev::LATEST), scd.due(Rev::BASE.with(Ecn::RetimerPollTimer)), scd.due(Rev::BASE)], [Some(us(80)), Some(us(60)), Some(us(80))]);
    assert_eq!(seen(Rev::BASE.with(Ecn::RetimerPollTimer), Rev::LATEST, &scd), r1);
    assert_eq!(seen(Rev::LATEST, Rev::BASE.with(Ecn::RetimerPollTimer), &scd), r1);
    // the four bursts at each port come first when they come late; no timer can make the exit earlier than that
    let late = SpeedDetect { bursts: [Some(us(5)), Some(us(100))], ..log };
    for (n, r) in REVS {
        assert_eq!(late.due(r), Some(us(100)), "{n}");
    }
    // a re-timer that never starts Polling.RxEQ, or starts it before the bursts: flagged
    let mut c = RetimerChecker::new(Rev::LATEST);
    c.observe(&log, None, us(100));
    assert_eq!(c.rule_set(), r1);
    let mut c = RetimerChecker::new(Rev::LATEST);
    c.observe(&SpeedDetect { bursts: [Some(us(5)), None], ..log }, Some(us(70)), us(100));
    assert_eq!(c.rule_set(), r1);
    let mut c = RetimerChecker::new(Rev::LATEST);
    c.observe(&log, None, us(61));
    assert_eq!(c.rule_set(), none, "the 1 us of slack");
}

/// U3-X11. GET_FW_STATUS / SET_FW_STATUS and the FWStatus capability: reserved at R1.0 (a device answers STALL and has no such capability), defined by the ECN.
#[test]
fn x11_firmware_status_by_revision() {
    use common::{bos_get, fw_get, fw_set};
    let fw_run = |fw: bool, fault: bool, reqs: &[[u8; 8]], rev: Rev| without_c6(common::fw_run(fw, fault, reqs, rev));
    let x11 = vec![Rule::FwStatus.id()];
    let none = Vec::<&str>::new();
    // a device that supports it: the capability and the requests are what the ECN says; R1.0 sees reserved codes answered
    for (req, what) in [(bos_get(), "BOS"), (fw_get(0, 1), "state"), (fw_get(1, 32), "hash"), (fw_set(0), "disallow")] {
        assert_eq!(fw_run(true, false, &[req], Rev::LATEST), none, "{what}: latest");
        assert_eq!(fw_run(true, false, &[req], Rev::R1_1), none, "{what}: R1.1");
        assert_eq!(fw_run(true, false, &[req], Rev::BASE), x11, "{what}: R1.0");
        assert_eq!(fw_run(true, false, &[req], Rev::BASE.with(Ecn::FwUpdate)), none, "{what}: R1.0 plus the ECN");
    }
    // a device that does not support it STALLs: right in every revision
    for (n, r) in REVS {
        assert_eq!(fw_run(false, false, &[fw_get(0, 1)], r), none, "{n}: STALL");
        assert_eq!(fw_run(false, false, &[fw_set(1)], r), none, "{n}: STALL");
    }
    // requests that are not well formed are STALLed by a device that supports the ECN, and that is right in every revision
    for req in [fw_get(2, 1), fw_get(0, 2), fw_get(1, 31), fw_set(2)] {
        for (n, r) in REVS {
            assert_eq!(fw_run(true, false, &[req], r), none, "{n}: {req:02x?}");
        }
    }
    // an invalid update state
    assert_eq!(fw_run(true, true, &[fw_get(0, 1)], Rev::LATEST), x11);
    assert_eq!(fw_run(true, true, &[fw_get(0, 1)], Rev::R1_1), x11);
}

/// U3-X10, the Deferred bit: a hub sends a copy of the host's ACK TP with Retry back with DF set; the host discards the retry (ECN NRDY ERDY Behavior).
fn retry_after_deferred(rev: Rev) -> Vec<&'static str> {
    let mut w = W::with_rev(rev);
    // a hub is part of the topology (only a hub sets the Deferred bit, 8.3)
    w.c = usb3::checker::Checker::new(usb3::checker::CheckCfg { tseq_sets: 3, rev, hub: true, ..Default::default() });
    w.to_u0();
    let ack = |rty: bool| Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, rty, ..Default::default() });
    let s = w.hp(0, ack(true));
    w.ack(0, s);
    w.flush();
    // the hub's copy, deferred
    let s1 = w.seq[1];
    w.seq[1] = (s1 + 1) & 7;
    w.tx[1].hp(&hp_bytes(ack(true).to_dw(), Lcw { seq: s1, df: true, ..Default::default() }));
    w.ack(1, s1);
    w.flush();
    let s = w.hp(0, ack(true));
    w.ack(0, s);
    without_c6(w.end())
}

#[test]
fn x10_retry_after_the_deferred_bit_by_revision() {
    assert_eq!(retry_after_deferred(Rev::BASE), Vec::<&str>::new());
    assert_eq!(retry_after_deferred(Rev::R1_1), Vec::<&str>::new());
    assert_eq!(retry_after_deferred(Rev::LATEST), vec![Rule::RetryAfterNrdy.id()]);
}

/// A negotiated line keeps its revision across the rate change (`CheckCfg::auto`, `set_gen2`).
#[test]
fn the_revision_survives_a_rate_change() {
    use usb3::checker::{CheckCfg, Checker};
    for (n, r) in REVS {
        let cfg = CheckCfg::auto(CheckCfg::default(), CheckCfg::gen2()).with_rev(r);
        let mut c = Checker::new(cfg);
        assert_eq!(c.cfg_rev(), r, "{n}");
        c.set_gen2(true, 1000);
        assert_eq!(c.cfg_rev(), r, "{n} after the switch to Gen 2");
        c.set_gen2(false, 2000);
        assert_eq!(c.cfg_rev(), r, "{n} after the switch back");
    }
}

#[test]
fn every_history_row_has_a_version_test() {
    // the rows of HISTORY and the tests of this file that exercise them
    let tested = ["U3-G9", "U3-G7", "U3-X10", "U3-T7", "U3-C6", "U3-C7", "U3-B8", "U3-P16", "U3-R1", "U3-X11"];
    for h in HISTORY {
        assert!(tested.contains(&h.id), "rule {} has a history but no version test in tests/versions.rs", h.id);
    }
    for t in tested {
        assert!(HISTORY.iter().any(|h| h.id == t), "{t} is tested but has no history");
    }
}
