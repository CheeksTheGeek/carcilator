// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ACS in a Switch Downstream Port (PCIe 6.0 6.12, 7.7.11): Source Validation (CXL-AC1), Translation Blocking (AC2), P2P Request Redirect (AC3), P2P Completion Redirect (AC4),
//! Upstream Forwarding (AC5), P2P Egress Control (AC6), Direct Translated P2P (AC7), the capability registers (AC8) and the violation handling (AC9). The rows of Table 6-11
//! are run for Posted and Non-Posted requests, every control has its at-limit pairs, each fault of the model is caught by exactly its own rule and each violation carries
//! the picosecond of its event.

mod common;

use common::swbench::*;
use cxl::Rule;
use cxl::swcfg::UpDid;
use cxl::swref::acs::*;

/// What a row sends to Downstream Port 0.
#[derive(Clone, Copy, Debug)]
enum K {
    /// A memory request: address, AT, Requester ID, Posted.
    Mem(u64, u8, u16, bool),
    /// An I/O request.
    Io(u64, u16, bool),
    /// A Completion for the requester `dest` with Relaxed Ordering `ro`.
    Cpl(u16, bool),
}

/// The address of a peer (the window of port 1, Port Number 2), of the port's own window, of nobody (Upstream), of the Upstream Port's BAR 0.
const PEER: u64 = 0xA010_0040;
const PEER_PF: u64 = 0x40_0010_0040;
const OWN: u64 = 0xA000_0040;
const NOBODY: u64 = 0x5000_0000;

fn exec(b: &mut Bench, k: K) -> UpDid {
    match k {
        K::Mem(a, at, rid, posted) => b.up(0, a, at, rid, posted),
        K::Io(a, rid, posted) => b.up_io(0, a, rid, posted),
        K::Cpl(d, ro) => b.cpl(0, d, ro),
    }
}

fn viol(posted: bool) -> UpDid {
    UpDid::Viol(if posted { None } else { Some(4) })
}

