// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AHB monitor (`amba::ahb::check`): the wait-state rules over every pair of transfer types, the data-phase bookkeeping (statistics, exclusive
//! reservations, locked sequences), the burst tracker, the reset handling and the watchdog. Oracle: `docs/ref/ahb/rules.md` and IHI0033 Issue C (cited in the comments).

use amba::ahb::check::{Checker, Rule};
use amba::ahb::*;

const X: AhbXf = AhbXf { trans: false, addr: false, ready: false, resp: false, ctl: false, wdata: false, rdata: false };

fn lite() -> AhbCfg {
    AhbCfg::lite(4)
}

fn tr(trans: u8, addr: u64) -> AhbM {
    AhbM { htrans: trans, haddr: addr, hsize: 2, hburst: SINGLE, hprot: 3, hwdata: vec![0; 4], hwstrb: 0xf, ..Default::default() }
}

fn ready() -> AhbS {
    AhbS::default()
}

fn wait() -> AhbS {
    AhbS { hready: false, ..Default::default() }
}

fn ok_resp() -> AhbS {
    AhbS { hexokay: false, ..Default::default() }
}

fn smp(c: &mut Checker, m: &AhbM, s: &AhbS) {
    c.sample(true, m, s, &X);
}

fn rst(c: &mut Checker) {
    for _ in 0..3 {
        c.sample(false, &tr(IDLE, 0), &ready(), &X);
    }
}

fn fresh(cfg: AhbCfg) -> Checker {
    let mut c = Checker::new(cfg);
    rst(&mut c);
    c
}

fn count(c: &Checker, r: Rule) -> usize {
    c.violations.iter().filter(|v| v.rule == r).count()
}

fn names(c: &Checker) -> Vec<String> {
    c.violations.iter().map(|v| v.to_string()).collect()
}

/// One transfer: the address phase, then an idle cycle that carries the response `s`.
fn one(c: &mut Checker, m: &AhbM, s: &AhbS) {
    smp(c, m, &ready());
    smp(c, &tr(IDLE, 0), s);
}

