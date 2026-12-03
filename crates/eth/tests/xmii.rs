// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! GMII (Clause 35) and MII (Clause 22) pin monitors on synthetic waveforms: every rule has a negative that reports exactly that rule, every timing limit is tested at the
//! limit and one picosecond outside it (clock period, high / low time, duty cycle, clock-to-output, setup, hold, frequency window).
use eth::frame::Frame;
use eth::gmii::GmiiMon;
use eth::mii::{MiiMon, Side};
use eth::rules::{GmiiRule, MiiRule, PinRule};

type Pins = (bool, bool, u8);

fn frame(n: usize) -> Frame {
    Frame::new([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], 0x0800, (0..n).map(|i| i as u8).collect())
}

/// One clock cycle: rising edge at its start, high for `hi`, low until the next rise at `period`; the pins of the NEXT sample change `dly` after the rising edge.
#[derive(Clone, Copy)]
struct Cyc {
    hi: u64,
    period: u64,
    dly: u64,
    pins: Pins,
}

/// Replay `cycles` into `eval(t, clk, en, er, d)`: the sample at rising edge k is the pins of cycle k-1.
fn replay(cycles: &[Cyc], mut eval: impl FnMut(u64, bool, Pins)) {
    #[derive(Clone, Copy)]
    enum E {
        Rise,
        Fall,
        Pins(Pins),
    }
    let mut ev: Vec<(u64, u8, E)> = Vec::new();
    let mut t = 100_000u64;
    for c in cycles {
        ev.push((t, 0, E::Rise));
        ev.push((t + c.hi, 1, E::Fall));
        ev.push((t + c.dly, 2, E::Pins(c.pins)));
        t += c.period;
    }
    ev.sort_by_key(|e| (e.0, e.1));
    let mut clk = false;
    let mut pins: Pins = (false, false, 0);
    eval(0, false, pins);
    for (t, _, e) in ev {
        match e {
            E::Rise => clk = true,
            E::Fall => clk = false,
            E::Pins(p) => pins = p,
        }
        eval(t, clk, pins);
    }
}

/// The per-cycle pins of a frame on the GMII (one octet per cycle) or MII (two nibbles) followed by `gap` idle cycles.
fn pins_of(w: &[u8], mii: bool, gap: usize) -> Vec<Pins> {
    let mut v: Vec<Pins> = Vec::new();
    for &b in w {
        if mii {
            v.push((true, false, b & 0xF));
            v.push((true, false, b >> 4));
        } else {
            v.push((true, false, b));
        }
    }
    v.extend(std::iter::repeat_n((false, false, 0), gap));
    v
}

fn cycles(p: &[Pins], period: u64, hi: u64, dly: u64) -> Vec<Cyc> {
    p.iter().map(|&pins| Cyc { hi, period, dly, pins }).collect()
}

fn gmii(c: &[Cyc]) -> GmiiMon {
    let mut m = GmiiMon::new();
    replay(c, |t, clk, (en, er, d)| m.eval(t, clk, en, er, d, true));
    m
}

fn mii(c: &[Cyc], side: Side, rate: u64) -> MiiMon {
    let mut m = MiiMon::new(side, rate);
    replay(c, |t, clk, (en, er, d)| m.eval(t, clk, en, er, d, true));
    m
}

fn gids(m: &GmiiMon) -> Vec<&'static str> {
    m.log.ids()
}
fn mids(m: &MiiMon) -> Vec<&'static str> {
    m.log.ids()
}

fn gframe_pins(n: usize) -> Vec<Pins> {
    let mut p = vec![(false, false, 0); 4];
    p.extend(pins_of(&frame(n).wire(), false, 20));
    p
}

#[test]
fn gmii_clean_frame_assembles() {
    let f = frame(100);
    let mut m = gmii(&cycles(&gframe_pins(100), 8000, 4000, 2000));
    assert!(m.log.is_empty() && m.pins.is_empty(), "{:?}", m.log.v);
    let fr = m.take_frames();
    assert_eq!(fr.len(), 1);
    assert_eq!(fr[0].body, f.octets());
    assert_eq!(fr[0].pre.len(), 7);
    assert_eq!(fr[0].t_ts - fr[0].t_first, 8 * 8000);
    assert_eq!(fr[0].t_end - fr[0].t_first, (8 + f.octets().len() as u64) * 8000);
}

