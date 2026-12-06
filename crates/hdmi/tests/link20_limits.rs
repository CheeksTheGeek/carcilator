// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit and picosecond-exact tests of the HDMI 2.0 rules: for every limit the value exactly at the limit passes and one unit (a character, a ps, a Hz step) beyond fails with
//! exactly the rule's id. Limits are those of the specification text (cited in `rules20.rs`); the unit of every time limit here is the picosecond.
mod t20;
use hdmi::hf_vsdb::{self, HfVsdb};
use hdmi::infoframe::Avi;
use hdmi::link20::Cfg20;
use hdmi::rev::Rev;
use hdmi::tmds;
use hdmi::{MS, US};
use t20::*;

fn ids(tl: &Tl, c: Cfg20) -> Vec<String> {
    tl.run(c).ids()
}

fn pass(tl: &Tl) {
    let i = ids(tl, cfg());
    assert!(i.is_empty(), "{i:?}");
}

fn only(tl: &Tl, id: &str) {
    assert_eq!(ids(tl, cfg()), vec![id.to_string()]);
}

/// Pass at `ok`, fail with `id` at `bad` (a builder over the limit value).
fn edge(id: &str, ok: u64, bad: u64, mk: impl Fn(u64) -> Tl) {
    let i = ids(&mk(ok), cfg());
    assert!(i.is_empty(), "{id}: at the limit {ok}: {i:?}");
    assert_eq!(ids(&mk(bad), cfg()), vec![id.to_string()], "{id}: beyond the limit at {bad}");
}

#[test]
fn r4_scrambled_video_within_100_ms_of_scrambling_enable() {
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    let fr = first_run(&canon);
    let mk = |gap: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x02, 1)).at(0, Ev::Write(0x20, 1)).at(0, Ev::Stop);
        let first = gap; // time of the first scrambled control code (index fr + 8)
        let base = first - (fr as u64 + 8) * CLK;
        tl.chars(base, CLK, &raw);
        tl.poll(10 * MS, base + raw.len() as u64 * CLK, 100 * MS);
        tl
    };
    edge("HDMI2-R4", 100 * MS, 100 * MS + 1, mk);
    edge("HDMI2-R4", 100 * MS, 100 * MS + CLK, mk);
}

#[test]
fn r12_r13_clock_resumes_between_1_and_100_ms_after_the_ratio_write() {
    let mk = |gap: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 0)).clocks(0, CLK, 10);
        tl.at(MS, Ev::Write(0x20, 2)).at(MS + gap, Ev::Clock);
        tl
    };
    edge("HDMI2-R12", MS, MS - 1, mk);
    edge("HDMI2-R13", 100 * MS, 100 * MS + 1, mk);
    // the same two limits with the clock pulse count unchanged: exactly at the limits no rule reports
    pass(&mk(MS));
    pass(&mk(100 * MS));
}

#[test]
fn r1_r2_the_340_mcsc_boundary_in_ps() {
    // ratio 1/10: the character period is the clock period; 340 Mcsc is a period of 2941.176 ps, so 2942 ps is below the limit and 2941 ps above it
    let mk = |p: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 1)).clocks(MS, p, 8);
        tl
    };
    edge("HDMI2-R2", 2942, 2941, mk);
    // ratio 1/40: the character period is a quarter of the clock period (340 Mcsc = 11764.7 ps); scrambling is not enabled here
    let mk2 = |p: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 2)).clocks(MS, p, 8);
        tl
    };
    only(&mk2(11_764), "HDMI2-R1");
    only(&mk2(11_765), "HDMI2-R2");
    // above the limit with scrambling and the right ratio: nothing
    let mk3 = |p: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 3)).clocks(MS, p, 8);
        tl
    };
    pass(&mk3(11_764));
}

#[test]
fn s7_update_flags_are_read_at_least_every_250_ms() {
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    let mk = |gap: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 1));
        tl.chars(MS, CLK, &raw);
        tl.at(5 * MS, Ev::Read(0x10, 0)).at(5 * MS, Ev::Stop);
        tl.at(5 * MS + gap, Ev::Tick);
        tl
    };
    edge("HDMI2-S7", 250 * MS, 250 * MS + 1, mk);
}

