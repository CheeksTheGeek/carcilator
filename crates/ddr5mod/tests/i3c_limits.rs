// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Picosecond-exact known-answer tests of the sideband monitor's limits (JESD403-1C Table 37): every limit is held as the literal spec
//! value here, a waveform on the limit stays clean and one picosecond inside it shows exactly the rule, so a mutated limit (+-1 ps) fails.

use ddr5mod::i3c::mon::I3cMon;
use ddr5mod::i3c::tgt::Tgt;
use ddr5mod::i3c::{Drv, I3cRule, Pins, resolve};
use ddr5mod::spd5118::Hub;

const NS: i64 = 1000;

struct Wv {
    m: I3cMon,
    scl: bool,
    h: Drv,
    d: Drv,
}

impl Wv {
    fn new() -> Wv {
        let mut w = Wv { m: I3cMon::new(), scl: true, h: Drv::Z, d: Drv::Z };
        w.m.observe(0, true, true, Drv::Z, Drv::Z);
        w
    }
    fn set(&mut self, t: i64, scl: Option<bool>, h: Option<Drv>, d: Option<Drv>) {
        if let Some(s) = scl {
            self.scl = s;
        }
        if let Some(x) = h {
            self.h = x;
        }
        if let Some(x) = d {
            self.d = x;
        }
        let (sda, _) = resolve(&[self.h, self.d]);
        self.m.observe(t, self.scl, sda, self.h, self.d);
    }
    fn ids(&mut self) -> Vec<&'static str> {
        let mut v: Vec<&str> = self.m.take_findings().iter().map(|f| f.rule.id()).collect();
        v.dedup();
        v
    }
    /// START at `t`, SCL falls `hd` later; returns the time of the SCL fall.
    fn start(&mut self, t: i64, hd: i64) -> i64 {
        self.set(t, None, Some(Drv::LOW), None);
        self.set(t + hd, Some(false), None, None);
        t + hd
    }
    /// One open-drain clock after the SCL fall at `tf`: host data `bit` set `su` before the rise; returns the next SCL fall.
    fn clock(&mut self, tf: i64, lo: i64, hi: i64, su: i64, bit: bool) -> i64 {
        self.set(tf + lo - su, None, Some(Drv::od(bit)), None);
        self.set(tf + lo, Some(true), None, None);
        self.set(tf + lo + hi, Some(false), None, None);
        tf + lo + hi
    }
}

fn one(r: I3cRule) -> Vec<&'static str> {
    vec![r.id()]
}

#[test]
fn tlow_open_drain_500ns() {
    for (lo, want) in [(500 * NS, vec![]), (500 * NS - 1, one(I3cRule::H1))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.clock(tf, lo, 500 * NS, 100 * NS, true);
        assert_eq!(w.ids(), want, "tLOW {lo} ps");
    }
}

#[test]
fn thigh_open_drain_260ns() {
    for (hi, want) in [(260 * NS, vec![]), (260 * NS - 1, one(I3cRule::H2))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.clock(tf, 500 * NS, hi, 100 * NS, true);
        assert_eq!(w.ids(), want, "tHIGH {hi} ps");
    }
}

#[test]
fn start_condition_hold_260ns() {
    for (hd, want) in [(260 * NS, vec![]), (260 * NS - 1, one(I3cRule::H3))] {
        let mut w = Wv::new();
        w.start(10_000_000, hd);
        assert_eq!(w.ids(), want, "tHD:STA {hd} ps");
    }
}

