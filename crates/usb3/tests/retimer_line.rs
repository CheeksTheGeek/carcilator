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