#[test]
fn s9_registers_reset_after_hpd_low_for_100_ms() {
    let mk = |low: u64, v: u8| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 1)).at(MS, Ev::Hpd(false)).at(MS + low, Ev::Hpd(true)).at(MS + low + MS, Ev::Read(0x20, v));
        tl
    };
    pass(&mk(100 * MS, 0));
    only(&mk(100 * MS, 1), "HDMI2-S9");
    // one ps short of 100 ms the sink keeps its configuration
    pass(&mk(100 * MS - 1, 1));
}

#[test]
fn s13_ced_update_when_more_than_4_errors_per_second() {
    let mk = |n: u64| {
        let mut tl = Tl::default();
        tl.at(MS, Ev::CedErr(n as usize)).at(2 * MS, Ev::Read(0x10, 0));
        tl
    };
    edge("HDMI2-S13", 4, 5, mk);
}

#[test]
fn q1_the_sink_waits_tbuf_of_4_7_us() {
    let mk = |idle: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1)).at(MS, Ev::Raise(1));
        tl.at(5 * MS, Ev::Bus(true, true, false));
        tl.at(5 * MS + idle, Ev::Bus(true, false, true));
        tl.at(5 * MS + idle + US, Ev::Bus(false, false, true));
        tl.at(5 * MS + idle + 2 * US, Ev::Bus(false, false, false));
        tl
    };
    edge("HDMI2-Q1", 4_700_000, 4_700_000 - 1, mk);
}

#[test]
fn q2_the_sink_releases_sda_within_3_45_us_of_scl_low() {
    let mk = |held: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1)).at(MS, Ev::Raise(1));
        tl.at(5 * MS - 10 * US, Ev::Bus(true, true, false));
        tl.at(5 * MS, Ev::Bus(true, false, true));
        tl.at(5 * MS + US, Ev::Bus(false, false, true));
        tl.at(5 * MS + US + held, Ev::Bus(false, false, true));
        tl.at(5 * MS + US + held + 1, Ev::Bus(false, false, false));
        tl
    };
    edge("HDMI2-Q2", 3_450_000, 3_450_001, mk);
}

#[test]
fn q3_the_sink_releases_sda_at_1_ms_without_scl() {
    let mk = |rel: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1)).at(MS, Ev::Raise(1));
        tl.at(5 * MS - 10 * US, Ev::Bus(true, true, false));
        tl.at(5 * MS, Ev::Bus(true, false, true));
        tl.at(5 * MS + rel, Ev::Bus(true, true, false));
        tl
    };
    edge("HDMI2-Q3", MS, MS + 1, mk);
}

#[test]
fn q4_retry_after_a_time_out_waits_10_ms() {
    let mk = |retry: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1)).at(MS, Ev::Raise(1));
        tl.at(5 * MS - 10 * US, Ev::Bus(true, true, false));
        tl.at(5 * MS, Ev::Bus(true, false, true));
        tl.at(5 * MS + MS, Ev::Bus(true, true, false));
        let r2 = 6 * MS + retry;
        tl.at(r2 - 10 * US, Ev::Bus(true, true, false));
        tl.at(r2, Ev::Bus(true, false, true));
        tl.at(r2 + US, Ev::Bus(false, false, true));
        tl.at(r2 + 2 * US, Ev::Bus(false, false, false));
        tl
    };
    edge("HDMI2-Q4", 10 * MS, 10 * MS - 1, mk);
}

fn test_rr(delay_ms: u64, at: u64) -> Tl {
    let mut tl = Tl::default();
    tl.at(0, Ev::Write(0x30, 1));
    tl.at(MS, Ev::Write(0xC0, 0x80 | delay_ms as u8)).at(MS, Ev::Stop);
    tl.at(MS + at - 10 * US, Ev::Bus(true, true, false));
    tl.at(MS + at, Ev::Bus(true, false, true));
    tl.at(MS + at + US, Ev::Bus(false, false, true));
    tl.at(MS + at + 2 * US, Ev::Bus(false, false, false));
    tl
}

