// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SCDC sink model (`Scdc`, `ScdcTarget`, `ReadRequest`) against the rules: the compliant sink reports nothing under every script; every injected sink defect (`SinkBug`) is
//! caught by exactly its rule; the register semantics of 10.4.1 are checked directly.
mod t20;
use hdmi::link20::Link20;
use hdmi::scdc::{ReadRequest, Scdc, ScdcTarget, SinkBug, off, upd};
use hdmi::{MS, Ps, US};
use periph::i2c::target::Behavior;
use std::sync::{Arc, Mutex};
use t20::cfg;

struct H {
    s: Scdc,
    l: Link20,
    t: Ps,
    errs: Vec<Ps>,
}

impl H {
    fn new(bug: SinkBug) -> H {
        let mut s = Scdc::new();
        s.bug = bug;
        H { s, l: Link20::new(cfg()), t: 0, errs: Vec::new() }
    }
    fn adv(&mut self, ms: u64) {
        self.t += ms * MS;
        self.s.tick(self.t);
    }
    fn w(&mut self, o: u8, v: u8) {
        self.s.write(self.t, o, v);
        self.l.scdc_write(self.t, o, v);
        self.stop();
    }
    fn r(&mut self, o: u8) -> u8 {
        let v = self.s.read(self.t, o);
        self.l.scdc_read(self.t, o, v);
        v
    }
    fn burst(&mut self, from: u8, to: u8) -> Vec<u8> {
        let v: Vec<u8> = (from..=to).map(|o| self.r(o)).collect();
        self.stop();
        v
    }
    fn stop(&mut self) {
        self.s.stop(self.t);
        self.l.scdc_stop(self.t);
    }
    fn raise(&mut self, m: u8) {
        self.s.set_update(m);
        self.l.sink_raise(self.t, m);
    }
    fn err(&mut self, lane: usize) {
        self.s.ced_error(self.t, lane);
        self.errs.push(self.t);
        let n = self.errs.iter().filter(|x| self.t - **x < 1000 * MS).count();
        self.l.ced_error(self.t, n);
    }
    fn hpd(&mut self, level: bool) {
        self.s.set_hpd(self.t, level);
        self.l.hpd(self.t, level);
    }
    fn p5v(&mut self, on: bool) {
        self.s.set_p5v(self.t, on);
        self.l.p5v(self.t, on);
    }
    fn ids(mut self) -> Vec<String> {
        self.l.finish(self.t);
        self.l.ids()
    }
}

fn script(bug: SinkBug) -> Vec<String> {
    let mut h = H::new(bug);
    h.adv(1);
    h.w(off::SOURCE_VERSION, 1);
    h.r(off::SINK_VERSION);
    h.r(0x03);
    h.w(off::TMDS_CONFIG, 1);
    h.w(off::CONFIG_0, 1);
    // update flags: raise, read, clear, read again
    h.raise(upd::CED_UPDATE | upd::STATUS_UPDATE);
    h.adv(1);
    h.r(off::UPDATE_0);
    h.w(off::UPDATE_0, upd::CED_UPDATE | upd::STATUS_UPDATE);
    h.adv(1);
    h.r(off::UPDATE_0);
    // status change -> Status_Update, then clear
    h.s.set_status(1, true);
    h.l.status_change(h.t);
    h.adv(1);
    let f = h.r(off::UPDATE_0);
    h.w(off::UPDATE_0, f);
    // character errors: valid lane 0, 6 errors within a second
    h.s.set_ced_valid(0, true);
    for _ in 0..6 {
        h.adv(10);
        h.err(0);
    }
    h.adv(1);
    let f = h.r(off::UPDATE_0);
    h.w(off::UPDATE_0, f);
    h.adv(1);
    h.burst(0x50, 0x56);
    h.adv(1);
    h.burst(0x50, 0x56);
    // scrambling disabled: the status must read 0
    h.s.set_scrambler_status(true);
    h.w(off::TMDS_CONFIG, 0);
    h.r(off::SCRAMBLER_STATUS);
    // the source version and the configuration survive nothing: HPD low 100 ms
    h.w(off::SOURCE_VERSION, 1);
    h.w(off::TMDS_CONFIG, 1);
    h.hpd(false);
    h.adv(100);
    h.hpd(true);
    h.adv(1);
    h.r(off::SOURCE_VERSION);
    h.r(off::TMDS_CONFIG);
    // +5 V loss
    h.w(off::TMDS_CONFIG, 3);
    h.w(off::CONFIG_0, 1);
    h.p5v(false);
    h.adv(1);
    h.p5v(true);
    h.r(off::TMDS_CONFIG);
    h.r(off::CONFIG_0);
    h.ids()
}