#[test]
fn catalogue_ids_names_and_citations_are_those_of_the_document() {
    let doc = include_str!("../../../docs/ref/ahb/rules.md");
    let mut bad = Vec::new();
    for r in Rule::all() {
        let row = doc.lines().filter(|l| l.starts_with("| ")).map(|l| l.split('|').map(str::trim).collect::<Vec<_>>()).find(|c| c.len() > 5 && c[1] == r.id());
        match row {
            None => bad.push(format!("{r:?} {} is not a row", r.id())),
            Some(row) => {
                if row[2] != format!("{r:?}") {
                    bad.push(format!("{}: name {:?} vs {:?}", r.id(), row[2], r));
                }
                if !r.cite().starts_with(row[4]) {
                    bad.push(format!("{}: document {:?}, model {:?}", r.id(), row[4], r.cite()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_fresh_monitor_numbers_samples_from_one_checks_the_width_once_and_holds_nothing() {
    let mut c = Checker::new(AhbCfg::lite(3));
    c.finish();
    assert!(c.violations.is_empty());
    for _ in 0..5 {
        c.sample(true, &tr(IDLE, 0), &ready(), &X);
    }
    assert_eq!(count(&c, Rule::CfgDataWidth), 1, "reported once");
    assert_eq!(c.violations[0].cycle, 1);
    assert!(c.violations[0].msg.starts_with("data bus is 24 bits"), "{}", c.violations[0].msg);
    assert_eq!((c.stats.samples, c.violations.len()), (5, 1));
    for (bytes, bad) in [(1usize, false), (4, false), (64, false), (128, false), (256, true), (3, true), (6, true)] {
        let mut c = Checker::new(AhbCfg::lite(bytes));
        smp(&mut c, &tr(IDLE, 0), &ready());
        assert_eq!(count(&c, Rule::CfgDataWidth), usize::from(bad), "{bytes} bytes");
    }
    // the second reset sample is cycle 2
    let mut c = Checker::new(lite());
    c.sample(false, &tr(NONSEQ, 0), &ready(), &X);
    c.sample(false, &tr(NONSEQ, 0), &ready(), &X);
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn reset_forgets_every_piece_of_state() {
    // the previous sample (a wait cycle) is not remembered across the reset
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0x10), &ready());
    smp(&mut c, &tr(NONSEQ, 0x14), &wait());
    rst(&mut c);
    let w = c.stats.wait_cycles;
    smp(&mut c, &tr(IDLE, 0), &ready());
    assert_eq!(c.stats.wait_cycles, w, "no wait cycle is counted for the cycle before the reset");
    // a burst in progress is forgotten: SEQ after the reset has no burst
    let mut c = fresh(lite());
    smp(&mut c, &AhbM { hburst: INCR4, ..tr(NONSEQ, 0x10) }, &ready());
    rst(&mut c);
    smp(&mut c, &tr(IDLE, 0), &ready());
    smp(&mut c, &AhbM { hburst: INCR4, ..tr(SEQ, 0x14) }, &ready());
    assert_eq!(count(&c, Rule::SeqOutsideBurst), 1, "{:?}", names(&c));
    c.finish();
    // a data phase in progress is forgotten at once
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0x10), &ready());
    rst(&mut c);
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0);
    smp(&mut c, &tr(IDLE, 0), &wait());
    assert_eq!(count(&c, Rule::IdleBusyResponse), 1, "no transfer is in its data phase after the reset");
    // an unfinished fixed-length burst is forgotten at once
    let mut c = fresh(lite());
    smp(&mut c, &AhbM { hburst: INCR4, ..tr(NONSEQ, 0x10) }, &ready());
    rst(&mut c);
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0);
    // and no SEQ beat continues it
    let mut c = fresh(lite());
    smp(&mut c, &AhbM { hburst: INCR4, ..tr(NONSEQ, 0x10) }, &ready());
    rst(&mut c);
    smp(&mut c, &AhbM { hburst: INCR4, ..tr(SEQ, 0x14) }, &ready());
    assert_eq!(count(&c, Rule::SeqOutsideBurst), 1, "{:?}", names(&c));
    // exclusive reservations are forgotten
    let ex = |a: u64, w: bool| AhbM { hexcl: true, hmaster: 1, hwrite: w, ..tr(NONSEQ, a) };
    let exok = AhbS { hexokay: true, ..ready() };
    let mut c = fresh(AhbCfg::ahb5(4));
    one(&mut c, &ex(0x40, false), &exok);
    rst(&mut c);
    smp(&mut c, &tr(IDLE, 0), &ready());
    one(&mut c, &ex(0x40, true), &exok);
    assert_eq!(count(&c, Rule::ExokayNoReservation), 1, "{:?}", names(&c));
    // a locked sequence is forgotten
    let mut k = lite();
    k.hmaster_bits = 2;
    let lk = |h: u32| AhbM { hmastlock: true, hmaster: h, ..tr(NONSEQ, 0x10) };
    let mut c = fresh(k);
    smp(&mut c, &lk(1), &ready());
    rst(&mut c);
    smp(&mut c, &lk(2), &ready());
    assert_eq!(count(&c, Rule::LockedMasterChange), 0, "{:?}", names(&c));
    // the stall count restarts
    for timeout in [1u32, 3] {
        let mut k = lite();
        k.timeout = timeout;
        let mut c = fresh(k);
        for _ in 0..timeout {
            smp(&mut c, &tr(IDLE, 0), &wait());
        }
        rst(&mut c);
        smp(&mut c, &tr(IDLE, 0), &wait());
        assert_eq!(count(&c, Rule::Timeout), 0, "timeout {timeout}: {:?}", names(&c));
    }
}

#[test]
fn watchdog_fires_at_the_timeout_plus_one_low_cycle() {
    for timeout in [1u32, 2, 5] {
        let mut k = lite();
        k.timeout = timeout;
        let mut c = fresh(k);
        let mut first = None;
        for i in 1..=30u32 {
            smp(&mut c, &tr(IDLE, 0), &wait());
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(timeout + 1), "timeout {timeout}");
        assert_eq!(count(&c, Rule::Timeout), 1);
    }
    // a HIGH cycle restarts the count; timeout 0 is off; a monitor never reset counts from its first sample
    let mut k = lite();
    k.timeout = 3;
    let mut c = fresh(k.clone());
    for _ in 0..3 {
        smp(&mut c, &tr(IDLE, 0), &wait());
    }
    smp(&mut c, &tr(IDLE, 0), &ready());
    for _ in 0..3 {
        smp(&mut c, &tr(IDLE, 0), &wait());
    }
    assert_eq!(count(&c, Rule::Timeout), 0);
    let mut c = fresh(lite());
    for _ in 0..40 {
        smp(&mut c, &tr(IDLE, 0), &wait());
    }
    assert_eq!(count(&c, Rule::Timeout), 0);
    let mut c = Checker::new(k);
    let mut first = None;
    for i in 1..=10u32 {
        smp(&mut c, &tr(IDLE, 0), &wait());
        if first.is_none() && count(&c, Rule::Timeout) > 0 {
            first = Some(i);
        }
    }
    assert_eq!(first, Some(4));
}

#[test]
fn x_flags() {
    let fire = |x: AhbXf, m: AhbM, r: Rule| {
        let mut c = fresh(lite());
        c.sample(true, &m, &ready(), &x);
        count(&c, r)
    };
    assert_eq!(fire(AhbXf { trans: true, ..X }, tr(IDLE, 0), Rule::XTrans), 1);
    assert_eq!(fire(AhbXf { addr: true, ..X }, tr(IDLE, 0), Rule::XAddr), 1);
    assert_eq!(fire(AhbXf { ready: true, ..X }, tr(IDLE, 0), Rule::XReady), 1);
    assert_eq!(fire(AhbXf { resp: true, ..X }, tr(IDLE, 0), Rule::XResp), 1);
    assert_eq!(fire(AhbXf { ctl: true, ..X }, tr(NONSEQ, 0), Rule::XCtl), 1);
    assert_eq!(fire(AhbXf { ctl: true, ..X }, tr(BUSY, 0), Rule::XCtl), 1);
    assert_eq!(fire(AhbXf { ctl: true, ..X }, tr(IDLE, 0), Rule::XCtl), 0, "an IDLE transfer has no control signals");
}

/// All 16 (previous, current) HTRANS pairs with a previous wait cycle: which of the three wait rules fires.
#[test]
fn waited_transfers_may_change_type_address_and_control_only_as_the_standard_allows() {
    for pt in 0u8..4 {
        for ct in 0u8..4 {
            for pburst in [INCR, WRAP4] {
                for addr_change in [false, true] {
                    for ctl_change in [false, true] {
                        let mut c = fresh(lite());
                        let pm = AhbM { hburst: pburst, ..tr(pt, 0x100) };
                        smp(&mut c, &pm, &wait());
                        let cm = AhbM { hburst: pburst, haddr: if addr_change { 0x104 } else { 0x100 }, hsize: if ctl_change { 1 } else { 2 }, ..tr(ct, 0x100) };
                        smp(&mut c, &cm, &ready());
                        let incr_undef = pburst == INCR;
                        let allowed = pt == ct || (pt == IDLE && ct == NONSEQ) || (pt == BUSY && ct == SEQ) || (pt == BUSY && incr_undef);
                        let free = pt == IDLE || (pt == BUSY && incr_undef && ct != SEQ);
                        let what = format!("{pt} -> {ct}, previous burst {pburst}, address change {addr_change}, control change {ctl_change}");
                        assert_eq!(count(&c, Rule::WaitTransChange), usize::from(!allowed), "{what}");
                        assert_eq!(count(&c, Rule::WaitAddrChange), usize::from(!free && addr_change), "{what}");
                        assert_eq!(count(&c, Rule::WaitCtlChange), usize::from(!free && ctl_change), "{what}");
                        assert_eq!(c.stats.wait_cycles, 1, "{what}");
                        assert_eq!(c.stats.wait_type_changes, u64::from(allowed && pt != ct), "{what}");
                        assert_eq!(c.stats.idle_addr_changes, u64::from(pt == IDLE && addr_change), "{what}");
                    }
                }
            }
        }
    }
    // every control signal is part of the control of a waited transfer
    let base = AhbM { hwrite: false, hsize: 2, hburst: INCR4, hprot: 3, hmastlock: false, hnonsec: false, hexcl: false, hmaster: 0, hauser: 0, ..tr(NONSEQ, 0x100) };
    let ch: Vec<(&str, Box<dyn Fn(&mut AhbM)>)> = vec![
        ("hwrite", Box::new(|m| m.hwrite = true)),
        ("hsize", Box::new(|m| m.hsize = 1)),
        ("hburst", Box::new(|m| m.hburst = INCR8)),
        ("hprot", Box::new(|m| m.hprot = 2)),
        ("hmastlock", Box::new(|m| m.hmastlock = true)),
        ("hnonsec", Box::new(|m| m.hnonsec = true)),
        ("hexcl", Box::new(|m| m.hexcl = true)),
        ("hmaster", Box::new(|m| m.hmaster = 1)),
        ("hauser", Box::new(|m| m.hauser = 1)),
    ];
    for (what, f) in ch {
        let mut c = fresh(lite());
        smp(&mut c, &base, &wait());
        let mut m2 = base.clone();
        f(&mut m2);
        smp(&mut c, &m2, &ready());
        assert_eq!(count(&c, Rule::WaitCtlChange), 1, "{what}");
    }
    // the first ERROR cycle is not a wait state of the next transfer
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0x100), &ready());
    smp(&mut c, &tr(NONSEQ, 0x104), &AhbS { hready: false, hresp: true, ..ready() });
    smp(&mut c, &tr(IDLE, 0), &AhbS { hresp: true, ..ready() });
    assert_eq!((count(&c, Rule::WaitTransChange), count(&c, Rule::WaitAddrChange), count(&c, Rule::WaitCtlChange), count(&c, Rule::ErrorIncomplete)), (0, 0, 0, 0), "{:?}", names(&c));
    assert_eq!((c.stats.wait_cycles, c.stats.errors), (1, 1));
}

