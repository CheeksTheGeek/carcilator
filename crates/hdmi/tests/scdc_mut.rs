// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests written to kill the survivors of the source mutation of `scdc.rs` (tools/hdmi2/mutate_src.sh, docs/ref/hdmi/mutation2.md): the register map of Table 10-15, the exact
//! boundaries of the 1 s / 4 errors rule of 10.4.1.8, the 100 ms HPD reset of 10.4.1.2, the TestReadRequest bit of 10.4.1.7 and the Read Request machine of 10.4.4.
use hdmi::scdc::{ReadRequest, RrOutcome, SCDC_ADDR, Scdc, ScdcTarget, SinkBug, Shared, off, upd};
use hdmi::{MS, Ps, US};
use periph::i2c::target::Behavior;
use std::sync::{Arc, Mutex};

const SEC: Ps = 1000 * MS;

fn shared(s: Scdc) -> Shared {
    Arc::new(Mutex::new(s))
}

#[test]
fn register_map_is_table_10_15() {
    // 10.4.2, Table 10-15 (offsets) and Table 10-18 (update flag bits of offset 0x10)
    assert_eq!(SCDC_ADDR, 0x54);
    assert_eq!(
        [off::SINK_VERSION, off::SOURCE_VERSION, off::UPDATE_0, off::UPDATE_1, off::TMDS_CONFIG, off::SCRAMBLER_STATUS, off::CONFIG_0, off::CONFIG_1, off::SOURCE_TEST],
        [0x01, 0x02, 0x10, 0x11, 0x20, 0x21, 0x30, 0x31, 0x35]
    );
    assert_eq!([off::STATUS_0, off::STATUS_1, off::STATUS_2, off::CED_0, off::CED_CHECKSUM, off::RSCC_LO], [0x40, 0x41, 0x42, 0x50, 0x56, 0x59]);
    assert_eq!([off::TEST_READ_REQUEST, off::MFR_OUI_1, off::MFR_SPECIFIC], [0xC0, 0xD0, 0xDE]);
    assert_eq!(
        [upd::STATUS_UPDATE, upd::CED_UPDATE, upd::RR_TEST, upd::SOURCE_TEST_UPDATE, upd::FRL_START, upd::FLT_UPDATE, upd::RSED_UPDATE, upd::ALL],
        [1, 2, 4, 8, 0x10, 0x20, 0x40, 0x7F]
    );
}

#[test]
fn power_on_state() {
    let mut s = Scdc::new();
    // the log time of an update raised before any time was given is 0
    s.set_update(upd::STATUS_UPDATE);
    assert_eq!(s.set_log, vec![(0, 1)]);
    let mut s = Scdc::new();
    assert_eq!(s.raw(off::SINK_VERSION), 1);
    assert_eq!((s.rr_events, s.last_write_done, s.last_update_read), (0, 0, None));
    // nothing counted: every CED / RSCC byte reads 0 (10.4.1.8)
    let all: Vec<u8> = (0x50..=0x5A).map(|o| s.read(5, o)).collect();
    assert_eq!(all, vec![0; 11]);
}

#[test]
fn tmds_configuration_and_frl_configuration_bits() {
    // 10.4.1.4 Scrambling_Enable bit 0, TMDS_Bit_Clock_Ratio bit 1; 10.4.1.6 FRL_Rate bits 3:0, FFE_Levels bits 7:4
    for (v, scr, ratio) in [(0u8, false, false), (1, true, false), (2, false, true), (3, true, true), (0xFD, true, false), (0xFE, false, true)] {
        let mut s = Scdc::new();
        s.write(0, off::TMDS_CONFIG, v);
        assert_eq!((s.scrambling_enable(), s.bit_clock_ratio_40()), (scr, ratio), "write {v:#x}");
        assert_eq!(s.raw(off::TMDS_CONFIG), v & 3);
    }
    let mut s = Scdc::new();
    s.write(0, off::CONFIG_1, 0xA5);
    assert_eq!((s.frl_rate(), s.ffe_levels()), (5, 0xA));
    s.write(1, off::CONFIG_1, 0x3C);
    assert_eq!((s.frl_rate(), s.ffe_levels()), (0xC, 3));
}

