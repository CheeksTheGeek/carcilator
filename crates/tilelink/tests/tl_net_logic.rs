// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The crossbar monitor (`net.rs`) fed beat by beat: for every rule N-1 .. N-7 a legal trace (no violation, the matching counted) and the one-field
//! mutation that must fire exactly that rule (TileLink 1.8.0 section 5.4: a request is routed by address, carries `(master << w) | source` on the outer
//! link, responses return by source, a Grant's sink is `(slave << outer sink bits) | sink`, a request nobody serves is answered denied, 4.5).

use tilelink::net::*;
use tilelink::xbar::{AddrRange, XbarCfg};
use tilelink::*;

fn cfg() -> XbarCfg {
    let mut inner = TlCfg::new(Level::C, 16);
    inner.source_bits = 4;
    inner.sink_bits = 3;
    XbarCfg::new(inner, 2, 2, vec![AddrRange { lo: 0, hi: 0x1000, out: 0 }, AddrRange { lo: 0x1000, hi: 0x2000, out: 1 }])
}

struct Tb {
    m: NetMon,
    cyc: u64,
}

fn idle() -> Vec<Link> {
    vec![Link::default(), Link::default()]
}

fn fire(c: &mut Ch, b: Beat) {
    c.valid = true;
    c.ready = true;
    c.beat = b;
}

fn req(opcode: u8, param: u8, size: u8, source: u32, address: u64) -> Beat {
    Beat { opcode, param, size, source, address, mask: 0xffff, data: vec![0; 16], ..Default::default() }
}

impl Tb {
    fn new() -> Tb {
        Tb { m: NetMon::new(cfg()), cyc: 0 }
    }
    fn sample(&mut self, f: impl Fn(&mut Vec<Link>, &mut Vec<Link>)) {
        let (mut i, mut o) = (idle(), idle());
        f(&mut i, &mut o);
        self.cyc += 1;
        self.m.sample(false, &i, &o);
    }
    fn rules(&self) -> Vec<NetRule> {
        self.m.violations.iter().map(|v| v.rule).collect()
    }
}

#[test]
fn rule_ids_and_citations_are_listed_in_order() {
    let ids: Vec<&str> = NetRule::all().map(NetRule::id).collect();
    assert_eq!(ids, vec!["N-1", "N-2", "N-3", "N-4", "N-5", "N-6", "N-7"]);
    let want = [
        (NetRule::AddressRoute, "N-1", "TL 2.3, 5.4 Table 5.4 (A and C are routed by address)"),
        (NetRule::SourceRemap, "N-2", "TL 5.4 (a crossbar combines the source identifiers of its masters into one namespace)"),
        (NetRule::ForwardAltered, "N-3", "TL 4.2.1 (forwarded message), 5.4 (the signals that identify an operation are carried across)"),
        (NetRule::ResponseRoute, "N-4", "TL 5.4 Table 5.4 (D is routed by d source)"),
        (NetRule::SinkRemap, "N-5", "TL 5.4 Table 5.4 (d sink is provided for use as e sink), 5.4 (sink identifiers)"),
        (NetRule::ProbeRoute, "N-6", "TL 5.4 Table 5.4 (B is routed by b source), 8.3.3"),
        (NetRule::DecodeError, "N-7", "TL 4.5, 6.2.5 (a request nobody serves is answered denied), 5.4"),
    ];
    for (r, id, cite) in want {
        assert_eq!((r.id(), r.cite()), (id, cite));
    }
    let v = NetViolation { cycle: 7, rule: NetRule::SinkRemap, msg: "m".into() };
    assert_eq!(v.to_string(), "TL N-5 SinkRemap (TL 5.4 Table 5.4 (d sink is provided for use as e sink), 5.4 (sink identifiers)) at cycle 7: m");
}