#[test]
fn q6_q7_the_test_read_request_window() {
    // TestReadRequestDelay 10 ms: from 10 - 0.5 ms to 10 + max(1, 20 % of 10) = 12 ms
    edge("HDMI2-Q6", 10 * MS - 500 * US, 10 * MS - 500 * US - 1, |at| test_rr(10, at));
    edge("HDMI2-Q7", 12 * MS, 12 * MS + 1, |at| test_rr(10, at));
    // delay 2 ms: the upper bound is 2 + max(1.0, 0.4) = 3 ms (the 1.0 ms floor)
    edge("HDMI2-Q7", 3 * MS, 3 * MS + 1, |at| test_rr(2, at));
    edge("HDMI2-Q6", 2 * MS - 500 * US, 2 * MS - 500 * US - 1, |at| test_rr(2, at));
}

#[test]
fn q8_a_flag_transition_is_followed_by_a_read_request_within_20_ms() {
    let mk = |at: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1)).at(MS, Ev::Raise(1));
        tl.at(MS + at - 10 * US, Ev::Bus(true, true, false));
        tl.at(MS + at, Ev::Bus(true, false, true));
        tl.at(MS + at + US, Ev::Bus(false, false, true));
        tl.at(MS + at + 2 * US, Ev::Bus(false, false, false));
        tl
    };
    edge("HDMI2-Q8", 20 * MS, 20 * MS + 1, mk);
}

#[test]
fn r5_the_unscrambled_sequence_is_exactly_eight_characters() {
    let canon = frames(4, Avi::default());
    let fr = first_run(&canon);
    let st = sscp_starts(&canon);
    let mk = |len: u64| {
        let runs: Vec<(usize, usize)> = std::iter::once((fr, 8)).chain(st.iter().enumerate().map(|(i, s)| (*s, if i == 1 { len as usize } else { 8 }))).collect();
        base(&scramble_runs(&canon, &runs), true, 1)
    };
    pass(&mk(8));
    only(&mk(7), "HDMI2-R5");
    only(&mk(9), "HDMI2-R5");
}

#[test]
fn r7_one_sscp_per_field_is_enough_and_none_is_not() {
    let canon = frames(4, Avi::default());
    let fr = first_run(&canon);
    let st = sscp_starts(&canon);
    // an SSCP in every field except field 2
    let runs: Vec<(usize, usize)> = vec![(fr, 8), (st[0], 8), (st[1], 8), (st[3], 8)];
    only(&base(&scramble_runs(&canon, &runs), true, 1), "HDMI2-R7");
}

#[test]
fn cts_sscp_on_every_control_period_is_accepted() {
    // 6.1.2.4.1: a Sink supports more frequent SSCPs than one per field (CTS test equipment sends one every one or more lines)
    let canon = frames(4, Avi::default());
    let ctl = |t: &hdmi::stream::Triple| t.iter().all(|c| tmds::decode_control(*c).is_some());
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 1;
    while i + 8 <= canon.len() {
        if ctl(&canon[i]) && !ctl(&canon[i - 1]) && canon[i..i + 8].iter().all(ctl) {
            runs.push((i, 8));
            i += 8;
        } else {
            i += 1;
        }
    }
    runs.insert(0, (first_run(&canon), 8));
    assert!(runs.len() > 20, "{}", runs.len());
    pass(&base(&scramble_runs(&canon, &runs), true, 1));
}

#[test]
fn r16_the_status_clears_two_field_periods_after_the_last_scrambled_codes() {
    let (tl0, _) = clean();
    let l = tl0.run(cfg());
    let (la, fp) = (l.last_activity().unwrap(), l.field_period().unwrap());
    let mk = |at: u64| {
        let (mut tl, _) = clean();
        tl.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
        tl.at(at, Ev::Read(0x21, 1)).at(at, Ev::Stop);
        tl
    };
    edge("HDMI2-R16", la + 2 * fp, la + 2 * fp + 1, mk);
}