#[test]
fn update_flags_log_and_read_request_events() {
    let mut s = Scdc::new();
    s.set_update(0);
    s.set_update(0x80);
    assert!(s.set_log.is_empty(), "no flag raised, nothing logged");
    s.set_update(0x83);
    assert_eq!(s.set_log, vec![(0, 3)], "bit 7 is not an update flag");
    assert_eq!(s.update_flags(), 3);
    // a Read Request is made by a 0 to 1 transition of a flag while RR_Enable is set (10.4.4); none without RR_Enable
    assert_eq!(s.rr_events, 0);
    let mut s = Scdc::new();
    s.write(0, off::CONFIG_0, 1);
    s.set_update(upd::STATUS_UPDATE);
    assert_eq!(s.rr_events, 1, "one transition, one event");
    s.set_update(upd::STATUS_UPDATE);
    assert_eq!(s.rr_events, 1, "the flag was already 1: no new event");
    s.set_update(upd::CED_UPDATE);
    assert_eq!(s.rr_events, 2);
    s.set_update(0);
    assert_eq!(s.rr_events, 2, "nothing raised");
    let mut s = Scdc::new();
    s.set_update(upd::STATUS_UPDATE);
    assert_eq!(s.rr_events, 0, "RR_Enable clear: no event");
}

#[test]
fn status_changes_and_pattern_requests() {
    let mut s = Scdc::new();
    s.set_status(1, true);
    assert_eq!((s.status_log.len(), s.update_flags()), (1, 1));
    s.write(1, off::UPDATE_0, 1);
    s.set_status(1, true);
    assert_eq!((s.status_log.len(), s.update_flags()), (1, 0), "no change: nothing logged, no Status_Update");
    s.set_status(1, false);
    assert_eq!((s.status_log.len(), s.update_flags()), (2, 1));
    // 0x41 lane 0 / 1, 0x42 lane 2 / 3, 4 bits each (10.4.1.6); FLT_update on a change only
    let mut s = Scdc::new();
    s.set_ltp_req(0, 0xA);
    s.set_ltp_req(1, 0xB);
    s.set_ltp_req(2, 0xC);
    s.set_ltp_req(3, 0xD);
    assert_eq!((s.raw(off::STATUS_1), s.raw(off::STATUS_2)), (0xBA, 0xDC));
    assert_eq!(s.update_flags(), upd::FLT_UPDATE);
    s.set_ltp_req(1, 0x1F);
    assert_eq!(s.raw(off::STATUS_1), 0xFA, "only the low nibble of the code is taken");
    s.set_ltp_req(1, 0);
    assert_eq!(s.raw(off::STATUS_1), 0x0A, "the nibble is cleared completely");
    s.set_ltp_req(0, 0);
    assert_eq!(s.raw(off::STATUS_1), 0);
    s.write(2, off::UPDATE_0, upd::FLT_UPDATE);
    s.set_ltp_req(0, 0);
    assert_eq!(s.update_flags(), 0, "no change, no FLT_update");
}

#[test]
fn valid_bit_clears_the_counter_on_a_0_to_1_transition_only() {
    let mut s = Scdc::new();
    for i in 0..3 {
        s.ced_error(i * US, 1);
        s.rs_correction(i * US);
    }
    s.set_ced_valid(1, false);
    s.set_rs_valid(false);
    let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(10 * US, o)).collect();
    assert_eq!((b[2], b[3], b[9], b[10]), (3, 0, 3, 0), "Valid stays 0: counters keep counting and keep their value");
    s.stop(11 * US);
    for i in 0..3 {
        s.ced_error(20 * US + i, 1);
        s.rs_correction(20 * US + i);
    }
    s.set_ced_valid(1, true);
    s.set_rs_valid(true);
    let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(30 * US, o)).collect();
    assert_eq!((b[2], b[3], b[9], b[10]), (0, 0x80, 0, 0x80), "0 to 1 transition of Valid cleared the counters");
    s.stop(31 * US);
    for i in 0..3 {
        s.ced_error(40 * US + i, 1);
        s.rs_correction(40 * US + i);
    }
    s.set_ced_valid(1, true);
    s.set_rs_valid(true);
    let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(50 * US, o)).collect();
    assert_eq!((b[2], b[3], b[9], b[10]), (3, 0x80, 3, 0x80), "Valid was already 1: no clearing");
}