/// The rows: name, ACS Control bits, Egress Control Vector of port 0 (bit 2 = the egress of port 1, Port Number 2), the TLP, what the switch must do.
fn rows() -> Vec<(String, u16, u32, K, UpDid)> {
    let mut v: Vec<(String, u16, u32, K, UpDid)> = vec![];
    let mut add = |n: &str, ctl: u16, ecv: u32, k: K, want: UpDid| v.push((n.to_string(), ctl, ecv, k, want));
    for posted in [true, false] {
        let p = if posted { "posted" } else { "non-posted" };
        let m = |at| K::Mem(PEER, at, RID0, posted);
        // Table 6-11, all six rows (E, R, vector bit of the egress port)
        add(&format!("E0 R0 {p}"), 0, 0x4, m(0), UpDid::Peer(1));
        add(&format!("E0 R1 {p} (vector 0)"), RR, 0, m(0), UpDid::Up);
        add(&format!("E0 R1 {p} (vector 1)"), RR, 0x4, m(0), UpDid::Up);
        add(&format!("E1 R0 V1 {p}"), EG, 0x4, m(0), viol(posted));
        add(&format!("E1 R0 V0 {p}"), EG, 0, m(0), UpDid::Peer(1));
        add(&format!("E1 R0 V0 {p} (the bit of another port is 1)"), EG, 0x8, m(0), UpDid::Peer(1));
        add(&format!("E1 R1 V1 {p}"), EG | RR, 0x4, m(0), UpDid::Up);
        add(&format!("E1 R1 V0 {p}"), EG | RR, 0, m(0), UpDid::Peer(1));
        // the same for a prefetchable-window peer and an I/O peer
        add(&format!("E1 R0 V1 pf {p}"), EG, 0x4, K::Mem(PEER_PF, 0, RID0, posted), viol(posted));
        // (I/O requests are Non-Posted)
        if !posted {
            add("E1 R0 V1 io", EG, 0x4, K::Io(0x2100, RID0, false), viol(false));
            add("E0 R1 io", RR, 0, K::Io(0x2100, RID0, false), UpDid::Up);
            add("DT does not exempt I/O", RR | DT, 0, K::Io(0x2100, RID0, false), UpDid::Up);
            add("TB does not touch I/O", TB, 0, K::Io(0x5000, RID0, false), UpDid::Up);
            add("SV I/O", SV, 0, K::Io(0x5000, RID1, false), viol(false));
        }
        // Direct Translated P2P: only AT = 10b is exempt from Request Redirect / Egress Control
        add(&format!("DT AT=2 over R {p}"), RR | DT, 0, m(2), UpDid::Peer(1));
        add(&format!("DT AT=2 over E {p}"), EG | DT, 0x4, m(2), UpDid::Peer(1));
        add(&format!("DT AT=2 over E and R {p}"), EG | RR | DT, 0x4, m(2), UpDid::Peer(1));
        add(&format!("DT AT=0 stays redirected {p}"), RR | DT, 0, m(0), UpDid::Up);
        add(&format!("DT AT=1 stays redirected {p}"), RR | DT, 0, m(1), UpDid::Up);
        add(&format!("DT AT=3 stays redirected {p}"), RR | DT, 0, m(3), UpDid::Up);
        add(&format!("DT AT=0 stays blocked {p}"), EG | DT, 0x4, m(0), viol(posted));
        add(&format!("DT disabled AT=2 redirected {p}"), RR, 0, m(2), UpDid::Up);
        // Translation Blocking: AT != 0 on any Upstream Memory Request, ahead of Direct Translated P2P and of every P2P control
        for at in 1..4u8 {
            add(&format!("TB AT={at} upstream-bound {p}"), TB, 0, K::Mem(NOBODY, at, RID0, posted), viol(posted));
            add(&format!("TB AT={at} over DT {p}"), TB | RR | DT, 0, m(at), viol(posted));
        }
        add(&format!("TB AT=0 passes {p}"), TB, 0, K::Mem(NOBODY, 0, RID0, posted), UpDid::Up);
        // Upstream Forwarding: a request that targets the port's own egress goes Upstream
        add(&format!("UF own {p}"), UF, 0, K::Mem(OWN, 0, RID0, posted), UpDid::Up);
        // nothing of the peer-to-peer controls touches what goes Upstream anyway, nor a request to the Upstream Port's BAR
        add(&format!("RR EG upstream-bound {p}"), RR | EG, 0x4, K::Mem(NOBODY, 0, RID0, posted), UpDid::Up);
        add(&format!("RR EG DT TB SV upstream-bound clean {p}"), RR | EG | DT | SV, 0x4, K::Mem(NOBODY, 0, RID0, posted), UpDid::Up);
        // Source Validation passes the requester's own bus and rejects another bus (the aperture of port 0 is bus 2 here)
        add(&format!("SV in range {p}"), SV, 0, K::Mem(NOBODY, 0, RID0, posted), UpDid::Up);
        add(&format!("SV bus 3 {p}"), SV, 0, K::Mem(NOBODY, 0, RID1, posted), viol(posted));
        add(&format!("SV bus 1 {p}"), SV, 0, K::Mem(NOBODY, 0, 0x0100, posted), viol(posted));
        add(&format!("SV bus 0 (Message before bus assignment) {p}"), SV, 0, K::Mem(NOBODY, 0, 0, posted), viol(posted));
        add(&format!("no SV, bus 3 {p}"), 0, 0, K::Mem(NOBODY, 0, RID1, posted), UpDid::Up);
    }
    // Completions: only Completion Redirect and Upstream Forwarding act on them
    add("CR non-RO", CR, 0, K::Cpl(RID1, false), UpDid::Up);
    add("CR RO", CR, 0, K::Cpl(RID1, true), UpDid::Peer(1));
    add("no CR non-RO", 0, 0, K::Cpl(RID1, false), UpDid::Peer(1));
    add("all request controls do not touch a Completion", RR | EG | DT | TB | SV, 0x4, K::Cpl(RID1, false), UpDid::Peer(1));
    add("CR upstream-bound", CR, 0, K::Cpl(0x0100, false), UpDid::Up);
    add("UF own Completion", UF, 0, K::Cpl(RID0, false), UpDid::Up);
    add("CR does not touch a Request", CR, 0, K::Mem(PEER, 0, RID0, true), UpDid::Peer(1));
    v
}

