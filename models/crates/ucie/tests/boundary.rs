// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The numeric limits of the checker at their edge: the value of the specification passes and one unit beyond it is reported (a tick is 125 ps; the sideband and mainband UI counts
//! are exact, the millisecond timers are scaled by `MS` ticks, "defined here"). The equality checks (64 UI words, 4 / 8 UI frames, 128 iterations, 4096 UI of LFSR, the UI of
//! 4 and 8 GT/s) are pinned by the clean runs of `tests/clean.rs`: a limit moved by one makes every clean run fail.

mod common;
use common::*;
use ucie::link::Link;
use ucie::pins::Geometry;
use ucie::sb;
use ucie::seq_table::*;

fn gap_run(gap_ui: u32) -> Vec<&'static str> {
    let mut s = Syn::new();
    s.state(10, 0, S_SBINIT, false);
    s.word(100, 0, sb::PATTERN, gap_ui).word(100 + 640 + 10 * u64::from(gap_ui), 0, sb::PATTERN, 32);
    s.run(3000)
}

#[test]
fn the_gap_between_words_is_32_ui() {
    assert_eq!(gap_run(32), Vec::<&str>::new());
    assert_eq!(gap_run(31), vec!["UC-SB2"]);
    assert_eq!(gap_run(33), Vec::<&str>::new());
}

#[test]
fn a_state_is_left_within_8_ms_plus_50_percent() {
    let limit = 8 * MS * 3 / 2;
    // SBINIT -> TRAINERROR (no handshake needed from SBINIT), entered from RESET at tick 100
    let mut s = Syn::new();
    s.state(100, 0, S_SBINIT, false).state(100 + limit + 1, 0, S_TRAINERROR, false);
    assert_eq!(s.run(100 + limit + 60), Vec::<&str>::new());
    let mut s = Syn::new();
    s.state(100, 0, S_SBINIT, false).state(100 + limit + 2, 0, S_TRAINERROR, false);
    assert_eq!(s.run(100 + limit + 60), vec!["UC-LT5"]);
}

#[test]
fn reset_lasts_at_least_4_ms() {
    let ms4 = 4 * MS;
    let run = |held: u64| {
        let mut s = Syn::new();
        s.state(100, 0, S_SBINIT, false).state(200, 0, S_TRAINERROR, false).state(300, 0, S_RESET, false).state(300 + held, 0, S_SBINIT, false);
        s.run(300 + held + 20)
    };
    assert_eq!(run(ms4), Vec::<&str>::new());
    assert_eq!(run(ms4 - 1), vec!["UC-LT6"]);
}

#[test]
fn pattern_bursts_repeat_every_2_ms() {
    let run = |apart: u64| {
        let mut s = Syn::new();
        s.state(10, 0, S_SBINIT, false);
        s.word(100, 0, sb::PATTERN, 32).word(100 + apart, 0, sb::PATTERN, 32);
        s.run(100 + apart + 3000)
    };
    // the check allows 5000 ticks of slack (four extra iterations after a detection and one word, "defined here")
    assert_eq!(run(2 * MS - 5000), Vec::<&str>::new());
    assert_eq!(run(2 * MS - 5001), vec!["UC-LT7"]);
}

fn tx_fault(f: impl Fn(&mut ucie::mb::MbFlt)) -> Vec<&'static str> {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    f(&mut l.a.mbtx.flt);
    run_checked(&mut l, 1_500_000, 5000).ids
}

#[test]
fn the_clock_runs_16_ui_after_the_last_frame() {
    // an odd postamble ends with CKP high and the park to differential low is one more clock edge, so 15 UI looks like 16; 14 UI is the first value the checker can tell
    assert_eq!(tx_fault(|f| f.post_ui = 16), Vec::<&str>::new());
    assert_eq!(tx_fault(|f| f.post_ui = 14), vec!["UC-MB4"]);
}

#[test]
fn the_clock_repair_pattern_is_quiet_for_16_ui() {
    // an iteration of 48 UI is 17 UI from the last edge of one burst to the first of the next; the rule needs 16 UI of quiet clock
    assert_eq!(tx_fault(|f| f.clk_iter = 48), Vec::<&str>::new());
    assert_eq!(tx_fault(|f| f.clk_iter = 47), Vec::<&str>::new());
    assert_eq!(tx_fault(|f| f.clk_iter = 46), vec!["UC-TR1"]);
}