/// A request accepted on inner link `i` must appear unchanged on the outer link the address names, with the source `(i << 4) | s`.
#[test]
fn requests_are_matched_routed_and_remapped() {
    // legal: master 1 reads 8 bytes at 0x1010 with source 2; the slave 1 sees source 0x12
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 2, 0x1010)));
    t.sample(|_, o| fire(&mut o[1].a, req(A_GET, 0, 3, 0x12, 0x1010)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    assert_eq!(t.m.stats.matched, [1, 0, 0, 0, 0]);
    // the same cycle is enough: the inner side is recorded first
    let mut t = Tb::new();
    t.sample(|i, o| {
        fire(&mut i[0].a, req(A_PUT_FULL, 0, 3, 1, 0x20));
        fire(&mut o[0].a, req(A_PUT_FULL, 0, 3, 1, 0x20));
    });
    assert!(t.m.violations.is_empty() && t.m.stats.matched[0] == 1);
    // wrong outer link: N-1 (the request is still matched as a forwarding of that master)
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 2, 0x1010)));
    t.sample(|_, o| fire(&mut o[0].a, req(A_GET, 0, 3, 0x12, 0x1010)));
    assert_eq!(t.rules(), vec![NetRule::AddressRoute]);
    assert_eq!(t.m.stats.matched[0], 1);
    // no master prefix on the outer source: N-2
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 2, 0x1010)));
    t.sample(|_, o| fire(&mut o[1].a, req(A_GET, 0, 3, 2, 0x1010)));
    assert_eq!(t.rules(), vec![NetRule::SourceRemap]);
    assert_eq!(t.m.stats.matched[0], 0, "a request with the wrong source is not counted as matched");
    // a field that identifies the operation changed: N-3 for each of opcode / param / size / address
    for (op, param, size, a) in [(A_PUT_FULL, 0, 3, 0x1010), (A_GET, 1, 3, 0x1010), (A_GET, 0, 2, 0x1010), (A_GET, 0, 3, 0x1018)] {
        let mut t = Tb::new();
        t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 2, 0x1010)));
        t.sample(|_, o| fire(&mut o[1].a, req(op, param, size, 0x12, a)));
        assert_eq!(t.rules(), vec![NetRule::ForwardAltered], "{op} {param} {size} {a:#x}");
    }
    // nothing was accepted on an inner link: N-3
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[1].a, req(A_GET, 0, 3, 0x12, 0x1010)));
    assert_eq!(t.rules(), vec![NetRule::ForwardAltered]);
    // two requests with the same key from two masters are told apart by their sources
    let mut t = Tb::new();
    t.sample(|i, _| {
        fire(&mut i[0].a, req(A_GET, 0, 3, 5, 0x40));
        fire(&mut i[1].a, req(A_GET, 0, 3, 5, 0x40));
    });
    t.sample(|_, o| fire(&mut o[0].a, req(A_GET, 0, 3, 0x15, 0x40)));
    t.sample(|_, o| fire(&mut o[0].a, req(A_GET, 0, 3, 5, 0x40)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    assert_eq!(t.m.stats.matched[0], 2);
    // a Release on C is routed by address like a request
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].c, req(C_RELEASE, PRUNE_BTON, 6, 9, 0x1040)));
    t.sample(|_, o| fire(&mut o[1].c, req(C_RELEASE, PRUNE_BTON, 6, 0x19, 0x1040)));
    assert!(t.m.violations.is_empty() && t.m.stats.matched[2] == 1);
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].c, req(C_RELEASE, PRUNE_BTON, 6, 9, 0x1040)));
    t.sample(|_, o| fire(&mut o[0].c, req(C_RELEASE, PRUNE_BTON, 6, 0x19, 0x1040)));
    assert_eq!(t.rules(), vec![NetRule::AddressRoute]);
}

/// Only the first beat of a burst is a message: a four-beat PutFull is one request.
#[test]
fn only_the_first_beat_of_a_burst_is_a_message() {
    let mut t = Tb::new();
    for k in 0..4 {
        t.sample(|i, _| fire(&mut i[0].a, req(A_PUT_FULL, 0, 6, 3, 0x80)));
        let _ = k;
    }
    for _ in 0..4 {
        t.sample(|_, o| fire(&mut o[0].a, req(A_PUT_FULL, 0, 6, 3, 0x80)));
    }
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    assert_eq!(t.m.stats.matched[0], 1);
    // a single-beat message right after a burst is a new message
    t.sample(|i, _| fire(&mut i[0].a, req(A_GET, 0, 3, 4, 0x80)));
    t.sample(|_, o| fire(&mut o[0].a, req(A_GET, 0, 3, 4, 0x80)));
    assert_eq!(t.m.stats.matched[0], 2);
    assert!(t.m.violations.is_empty());
}