#[test]
fn gmii_setup_and_hold_are_exact() {
    // data launched `dly` after the rising edge: hold = dly, setup = 8000 - dly (Table 35-8: 2.50 ns setup, 0.50 ns hold)
    for (dly, want) in [(500, vec![]), (499, vec!["ETH-G5"]), (5500, vec![]), (5501, vec!["ETH-G4"])] {
        let m = gmii(&cycles(&gframe_pins(60), 8000, 4000, dly));
        assert_eq!(gids(&m), want, "dly {dly}: {:?}", m.log.v);
    }
}

#[test]
fn gmii_clock_rules_are_exact() {
    let base = || cycles(&gframe_pins(60), 8000, 4000, 2000);
    // period: a pair of cycles 7500 + 8500 passes (and keeps the mean), 7499 + 8501 breaks tPERIOD only
    for (a, b, want) in [(7500u64, 8500u64, vec![]), (7499, 8500, vec!["ETH-G1"]), (7500, 8501, vec!["ETH-G1"]), (7499, 8501, vec!["ETH-G1"])] {
        let mut c = base();
        (c[10].period, c[10].hi) = (a, a / 2);
        (c[11].period, c[11].hi) = (b, b / 2);
        let m = gmii(&c);
        assert_eq!(gids(&m), want, "periods {a} {b}: {:?}", m.log.v);
    }
    // high / low time: 2500 ps passes, 2499 is tHIGH (the low time of the same cycle is long enough); and the same for the low time
    for (hi, want) in [(2500u64, vec![]), (2499, vec!["ETH-G3"]), (5500, vec![]), (5501, vec!["ETH-G3"])] {
        let mut c = base();
        c[10].hi = hi;
        let m = gmii(&c);
        assert_eq!(gids(&m), want, "high {hi}: {:?}", m.log.v);
    }
    // frequency: over 256 periods the sum may be 204 ps off (100 ppm of 256 x 8000 ps, rounded down), 205 ps is too much
    for (extra, want) in [(204u64, vec![]), (205, vec!["ETH-G2"])] {
        let mut c = cycles(&vec![(false, false, 0); 300], 8000, 4000, 2000);
        for x in c.iter_mut().take(extra as usize) {
            x.period += 1;
        }
        let m = gmii(&c);
        assert_eq!(gids(&m), want, "extra {extra}");
    }
}

#[test]
fn gmii_tx_er_without_tx_en() {
    let mut p = gframe_pins(60);
    p[2] = (false, true, 0x00);
    assert_eq!(gids(&gmii(&cycles(&p, 8000, 4000, 2000))), ["ETH-G6"]);
    // TX_ER inside a frame is error propagation, not a violation: the frame is flagged
    let mut p = gframe_pins(60);
    p[20].1 = true;
    let mut m = gmii(&cycles(&p, 8000, 4000, 2000));
    assert!(m.log.is_empty());
    assert!(m.take_frames()[0].err);
}

#[test]
fn gmii_every_rule_is_covered_and_unknown_pins_are_reported() {
    for &r in GmiiRule::ALL {
        // the exhaustive match keeps this list in step with the enum; each arm is the test above that reports exactly that rule
        match r {
            GmiiRule::Period | GmiiRule::Frequency | GmiiRule::HighLow | GmiiRule::Setup | GmiiRule::Hold | GmiiRule::Encoding => {}
        }
    }
    let mut m = GmiiMon::new();
    m.eval(1000, false, false, false, 0, true);
    m.eval(2000, true, true, false, 0x55, false);
    assert_eq!(m.pins.ids(), [PinRule::Unknown.id()]);
}

fn mframe_pins(n: usize) -> Vec<Pins> {
    let mut p = vec![(false, false, 0); 4];
    p.extend(pins_of(&frame(n).wire(), true, 30));
    p
}

#[test]
fn mii_clean_frames_at_both_rates() {
    for (rate, period) in [(100u64, 40_000u64), (10, 400_000)] {
        let f = frame(77);
        let mut m = mii(&cycles(&mframe_pins(77), period, period / 2, 10_000), Side::Tx, rate);
        assert!(m.log.is_empty(), "{rate}: {:?}", m.log.v);
        let fr = m.take_frames();
        assert_eq!(fr.len(), 1);
        assert_eq!(fr[0].body, f.octets());
        // an octet is two clocks: the timestamp point is 8 octets after the first preamble nibble
        assert_eq!(fr[0].t_ts - fr[0].t_first, 16 * period);
    }
}