#[test]
fn table_6_11_and_every_control_with_posted_and_non_posted_requests() {
    let rows = rows();
    for (name, ctl, ecv, k, want) in &rows {
        let mut b = Bench::standard();
        b.acs(0, *ctl);
        b.ecv(0, *ecv);
        let got = exec(&mut b, *k);
        assert_eq!(got, *want, "{name}: the model");
        assert!(b.clean(), "{name}: the checker reports {:?}", b.ids());
    }
    eprintln!("{} ACS rows", rows.len());
}

/// ACS Source Validation is a test of the Requester ID's bus against the INCLUSIVE Secondary .. Subordinate range (6.12.1.1): at-limit pairs on both ends.
#[test]
fn source_validation_range_is_inclusive() {
    for posted in [true, false] {
        let mut b = Bench::standard();
        b.wr(Some(0), 0x18, 1 | 2 << 8 | 4 << 16);
        b.acs(0, SV);
        for (bus, ok) in [(0u16, false), (1, false), (2, true), (3, true), (4, true), (5, false), (255, false)] {
            let got = b.up(0, NOBODY, 0, bus << 8 | 0x10, posted);
            assert_eq!(got, if ok { UpDid::Up } else { viol(posted) }, "bus {bus} posted={posted}");
        }
        assert!(b.clean(), "{:?}", b.ids());
        // Completions are never affected, a Request is, an I/O request too
        assert_eq!(b.cpl(0, 0x0500, false), UpDid::Up);
        b.up_io(0, 0x5000, 0x0500, posted);
        assert!(b.clean(), "{:?}", b.ids());
    }
}

/// 6.12.1.1: with Upstream Forwarding disabled the handling of a TLP that targets the port's own egress is undefined: the checker gives no verdict, whatever the switch did.
#[test]
fn upstream_forwarding_disabled_is_not_judged() {
    for did in [UpDid::Up, UpDid::Ur(None), UpDid::Peer(0), UpDid::Usp] {
        let mut b = Bench::standard();
        for k in [K::Mem(OWN, 0, RID0, true), K::Cpl(RID0, false)] {
            let t = b.tick();
            let ev = match k {
                K::Mem(a, at, rid, posted) => cxl::swcfg::SwCfgEv::UpReq { ingress: 0, io: false, addr: a, at, rid, posted, did },
                K::Cpl(d, ro) => cxl::swcfg::SwCfgEv::UpCpl { ingress: 0, dest: d, ro, did },
                K::Io(..) => unreachable!(),
            };
            b.chk.feed_at(t, ev);
        }
        assert!(b.clean(), "{did:?}: {:?}", b.ids());
    }
}

#[test]
fn request_to_the_upstream_port_bar_is_not_redirected() {
    let mut b = Bench::standard();
    b.wr(None, 0x10, 0xB000_0000);
    b.acs(0, RR | EG);
    b.ecv(0, 0x4);
    assert_eq!(b.up(0, 0xB000_0040, 0, RID0, true), UpDid::Usp);
    assert!(b.clean(), "{:?}", b.ids());
}

/// The order of the gates when several apply (defined here where the specification gives none): Bus Master Enable first (UR), then Source Validation, then Translation Blocking.
#[test]
fn gate_order_is_defined() {
    let mut b = Bench::standard();
    b.acs(0, SV | TB);
    b.wr(Some(0), 0x04, 3); // BME clear
    assert_eq!(b.up(0, NOBODY, 2, RID1, false), UpDid::Ur(Some(1)));
    b.wr(Some(0), 0x04, 7);
    assert_eq!(b.up(0, NOBODY, 2, RID1, false), viol(false));
    assert!(b.clean(), "{:?}", b.ids());
}