/// A response / probe appearing on an inner link must be one an outer link delivered: with the source `(i << 4) | s`; a Grant's sink gains the slave prefix.
#[test]
fn responses_probes_and_grants_return_by_source_and_sink() {
    let d = |op: u8, param: u8, size: u8, source: u32, sink: u32| Beat { opcode: op, param, size, source, sink, data: vec![0; 16], ..Default::default() };
    // AccessAckData for master 1, source 2 (outer 0x12) from slave 0
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[0].d, d(D_ACCESS_ACK_DATA, 0, 3, 0x12, 0)));
    t.sample(|i, _| fire(&mut i[1].d, d(D_ACCESS_ACK_DATA, 0, 3, 2, 0)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    assert_eq!(t.m.stats.matched[3], 1);
    // delivered to the wrong master / with another source / opcode / size / param / denied: N-4
    for (i_idx, src, op, size, param, denied) in [(0usize, 2u32, D_ACCESS_ACK_DATA, 3u8, 0u8, false), (1, 3, D_ACCESS_ACK_DATA, 3, 0, false), (1, 2, D_ACCESS_ACK, 3, 0, false), (1, 2, D_ACCESS_ACK_DATA, 2, 0, false), (1, 2, D_ACCESS_ACK_DATA, 3, 1, false), (1, 2, D_ACCESS_ACK_DATA, 3, 0, true)] {
        let mut t = Tb::new();
        t.sample(|_, o| fire(&mut o[0].d, d(D_ACCESS_ACK_DATA, 0, 3, 0x12, 0)));
        t.sample(|i, _| {
            let mut b = d(op, param, size, src, 0);
            b.denied = denied;
            fire(&mut i[i_idx].d, b);
        });
        assert_eq!(t.rules(), vec![NetRule::ResponseRoute], "master {i_idx} source {src} op {op} size {size} param {param} denied {denied}");
        assert_eq!(t.m.stats.matched[3], 0);
    }
    // a Grant from slave 1 with outer sink 5 reaches master 0 with the inner sink (1 << outer sink bits) | 5; the outer sink has 3 - 1 = 2 bits
    let outer_bits = cfg().outer().sink_bits;
    assert_eq!(outer_bits, 2);
    let inner_sink = (1u32 << outer_bits) | 3;
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[1].d, d(D_GRANT_DATA, CAP_TOT, 6, 7, 3)));
    t.sample(|i, _| fire(&mut i[0].d, d(D_GRANT_DATA, CAP_TOT, 6, 7, inner_sink)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[1].d, d(D_GRANT_DATA, CAP_TOT, 6, 7, 3)));
    t.sample(|i, _| fire(&mut i[0].d, d(D_GRANT_DATA, CAP_TOT, 6, 7, 3)));
    assert_eq!(t.rules(), vec![NetRule::SinkRemap], "no slave prefix in the sink");
    // the GrantAck: inner sink -> (slave, outer sink)
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[0].e, Beat { sink: inner_sink, ..Default::default() }));
    t.sample(|_, o| fire(&mut o[1].e, Beat { sink: 3, ..Default::default() }));
    assert!(t.m.violations.is_empty() && t.m.stats.matched[4] == 1, "{:?}", t.rules());
    for (slave, sink) in [(0usize, 3u32), (1, 2)] {
        let mut t = Tb::new();
        t.sample(|i, _| fire(&mut i[0].e, Beat { sink: inner_sink, ..Default::default() }));
        t.sample(|_, o| fire(&mut o[slave].e, Beat { sink, ..Default::default() }));
        assert_eq!(t.rules(), vec![NetRule::SinkRemap], "slave {slave} sink {sink}");
        assert_eq!(t.m.stats.matched[4], 0);
    }
    // probes: B from slave 0 for master 1 (outer source 0x13) arrives on inner link 1 with source 3
    let b = |source: u32, op: u8, addr: u64| Beat { opcode: op, param: CAP_TON, size: 6, source, address: addr, mask: 0xffff, data: vec![0; 16], ..Default::default() };
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[0].b, b(0x13, B_PROBE_BLOCK, 0x40)));
    t.sample(|i, _| fire(&mut i[1].b, b(3, B_PROBE_BLOCK, 0x40)));
    assert!(t.m.violations.is_empty() && t.m.stats.matched[1] == 1, "{:?}", t.rules());
    for (link, src, op, addr) in [(0usize, 3u32, B_PROBE_BLOCK, 0x40u64), (1, 4, B_PROBE_BLOCK, 0x40), (1, 3, B_PROBE_PERM, 0x40), (1, 3, B_PROBE_BLOCK, 0x80)] {
        let mut t = Tb::new();
        t.sample(|_, o| fire(&mut o[0].b, b(0x13, B_PROBE_BLOCK, 0x40)));
        t.sample(|i, _| fire(&mut i[link].b, b(src, op, addr)));
        assert_eq!(t.rules(), vec![NetRule::ProbeRoute], "link {link} source {src} op {op} addr {addr:#x}");
    }
}