fn spread(times: &[Ps], rs: bool) -> u8 {
    let mut s = Scdc::new();
    for t in times {
        if rs { s.rs_correction(*t) } else { s.ced_error(*t, 0) }
    }
    s.update_flags()
}

#[test]
fn ced_update_needs_more_than_4_errors_inside_1_second_exactly() {
    // 10.4.1.8: CED_Update when the error count rises by more than 4 per second. Window: an error counts while now - t < 1 s (defined here).
    for (rs, flag) in [(false, upd::CED_UPDATE), (true, upd::RSED_UPDATE)] {
        let t5 = |last: Ps| [0, 250 * MS, 500 * MS, 750 * MS, last];
        assert_eq!(spread(&t5(SEC - 1), rs), flag, "5 within 1 s - 1 ps (rs {rs})");
        assert_eq!(spread(&t5(SEC), rs), 0, "the oldest is exactly 1 s old: out of the window (rs {rs})");
        assert_eq!(spread(&t5(SEC + 1), rs), 0, "(rs {rs})");
        assert_eq!(spread(&t5(999 * MS + MS / 2), rs), flag, "5 within 999.5 ms (rs {rs})");
        assert_eq!(spread(&t5(1000 * MS + MS / 2), rs), 0, "5 within 1000.5 ms is not one second (rs {rs})");
        assert_eq!(spread(&[0, 100 * MS, 200 * MS, 300 * MS], rs), 0, "4 in a second is not more than 4 (rs {rs})");
    }
}

#[test]
fn counters_saturate_at_0x7fff_and_set_the_update_at_the_maximum() {
    // 10.4.1.8: 15 bit counters; reaching the maximum sets the update flag even at a low rate
    let mut s = Scdc::new();
    for i in 1..=0x7FFEu64 {
        s.ced_error(i * 2 * SEC, 0);
        s.rs_correction(i * 2 * SEC);
    }
    assert_eq!(s.update_flags(), 0, "0x7FFE is not the maximum");
    s.ced_error(0x7FFF * 2 * SEC, 0);
    s.rs_correction(0x7FFF * 2 * SEC);
    assert_eq!(s.update_flags(), upd::CED_UPDATE | upd::RSED_UPDATE);
    for i in 0..10u64 {
        s.ced_error((0x8000 + i) * 2 * SEC, 0);
        s.rs_correction((0x8000 + i) * 2 * SEC);
    }
    let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(1, o)).collect();
    assert_eq!((b[0], b[1] & 0x7F, b[9], b[10] & 0x7F), (0xFF, 0x7F, 0xFF, 0x7F), "saturated at 0x7FFF");
}

#[test]
fn the_fourth_lane_and_the_rscc_bytes_carry_a_15_bit_count() {
    for rscc_n in [0x0123u32, 0x7FFF - 5] {
        let mut s = Scdc::new();
        s.set_ced_valid(3, true);
        s.set_rs_valid(true);
        for i in 0..0x123u64 {
            s.ced_error(i * 2 * SEC, 3);
        }
        for i in 0..u64::from(rscc_n) {
            s.rs_correction(i * 2 * SEC);
        }
        let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(1, o)).collect();
        assert_eq!((b[7], b[8]), (0x23, 0x81), "lane 3: low byte, high byte | Valid");
        assert_eq!((b[9], b[10]), (rscc_n as u8, (rscc_n >> 8) as u8 | 0x80), "RSCC");
    }
}