#[test]
fn write_data_of_a_waited_write_is_stable_in_the_active_lanes() {
    let run = |k: AhbCfg, size: u8, change: &dyn Fn(&mut AhbM), r: usize| {
        let mut c = fresh(k);
        smp(&mut c, &AhbM { hwrite: true, hsize: size, ..tr(NONSEQ, 0) }, &ready());
        let a = AhbM { hwdata: vec![1, 2, 3, 4], hwstrb: 0xf, ..tr(IDLE, 0) };
        smp(&mut c, &a, &wait());
        let mut b = a.clone();
        change(&mut b);
        smp(&mut c, &b, &ready());
        assert_eq!(count(&c, Rule::WdataUnstable), r, "size {size}: {:?}", names(&c));
    };
    // a word write: every lane is active
    for lane in 0..4usize {
        run(lite(), 2, &|b| b.hwdata[lane] ^= 0xff, 1);
    }
    // a byte write at address 0: lane 0 only
    run(lite(), 0, &|b| b.hwdata[0] ^= 1, 1);
    run(lite(), 0, &|b| b.hwdata[3] ^= 1, 0);
    run(lite(), 2, &|_| {}, 0);
    // write strobes of the active lanes
    let mut k = lite();
    k.write_strobes = true;
    run(k.clone(), 2, &|b| b.hwstrb = 0x7, 1);
    run(k.clone(), 0, &|b| b.hwstrb = 0x7, 0);
    run(k.clone(), 0, &|b| b.hwstrb = 0xe, 1);
    run(lite(), 2, &|b| b.hwstrb = 0x7, 0);
    // the user data bits, when there are some
    for (bits, want) in [(0u32, 0usize), (1, 1), (4, 1)] {
        let mut k = lite();
        k.user_data_bits = bits;
        run(k, 2, &|b| b.hwuser = 1, want);
    }
    // a read has no write data; a data phase that was not waited has nothing to compare
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0), &ready());
    smp(&mut c, &AhbM { hwdata: vec![1; 4], ..tr(IDLE, 0) }, &wait());
    smp(&mut c, &AhbM { hwdata: vec![2; 4], ..tr(IDLE, 0) }, &ready());
    assert_eq!(count(&c, Rule::WdataUnstable), 0);
}

