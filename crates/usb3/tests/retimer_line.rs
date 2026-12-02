// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The re-timer model of the Carcilator testbench (`usb3::retimer::ReTimer`) in the line between two MACs: both ports train through it and the instant it starts Polling.RxEQ is the one the
//! revisions' exit conditions give (rule `U3-R1`, `RetimerChecker`); the version pair is the same run judged under R1.0 and under the ECN text.

use usb3::checker::{Encoder, LineItem};
use usb3::code::{Dec, Rd, SUB, decode};
use usb3::mac::{Item, L, Mac, Role, Timing};
use usb3::retimer::{Observer, ReTimer, RetimerChecker, RtFault, RtMode};
use usb3::rev::Rev;
use usb3::sym::Sym;

struct Dec1 {
    rd: Rd,
    free: bool,
}

impl Dec1 {
    fn item(&mut self, li: LineItem) -> Item {
        match li {
            LineItem::Code(g) => {
                let (mut dec, mut rd) = decode(g, self.rd);
                if self.free && !matches!(dec, Dec::Ok { .. }) {
                    let other = if self.rd == Rd::Minus { Rd::Plus } else { Rd::Minus };
                    let (d2, r2) = decode(g, other);
                    if matches!(d2, Dec::Ok { .. }) {
                        dec = d2;
                        rd = r2;
                    }
                }
                self.free = false;
                self.rd = rd;
                match dec {
                    Dec::Ok { d, k } | Dec::Disp { d, k } => Item::Sym(Sym { d, k }),
                    Dec::Invalid => Item::Sym(Sym { d: SUB, k: true }),
                }
            }
            LineItem::Lfps => {
                self.free = true;
                Item::Lfps
            }
            _ => {
                self.free = true;
                Item::Idle
            }
        }
    }
}

/// Run a host and a device through a re-timer; the host waits `skew` more ticks in Rx.Detect.Quiet. Returns (host state, device state, observer, open time).
fn run(mode: RtMode, fault: RtFault, skew: u64, ticks: u64) -> (L, L, Observer, Option<u64>) {
    let cfg = Timing { rxdetect_quiet: 50 + skew, tseq_sets: 40, ..Timing::default() };
    let cfg_d = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() };
    let mut host = Mac::new(Role::Down, cfg);
    let mut dev = Mac::new(Role::Up, cfg_d);
    let mut rt = ReTimer::new(mode, fault, 40);
    let mut mon = Observer::default();
    let (mut eh, mut ed) = (Encoder::default(), Encoder::default());
    let (mut dh, mut dd) = (Dec1 { rd: Rd::Minus, free: true }, Dec1 { rd: Rd::Minus, free: true });
    let (mut to_host, mut to_dev) = (LineItem::Idle, LineItem::Idle);
    for n in 1..=ticks {
        let t = n * 2000;
        let (hterm, dterm) = (host.term_on, dev.term_on);
        let h_out = host.tick(dh.item(to_host), dterm);
        let d_out = dev.tick(dd.item(to_dev), hterm);
        let rx = [eh.enc(h_out), ed.enc(d_out)];
        let tx = rt.step(t, rx);
        mon.step(t, rx, tx);
        to_host = tx[0];
        to_dev = tx[1];
    }
    (host.st, dev.st, mon, rt.open_at())
}

#[test]
fn both_ports_train_through_the_retimer() {
    let (h, d, mon, open) = run(RtMode::PerPort, RtFault::None, 0, 200_000);
    eprintln!("host {h:?} dev {d:?} log {:?} rx_eq {:?} open {open:?}", mon.log, mon.rx_eq);
    assert_eq!((h, d), (L::U0, L::U0));
    assert!(open.is_some());
}