#[test]
fn checksum_covers_three_lanes_and_the_fourth_only_with_frl_rate_3_or_more() {
    // 10.4.1.8: the sum of the 6 (TMDS, 3 channels) or 8 (FRL with 4 lanes) bytes and the checksum is 0 (mod 256)
    let sum = |s: &mut Scdc, to: u8| (0x50..=to).fold(0u8, |a, o| a.wrapping_add(s.read(100, o)));
    for (rate, four) in [(0u8, false), (2, false), (3, true), (6, true)] {
        let mut s = Scdc::new();
        s.write(0, off::CONFIG_1, rate);
        s.set_ced_valid(0, true);
        s.set_ced_valid(3, true);
        for i in 0..5u64 {
            s.ced_error(i, 0);
        }
        for i in 0..7u64 {
            s.ced_error(i, 3);
        }
        let bytes: Vec<u8> = (0x50..=0x58).map(|o| s.read(10, o)).collect();
        s.stop(11);
        let first6 = bytes[..6].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        let lane3 = bytes[7].wrapping_add(bytes[8]);
        let want = 0u8.wrapping_sub(first6).wrapping_sub(if four { lane3 } else { 0 });
        assert_eq!(bytes[6], want, "FRL_Rate {rate}");
        let mut again = Scdc::new();
        again.write(0, off::CONFIG_1, rate);
        let _ = sum(&mut again, 0x56);
    }
    // a sink defect that adds one to the checksum is exactly one off, whatever the counts
    let mut s = Scdc::new();
    s.bug = SinkBug::CedBadChecksum;
    assert_eq!(s.read(1, off::CED_CHECKSUM), 1);
}

#[test]
fn reserved_offsets_read_0_and_every_defined_offset_reads_its_register() {
    // Table 10-15: the listed offsets read their register, every other offset is reserved (0, or 0x5A for the injected defect)
    let mut s = Scdc::new();
    s.bug = SinkBug::ReservedNonZero;
    let defined = |o: u8| matches!(o, 0x01 | 0x02 | 0x10 | 0x11 | 0x20 | 0x21 | 0x30 | 0x31 | 0x35 | 0x40..=0x42 | 0x50..=0x5A | 0xC0 | 0xD0..=0xFF);
    for o in 0..=255u8 {
        let v = s.read(1, o);
        s.stop(2);
        if defined(o) {
            assert_ne!(v, 0x5A, "offset {o:#x} is defined");
        } else {
            assert_eq!(v, 0x5A, "offset {o:#x} is reserved");
        }
    }
    let mut s = Scdc::new();
    for o in 0..=255u8 {
        if !defined(o) {
            assert_eq!(s.read(1, o), 0, "reserved offset {o:#x}");
            s.stop(2);
        }
    }
    let mut s = Scdc::new();
    s.bug = SinkBug::BadVersion;
    assert_eq!(s.read(1, off::SINK_VERSION), 2);
    assert_eq!(Scdc::new().read(1, off::SINK_VERSION), 1);
}

#[test]
fn only_reads_of_the_update_flag_registers_are_stamped() {
    for (o, stamped) in [(0x10u8, true), (0x11, true), (0x0F, false), (0x12, false), (0x20, false), (0x40, false)] {
        let mut s = Scdc::new();
        s.read(77, o);
        assert_eq!(s.last_update_read, if stamped { Some(77) } else { None }, "offset {o:#x}");
    }
}

#[test]
fn writable_bits_and_ranges() {
    // CONFIG_0: RR_Enable bit 0 for the Source; the test equipment may also set FLT_no_retrain (bit 1, 10.4.1.6)
    for (te, v, want) in [(false, 3u8, 1u8), (false, 0xFF, 1), (false, 2, 0), (true, 3, 3), (true, 2, 2), (true, 0xFF, 3), (true, 4, 0)] {
        let mut s = Scdc::new();
        s.test_equipment = te;
        s.write(1, off::CONFIG_0, v);
        assert_eq!(s.raw(off::CONFIG_0), want, "test equipment {te}, write {v:#x}");
    }
    // the manufacturer specific block 0xDE..=0xFF is writable, the identification 0xD0..=0xDD is not
    let mut s = Scdc::new();
    for o in [0xDDu8, 0xD0, 0xDC, 0x40, 0x50, 0x56, 0x59, 0x5A, 0x21] {
        s.write(1, o, 0xA5);
        assert_eq!(s.raw(o), 0, "offset {o:#x} ignores writes");
    }
    for o in [0xDEu8, 0xDF, 0xFE, 0xFF] {
        s.write(1, o, 0xA5);
        assert_eq!(s.raw(o), 0xA5, "offset {o:#x} is writable");
    }
    s.write(2, off::SOURCE_VERSION, 2);
    assert_eq!(s.source_version(), 2);
}