#[test]
fn completed_transfers_are_counted_by_kind() {
    let mut c = fresh(lite());
    one(&mut c, &AhbM { hwrite: true, ..tr(NONSEQ, 0x10) }, &ready());
    assert_eq!((c.stats.transfers, c.stats.writes, c.stats.reads, c.stats.errors), (1, 1, 0, 0));
    one(&mut c, &tr(NONSEQ, 0x14), &ready());
    assert_eq!((c.stats.transfers, c.stats.writes, c.stats.reads, c.stats.errors), (2, 1, 1, 0));
    one(&mut c, &tr(NONSEQ, 0x18), &ready());
    assert_eq!((c.stats.transfers, c.stats.writes, c.stats.reads), (3, 1, 2));
    assert_eq!(c.stats.bursts[SINGLE as usize], 3);
    assert_eq!(c.stats.idle, 3);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // an error response
    let mut c = fresh(lite());
    smp(&mut c, &AhbM { hwrite: true, ..tr(NONSEQ, 0x10) }, &ready());
    smp(&mut c, &tr(IDLE, 0), &AhbS { hready: false, hresp: true, ..ready() });
    smp(&mut c, &tr(IDLE, 0), &AhbS { hresp: true, ..ready() });
    assert_eq!((c.stats.transfers, c.stats.writes, c.stats.errors), (1, 1, 1));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // X data: only of the completing transfer, only of a write (HWDATA) or of a read without error (HRDATA)
    let cx = |wr: bool, resp: bool, xw: bool, xr: bool, r: Rule| {
        let mut c = fresh(lite());
        smp(&mut c, &AhbM { hwrite: wr, ..tr(NONSEQ, 0x10) }, &ready());
        if resp {
            c.sample(true, &tr(IDLE, 0), &AhbS { hready: false, hresp: true, ..ready() }, &X);
            c.sample(true, &tr(IDLE, 0), &AhbS { hresp: true, ..ready() }, &AhbXf { wdata: xw, rdata: xr, ..X });
        } else {
            c.sample(true, &tr(IDLE, 0), &ready(), &AhbXf { wdata: xw, rdata: xr, ..X });
        }
        count(&c, r)
    };
    assert_eq!(cx(true, false, true, false, Rule::XWdata), 1);
    assert_eq!(cx(false, false, true, false, Rule::XWdata), 0);
    assert_eq!(cx(false, false, false, true, Rule::XRdata), 1);
    assert_eq!(cx(true, false, false, true, Rule::XRdata), 0);
    assert_eq!(cx(false, true, false, true, Rule::XRdata), 0, "an ERROR response carries no data");
}