#[test]
fn the_instant_of_polling_rxeq_is_the_one_of_the_text_and_the_revisions_differ() {
    // the host starts its Polling.LFPS 6 us after the device: the handshake completes at the two receivers 6 us apart
    let skew = 3000;
    let (h, d, mon, _) = run(RtMode::PerPort, RtFault::None, skew, 200_000);
    assert_eq!((h, d), (L::U0, L::U0));
    let end = 400_000_000;
    let mut ecn = RetimerChecker::new(Rev::LATEST);
    ecn.observe(&mon.log, mon.rx_eq, end);
    assert_eq!(ecn.rule_set(), Vec::<&str>::new(), "{:?}", ecn.v);
    let mut r10 = RetimerChecker::new(Rev::BASE);
    r10.observe(&mon.log, mon.rx_eq, end);
    assert_eq!(r10.rule_set(), vec!["U3-R1"]);
    // a re-timer that implements the R1.0 text is right at R1.0 and wrong from the ECN on
    let (_, _, mon, _) = run(RtMode::Single, RtFault::None, skew, 200_000);
    let mut r10 = RetimerChecker::new(Rev::BASE);
    r10.observe(&mon.log, mon.rx_eq, end);
    assert_eq!(r10.rule_set(), Vec::<&str>::new());
    let mut ecn = RetimerChecker::new(Rev::LATEST);
    ecn.observe(&mon.log, mon.rx_eq, end);
    assert_eq!(ecn.rule_set(), vec!["U3-R1"]);
    // defects: early and late exits are caught at every revision
    for f in [RtFault::Early, RtFault::Late] {
        let (_, _, mon, _) = run(RtMode::PerPort, f, 0, 200_000);
        let mut c = RetimerChecker::new(Rev::LATEST);
        c.observe(&mon.log, mon.rx_eq, end);
        assert_eq!(c.rule_set(), vec!["U3-R1"], "{f:?}");
    }
}

// ---- the pieces of the model, limit by limit (mutation round of the re-timer region) ----

use usb3::retimer::{Burst, BurstDet};

const TICK: u64 = 2000;

fn burst(det: &mut BurstDet, start_tick: u64, len_ticks: u64) -> Option<Burst> {
    for n in start_tick..start_tick + len_ticks {
        assert!(det.step(n * TICK, true).is_none());
    }
    det.step((start_tick + len_ticks) * TICK, false)
}

#[test]
fn a_burst_is_polling_lfps_from_0_5_to_1_5_us_and_consecutive_within_15_us() {
    // length: 249 ticks (498 ns) is too short, 250 (500 ns) and 750 (1.5 us) are right, 751 is too long
    for (len, ok) in [(249, false), (250, true), (750, true), (751, false)] {
        let mut d = BurstDet::default();
        assert_eq!(burst(&mut d, 10, len).is_some(), ok, "{len} ticks");
    }
    // consecutive: 7500 ticks (15 us) between the starts is, 7501 is not; the count goes 1, 2, 3
    let mut d = BurstDet::default();
    assert_eq!(burst(&mut d, 0, 500).map(|b| b.consec), Some(1));
    assert_eq!(burst(&mut d, 7500, 500).map(|b| b.consec), Some(2));
    assert_eq!(burst(&mut d, 15000, 500).map(|b| b.consec), Some(3));
    assert_eq!(burst(&mut d, 15000 + 7501, 500).map(|b| b.consec), Some(1));
    // a burst of the wrong length ends the run of consecutive bursts
    let mut d = BurstDet::default();
    assert_eq!(burst(&mut d, 0, 500).map(|b| b.consec), Some(1));
    assert_eq!(burst(&mut d, 2000, 100), None);
    assert_eq!(burst(&mut d, 4000, 500).map(|b| b.consec), Some(1));
    // the burst carries its start and end
    let mut d = BurstDet::default();
    assert_eq!(burst(&mut d, 3, 500), Some(Burst { start: 3 * TICK, end: 503 * TICK, consec: 1 }));
}

/// Feed bursts per port (start ticks, 500 ticks long) to a re-timer and an observer; returns the observer, the re-timer and its output items.
fn feed(mode: RtMode, fault: RtFault, starts: [&[u64]; 2], ticks: u64) -> (Observer, ReTimer, Vec<[LineItem; 2]>) {
    let mut rt = ReTimer::new(mode, fault, 2);
    let mut obs = Observer::default();
    let mut outs = Vec::new();
    for n in 0..ticks {
        let rx = [0, 1].map(|p| if starts[p].iter().any(|&s| n >= s && n < s + 500) { LineItem::Lfps } else { LineItem::Idle });
        let tx = rt.step(n * TICK, rx);
        obs.step(n * TICK, rx, tx);
        outs.push(tx);
    }
    (obs, rt, outs)
}

