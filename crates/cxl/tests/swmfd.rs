// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ACS in Multi-Function Devices and in the Upstream Switch Port as a Function of one (PCIe 6.0 6.12.1.2, 6.12.1.3): peer-to-peer Requests between Functions (CXL-AC15), peer-to-peer
//! Completions (AC16), the capability registers (AC17), the absence of the capability in a single-function device (AC18) and the violation handling (AC9). Negative, at-limit and
//! picosecond-exact tests, and the isolation matrix.

mod common;

use common::mfdcases::*;
use cxl::mfd::*;
use cxl::swref::acs::*;

#[test]
fn cases_are_clean_on_an_intact_device_and_the_model_does_what_they_expect() {
    for c in mcases() {
        let (ids, _, _, bad) = mrun(&c, None);
        assert!(ids.is_empty(), "{}: {ids:?}", c.fault);
        assert!(bad.is_empty(), "{}: {bad:?}", c.fault);
    }
}

#[test]
fn each_fault_is_caught_by_exactly_its_rule() {
    for c in mcases() {
        let (ids, ..) = mrun(&c, Some(&c));
        assert_eq!(ids, vec![c.rule.id()], "fault {}", c.fault);
    }
    assert_eq!(single_function_fault_ids(), vec!["CXL-AC18"]);
}

#[test]
fn faults_do_not_leak_into_other_rules() {
    let cs = mcases();
    for f in &cs {
        for c in &cs {
            let (ids, ..) = mrun(c, Some(f));
            assert!(ids.is_empty() || ids == vec![f.rule.id()], "fault {} against the case of {}: {ids:?}", f.fault, c.fault);
        }
    }
}

#[test]
fn violations_carry_the_picosecond_of_their_event() {
    for c in mcases() {
        let (ids, first, last, _) = mrun(&c, Some(&c));
        assert_eq!(ids.len(), 1, "{}", c.fault);
        assert_eq!(first, Some(last), "{}", c.fault);
    }
}

/// Table 6-11 for Functions: the six rows with Posted and Non-Posted requests; the vector bit is that of the TARGET Function Number (bit 1 for Function 1).
#[test]
fn table_6_11_between_functions() {
    for posted in [true, false] {
        let viol = MfdDid::Viol(if posted { None } else { Some(4) });
        for (name, ctl, ecv, at, want) in [
            ("E0 R0", 0u16, 0x2u32, 0u8, MfdDid::Fn(1)),
            ("E0 R1", RR, 0, 0, MfdDid::Up),
            ("E1 R0 V1", EG, 0x2, 0, viol),
            ("E1 R0 V0", EG, 0x4, 0, MfdDid::Fn(1)),
            ("E1 R1 V1", EG | RR, 0x2, 0, MfdDid::Up),
            ("E1 R1 V0", EG | RR, 0, 0, MfdDid::Fn(1)),
            ("DT AT=2 over R", RR | DT, 0, 2, MfdDid::Fn(1)),
            ("DT AT=2 over E", EG | DT, 0x2, 2, MfdDid::Fn(1)),
            ("DT AT=0 stays redirected", RR | DT, 0, 0, MfdDid::Up),
            ("DT AT=1 stays blocked", EG | DT, 0x2, 1, viol),
            ("DT AT=3 stays blocked", EG | DT, 0x2, 3, viol),
            ("DT disabled AT=2", RR, 0, 2, MfdDid::Up),
        ] {
            let mut b = MBench::new(3);
            b.acs(0, ctl);
            b.ecv(0, ecv);
            let got = b.req(0, fa(1, 0x40), at, posted);
            assert_eq!(got, want, "{name} posted={posted}");
            assert!(b.clean(), "{name}: {:?}", b.ids());
        }
    }
}