#[test]
fn words_closer_than_3_ui_are_judged_by_their_length_and_gap_only() {
    // a 64 UI word followed by another within 2 UI is a gap violation and not a length violation (the length check at the start of the next word)
    assert_eq!(gap_run(2), vec!["UC-SB2"]);
    // a 62 UI word followed within 2 UI is both
    let mut s = Syn::new();
    s.state(10, 0, S_SBINIT, false);
    s.word(100, 0, sb::PATTERN, 2).word(100 + 640 + 20, 0, sb::PATTERN, 32);
    s.tweak(|t, i, d| {
        if i == 0 && (100 + 620..100 + 640).contains(&t) {
            d.sb_ck = ucie::pins::Level::Lo;
        }
    });
    let ids = s.run(3000);
    assert!(ids.contains(&"UC-SB1") && ids.contains(&"UC-SB2"), "{ids:?}");
}

fn irdy_after_linkerror(clocks: usize) -> Vec<&'static str> {
    use ucie::ifc::{self, IfcChecker, Kind, Sample};
    let s = |sts: u8, irdy: bool| Sample { sts, irdy, ..Sample::default() };
    let mut c = IfcChecker::new(Kind::Rdi);
    c.sample(s(ifc::RESET, false));
    c.sample(s(ifc::LINKERROR, false));
    for _ in 0..clocks {
        c.sample(s(ifc::RESET, true));
    }
    c.rule_ids()
}

#[test]
fn lp_irdy_after_linkerror_is_allowed_for_8_clocks_only() {
    // 10.1.3: "permitted for lp_irdy to be asserted for a few clocks but it must be de-asserted eventually"; the number of clocks is defined here (ifc::IRDY_LE_CLOCKS = 8)
    assert_eq!(irdy_after_linkerror(ucie::ifc::IRDY_LE_CLOCKS as usize), Vec::<&str>::new());
    assert_eq!(irdy_after_linkerror(ucie::ifc::IRDY_LE_CLOCKS as usize + 1), vec!["UC-RD3"]);
}

#[test]
fn lp_irdy_in_a_reset_that_did_not_come_from_linkerror_is_never_allowed() {
    use ucie::ifc::{self, IfcChecker, Kind, Sample};
    let mut c = IfcChecker::new(Kind::Rdi);
    c.sample(Sample { sts: ifc::RESET, irdy: true, ..Sample::default() });
    assert_eq!(c.rule_ids(), vec!["UC-RD3"]);
}

#[test]
fn pl_trdy_in_linkerror_only_during_the_stall_handshake() {
    use ucie::ifc::{self, IfcChecker, Kind, Sample};
    let run = |stallreq: bool, stallack: bool| {
        let mut c = IfcChecker::new(Kind::Rdi);
        c.sample(Sample { sts: ifc::RESET, ..Sample::default() });
        c.sample(Sample { sts: ifc::LINKERROR, trdy: true, stallreq, stallack, ..Sample::default() });
        c.rule_ids()
    };
    assert_eq!(run(true, false), Vec::<&str>::new());
    assert_eq!(run(false, false), vec!["UC-RD4"]);
    // after lp_stallack the Physical Layer de-asserts pl_trdy (10.3.3.7)
    assert_eq!(run(true, true), vec!["UC-RD4"]);
}

/// The 68B stream is not paused in its middle (3.3.2.1): the transmitter withholds the PDS for `ticks` ticks; the PHY's block queue drains first and Valid frames stay on the
/// 8 UI grid (UC-MB1), so a withholding of up to `PDS_GAP_OK_TICKS` ticks leaves a gap of 8 UI on the pins at most and one tick more a gap of 16 UI. The checker reports a gap of
/// at least 16 UI (defined here): the limit is observable only above 16 (a limit of 9 .. 16 reports the same gaps, because gaps come in multiples of 8 UI), which the +1 mutant of
/// `f2_idle_ui` shows; the -1 mutant is an equivalent mutant (mutation-report.md).
fn nopds_run(ticks: u64) -> Vec<&'static str> {
    use ucie::d2d::{Adapter, F2Flt};
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    let (mut aa, ab) = (Adapter::with_format(200, 2), Adapter::with_format(200, 2));
    aa.flt2 = Some(F2Flt::NoPds(3, ticks));
    l.ada = Some(aa);
    l.adb = Some(ab);
    run_checked_ad(&mut l, 6_000_000, 200).ids
}