#[test]
fn the_observer_logs_the_handshake_at_the_second_burst_and_the_four_bursts_after_the_first() {
    let b0: Vec<u64> = (0..6).map(|i| 100 + i * 5000).collect();
    let b1: Vec<u64> = (0..6).map(|i| 1100 + i * 5000).collect();
    let mut o = Observer::default();
    for n in 0..40_000u64 {
        let rx = [0, 1].map(|p| if [&b0, &b1][p].iter().any(|&s| n >= s && n < s + 500) { LineItem::Lfps } else { LineItem::Idle });
        // what a re-timer would transmit: each port sends what the other receives
        let tx = [rx[1], rx[0]];
        o.step(n * TICK, rx, tx);
    }
    // the handshake is complete at the end of the second burst of each receiver
    assert_eq!(o.log.hs, [Some((100 + 5000 + 500) * TICK), Some((1100 + 5000 + 500) * TICK)]);
    // four consecutive bursts transmitted after receiving one: port 0 transmits port 1's bursts, the fourth ends at 1100 + 3 * 5000 + 500
    assert_eq!(o.log.bursts, [Some((1100 + 15000 + 500) * TICK), Some((100 + 15000 + 500) * TICK)]);
    // a transmitter that sent its four bursts before the receiver saw the first one has not "transmitted after receiving one": the fourth burst starts exactly where the first reception does
    let mut o = Observer::default();
    for n in 0..30_000u64 {
        let tx0 = if (0..4).any(|i| n >= i * 5000 && n < i * 5000 + 500) { LineItem::Lfps } else { LineItem::Idle };
        let rx0 = if (15_000..15_500).contains(&n) { LineItem::Lfps } else { LineItem::Idle };
        o.step(n * TICK, [rx0, LineItem::Idle], [tx0, LineItem::Idle]);
    }
    assert_eq!(o.log.bursts[0], None);
    // the first non-LFPS symbol on a transmitter is the start of Polling.RxEQ
    let mut o = Observer::default();
    o.step(0, [LineItem::Idle; 2], [LineItem::Lfps, LineItem::Idle]);
    assert_eq!(o.rx_eq, None);
    o.step(2000, [LineItem::Idle; 2], [LineItem::Idle, LineItem::Code(0x12)]);
    assert_eq!(o.rx_eq, Some(2000));
}

#[test]
fn the_exit_is_due_to_the_tick_and_the_tseq_ordered_sets_follow() {
    // the host's bursts start 600 ticks (1.2 us) after the device's: the handshakes complete at different instants
    let b0: Vec<u64> = (0..12).map(|i| 600 + i * 5000).collect();
    let b1: Vec<u64> = (0..12).map(|i| i * 5000).collect();
    for (mode, fault, t_ps, pick_max) in [
        (RtMode::PerPort, RtFault::None, 60_000_000u64, false),
        (RtMode::Single, RtFault::None, 60_000_000, true),
        (RtMode::PerPort, RtFault::Early, 30_000_000, false),
        (RtMode::PerPort, RtFault::Late, 75_000_000, false),
    ] {
        let (obs, rt, _) = feed(mode, fault, [&b0, &b1], 60_000);
        let hs = [obs.log.hs[0].unwrap(), obs.log.hs[1].unwrap()];
        assert_ne!(hs[0], hs[1]);
        let hs = if pick_max { hs[0].max(hs[1]) } else { hs[0].min(hs[1]) };
        assert_eq!(rt.open_at(), Some(hs + t_ps), "{mode:?} {fault:?}");
    }
    // the TSEQ ordered sets: `tseq_sets` x 32 symbols, K28.5 first, D10.2 last, on both transmitters, then the line is forwarded
    let (_, rt, outs) = feed(RtMode::PerPort, RtFault::None, [&b0, &b1], 60_000);
    let open = (rt.open_at().unwrap() / TICK) as usize;
    let mut dec = Dec1 { rd: Rd::Minus, free: true };
    let syms: Vec<Item> = outs[open..open + 70].iter().map(|o| dec.item(o[0])).collect();
    let n_code = outs[open..].iter().take_while(|o| matches!(o[0], LineItem::Code(_))).count();
    assert_eq!(n_code, 2 * 32, "two TSEQ ordered sets of 32 symbols");
    assert_eq!(syms[0], Item::Sym(Sym { d: 0xbc, k: true }));
    assert_eq!(syms[31], Item::Sym(Sym { d: 0x4a, k: false }));
    assert_eq!(syms[32], Item::Sym(Sym { d: 0xbc, k: true }));
    assert!(matches!(outs[open + 40][1], LineItem::Code(_)), "both transmitters");
}