/// A Request outside every BAR leaves the device whatever the controls say (Upstream); the BAR edges; Memory Space Enable of the target gates its BAR.
#[test]
fn bar_edges_and_requests_that_leave_the_device() {
    let mut b = MBench::new(3);
    b.acs(0, RR);
    for (a, want) in [
        (FN_BASE - 4, MfdDid::Up),
        (fa(1, 0), MfdDid::Up),
        (fa(1, 0xFFC), MfdDid::Up),
        (fa(2, 0), MfdDid::Up),
        (fa(3, 0), MfdDid::Up),
        (0x5000_0000, MfdDid::Up),
    ] {
        assert_eq!(b.req(0, a, 0, true), want, "{a:#x}");
    }
    // without Request Redirect the same addresses reach their Function, the edges exactly
    b.acs(0, 0);
    for (a, want) in [(FN_BASE - 4, MfdDid::Up), (fa(1, 0), MfdDid::Fn(1)), (fa(1, 0xFFC), MfdDid::Fn(1)), (fa(1, 0xFFF), MfdDid::Fn(1)), (fa(2, 0), MfdDid::Fn(2)), (fa(2, 0xFFC), MfdDid::Fn(2)), (fa(3, 0), MfdDid::Up)] {
        assert_eq!(b.req(0, a, 0, true), want, "{a:#x}");
    }
    b.wr(1, 0x04, 4); // Memory Space Enable of the target clear
    assert_eq!(b.req(0, fa(1, 0), 0, true), MfdDid::Up);
    assert!(b.clean(), "{:?}", b.ids());
    // the sender's own BAR is not peer-to-peer: no verdict, whatever the device did
    for did in [MfdDid::Fn(0), MfdDid::Up, MfdDid::Viol(None)] {
        let t = b.tick();
        b.c.feed_at(t, MfdEv::Req { src: 0, addr: fa(0, 0x40), at: 0, posted: true, did });
    }
    assert!(b.clean(), "{:?}", b.ids());
}

/// P2P Completion Redirect: a Completion with Relaxed Ordering clear is redirected, one with it set goes to the Function; Requests are not touched; a Completion for no Function leaves the device.
#[test]
fn completion_redirect() {
    let mut b = MBench::new(3);
    assert_eq!(b.cpl(1, 2, false), MfdDid::Fn(2));
    b.acs(1, CR);
    assert_eq!(b.cpl(1, 2, false), MfdDid::Up);
    assert_eq!(b.cpl(1, 2, true), MfdDid::Fn(2));
    assert_eq!(b.cpl(1, 7, false), MfdDid::Up);
    assert_eq!(b.cpl(0, 2, false), MfdDid::Fn(2), "Function 0 has the control clear");
    assert_eq!(b.req(1, fa(2, 0x10), 0, true), MfdDid::Fn(2), "Requests are never affected");
    assert!(b.clean(), "{:?}", b.ids());
}

/// 7.7.11: the capability of a Function of a Multi-Function Device: Request / Completion Redirect, Egress Control and Direct Translated P2P with the vector size; the others hardwired 0.
#[test]
fn capability_registers() {
    let mut b = MBench::new(3);
    for g in 0..3 {
        assert_eq!(b.rd(g, OFF), 0x0001_000D);
        assert_eq!(b.rd(g, OFF + 4), 0x0000_086C);
        b.wr(g, OFF + 4, 0xFFFF_0000);
        assert_eq!(b.rd(g, OFF + 4), 0x006C_086C, "only the implemented controls are read-write");
        b.wr(g, OFF + 8, 0xFFFF_FFFF);
        assert_eq!(b.rd(g, OFF + 8), 0xFF & !(1 << g), "the bit of Function {g} is hardwired 0, the vector has 8 bits");
        b.wr(g, OFF + 8, 0);
        b.wr(g, OFF + 4, 0);
    }
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.1.3: a single-function device has no ACS Extended Capability; the controls are not writable.
#[test]
fn single_function_device_has_no_acs() {
    let mut b = MBench::new(1);
    assert_eq!(b.rd(0, OFF), 0);
    b.wr(0, OFF + 4, 0xFFFF_0000);
    assert_eq!(b.rd(0, OFF + 4), 0);
    assert_eq!(b.rd(0, OFF + 8), 0);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.5: the sending Function that violates sets Signaled Target Abort in its own Status register (RW1C, bit 11 of the DWORD at 04h); a Posted request gets nothing back.
#[test]
fn violation_handling() {
    let mut b = MBench::new(3);
    b.acs(2, EG);
    b.ecv(2, 1 << 1);
    assert_eq!(b.rd(2, 0x04) >> 27 & 1, 0);
    assert_eq!(b.req(2, fa(1, 0x10), 0, false), MfdDid::Viol(Some(4)));
    assert_eq!(b.req(2, fa(1, 0x10), 0, true), MfdDid::Viol(None));
    assert_eq!(b.rd(2, 0x04) >> 27 & 1, 1);
    assert_eq!(b.rd(0, 0x04) >> 27 & 1, 0, "only the sender");
    b.wr(2, 0x04, 1 << 27 | 6);
    assert_eq!(b.rd(2, 0x04) >> 27 & 1, 0);
    assert!(b.clean(), "{:?}", b.ids());
}