#[test]
fn the_compliant_sink_passes_the_whole_script() {
    assert_eq!(script(SinkBug::None), Vec::<String>::new());
}

#[test]
fn every_sink_defect_is_caught_by_its_rule() {
    let cases = [
        (SinkBug::BadVersion, "HDMI2-S2"),
        (SinkBug::ReservedNonZero, "HDMI2-S4"),
        (SinkBug::FlagStuck, "HDMI2-S6"),
        (SinkBug::CedNotCleared, "HDMI2-S12"),
        (SinkBug::CedBadChecksum, "HDMI2-S11"),
        (SinkBug::VersionSurvivesHpd, "HDMI2-S5"),
        (SinkBug::ConfigSurvives5v, "HDMI2-S10"),
        (SinkBug::ScramblerStatusSticky, "HDMI2-R17"),
        (SinkBug::NoStatusUpdate, "HDMI2-S14"),
        (SinkBug::RrEnableSurvives5v, "HDMI2-S10"),
        (SinkBug::NoCedUpdate, "HDMI2-S13"),
    ];
    for (b, id) in cases {
        let got = script(b);
        assert_eq!(got, vec![id.to_string()], "{b:?}");
    }
}

#[test]
fn ced_window_counts_more_than_four_in_one_second() {
    let mut s = Scdc::new();
    s.set_ced_valid(0, true);
    for i in 0..4 {
        s.ced_error(i * 100 * MS, 0);
    }
    assert_eq!(s.update_flags() & upd::CED_UPDATE, 0, "four errors in a second do not raise CED_Update");
    s.ced_error(900 * MS, 0);
    assert_ne!(s.update_flags() & upd::CED_UPDATE, 0, "the fifth does");
    // the window is exactly one second: the first of five errors one second earlier no longer counts
    let mut s = Scdc::new();
    s.set_ced_valid(0, true);
    for t in [0, 100 * MS, 200 * MS, 300 * MS] {
        s.ced_error(t, 0);
    }
    s.ced_error(1000 * MS, 0);
    assert_eq!(s.update_flags() & upd::CED_UPDATE, 0);
    let mut s = Scdc::new();
    s.set_ced_valid(0, true);
    for t in [0, 100 * MS, 200 * MS, 300 * MS] {
        s.ced_error(t, 0);
    }
    s.ced_error(1000 * MS - 1, 0);
    assert_ne!(s.update_flags() & upd::CED_UPDATE, 0);
}

#[test]
fn valid_bit_rising_clears_the_counter_and_the_counter_saturates() {
    let mut s = Scdc::new();
    s.set_ced_valid(1, true);
    for i in 0..3 {
        s.ced_error(i, 1);
    }
    s.set_ced_valid(1, false);
    s.set_ced_valid(1, true);
    assert_eq!(s.read(10, 0x52), 0);
    let mut s = Scdc::new();
    s.set_ced_valid(0, true);
    for i in 0..0x8000u64 {
        s.ced_error(i * 10 * MS, 0);
    }
    assert_eq!(s.read(1, 0x50), 0xFF);
    assert_eq!(s.read(1, 0x51), 0xFF, "0x7FFF with the Valid bit");
}