#[test]
fn manufacturer_block() {
    // 10.4.2: 0xD0..0xD2 the OUI (third octet first), 0xD3..0xDA the Device ID string, 0xDB the hardware revision (major high nibble), 0xDC / 0xDD the firmware revision
    let mut s = Scdc::new();
    s.set_manufacturer([1, 2, 3], "ABCDEFGH", (0xA, 0xB), (7, 9));
    let got: Vec<u8> = (0xD0..=0xDD).map(|o| s.raw(o)).collect();
    assert_eq!(got, vec![3, 2, 1, b'A', b'B', b'C', b'D', b'E', b'F', b'G', b'H', 0xAB, 7, 9]);
    s.set_manufacturer([0, 0, 0], "AB", (0x1, 0xFF), (0, 0));
    let got: Vec<u8> = (0xD0..=0xDD).map(|o| s.raw(o)).collect();
    assert_eq!(got, vec![0, 0, 0, b'A', b'B', 0, 0, 0, 0, 0, 0, 0x1F, 0, 0], "short ids are padded with 0; only the low nibble of the minor revision");
}

#[test]
fn p5v_loss_resets_everything_the_text_lists_and_nothing_on_a_repeat() {
    let mut s = Scdc::new();
    s.set_ced_valid(0, true);
    s.ced_error(1, 0);
    s.rs_correction(1);
    s.write(2, off::TMDS_CONFIG, 3);
    s.write(3, off::CONFIG_0, 1);
    s.set_update(upd::STATUS_UPDATE);
    assert_eq!(s.rr_events, 1);
    s.set_p5v(10, true);
    assert_eq!((s.raw(off::TMDS_CONFIG), s.raw(off::CONFIG_0)), (3, 1), "+5 V still present: nothing resets");
    s.set_p5v(20, false);
    assert!(!s.p5v());
    assert_eq!((s.raw(off::TMDS_CONFIG), s.raw(off::CONFIG_0), s.update_flags(), s.rr_events), (0, 0, 0, 0));
    let b: Vec<u8> = (0x50..=0x5A).map(|o| s.read(21, o)).collect();
    assert_eq!(b, vec![0, 0x80, 0, 0, 0, 0, 0x80, 0, 0, 0, 0], "CED counts reset (Valid is a lane property and stays; the checksum of the one Valid bit is 0x80)");
    assert!((0x4F..=0x5B).all(|o| s.raw(o) == 0), "the CED register bytes read 0 (raw)");
    s.stop(22);
    // a second loss while the power is already off is not a new event
    s.write(23, off::TMDS_CONFIG, 3);
    s.set_p5v(30, false);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3);
    s.set_p5v(40, true);
    assert!(s.p5v());
}

#[test]
fn p5v_loss_clears_exactly_the_ced_register_bytes_0x50_to_0x5a() {
    // 10.4.1.8: the CED fields (0x50 .. 0x5A) are reset by the loss of +5 V; the neighbours 0x4F and 0x5B (reserved) are not touched
    let mut s = Scdc::new();
    for o in 0x4Eu8..=0x5C {
        s.sink_set(o, 0xA5);
    }
    s.set_p5v(10, false);
    for o in 0x4Eu8..=0x5C {
        let want = if (0x50..=0x5A).contains(&o) { 0 } else { 0xA5 };
        assert_eq!(s.raw(o), want, "offset {o:#x}");
    }
}

#[test]
fn sink_defect_rr_enable_survives_only_rr_enable() {
    let mut s = Scdc::new();
    s.bug = SinkBug::RrEnableSurvives5v;
    s.write(1, off::CONFIG_0, 1);
    s.write(2, off::TMDS_CONFIG, 3);
    s.write(3, off::CONFIG_1, 0x44);
    s.set_p5v(10, false);
    assert_eq!((s.raw(off::CONFIG_0), s.raw(off::TMDS_CONFIG), s.raw(off::CONFIG_1)), (1, 0, 0));
    let mut s = Scdc::new();
    s.bug = SinkBug::ConfigSurvives5v;
    s.write(2, off::TMDS_CONFIG, 3);
    s.set_p5v(10, false);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3);
}