#[test]
fn mii_clock_to_output_is_exact() {
    for (dly, want) in [(25_000u64, vec![]), (25_001, vec!["ETH-I3"])] {
        let m = mii(&cycles(&mframe_pins(60), 40_000, 20_000, dly), Side::Tx, 100);
        assert_eq!(mids(&m), want, "dly {dly}: {:?}", m.log.v);
    }
}

#[test]
fn mii_clock_frequency_and_duty_are_exact() {
    // 100 ppm of 64 x 40 ns is 256 ps: 4 ps per period at the limit, 5 ps is too much
    for (extra, want) in [(4u64, vec![]), (5, vec!["ETH-I1"])] {
        let mut c = cycles(&vec![(false, false, 0); 200], 40_000, 20_000, 10_000);
        for x in c.iter_mut() {
            x.period += extra;
        }
        let m = mii(&c, Side::Tx, 100);
        assert_eq!(mids(&m), want, "extra {extra}");
    }
    // 100 ppm exactly: 63 periods 4 ps long and one 5 ps long is 257 ps over 64 periods (256 allowed); 101 ppm would allow it
    let mut c = cycles(&vec![(false, false, 0); 200], 40_000, 20_000, 10_000);
    for x in c.iter_mut() {
        x.period += 4;
    }
    c[10].period += 1;
    assert_eq!(mids(&mii(&c, Side::Tx, 100)), ["ETH-I1"]);
    // the duty cycle: 35% and 65% of a 40 ns period pass, 1 ps beyond does not
    for (hi, want) in [(14_000u64, vec![]), (13_999, vec!["ETH-I2"]), (26_000, vec![]), (26_001, vec!["ETH-I2"])] {
        let mut c = cycles(&mframe_pins(60), 40_000, 20_000, 10_000);
        c[10].hi = hi;
        let m = mii(&c, Side::Tx, 100);
        assert_eq!(mids(&m), want, "high {hi}: {:?}", m.log.v);
    }
}

#[test]
fn mii_odd_nibble_and_tx_er_encodings() {
    let mut p = mframe_pins(60);
    let n = p.len() - 30;
    p.insert(n, (true, false, 0)); // one nibble too many after the FCS
    assert_eq!(mids(&mii(&cycles(&p, 40_000, 20_000, 10_000), Side::Tx, 100)), ["ETH-I4"]);
    let mut p = mframe_pins(60);
    p[2] = (false, true, 1); // Assert LPI: EEE is not supported here
    assert_eq!(mids(&mii(&cycles(&p, 40_000, 20_000, 10_000), Side::Tx, 100)), ["ETH-I5"]);
    let mut p = mframe_pins(60);
    p[20].1 = true; // transmit error propagation inside the frame
    let mut m = mii(&cycles(&p, 40_000, 20_000, 10_000), Side::Tx, 100);
    assert!(m.log.is_empty());
    assert!(m.take_frames()[0].err);
}

#[test]
fn mii_receive_setup_and_hold_are_exact() {
    // RX_DV / RXD / RX_ER move `dly` after the edge: hold = dly, setup = 40000 - dly, each at least 10 ns
    for (dly, want) in [(10_000u64, vec![]), (9_999, vec!["ETH-I7"]), (30_000, vec![]), (30_001, vec!["ETH-I6"])] {
        let m = mii(&cycles(&mframe_pins(60), 40_000, 20_000, dly), Side::Rx, 100);
        assert_eq!(mids(&m), want, "dly {dly}: {:?}", m.log.v);
    }
}

#[test]
fn mii_every_rule_is_covered_and_unknown_pins_are_reported() {
    for &r in MiiRule::ALL {
        match r {
            MiiRule::Frequency | MiiRule::Duty | MiiRule::ClockToOutput | MiiRule::OddNibble | MiiRule::TxErIdle | MiiRule::RxSetup | MiiRule::RxHold => {}
        }
    }
    let mut m = MiiMon::new(Side::Tx, 100);
    m.eval(1000, false, false, false, 0, true);
    m.eval(2000, true, true, false, 5, false);
    assert_eq!(m.pins.ids(), [PinRule::Unknown.id()]);
}