fn ex(addr: u64, w: bool, master: u32) -> AhbM {
    AhbM { hexcl: true, hmaster: master, hwrite: w, ..tr(NONSEQ, addr) }
}

#[test]
fn exclusive_reservations_match_on_every_field_and_belong_to_one_master() {
    let exok = AhbS { hexokay: true, ..ready() };
    let cfg = || AhbCfg::ahb5(4);
    // a matching exclusive write succeeds; the reservation is used up
    let mut c = fresh(cfg());
    one(&mut c, &ex(0x40, false, 1), &exok);
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (1, 0));
    one(&mut c, &ex(0x40, true, 1), &exok);
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (2, 0));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    one(&mut c, &ex(0x40, true, 1), &exok);
    assert_eq!(count(&c, Rule::ExokayNoReservation), 1);
    // each field alone breaks the match
    let ch: Vec<(&str, Box<dyn Fn(&mut AhbM)>)> = vec![
        ("addr", Box::new(|m| m.haddr = 0x44)),
        ("size", Box::new(|m| m.hsize = 1)),
        ("prot", Box::new(|m| m.hprot = 2)),
        ("burst", Box::new(|m| m.hburst = INCR)),
        ("nonsec", Box::new(|m| m.hnonsec = true)),
        ("master", Box::new(|m| m.hmaster = 2)),
    ];
    for (what, f) in ch {
        let mut c = fresh(cfg());
        one(&mut c, &ex(0x40, false, 1), &exok);
        let mut w = ex(0x40, true, 1);
        f(&mut w);
        one(&mut c, &w, &exok);
        assert_eq!(count(&c, Rule::ExokayNoReservation), 1, "{what}: {:?}", names(&c));
    }
    // a failed exclusive read reserves nothing; a failed exclusive write is counted and legal
    let mut c = fresh(cfg());
    one(&mut c, &ex(0x40, false, 1), &ready());
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (0, 1));
    one(&mut c, &ex(0x40, true, 1), &ready());
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (0, 2));
    one(&mut c, &ex(0x40, true, 1), &exok);
    assert_eq!(count(&c, Rule::ExokayNoReservation), 1);
    // an exclusive write removes its own master's reservation only; a second read replaces the first
    let mut c = fresh(cfg());
    one(&mut c, &ex(0x40, false, 1), &exok);
    one(&mut c, &ex(0x80, false, 2), &exok);
    one(&mut c, &ex(0x40, true, 1), &exok);
    one(&mut c, &ex(0x80, true, 2), &exok);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    assert_eq!(c.stats.excl_ok, 4);
    let mut c = fresh(cfg());
    one(&mut c, &ex(0x40, false, 1), &exok);
    one(&mut c, &ex(0x80, false, 1), &exok);
    one(&mut c, &ex(0x40, true, 1), &exok);
    assert_eq!(count(&c, Rule::ExokayNoReservation), 1, "the second read of the master replaced the first reservation");
    // other masters' reservations survive a successful exclusive read of another master
    let mut c = fresh(cfg());
    one(&mut c, &ex(0x40, false, 1), &exok);
    one(&mut c, &ex(0x80, false, 2), &exok);
    one(&mut c, &ex(0x40, true, 1), &exok);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // a non-exclusive transfer with the exclusive property on: no exclusive accounting; with the property off the same pins mean nothing
    let mut c = fresh(cfg());
    one(&mut c, &tr(NONSEQ, 0x40), &ready());
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (0, 0));
    let mut c = fresh(lite());
    one(&mut c, &ex(0x40, false, 1), &ready());
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail), (0, 0));
    // an exclusive transfer that ends in ERROR is neither
    let mut c = fresh(cfg());
    smp(&mut c, &ex(0x40, false, 1), &ready());
    smp(&mut c, &tr(IDLE, 0), &AhbS { hready: false, hresp: true, ..ready() });
    smp(&mut c, &tr(IDLE, 0), &AhbS { hresp: true, ..ready() });
    assert_eq!((c.stats.excl_ok, c.stats.excl_fail, c.stats.errors), (0, 0, 1));
}