const PDS_GAP_OK_TICKS: u64 = 63;

#[test]
fn a_gap_in_a_68b_stream_is_allowed_up_to_16_ui() {
    assert_eq!(nopds_run(10), Vec::<&str>::new());
    // calibrated: 63 ticks of withholding leave a gap of 8 UI on the pins, 64 ticks a gap of 16 UI (the Sequence Number Handshake Phase shifts the tick alignment of the third idle point)
    assert_eq!(nopds_run(PDS_GAP_OK_TICKS), Vec::<&str>::new());
    assert_eq!(nopds_run(PDS_GAP_OK_TICKS + 1), vec!["UC-AD15"]);
}

/// Module 0 requests L1 at tick 100 and module 1 answers (PM response) with the word starting at `resp_t`.
fn pm_response_at(resp_t: u64) -> Vec<&'static str> {
    use ucie::chk::Checker;
    let m = ucie::msg::by_name("LinkMgmt.RDI.Req.L1");
    let r = ucie::msg::by_name("LinkMgmt.RDI.Rsp.L1");
    let rq = ucie::sb::msg_hdr(ucie::sb::SRC_ADAPTER, ucie::sb::DST_REMOTE | 1, m.code, m.sub, 0, None);
    let rs = ucie::sb::msg_hdr(ucie::sb::SRC_ADAPTER, ucie::sb::DST_REMOTE | 1, r.code, r.sub, 0, None);
    let _ = Checker::new(Geometry::STD16, MS);
    let mut s = Syn::new();
    s.pm_adapter(0, ucie::phy::RDI_L1);
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = ucie::pins::Level::Lo);
    s.pkt(100, 0, rq, None).pkt(resp_t, 1, rs, None);
    s.run(resp_t + 3000)
}

/// 10.1.7: "must respond to it within 2 us": the response whose word starts 16001 ticks after the request word is in time (the request word is decoded about 640 ticks after it
/// starts and the 2 us limit is 16000 ticks of 125 ps; the offset was calibrated), one tick later it is not.
#[test]
fn a_pm_response_is_due_within_2_us() {
    assert_eq!(pm_response_at(100 + 16_001), Vec::<&str>::new());
    assert!(pm_response_at(100 + 16_002).contains(&"UC-PM2"));
}

/// Module 0 requests L1 at 100, module 1 answers PMNAK at 900, module 0 requests again at `again_t`.
fn pm_retry_at(again_t: u64) -> Vec<&'static str> {
    let mk = |n: &str| {
        let m = ucie::msg::by_name(n);
        ucie::sb::msg_hdr(ucie::sb::SRC_ADAPTER, ucie::sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
    };
    let mut s = Syn::new();
    s.pm_adapter(0, ucie::phy::RDI_L1);
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = ucie::pins::Level::Lo);
    s.pkt(100, 0, mk("LinkMgmt.RDI.Req.L1"), None).pkt(900, 1, mk("LinkMgmt.RDI.Rsp.PMNAK"), None).pkt(again_t, 0, mk("LinkMgmt.RDI.Req.L1"), None);
    s.run(again_t + 3000)
}

/// 10.1.7: PM entry is retried "at least 2 us after receiving the {LinkMgmt.RDI.Rsp.PMNAK}": the PMNAK word starts at 900, so a request word starting at 16900 (16000 ticks later) is
/// in time and one starting a tick earlier is UC-PM5.
#[test]
fn a_pm_request_after_a_pmnak_waits_2_us() {
    assert_eq!(pm_retry_at(900 + 16_000), Vec::<&str>::new());
    assert_eq!(pm_retry_at(900 + 15_999), vec!["UC-PM5"]);
}