#[test]
fn hpd_low_for_100_ms_resets_to_the_picosecond() {
    // 10.4.1.2: a Hot Plug Detect low of at least 100 ms resets the registers (CED fields excepted)
    let t0: Ps = 10;
    let mut s = Scdc::new();
    s.write(1, off::TMDS_CONFIG, 3);
    s.write(1, off::SOURCE_VERSION, 1);
    s.set_hpd(t0, false);
    assert_eq!(s.wake(), Some(t0 + 100 * MS), "the reset is due 100 ms after the fall");
    s.tick(t0 + 100 * MS - 1);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3, "99.999999999 ms: not yet");
    s.tick(t0 + 99 * MS + MS / 2);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3);
    s.tick(t0 + 100 * MS);
    assert_eq!((s.raw(off::TMDS_CONFIG), s.source_version()), (0, 0));
    assert_eq!(s.wake(), None, "reset done: nothing pending");
    // the reset happened once: a later write survives later ticks while HPD stays low
    s.write(t0 + 200 * MS, off::TMDS_CONFIG, 3);
    s.tick(t0 + 300 * MS);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3);
    // a short low does nothing and is forgotten
    let mut s = Scdc::new();
    s.write(1, off::TMDS_CONFIG, 3);
    s.set_hpd(t0, false);
    s.set_hpd(t0 + 50 * MS, true);
    s.tick(t0 + 500 * MS);
    assert_eq!(s.raw(off::TMDS_CONFIG), 3);
    assert_eq!(s.wake(), None);
}

#[test]
fn test_read_request_fires_exactly_the_programmed_delay_after_the_write() {
    // 10.4.1.7 TestReadRequest: bit 7 starts the test, bits 6:0 the delay in ms; RR_Test is raised then and bit 7 returns to 0
    let mut s = Scdc::new();
    let t1 = 7 * MS;
    s.write(t1, off::TEST_READ_REQUEST, 0x81);
    assert_eq!(s.wake(), Some(t1 + MS));
    s.tick(t1 + MS - 1);
    assert_eq!(s.update_flags(), 0);
    s.tick(t1 + MS);
    assert_eq!(s.update_flags(), upd::RR_TEST);
    assert_eq!(s.raw(off::TEST_READ_REQUEST), 0x01, "only bit 7 returns to 0, the delay stays");
    assert_eq!(s.wake(), None);
    // writing the same value again re-arms it (bit 7 was 0)
    let t2 = 50 * MS;
    s.write(t2, off::TEST_READ_REQUEST, 0x81);
    assert_eq!(s.wake(), Some(t2 + MS));
    // while bit 7 is still 1 a further write does not move the time
    let mut s = Scdc::new();
    s.write(t1, off::TEST_READ_REQUEST, 0x85);
    s.write(t1 + MS, off::TEST_READ_REQUEST, 0x85);
    assert_eq!(s.wake(), Some(t1 + 5 * MS));
    // a delay of 0 is allowed, a write without bit 7 starts nothing
    let mut s = Scdc::new();
    s.write(t1, off::TEST_READ_REQUEST, 0x80);
    assert_eq!(s.wake(), Some(t1));
    for v in [0u8, 0x01, 0x05, 0x7F] {
        let mut s = Scdc::new();
        s.write(t1, off::TEST_READ_REQUEST, v);
        assert_eq!(s.wake(), None, "write {v:#x}");
    }
}

