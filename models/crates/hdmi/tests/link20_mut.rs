// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests written to kill the survivors of the source mutation of `link20.rs` (tools/hdmi2/mutate_src.sh, docs/ref/hdmi/mutation2.md): the places where a boundary, a table of
//! register offsets or an attribution was pinned by no test. Every test names the rule and the clause it holds the checker to.
mod t20;
use hdmi::hf_vsdb::HfVsdb;
use hdmi::infoframe::Avi;
use hdmi::{MS, US};
use t20::*;

fn omitting(frames_n: usize, omit: Option<usize>) -> Tl {
    let canon = frames(frames_n, Avi::default());
    let fr = first_run(&canon);
    let st = sscp_starts(&canon);
    let mut runs: Vec<(usize, usize)> = vec![(fr, 8)];
    for (i, s) in st.iter().enumerate() {
        if Some(i) != omit {
            runs.push((*s, 8));
        }
    }
    base(&scramble_runs(&canon, &runs), true, 1)
}

#[test]
fn r7_the_first_field_is_not_judged_and_a_single_sscp_does_not_excuse_later_fields() {
    // 6.1.2.4: one SSCP per field. The stream starts mid-field with its own SSCP: the first field boundary is not judged (defined here), every later field without an SSCP is,
    // the last one only when the next boundary arrives (so an omission in the final field of the stream is not reported).
    let n = sscp_starts(&frames(6, Avi::default())).len();
    assert_eq!(n, 6);
    for omit in 0..n {
        let want: Vec<&str> = if omit == 0 || omit == n - 1 { vec![] } else { vec!["HDMI2-R7"] };
        assert_eq!(omitting(6, Some(omit)).run(cfg()).ids(), want, "SSCP of field {omit} omitted");
    }
    // only the stream's own first SSCP, nothing else: every later field is missing one
    let canon = frames(6, Avi::default());
    let only_first = base(&scramble_runs(&canon, &[(first_run(&canon), 8)]), true, 1);
    assert_eq!(only_first.run(cfg()).ids(), vec!["HDMI2-R7"]);
}

#[test]
fn r7_is_judged_from_the_start_of_active_video_exactly() {
    // the field boundary at time `t` counts when `t >= video_from` (the polling rule S7 and R7 apply from the first active video: defined here)
    let l = omitting(6, Some(2)).run(cfg());
    let t = l.reports.iter().find(|r| r.id == "HDMI2-R7").expect("R7").t;
    let mut c = cfg();
    c.video_from = Some(t);
    assert_eq!(omitting(6, Some(2)).run(c).ids(), vec!["HDMI2-R7"], "video starts exactly at the boundary");
    let mut c = cfg();
    c.video_from = Some(t + 1);
    assert!(omitting(6, Some(2)).run(c).ids().is_empty(), "video starts 1 ps after the boundary");
}

#[test]
fn clock_edges_a_whole_millisecond_apart_are_not_a_running_clock() {
    // a gap of 1 ms or more is a stopped clock (6.1.3.2 allows 1 ms .. 100 ms of suspension): no character rate is derived from it, one ps less and it is a (slow) clock
    let rate = |gap: u64| {
        let mut tl = Tl::default();
        tl.at(5 * MS, Ev::Clock).at(5 * MS + gap, Ev::Clock);
        tl.run(cfg()).char_rate_hz
    };
    assert_eq!(rate(MS), None);
    assert!(rate(MS - 1).is_some());
}

#[test]
fn s1_a_read_without_scdc_present_is_reported() {
    let mut c = cfg();
    c.hf = Some(HfVsdb { scdc_present: false, ..HfVsdb::scdc() });
    let mut tl = Tl::default();
    tl.at(MS, Ev::Read(0x10, 0)).at(MS, Ev::Stop);
    assert_eq!(tl.run(c).ids(), vec!["HDMI2-S1"]);
}