#[test]
fn bursts_are_counted_by_kind_and_tracked_to_their_last_beat() {
    // every HBURST value counts at its own index
    for hburst in 0u8..8 {
        let mut c = fresh(lite());
        smp(&mut c, &AhbM { hburst, ..tr(NONSEQ, 0x100) }, &ready());
        smp(&mut c, &tr(IDLE, 0), &ready());
        for k in 0..8usize {
            assert_eq!(c.stats.bursts[k], u64::from(k == hburst as usize), "HBURST {hburst}");
        }
    }
    // SINGLE is a burst of one: no burst is open after it
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0x100), &ready());
    smp(&mut c, &tr(BUSY, 0x104), &ready());
    assert_eq!(count(&c, Rule::BusyOutsideBurst), 1);
    let mut c = fresh(lite());
    smp(&mut c, &tr(NONSEQ, 0x100), &ready());
    smp(&mut c, &tr(SEQ, 0x104), &ready());
    assert_eq!(count(&c, Rule::SeqOutsideBurst), 1);
    // INCR4: the fourth beat closes the burst
    let beat = |t: u8, a: u64| AhbM { hburst: INCR4, ..tr(t, a) };
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &beat(SEQ, 0x104), &ready());
    smp(&mut c, &beat(SEQ, 0x108), &ready());
    smp(&mut c, &beat(SEQ, 0x10c), &ready());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 1, "only the data phase of the last beat");
    smp(&mut c, &beat(SEQ, 0x110), &ready());
    assert_eq!(count(&c, Rule::SeqOutsideBurst), 1, "a fifth beat is outside the burst");
    // BUSY counts, inside a burst it is legal with the next address
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &beat(BUSY, 0x104), &ready());
    smp(&mut c, &beat(BUSY, 0x104), &ready());
    assert_eq!(c.stats.busy, 2);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // abandoning a fixed-length burst: by IDLE or NONSEQ, the message states the progress; an ERROR cancel is legal and counted
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &beat(SEQ, 0x104), &ready());
    smp(&mut c, &tr(IDLE, 0), &ready());
    assert_eq!(count(&c, Rule::FixedBurstEarlyEnd), 1);
    assert!(c.violations.iter().any(|v| v.msg.contains("INCR4 burst abandoned after 2 of 4 beats by IDLE")), "{:?}", names(&c));
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &tr(NONSEQ, 0x200), &ready());
    assert!(c.violations.iter().any(|v| v.msg.contains("INCR4 burst abandoned after 1 of 4 beats by NONSEQ")), "{:?}", names(&c));
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &beat(SEQ, 0x104), &AhbS { hready: false, hresp: true, ..ready() });
    smp(&mut c, &tr(IDLE, 0), &AhbS { hresp: true, ..ready() });
    assert_eq!((count(&c, Rule::FixedBurstEarlyEnd), c.stats.error_cancels), (0, 1), "{:?}", names(&c));
    // an INCR burst of undefined length may stop at any time
    let mut c = fresh(lite());
    smp(&mut c, &AhbM { hburst: INCR, ..tr(NONSEQ, 0x100) }, &ready());
    smp(&mut c, &tr(IDLE, 0), &ready());
    assert_eq!(count(&c, Rule::FixedBurstEarlyEnd), 0);
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0);
    // an unfinished fixed burst at the end
    let mut c = fresh(lite());
    smp(&mut c, &beat(NONSEQ, 0x100), &ready());
    smp(&mut c, &beat(SEQ, 0x104), &ready());
    smp(&mut c, &beat(SEQ, 0x108), &ready());
    smp(&mut c, &tr(IDLE, 0), &ready());
    let n = c.violations.len();
    c.finish();
    assert_eq!(c.violations.len(), n, "the burst was already reported when IDLE abandoned it, and IDLE ended it");
}