#[test]
fn scdc_target_offsets_auto_increment_and_the_update_read() {
    let s = shared(Scdc::new());
    let mut t = ScdcTarget::new(s.clone());
    // write transaction: offset byte, then two data bytes to 0x30 and 0x31
    assert!(t.select(0, SCDC_ADDR, false));
    t.write(1, off::CONFIG_0);
    t.write(2, 1);
    t.write(3, 0x35);
    t.stop(4);
    let regs = {
        let g = s.lock().unwrap();
        (g.raw(0x30), g.raw(0x31), g.raw(0x32))
    };
    assert_eq!(regs, (1, 0x35, 0));
    assert_eq!(s.lock().unwrap().last_write_done, 4);
    // offset write, repeated START, read from the offset with auto-increment
    t.select(10, SCDC_ADDR, false);
    t.write(11, off::CONFIG_0);
    t.select(12, SCDC_ADDR, true);
    assert_eq!((t.read(13), t.read(14), t.read(15)), (1, 0x35, 0));
    t.stop(16);
    // a read with no offset in this transaction is the Update Read from 0x10 (Figure 10-1)
    s.lock().unwrap().set_update(upd::CED_UPDATE | upd::STATUS_UPDATE);
    t.select(20, SCDC_ADDR, true);
    assert_eq!(t.read(21), 3);
    t.stop(22);
    // a write transaction with an offset only (no data) does not leave the offset behind for a later plain read
    t.select(30, SCDC_ADDR, false);
    t.write(31, 0x40);
    t.stop(32);
    t.select(33, SCDC_ADDR, true);
    assert_eq!(t.read(34), 3, "plain read after a STOP: Update Read");
    t.stop(35);
}

struct Bus {
    rr: ReadRequest,
    s: Shared,
}

impl Bus {
    fn new() -> Bus {
        let s = shared(Scdc::new());
        s.lock().unwrap().write(0, off::CONFIG_0, 1);
        s.lock().unwrap().set_update(upd::STATUS_UPDATE);
        Bus { rr: ReadRequest::new(), s }
    }
    fn eval(&mut self, t: Ps, scl: bool, sda: bool) -> bool {
        self.rr.eval(t, scl, sda, &self.s)
    }
    /// Idle bus until the Read Request starts: returns the start time.
    fn start(&mut self) -> Ps {
        let tb = self.rr.tbuf;
        assert!(!self.eval(0, true, true));
        assert!(!self.eval(tb - 1, true, true), "tBUF - 1 ps: the bus has not been free long enough");
        assert!(self.eval(tb, true, true), "exactly tBUF");
        assert_eq!(self.rr.starts, vec![tb]);
        tb
    }
}

#[test]
fn read_request_defaults_are_the_spec_values() {
    // 10.4.4: tBUF 4.7 us (standard mode I2C), time-out 1 ms, hold-off 10 ms between requests for the same flag
    let r = ReadRequest::new();
    assert_eq!((r.tbuf, r.timeout, r.holdoff), (4_700_000, MS, 10 * MS));
}

#[test]
fn read_request_waits_for_a_free_bus_for_tbuf() {
    let mut b = Bus::new();
    let tb = b.rr.tbuf;
    // a busy bus (SCL high, SDA low) is not a free bus, however long
    assert!(!b.eval(0, true, false));
    assert!(!b.eval(tb, true, true), "free only since tBUF: the 4.7 us start now");
    assert!(b.eval(2 * tb, true, true));
    // with RR_Enable cleared the request is dropped, even though the flag event was pending
    let mut b = Bus::new();
    b.s.lock().unwrap().write(1, off::CONFIG_0, 0);
    assert!(!b.eval(2, true, true));
    assert!(!b.eval(2 + tb, true, true));
    b.s.lock().unwrap().write(2 + tb + 1, off::CONFIG_0, 1);
    assert!(!b.eval(10 * tb, true, true), "the event was served by the disable");
    assert!(!b.eval(20 * tb, true, true));
    // +5 V loss with the defective sink that keeps RR_Enable: the feature is disabled
    let mut b = Bus::new();
    b.s.lock().unwrap().bug = SinkBug::RrEnableSurvives5v;
    b.s.lock().unwrap().set_p5v(1, false);
    b.s.lock().unwrap().set_update(upd::CED_UPDATE);
    assert!(b.s.lock().unwrap().rr_enable());
    assert!(!b.eval(2, true, true));
    assert!(!b.eval(2 + tb, true, true));
    assert!(!b.eval(2 + 10 * tb, true, true));
}