/// The ACS Extended Capability registers (7.7.11): header 000Dh version 1, capabilities bits 0..6 and the vector size, control bits writable only when implemented,
/// RsvdP bits, the Egress Control Vector with its size and the hardwired bit of the port's own Port Number.
#[test]
fn capability_registers() {
    let mut b = Bench::standard();
    assert_eq!(b.rd(Some(0), OFF), 0x1401_000D, "capability ID 000Dh, version 1, next capability (AER) at 140h");
    assert_eq!(b.rd(Some(0), OFF + 4), 0x0000_087F, "Capability Register: bits 0..6 and Egress Control Vector Size 8");
    // every control bit that is implemented is writable, the Enhanced Capability bits (7..12) and 15:13 are RsvdP
    b.wr(Some(0), OFF + 4, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(0), OFF + 4), 0x007F_087F);
    b.wr(Some(0), OFF + 4, 0);
    assert_eq!(b.rd(Some(0), OFF + 4), 0x0000_087F, "the capability bits are read-only");
    // the vector: 8 bits, the bit of the port's own Port Number (1 for port 0, 2 for port 1) is hardwired 0
    b.wr(Some(0), OFF + 8, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(0), OFF + 8), 0xFD);
    b.wr(Some(1), OFF + 8, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(1), OFF + 8), 0xFB);
    // at the size limit: bit 7 exists, bit 8 is RsvdP
    b.wr(Some(0), OFF + 8, 0x80);
    assert_eq!(b.rd(Some(0), OFF + 8), 0x80);
    b.wr(Some(0), OFF + 8, 0x100);
    assert_eq!(b.rd(Some(0), OFF + 8), 0);
    // a port that implements only some controls: the others stay 0
    b.sw.acs[1].cap = SV | RR | (8 << 8);
    b.chk.port_mut(Some(1)).acs_cap = SV | RR | (8 << 8);
    b.wr(Some(1), OFF + 4, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(1), OFF + 4), ((SV | RR) as u32) << 16 | (SV | RR | 8 << 8) as u32);
    // without the Egress Control capability the vector is not there (reads 0, ignores writes)
    b.wr(Some(1), OFF + 8, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(1), OFF + 8), 0);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.5: an ACS Violation completes a Non-Posted request with Completer Abort (4), drops a Posted one, and sets Signaled Target Abort (Secondary Status bit 11, RW1C).
#[test]
fn violation_handling() {
    let mut b = Bench::standard();
    assert_eq!(b.rd(Some(0), 0x1C) >> 27 & 1, 0);
    b.acs(0, SV);
    assert_eq!(b.up(0, NOBODY, 0, RID1, true), UpDid::Viol(None));
    assert_eq!(b.up(0, NOBODY, 0, RID1, false), UpDid::Viol(Some(4)));
    assert_eq!(b.rd(Some(0), 0x1C) >> 27 & 1, 1, "Signaled Target Abort is set");
    assert_eq!(b.rd(Some(1), 0x1C) >> 27 & 1, 0, "only the detecting port sets it");
    b.wr(Some(0), 0x1C, 1 << 27); // RW1C
    assert_eq!(b.rd(Some(0), 0x1C) >> 27 & 1, 0);
    assert!(b.clean(), "{:?}", b.ids());
}

type Setup = fn(&mut Bench);

/// Run every row with the fault armed (no assertions: the checker judges), then the register and violation scenarios.
fn fault_run(arm: Setup) -> Vec<&'static str> {
    let mut b = Bench::standard();
    arm(&mut b);
    for (_, ctl, ecv, k, _) in rows() {
        b.acs(0, ctl);
        b.ecv(0, ecv);
        exec(&mut b, k);
    }
    b.acs(0, 0);
    // registers and the violation status
    b.rd(Some(0), OFF);
    b.rd(Some(0), OFF + 4);
    b.wr(Some(0), OFF + 4, 0xFFFF_FFFF);
    b.rd(Some(0), OFF + 4);
    b.wr(Some(0), OFF + 8, 0xFFFF_FFFF);
    b.rd(Some(0), OFF + 8);
    b.acs(0, SV);
    b.up(0, NOBODY, 0, RID1, false);
    b.rd(Some(0), 0x1C);
    if std::env::var_os("SW_DEBUG").is_some() {
        for v in b.chk.r.v.iter().take(6) {
            eprintln!("{} t={} {}", v.rule.id(), v.t, v.msg);
        }
    }
    b.ids()
}