#[test]
fn s4_exactly_the_offsets_of_table_10_15_are_defined() {
    // Table 10-15 (10.4.1.1): 0x01 0x02 0x10 0x11 0x20 0x21 0x30 0x31 0x35 0x40 0x41 0x42 0x50 .. 0x5A 0xC0 0xD0 .. 0xFF; "All Remaining Offsets: Reserved, Sinks shall return 0"
    let defined = |o: u8| matches!(o, 0x01 | 0x02 | 0x10 | 0x11 | 0x20 | 0x21 | 0x30 | 0x31 | 0x35 | 0x40..=0x42 | 0x50..=0x5A | 0xC0 | 0xD0..=0xFF);
    for o in 0..=255u8 {
        if o == 0x21 {
            continue; // the scrambler status has its own rules
        }
        let mut tl = Tl::default();
        tl.at(MS, Ev::Read(o, 1)).at(MS, Ev::Stop);
        let want: Vec<&str> = if defined(o) { vec![] } else { vec!["HDMI2-S4"] };
        assert_eq!(tl.run(cfg()).ids(), want, "offset {o:#04x} reads 1");
    }
}

#[test]
fn s12_every_counter_register_must_read_zero_after_a_read_of_the_block() {
    // 10.4.1.8: reading the CED block clears the counters (the Valid bit of the high bytes stays): a second read of any counter byte that is non zero is S12; the checksum is not a counter
    let block = [1u8, 0x80, 0, 0x80, 0, 0x80, 0x7F]; // Lane 0 count 1, valid bits of lanes 0 .. 2, checksum: the seven bytes add up to 0
    assert_eq!(block.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
    let is_count = |o: u8| matches!(o, 0x50..=0x55 | 0x57..=0x5A);
    let is_high = |o: u8| matches!(o, 0x51 | 0x53 | 0x55 | 0x58 | 0x5A);
    for o in 0x50..=0x5Au8 {
        for v in [0x01u8, 0x7F, 0x80, 0xFF] {
            let mut tl = Tl::default();
            for (i, b) in block.iter().enumerate() {
                tl.at(MS, Ev::Read(0x50 + i as u8, *b));
            }
            tl.at(MS, Ev::Stop).at(2 * MS, Ev::Read(o, v)).at(2 * MS, Ev::Stop);
            let value_bits = if is_high(o) { v & 0x7F } else { v };
            let want: Vec<&str> = if is_count(o) && value_bits != 0 { vec!["HDMI2-S12"] } else { vec![] };
            let got = tl.run(cfg()).ids();
            // the second read of 0x56 .. is a lone byte: the sums of the block rules (S11) cannot apply to it
            assert_eq!(got, want, "offset {o:#04x} reads {v:#04x} after a non zero block");
        }
    }
}

#[test]
fn s6_a_flag_raised_in_the_same_instant_as_its_clear_is_a_new_flag() {
    // 10.4.1.3: a flag the Source cleared is set again only by a new event of the Sink; an event at the same time as the clear counts as such
    let mk = |raise_at: u64| {
        let mut tl = Tl::default();
        tl.at(MS, Ev::Write(0x10, 1)).at(MS, Ev::Stop).at(raise_at, Ev::Raise(1));
        tl.at(2 * MS, Ev::Read(0x10, 1)).at(2 * MS, Ev::Stop);
        tl
    };
    assert!(mk(MS).run(cfg()).ids().is_empty());
    assert_eq!(mk(MS - 1).run(cfg()).ids(), vec!["HDMI2-S6"], "the raise before the clear does not excuse the flag");
}

#[test]
fn r14_a_status_read_at_the_first_scrambled_control_code_is_after_it() {
    // 6.1.2.3: TMDS_Scrambler_Status may be set from the first scrambled control codes on (the instant itself included)
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    let first = base(&raw, true, 1).run(cfg()).descr.first_scrambled.expect("scrambled");
    let mk = |at: u64| {
        let mut tl = base(&raw, true, 1);
        tl.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
        tl.at(at, Ev::Read(0x21, 1)).at(at, Ev::Stop);
        tl
    };
    assert!(mk(first).run(cfg()).ids().is_empty());
    assert_eq!(mk(first - 1).run(cfg()).ids(), vec!["HDMI2-R14"]);
}

#[test]
fn r15_the_status_must_be_set_from_the_second_sscp_on() {
    // 6.1.2.3: after two SSCPs the sink has detected scrambling: reading TMDS_Scrambler_Status = 0 from the instant of the second SSCP on is R15, not before
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    let s1 = base(&raw, true, 1).run(cfg()).descr.sscps[1];
    let mk = |at: u64| {
        let mut tl = base(&raw, true, 1);
        tl.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
        tl.at(at, Ev::Read(0x21, 0)).at(at, Ev::Stop);
        tl
    };
    assert!(mk(s1 - 1).run(cfg()).ids().is_empty());
    assert_eq!(mk(s1).run(cfg()).ids(), vec!["HDMI2-R15"]);
}

#[test]
fn s7_needs_video_and_counts_from_the_first_character() {
    // 10.4.3 Update Read at least every 250 ms: nothing is expected before video starts (no character seen: defined here), one character is enough to start the count
    let mk = |chars: usize| {
        let canon = frames(1, Avi::default());
        let mut c = cfg();
        c.video_from = Some(0);
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x02, 1)).at(0, Ev::Stop);
        for (i, t) in canon.iter().take(chars).enumerate() {
            tl.at(MS + i as u64 * CLK, Ev::Chars(*t));
        }
        tl.at(300 * MS, Ev::Tick);
        (tl, c)
    };
    let (tl, c) = mk(0);
    assert!(tl.run(c).ids().is_empty(), "no character, no polling rule");
    let (tl, c) = mk(1);
    assert_eq!(tl.run(c).ids(), vec!["HDMI2-S7"], "one character");
}