#[test]
fn y1_the_pixel_clock_of_4_2_0_is_at_least_590_mhz() {
    let canon = frames_cfg(3, |s| s.avi = Some(Avi { y: 3, vic: 97, ..Default::default() }));
    let mk = |hz: u64| {
        let mut tl = Tl::default();
        tl.chars(MS, 3_000, &canon);
        let mut c = cfg();
        c.sends_420 = true;
        c.pixel_clock_hz = Some(hz);
        (tl, c)
    };
    let (a, ca) = mk(590_000_000);
    assert!(ids(&a, ca).is_empty());
    let (b, cb) = mk(589_999_999);
    assert_eq!(ids(&b, cb), vec!["HDMI2-Y1"]);
    // and from the measured clock: pixel clock = 2 x character rate at 8 bit
    let mkm = |p: u64| {
        let mut tl = Tl::default();
        tl.chars(MS, p, &canon).clocks(MS, p, 10);
        let mut c = cfg();
        c.sends_420 = true;
        (tl, c)
    };
    let (a, ca) = mkm(3_389);
    assert!(ids(&a, ca).is_empty(), "3389 ps");
    let (b, cb) = mkm(3_390);
    assert_eq!(ids(&b, cb), vec!["HDMI2-Y1"], "3390 ps");
}

#[test]
fn e1_e4_hf_vsdb_limits() {
    use hdmi::edid::{CeaExt, EdidBuilder, Vsdb};
    let edid = |h: HfVsdb| {
        let mut e = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
        let mut c: CeaExt = e.cea.take().unwrap();
        c.extra_blocks.push(h.block());
        e.cea = Some(c);
        e.build()
    };
    let ids = |h: HfVsdb| hf_vsdb::check(&edid(h), Rev::V20).iter().map(|v| v.rule.id()).collect::<Vec<_>>();
    let h = |len: usize| HfVsdb { length: Some(len), ..HfVsdb::scdc() };
    assert!(ids(h(7)).is_empty());
    assert!(ids(h(31)).is_empty());
    assert_eq!(ids(h(6)), vec!["HDMI2-E1"]);
    let f = |frl: u8, rate: u8| HfVsdb { max_frl_rate: frl, max_tmds_char_rate: rate, ..HfVsdb::scdc() };
    assert!(ids(f(1, 60)).is_empty());
    assert_eq!(ids(f(1, 59)), vec!["HDMI2-E4"]);
    assert!(ids(f(2, 120)).is_empty());
    assert_eq!(ids(f(2, 119)), vec!["HDMI2-E4"]);
    let _ = tmds::CONTROL;
}

#[test]
fn r13_and_r4_one_clock_outage_is_one_defect() {
    // One write sets Scrambling_Enable and changes the ratio. The clock resumes `clock_at` after it and the first scrambled control code follows at `video_at`.
    // Clock 120 ms, video 120 ms is ONE defect (the outage overruns 6.1.3.2 step 3: R13); the video that cannot start while the clock is off is its consequence, not a second
    // report of 6.1.3.1. A clock back at 50 ms with scrambled video 100 ms + 1 ps after the write is R4 alone (the attribution does not hide a real 6.1.3.1 defect).
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    let fr = first_run(&canon);
    let mk = |clock_at: u64, video_at: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x20, 3)).at(0, Ev::Stop).at(clock_at, Ev::Clock);
        let base = video_at - (fr as u64 + 8) * CLK;
        tl.chars(base, CLK, &raw);
        tl.poll(10 * MS, base + raw.len() as u64 * CLK, 100 * MS);
        tl
    };
    assert_eq!(ids(&mk(120 * MS, 120 * MS), cfg()), vec!["HDMI2-R13".to_string()]);
    assert_eq!(ids(&mk(50 * MS, 100 * MS + 1), cfg()), vec!["HDMI2-R4".to_string()]);
}