#[test]
fn repeated_start_setup_260ns() {
    for (su, want) in [(260 * NS, vec![]), (260 * NS - 1, one(I3cRule::H3))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        // clock 1 (bit 1), then SCL high of clock 2 and the repeated START `su` after its rise
        let tf = w.clock(tf, 500 * NS, 500 * NS, 100 * NS, true);
        w.set(tf + 100 * NS, None, Some(Drv::Z), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        w.set(tf + 500 * NS + su, None, Some(Drv::LOW), None);
        assert_eq!(w.ids(), want, "tSU:STA {su} ps");
    }
}

#[test]
fn stop_setup_260ns_and_bus_free_500ns() {
    for (su, want) in [(260 * NS, vec![]), (260 * NS - 1, one(I3cRule::H3))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.set(tf + 100 * NS, None, Some(Drv::LOW), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        w.set(tf + 500 * NS + su, None, Some(Drv::Z), None); // STOP
        assert_eq!(w.ids(), want, "tSU:STO {su} ps");
    }
    for (buf, want) in [(500 * NS, vec![]), (500 * NS - 1, one(I3cRule::H4))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.set(tf + 100 * NS, None, Some(Drv::LOW), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        let stop = tf + 500 * NS + 260 * NS;
        w.set(stop, None, Some(Drv::Z), None);
        w.set(stop + buf, None, Some(Drv::LOW), None); // START
        assert_eq!(w.ids(), want, "tBUF {buf} ps");
    }
}

#[test]
fn data_setup_50ns() {
    for (su, want) in [(50 * NS, vec![]), (50 * NS - 1, one(I3cRule::H5))] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.set(tf + 10 * NS, None, Some(Drv::Z), None);
        w.clock(tf, 500 * NS, 500 * NS, su, false);
        assert_eq!(w.ids(), want, "tSU:DAT {su} ps");
    }
}

/// A frame up to the end of the address ACK clock of 0x7E / W (so the following clocks are SDR): returns the time of the 9th SCL fall.
fn bcast_frame(w: &mut Wv, ack_after: i64) -> i64 {
    let mut tf = w.start(10_000_000, 260 * NS);
    let addr = 0xFCu8;
    for i in (0..8).rev() {
        tf = w.clock(tf, 500 * NS, 500 * NS, 100 * NS, addr >> i & 1 == 1);
        if i == 1 {
            // the device acknowledges after the 8th SCL fall (the next clock is the ACK clock)
        }
    }
    // tf = the 8th fall: the ACK is driven `ack_after` after it, the controller releases SDA
    w.set(tf + 100 * NS, None, Some(Drv::Z), None);
    w.set(tf + ack_after, None, None, Some(Drv::LOW));
    w.set(tf + 500 * NS, Some(true), None, None);
    let t9 = tf + 1000 * NS;
    w.set(t9, Some(false), None, None);
    t9
}

#[test]
fn device_output_delay_window() {
    // open drain (the ACK after the 8th SCL fall): tHD:DAT 0.5 ... 350 ns
    for (dt, want) in [(500, vec![]), (499, one(I3cRule::D1)), (350 * NS, vec![]), (350 * NS + 1, one(I3cRule::D1))] {
        let mut w = Wv::new();
        bcast_frame(&mut w, dt);
        assert_eq!(w.ids(), want, "tHD:DAT {dt} ps");
    }
    // push-pull (the release of the ACK after the 9th SCL fall): tDOUT 0.5 ... 12 ns
    for (dt, want) in [(500, vec![]), (499, one(I3cRule::D1)), (12 * NS, vec![]), (12 * NS + 1, one(I3cRule::D1))] {
        let mut w = Wv::new();
        let t9 = bcast_frame(&mut w, 5 * NS);
        w.set(t9 + dt, None, None, Some(Drv::Z));
        assert_eq!(w.ids(), want, "tDOUT {dt} ps");
    }
}

#[test]
fn in_band_interrupt_waits_tavail_1us() {
    // a device pulls SDA low while idle after a STOP: not earlier than tAVAL (1 us)
    for (gap, want_msgs) in [(1_000_000, 0), (999_999, 1)] {
        let mut w = Wv::new();
        let tf = w.start(10_000_000, 260 * NS);
        w.set(tf + 100 * NS, None, Some(Drv::LOW), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        let stop = tf + 500 * NS + 260 * NS;
        w.set(stop, None, Some(Drv::Z), None);
        w.set(stop + gap, None, None, Some(Drv::LOW));
        let n = w.m.take_findings().iter().filter(|f| f.msg.contains("tAVAL")).count();
        assert_eq!(n, want_msgs, "tAVAL gap {gap} ps");
    }
}

/// Host-driven push-pull byte with its T bit after the SCL fall at `tf` (1 us clocks); returns the next SCL fall.
fn pp_byte(w: &mut Wv, mut tf: i64, b: u8) -> i64 {
    for i in (0..8).rev() {
        w.set(tf + 400 * NS, None, Some(Drv::pp(b >> i & 1 == 1)), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        w.set(tf + 1000 * NS, Some(false), None, None);
        tf += 1000 * NS;
    }
    w.set(tf + 400 * NS, None, Some(Drv::pp(ddr5mod::sb::t_bit(b))), None);
    w.set(tf + 500 * NS, Some(true), None, None);
    w.set(tf + 1000 * NS, Some(false), None, None);
    tf + 1000 * NS
}

#[test]
fn timed_reset_after_50ms_low() {
    use ddr5mod::sb::{SbDev, ccc};
    let full = 50_000_000_000i64;
    // the target engine: SCL low for tTIMEOUT (50 ms) returns the hub to I2C mode
    for (low, still_i3c) in [(full, false), (full - 1, true)] {
        let mut hub = Hub::new(0);
        hub.ccc(0, ccc::SETAASA, &[]);
        let mut t = Tgt::new(hub);
        let mut now = 1_000;
        t.eval(now, Pins::IDLE);
        now += 1_000;
        t.eval(now, Pins { scl: false, sda: true });
        t.eval(now + low, Pins { scl: false, sda: true });
        assert_eq!(t.dev.i3c(), still_i3c, "engine: SCL low {low} ps");
    }
    // the monitor: it rebuilds the mode from the SETAASA frame on the wire and drops it after the same time
    for (low, still_i3c) in [(full, false), (full - 1, true)] {
        let mut w = Wv::new();
        let t9 = bcast_frame(&mut w, 5 * NS);
        w.set(t9 + 5 * NS, None, None, Some(Drv::Z));
        let tf = pp_byte(&mut w, t9, ccc::SETAASA);
        w.set(tf + 100 * NS, None, Some(Drv::LOW), None);
        w.set(tf + 500 * NS, Some(true), None, None);
        w.set(tf + 760 * NS, None, Some(Drv::Z), None); // STOP: the mode is now I3C
        assert!(w.m.i3c_mode(), "SETAASA seen");
        let t0 = tf + 5_000 * NS;
        w.set(t0, None, Some(Drv::LOW), None);
        w.set(t0 + 300 * NS, Some(false), None, None); // START, SCL low from here
        w.set(t0 + 300 * NS + low, None, Some(Drv::od(true)), None); // an event while SCL is still low
        assert_eq!(w.m.i3c_mode(), still_i3c, "monitor: SCL low {low} ps");
    }
}

/// A 7E / W frame up to the first push-pull clock: returns the monitor and the time of the SCL fall that opens it.
fn pp_ctx() -> (Wv, i64) {
    let mut w = Wv::new();
    let t9 = bcast_frame(&mut w, 5 * NS);
    w.set(t9 + 5 * NS, None, None, Some(Drv::Z));
    (w, t9)
}

#[test]
fn push_pull_clock_limits_35ns() {
    // tLOW and tHIGH (both 35 ns) of a push-pull clock
    for (lo, hi, want) in [
        (35 * NS, 35 * NS, vec![]),
        (35 * NS - 1, 35 * NS, one(I3cRule::H1)),
        (35 * NS, 35 * NS - 1, one(I3cRule::H2)),
    ] {
        let (mut w, t9) = pp_ctx();
        w.set(t9 + lo - 20 * NS, None, Some(Drv::pp(true)), None);
        w.set(t9 + lo, Some(true), None, None);
        w.set(t9 + lo + hi, Some(false), None, None);
        assert_eq!(w.ids(), want, "push-pull tLOW {lo} tHIGH {hi}");
    }
}

#[test]
fn push_pull_data_setup_8ns() {
    for (su, want) in [(8 * NS, vec![]), (8 * NS - 1, one(I3cRule::H5))] {
        let (mut w, t9) = pp_ctx();
        w.set(t9 + 100 * NS, None, Some(Drv::pp(true)), None);
        w.set(t9 + 500 * NS - su, None, Some(Drv::pp(false)), None);
        w.set(t9 + 500 * NS, Some(true), None, None);
        w.set(t9 + 1000 * NS, Some(false), None, None);
        assert_eq!(w.ids(), want, "push-pull tSU:DAT {su} ps");
    }
}

#[test]
fn push_pull_start_and_stop_conditions() {
    // repeated START setup 19.2 ns after a push-pull clock, START hold 38.4 ns
    for (su, hd, want) in [
        (19_200, 38_400, vec![]),
        (19_199, 38_400, one(I3cRule::H3)),
        (19_200, 38_399, one(I3cRule::H3)),
    ] {
        let (mut w, t9) = pp_ctx();
        w.set(t9 + 100 * NS, None, Some(Drv::pp(true)), None);
        w.set(t9 + 500 * NS, Some(true), None, None);
        w.set(t9 + 500 * NS + su, None, Some(Drv::LOW), None); // Sr
        w.set(t9 + 500 * NS + su + hd, Some(false), None, None);
        assert_eq!(w.ids(), want, "push-pull tSU:STA {su} tHD:STA {hd}");
    }
    // STOP setup 19.2 ns
    for (su, want) in [(19_200, vec![]), (19_199, one(I3cRule::H3))] {
        let (mut w, t9) = pp_ctx();
        w.set(t9 + 100 * NS, None, Some(Drv::LOW), None);
        w.set(t9 + 500 * NS, Some(true), None, None);
        w.set(t9 + 500 * NS + su, None, Some(Drv::Z), None);
        assert_eq!(w.ids(), want, "push-pull tSU:STO {su} ps");
    }
}

#[test]
fn engine_starts_the_interrupt_tavail_after_the_stop() {
    use ddr5mod::sb::{SbDev, ccc};
    for (gap, low) in [(1_000_000 - 1, false), (1_000_000, true)] {
        let mut hub = Hub::new(0);
        hub.ccc(0, ccc::SETAASA, &[]);
        hub.ccc(0, ccc::ENEC_B, &[1]);
        hub.set_temp_c(130.0);
        let mut t = Tgt::new(hub);
        t.eval(1_000, Pins::IDLE);
        t.eval(2_000, Pins { scl: true, sda: false }); // a START
        let stop = 10_000_000;
        t.eval(stop, Pins::IDLE); // the STOP
        let d = t.eval(stop + gap, Pins::IDLE);
        assert_eq!(d.low(), low, "interrupt request {gap} ps after the STOP");
    }
}