#[test]
fn locked_sequences_keep_master_and_region() {
    let mut k = lite();
    k.hmaster_bits = 1;
    k.regions = vec![(0, 0x1000), (0x1000, 0x2000)];
    let lk = |t: u8, a: u64, h: u32| AhbM { hmastlock: true, hmaster: h, ..tr(t, a) };
    // the locked transfers are counted (not idle / busy cycles)
    let mut c = fresh(k.clone());
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &lk(IDLE, 0x10, 0), &ready());
    smp(&mut c, &lk(NONSEQ, 0x14, 0), &ready());
    assert_eq!(c.stats.locked, 2);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // a change of HMASTER / region inside the sequence
    let mut c = fresh(k.clone());
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &lk(NONSEQ, 0x14, 1), &ready());
    assert_eq!(count(&c, Rule::LockedMasterChange), 1);
    let mut c = fresh(k.clone());
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &lk(NONSEQ, 0x1010, 0), &ready());
    assert_eq!(count(&c, Rule::LockedRegion), 1);
    // the sequence ends with HMASTLOCK LOW: a new sequence may use another master / region
    let mut c = fresh(k.clone());
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &tr(NONSEQ, 0x14), &ready());
    smp(&mut c, &lk(NONSEQ, 0x1010, 1), &ready());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // an interface without HMASTER bits does not check the master; one without regions does not check them
    let mut c = fresh(lite());
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &lk(NONSEQ, 0x14, 1), &ready());
    assert_eq!(count(&c, Rule::LockedMasterChange), 0);
    let mut k1 = lite();
    k1.hmaster_bits = 1;
    let mut c = fresh(k1);
    smp(&mut c, &lk(NONSEQ, 0x10, 0), &ready());
    smp(&mut c, &lk(NONSEQ, 0x1010, 0), &ready());
    assert_eq!(count(&c, Rule::LockedRegion), 0);
    // two master bits are a master identity too
    let mut k2 = lite();
    k2.hmaster_bits = 2;
    let mut c = fresh(k2);
    smp(&mut c, &lk(NONSEQ, 0x10, 1), &ready());
    smp(&mut c, &lk(NONSEQ, 0x14, 2), &ready());
    assert_eq!(count(&c, Rule::LockedMasterChange), 1);
}