#[test]
fn q7_a_test_read_request_that_never_comes_is_reported_at_the_end_of_the_window() {
    // 10.4.4: TestReadRequestDelay d ms after the write; the window ends max(1 ms, d / 5) later (defined here, like the 0.5 ms before it)
    let mk = |d: u64, at: u64| {
        let mut tl = Tl::default();
        tl.at(0, Ev::Write(0x30, 1));
        tl.at(MS, Ev::Write(0xC0, 0x80 | d as u8)).at(MS, Ev::Stop);
        tl.at(MS + at, Ev::Tick);
        tl
    };
    let edge = |d: u64, ok: u64| {
        assert!(mk(d, ok).run(cfg()).ids().is_empty(), "delay {d} ms, at the end of the window");
        assert_eq!(mk(d, ok + 1).run(cfg()).ids(), vec!["HDMI2-Q7"], "delay {d} ms, 1 ps later");
    };
    edge(10, 12 * MS);
    edge(100, 120 * MS);
    edge(2, 3 * MS);
}

#[test]
fn q3_and_q4_a_sink_that_holds_sda_too_long_and_retries_too_early_breaks_two_rules() {
    // two defects, two rules: SDA held 1.5 ms (10.4.4: released after 1 ms: Q3) and the retry 5 ms after the release (10 ms hold-off: Q4). The hold-off runs from the release.
    let mut tl = Tl::default();
    tl.at(0, Ev::Write(0x30, 1));
    let t0 = 10 * MS;
    tl.at(t0 - 10 * US, Ev::Bus(true, true, false)).at(t0, Ev::Bus(true, false, true));
    let rel = t0 + MS + 500 * US;
    tl.at(rel, Ev::Bus(true, true, false));
    let t1 = rel + 5 * MS;
    tl.at(t1 - 10 * US, Ev::Bus(true, true, false)).at(t1, Ev::Bus(true, false, true));
    tl.at(t1 + US, Ev::Bus(false, false, true)).at(t1 + 2 * US, Ev::Bus(false, false, false));
    assert_eq!(tl.run(cfg()).ids(), vec!["HDMI2-Q3".to_string(), "HDMI2-Q4".to_string()]);
    // the same retry after the full 10 ms hold-off is clean as far as Q4 goes (Q3 stays)
    let mut tl = Tl::default();
    tl.at(0, Ev::Write(0x30, 1));
    tl.at(t0 - 10 * US, Ev::Bus(true, true, false)).at(t0, Ev::Bus(true, false, true)).at(rel, Ev::Bus(true, true, false));
    let t1 = rel + 10 * MS;
    tl.at(t1 - 10 * US, Ev::Bus(true, true, false)).at(t1, Ev::Bus(true, false, true));
    tl.at(t1 + US, Ev::Bus(false, false, true)).at(t1 + 2 * US, Ev::Bus(false, false, false));
    assert_eq!(tl.run(cfg()).ids(), vec!["HDMI2-Q3".to_string()]);
}