#[test]
fn read_request_times_out_after_1_ms_and_holds_off_10_ms() {
    let mut b = Bus::new();
    let t0 = b.start();
    let to = b.rr.timeout;
    // SDA is pulled low and SCL stays high: no "fall" of SCL, the request keeps driving
    assert!(b.eval(t0 + 1, true, false));
    assert!(b.eval(t0 + to - 1, true, false));
    assert!(b.rr.outcomes.is_empty());
    assert_eq!(b.rr.wake(), Some(t0 + to));
    assert!(!b.eval(t0 + to, true, false), "released at exactly the time-out");
    assert_eq!(b.rr.outcomes, vec![(t0 + to, RrOutcome::TimedOut)]);
    let until = t0 + to + b.rr.holdoff;
    assert_eq!(b.rr.wake(), Some(until));
    assert!(!b.eval(until - 1, true, true));
    assert_eq!(b.rr.wake(), Some(until), "hold-off lasts to the picosecond");
    assert!(!b.eval(until, true, true));
    assert_ne!(b.rr.wake(), Some(until), "hold-off over exactly at `until`");
    // the same flag is requested again after the hold-off, once the bus has been free for tBUF
    assert!(b.eval(until + b.rr.tbuf, true, true));
    assert_eq!(b.rr.starts.len(), 2);
}

fn released(b: &mut Bus, t0: Ps) -> Ps {
    // the Source saw the START and took SCL low: the sink releases SDA
    assert!(b.eval(t0 + 1, true, false));
    assert!(!b.eval(t0 + 2, false, false));
    t0 + 2
}

#[test]
fn read_request_stop_only_answer_is_an_acknowledge() {
    let mut b = Bus::new();
    let t0 = b.start();
    let t = released(&mut b, t0);
    // one SCL pulse then STOP (Figure 10-5): case 2
    assert!(!b.eval(t + 1, true, false));
    assert!(!b.eval(t + 2, true, true));
    assert_eq!(b.rr.outcomes, vec![(t + 2, RrOutcome::Acknowledged)]);
    // served: no further request for the same event
    assert!(!b.eval(t + 10 * MS, true, true));
    assert!(!b.eval(t + 20 * MS, true, true));
    assert_eq!(b.rr.starts.len(), 1);
}

#[test]
fn read_request_transfer_that_does_not_read_the_flags_is_not_acknowledged() {
    // a transaction (several SCL pulses) that never reads 0x10 / 0x11 leaves the request unserved (case 3); a data bit 1 is not a STOP
    let mut b = Bus::new();
    let t0 = b.start();
    let t = released(&mut b, t0);
    for (i, (scl, sda)) in [(false, true), (true, true), (false, true), (false, false), (true, false), (true, true)].into_iter().enumerate() {
        b.eval(t + 1 + i as Ps, scl, sda);
    }
    assert_eq!(b.rr.outcomes.len(), 1, "{:?}", b.rr.outcomes);
    assert_eq!(b.rr.outcomes[0].1, RrOutcome::NotAcknowledged);
    // not served: the request is made again once the bus is free
    assert!(b.eval(t + 100 + b.rr.tbuf + 10, true, true) || b.eval(t + 100 + 2 * b.rr.tbuf + 10, true, true));
    assert_eq!(b.rr.starts.len(), 2);
}

#[test]
fn read_request_transfer_that_reads_the_flags_is_acknowledged() {
    let mut b = Bus::new();
    let t0 = b.start();
    let t = released(&mut b, t0);
    // the Source reads offset 0x10 during a long transaction (case 1)
    for (i, (scl, sda)) in [(true, false), (false, false), (true, false), (false, false), (true, false), (false, false), (true, false)].into_iter().enumerate() {
        b.eval(t + 1 + i as Ps, scl, sda);
    }
    b.s.lock().unwrap().read(t + 20, off::UPDATE_0);
    b.eval(t + 21, true, true);
    assert_eq!(b.rr.outcomes.len(), 1);
    assert_eq!(b.rr.outcomes[0].1, RrOutcome::Acknowledged);
}