/// A request nobody serves is answered denied by the crossbar itself, with the opcode its kind needs and its size; forwarding it is a violation.
#[test]
fn unmapped_requests_are_answered_denied_and_never_forwarded() {
    let unm = 0x9000u64;
    let resp = |op: u8, size: u8, source: u32, denied: bool| Beat { opcode: op, size, source, denied, data: vec![0; 16], ..Default::default() };
    for (req_op, want_op) in [(A_GET, D_ACCESS_ACK_DATA), (A_ARITH, D_ACCESS_ACK_DATA), (A_LOGIC, D_ACCESS_ACK_DATA), (A_INTENT, D_HINT_ACK), (A_PUT_FULL, D_ACCESS_ACK), (A_PUT_PARTIAL, D_ACCESS_ACK)] {
        let mut t = Tb::new();
        t.sample(|i, _| fire(&mut i[1].a, req(req_op, 0, 3, 6, unm)));
        t.sample(|i, _| fire(&mut i[1].d, resp(want_op, 3, 6, true)));
        assert!(t.m.violations.is_empty(), "op {req_op}: {:?}", t.rules());
        assert_eq!(t.m.stats.decode, 1);
        assert_eq!(t.m.stats.matched[3], 0, "a decode error is not a forwarded response");
        // wrong opcode / size / not denied / wrong master / wrong source: N-7 (the pending request is consumed by the response of its master and source)
        let other = if want_op == D_ACCESS_ACK { D_ACCESS_ACK_DATA } else { D_ACCESS_ACK };
        for (o, size, denied) in [(other, 3u8, true), (want_op, 2, true), (want_op, 3, false)] {
            let mut t = Tb::new();
            t.sample(|i, _| fire(&mut i[1].a, req(req_op, 0, 3, 6, unm)));
            t.sample(|i, _| fire(&mut i[1].d, resp(o, size, 6, denied)));
            assert_eq!(t.rules(), vec![NetRule::DecodeError], "req {req_op} resp op {o} size {size} denied {denied}");
            assert_eq!(t.m.stats.decode, 0);
        }
    }
    // a response from the wrong master's link is not the decode response: it matches nothing (N-4)
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 6, unm)));
    t.sample(|i, _| fire(&mut i[0].d, resp(D_ACCESS_ACK_DATA, 3, 6, true)));
    assert_eq!(t.rules(), vec![NetRule::ResponseRoute]);
    // forwarded to an outer link: N-7, and nothing else is reported
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 6, unm)));
    t.sample(|_, o| fire(&mut o[0].a, req(A_GET, 0, 3, 0x16, unm)));
    assert_eq!(t.rules(), vec![NetRule::DecodeError]);
    // a TL-C Acquire to an unmapped address is not a decode error: it is forwarded like any request (the hubs are the slaves)
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_ACQUIRE_BLOCK, GROW_NTOT, 6, 6, unm)));
    t.sample(|_, o| fire(&mut o[0].a, req(A_ACQUIRE_BLOCK, GROW_NTOT, 6, 0x16, unm)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
    assert_eq!(t.m.stats.matched[0], 1);
    let mut t = Tb::new();
    t.sample(|i, _| fire(&mut i[1].a, req(A_ACQUIRE_PERM, GROW_BTOT, 6, 6, unm)));
    t.sample(|_, o| fire(&mut o[1].a, req(A_ACQUIRE_PERM, GROW_BTOT, 6, 0x16, unm)));
    assert!(t.m.violations.is_empty(), "{:?}", t.rules());
}

/// A reset clears every pending match but keeps the violations found so far and the cycle count.
#[test]
fn a_reset_forgets_the_pending_requests_and_keeps_the_violations() {
    let mut t = Tb::new();
    t.sample(|_, o| fire(&mut o[1].a, req(A_GET, 0, 3, 0x12, 0x1010)));
    assert_eq!(t.rules(), vec![NetRule::ForwardAltered]);
    t.sample(|i, _| fire(&mut i[1].a, req(A_GET, 0, 3, 2, 0x1010)));
    t.m.sample(true, &idle(), &idle());
    t.sample(|_, o| fire(&mut o[1].a, req(A_GET, 0, 3, 0x12, 0x1010)));
    assert_eq!(t.rules(), vec![NetRule::ForwardAltered, NetRule::ForwardAltered], "the request accepted before the reset is forgotten");
    assert_eq!(t.m.violations[0].cycle, 1);
    assert_eq!(t.m.violations[1].cycle, 4, "the cycle count goes on across a reset");
    assert!(t.m.fired(NetRule::ForwardAltered));
    assert!(!t.m.fired(NetRule::SinkRemap));
    assert_eq!(t.m.cfg().n_in, 2);
}