#[test]
fn four_lane_checksum_covers_lane_3() {
    let mut s = Scdc::new();
    s.write(0, off::CONFIG_1, 3);
    s.set_ced_valid(3, true);
    s.ced_error(1, 3);
    let v: Vec<u8> = (0x50..=0x58).map(|o| s.read(5, o)).collect();
    assert_eq!(v.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
    assert_eq!(v[7], 1);
}

#[test]
fn flags_status_ltp_and_test_registers() {
    let mut s = Scdc::new();
    s.set_ltp_req(2, 0x5);
    s.set_ltp_req(3, 0xA);
    assert_eq!(s.read(0, off::STATUS_2), 0xA5);
    assert_ne!(s.update_flags() & upd::FLT_UPDATE, 0);
    // a TestReadRequest: the flag is raised after the delay and the bit cleared
    s.write(0, off::CONFIG_0, 1);
    s.write(MS, off::TEST_READ_REQUEST, 0x80 | 5);
    s.tick(MS + 5 * MS - 1);
    assert_eq!(s.update_flags() & upd::RR_TEST, 0);
    s.tick(6 * MS);
    assert_ne!(s.update_flags() & upd::RR_TEST, 0);
    assert_eq!(s.read(6 * MS, off::TEST_READ_REQUEST) & 0x80, 0);
}

#[test]
fn update_read_without_offset_starts_at_0x10_and_combined_read_uses_the_offset() {
    let sh = Arc::new(Mutex::new(Scdc::new()));
    sh.lock().unwrap().set_update(upd::STATUS_UPDATE);
    let mut t = ScdcTarget::new(sh.clone());
    // Update Read: START, address read, two bytes
    t.select(0, 0x54, true);
    assert_eq!(t.read(0), 0x01);
    assert_eq!(t.read(0), 0x00);
    t.stop(0);
    // combined: write the offset 0x01, repeated START, read
    t.select(0, 0x54, false);
    t.write(0, 0x01);
    t.select(0, 0x54, true);
    assert_eq!(t.read(0), 1, "Sink_Version");
    t.stop(0);
}

#[test]
fn a_read_request_is_made_and_acknowledged_by_a_stop() {
    let sh = Arc::new(Mutex::new(Scdc::new()));
    let mut rr = ReadRequest::new();
    sh.lock().unwrap().write(0, off::CONFIG_0, 1);
    sh.lock().unwrap().set_update(upd::STATUS_UPDATE);
    // bus idle for tBUF, then the sink pulls SDA low
    let mut t = 0;
    let mut driving = false;
    while t < 20 * US && !driving {
        driving = rr.eval(t, true, true, &sh);
        t += US;
    }
    assert!(driving && rr.starts.len() == 1, "{:?}", rr.starts);
    assert!(t > 4 * US, "not before tBUF");
    // the source takes SCL low: the sink releases SDA; then a STOP with a single SCL pulse (Figure 10-5)
    assert!(!rr.eval(t, false, false, &sh));
    t += US;
    rr.eval(t, true, false, &sh);
    t += US;
    rr.eval(t, true, true, &sh);
    assert_eq!(rr.outcomes.last().unwrap().1, hdmi::scdc::RrOutcome::Acknowledged);
}

#[test]
fn a_read_request_with_no_scl_times_out_at_1_ms() {
    let sh = Arc::new(Mutex::new(Scdc::new()));
    let mut rr = ReadRequest::new();
    sh.lock().unwrap().write(0, off::CONFIG_0, 1);
    sh.lock().unwrap().set_update(upd::STATUS_UPDATE);
    let mut t = 0;
    while !rr.eval(t, true, true, &sh) {
        t += US;
    }
    let t0 = t;
    // SDA is pulled low by the sink: the bus shows SDA low, SCL stays high
    let mut released_at = None;
    while t < t0 + 2 * MS {
        t += US;
        if !rr.eval(t, true, false, &sh) {
            released_at = Some(t);
            break;
        }
    }
    let r = released_at.unwrap() - t0;
    assert!((MS..MS + 2 * US).contains(&r), "released {r} ps after the START");
    assert_eq!(rr.outcomes.last().unwrap().1, hdmi::scdc::RrOutcome::TimedOut);
    // no new request for 10 ms for the same flag
    let before = rr.starts.len();
    let mut tt = t;
    while tt < t + 9 * MS {
        tt += 10 * US;
        rr.eval(tt, true, true, &sh);
    }
    assert_eq!(rr.starts.len(), before);
}

#[test]
fn an_update_read_after_a_combined_read_that_ended_without_a_stop_event_starts_at_0x10() {
    // the periph target does not forward the STOP that follows a NACKed read: the pointer of the combined read (0x21) must not leak into the next Update Read
    let sh = Arc::new(Mutex::new(Scdc::new()));
    sh.lock().unwrap().set_update(upd::STATUS_UPDATE);
    let mut t = ScdcTarget::new(sh.clone());
    t.select(0, 0x54, false);
    t.write(0, 0x21);
    t.select(0, 0x54, true);
    let _ = t.read(0);
    // no stop() call: the next transaction is an Update Read
    t.select(0, 0x54, true);
    assert_eq!(t.read(0), 0x01, "flags at 0x10");
}