#[test]
fn each_fault_is_caught_by_exactly_its_rule() {
    let clean: Setup = |_| {};
    assert_eq!(fault_run(clean), Vec::<&str>::new(), "the rows and scenarios of the fault runs are clean on an intact switch");
    let cases: Vec<(&str, Setup, &str)> = vec![
        ("sv_ignored", |b| b.sw.fa.sv_ignored = true, "CXL-AC1"),
        ("sv_limit_exclusive", |b| b.sw.fa.sv_limit_exclusive = true, "CXL-AC1"),
        ("tb_ignored", |b| b.sw.fa.tb_ignored = true, "CXL-AC2"),
        ("rr_ignored", |b| b.sw.fa.rr_ignored = true, "CXL-AC3"),
        ("cr_ignored", |b| b.sw.fa.cr_ignored = true, "CXL-AC4"),
        ("cr_ignores_ro", |b| b.sw.fa.cr_ignores_ro = true, "CXL-AC4"),
        ("uf_ignored", |b| b.sw.fa.uf_ignored = true, "CXL-AC5"),
        ("eg_ignored", |b| b.sw.fa.eg_ignored = true, "CXL-AC6"),
        ("eg_bit_inverted", |b| b.sw.fa.eg_bit_inverted = true, "CXL-AC6"),
        ("dt_ignored", |b| b.sw.fa.dt_ignored = true, "CXL-AC7"),
        ("cap_bits_stuck", |b| b.sw.fa.cap_bits_stuck = true, "CXL-AC8"),
        ("ecv_own_bit_rw", |b| b.sw.fa.ecv_own_bit_rw = true, "CXL-AC8"),
        ("viol_no_cpl", |b| b.sw.fa.viol_no_cpl = true, "CXL-AC9"),
        ("viol_ur_status", |b| b.sw.fa.viol_ur_status = true, "CXL-AC9"),
        ("viol_no_sta", |b| b.sw.fa.viol_no_sta = true, "CXL-AC9"),
    ];
    for (name, arm, rule) in cases {
        assert_eq!(fault_run(arm), vec![rule], "fault {name}");
    }
}

/// Picosecond-exact: a violation carries the time of its event, the clean event before it is not flagged.
#[test]
fn violations_carry_the_exact_picosecond_of_their_event() {
    type Arm = fn(&mut Bench);
    let cases: Vec<(Rule, u16, u32, Arm, K)> = vec![
        (Rule::AcsSrcVal, SV, 0, |b| b.sw.fa.sv_ignored = true, K::Mem(NOBODY, 0, RID1, false)),
        (Rule::AcsTransBlock, TB, 0, |b| b.sw.fa.tb_ignored = true, K::Mem(NOBODY, 2, RID0, false)),
        (Rule::AcsReqRedirect, RR, 0, |b| b.sw.fa.rr_ignored = true, K::Mem(PEER, 0, RID0, true)),
        (Rule::AcsCplRedirect, CR, 0, |b| b.sw.fa.cr_ignored = true, K::Cpl(RID1, false)),
        (Rule::AcsUpFwd, UF, 0, |b| b.sw.fa.uf_ignored = true, K::Mem(OWN, 0, RID0, true)),
        (Rule::AcsEgress, EG, 0x4, |b| b.sw.fa.eg_ignored = true, K::Mem(PEER, 0, RID0, true)),
        (Rule::AcsDirectTrans, RR | DT, 0, |b| b.sw.fa.dt_ignored = true, K::Mem(PEER, 2, RID0, true)),
        (Rule::AcsViolation, SV, 0, |b| b.sw.fa.viol_no_cpl = true, K::Mem(NOBODY, 0, RID1, false)),
    ];
    for (rule, ctl, ecv, arm, k) in cases {
        let mut b = Bench::standard();
        b.acs(0, ctl);
        b.ecv(0, ecv);
        // a clean event first (an upstream-bound request from the right bus)
        b.up(0, NOBODY, 0, RID0, true);
        assert!(b.clean());
        arm(&mut b);
        let at = b.t + 1000;
        exec(&mut b, k);
        assert_eq!(b.ids(), vec![rule.id()], "{rule:?}");
        assert_eq!(b.first_t(), Some(at), "{rule:?}: stamped with the picosecond of its event");
        let n = b.chk.r.v.len();
        exec(&mut b, k);
        assert_eq!(b.chk.r.v[n].t, at + 1000, "{rule:?}");
    }
    // a register violation: a read stamped with its own time
    let mut b = Bench::standard();
    b.sw.fa.ecv_own_bit_rw = true;
    b.wr(Some(0), OFF + 8, 0xFF);
    let at = b.t + 1000;
    b.rd(Some(0), OFF + 8);
    assert_eq!(b.first_t(), Some(at));
    assert_eq!(b.ids(), vec!["CXL-AC8"]);
}
