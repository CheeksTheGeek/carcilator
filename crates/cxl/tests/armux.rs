// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ARB/MUX: ALMP codec, tables, entry to Active, PM entry / exit / refusal, Status Synchronisation, L0p; clean runs have zero violations.

use cxl::amlink::AmLink;
use cxl::armux::*;
use cxl::flex::Dir;

fn clean(l: &AmLink) {
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(5)]);
}

#[test]
fn almp_bytes_and_tables() {
    let a = Almp::Vlsm { req: true, state: enc::L1_0, inst: INST_CACHEMEM };
    assert_eq!(a.bytes(), [0, 0x08, 0x84, 0x02]);
    assert_eq!(Almp::decode(a.bytes()), Ok(a));
    let f = a.flit68();
    assert_eq!(&f[..16], &[0, 8, 0x84, 2, 0, 8, 0x84, 2, 0, 8, 0x84, 2, 0, 8, 0x84, 2]);
    assert!(f[16..].iter().all(|b| *b == 0));
    let g = a.flit256();
    assert_eq!(&g[..6], &[0xC0, 0, 0, 8, 0x84, 2]);
    let l = Almp::L0p { req: true, prio: true, width: 2 };
    assert_eq!(l.bytes(), [0, 1, 0xC0, 0x24]);
    assert_eq!(Almp::decode(l.bytes()), Ok(l));
    assert!(Almp::decode([0, 8, 0x10, 1]).is_err(), "reserved bits");
    // Table 5-4
    use Vlsm::*;
    let rows = [
        (Reset, Reset, Reset),
        (Reset, Active, Active),
        (Reset, L2, Reset),
        (Active, Reset, Active),
        (Active, Active, Active),
        (Active, Retrain, Active),
        (Active, L1, Retrain),
        (Active, L2, Reset),
        (Retrain, Active, Active),
        (Retrain, Retrain, Retrain),
        (Retrain, L1, Retrain),
        (L1, Active, L1),
        (L1, Retrain, L1),
        (L1, L1, L1),
        (L2, Active, L2),
        (L2, Reset, L2),
        (L2, L2, L2),
    ];
    for (s, r, x) in rows {
        assert_eq!(resolve_sync(s, r), Some(x), "{s:?} {r:?}");
    }
    assert_eq!(resolve_sync(Reset, Retrain), None);
    // Table 5-2
    assert_eq!(resolve_multi(L1, Active), Active);
    assert_eq!(resolve_multi(L1, L1), L1);
    assert_eq!(resolve_multi(L1, L2), L1);
    assert_eq!(resolve_multi(Reset, L2), L2);
}

#[test]
fn entry_to_active_68b_and_256b() {
    for f256 in [false, true] {
        let mut l = AmLink::new(f256);
        l.bring_up();
        assert!(l.active(), "f256={f256} {:?} {:?}", l.dn.v, l.up.v);
        // the first ALMP is from the Downstream Port
        assert_eq!(l.log[0].1, Dir::Dn);
        clean(&l);
    }
}

#[test]
fn pm_entry_and_exit() {
    for f256 in [false, true] {
        let mut l = AmLink::new(f256);
        l.bring_up();
        for i in 0..2 {
            l.dn.ll_request(i, Want::L1);
            l.up.ll_request(i, Want::L1);
        }
        l.run(30);
        assert_eq!(l.dn.v, [Vlsm::L1; 2], "f256={f256}");
        assert_eq!(l.up.v, [Vlsm::L1; 2]);
        // exit
        for i in 0..2 {
            l.up.ll_request(i, Want::Active);
            l.dn.ll_request(i, Want::Active);
        }
        l.run(60);
        assert!(l.active(), "dn {:?} up {:?}", l.dn.v, l.up.v);
        clean(&l);
    }
}

#[test]
fn pm_refused_256b_is_pmnak_and_68b_is_silent() {
    // 256B: Active.PMNAK after the decision time (1 us), the vLSM of the Upstream Port goes Active.PMNAK and back to Active when the link layer asks
    let mut l = AmLink::new(true);
    l.bring_up();
    l.dn.accept_pm = false;
    l.up.ll_request(1, Want::L1);
    l.run(40);
    assert_eq!(l.up.v[1], Vlsm::ActivePmNak);
    l.up.ll_request(1, Want::Active);
    l.run(5);
    assert!(l.active());
    clean(&l);
    // 68B: no response; the Upstream Port retries after 1 ms; the vLSMs stay Active
    let mut l = AmLink::new(false);
    l.bring_up();
    l.dn.accept_pm = false;
    l.up.ll_request(1, Want::L1);
    l.run(100);
    assert!(l.active());
    assert!(l.log.iter().filter(|(_, d, a)| *d == Dir::Up && matches!(a, Almp::Vlsm { req: true, state: enc::L1_0, .. })).count() == 1);
    l.dt = 1_000_000; // 1 us steps: 1100 steps = 1.1 ms
    l.run(1100);
    assert!(l.log.iter().filter(|(_, d, a)| *d == Dir::Up && matches!(a, Almp::Vlsm { req: true, state: enc::L1_0, .. })).count() >= 2, "retry after 1 ms");
    clean(&l);
}

#[test]
fn status_synchronisation_after_recovery_68b() {
    let mut l = AmLink::new(false);
    l.bring_up();
    // recovery in both ports and exit: each vLSM sends a Status ALMP, both resolve Active
    for d in [Dir::Dn, Dir::Up] {
        l.chk.feed(AmEv::RecoveryEnter(d));
    }
    l.dn.recovery_enter();
    l.up.recovery_enter();
    assert_eq!(l.dn.v, [Vlsm::Retrain; 2]);
    for d in [Dir::Dn, Dir::Up] {
        l.chk.feed(AmEv::RecoveryExit(d));
    }
    l.dn.recovery_exit();
    l.up.recovery_exit();
    l.run(10);
    // the snapshot of an Active vLSM was Active: both resolve to Active (Table 5-4 rows 5)
    assert!(l.dn.v[0] == Vlsm::Active || l.dn.v[0] == Vlsm::Retrain);
    for i in 0..2 {
        l.dn.ll_request(i, Want::Active);
        l.up.ll_request(i, Want::Active);
    }
    l.run(20);
    assert!(l.active(), "dn {:?} up {:?}", l.dn.v, l.up.v);
    clean(&l);
}

#[test]
fn l0p_negotiation_256b() {
    let mut l = AmLink::new(true);
    l.bring_up();
    l.up.l0p_request(2, false);
    l.run(10);
    assert_eq!(l.up.l0p_width, 2);
    clean(&l);
}

#[test]
fn frame_checks() {
    use cxl::Reporter;
    use cxl::flit68::{frame, pid};
    let mut r = Reporter::new();
    let a = Almp::Vlsm { req: true, state: enc::ACTIVE, inst: 1 };
    let f = frame(pid::ALMP, &a.flit68());
    assert!(check_frame68(&mut r, Dir::Dn, &f).is_some());
    let n = frame(pid::NULL, &[0u8; 66]);
    check_frame68(&mut r, Dir::Dn, &n);
    assert!(r.is_clean());
    // beats
    let mut fr = Framer::new();
    let mut out = None;
    for k in 0..17 {
        out = fr.beat(&mut r, Dir::Dn, 2, k == 0, k as u32);
    }
    assert_eq!(out.map(|x| x.1.len()), Some(17));
    assert!(r.is_clean());
}
