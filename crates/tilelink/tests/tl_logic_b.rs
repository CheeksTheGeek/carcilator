// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the TileLink crossbar (`tilelink::xbar`) driven beat by beat with full valid / ready rates: the source and sink remapping (TL 5.4), the
//! routing of every channel, the decode-error answer of an unmapped request (rule N-7), the FIFO depth, the statistics counters, the defects the crossbar can be told
//! to have, the idle predicate and the reset.

use tilelink::xbar::*;
use tilelink::*;

fn cfg(n_in: usize, n_out: usize) -> XbarCfg {
    let mut inner = TlCfg::new(Level::C, 4);
    inner.source_bits = 4;
    inner.sink_bits = 4;
    // outer link j: addresses [j * 0x1000, (j + 1) * 0x1000)
    let map = (0..n_out).map(|j| AddrRange { lo: j as u64 * 0x1000, hi: (j as u64 + 1) * 0x1000, out: j }).collect();
    let mut c = XbarCfg::new(inner, n_in, n_out, map);
    c.valid_pct = 100;
    c.ready_pct = 100;
    c
}

fn a_get(addr: u64, size: u8, source: u32) -> Beat {
    Beat { opcode: A_GET, size, source, address: addr, mask: 0xf, data: vec![0; 4], ..Default::default() }
}

struct Bench {
    x: Xbar,
    ms: Vec<MOut>,
    ss: Vec<SOut>,
    /// accepted by the outer links: (link, beat) per channel
    oa: Vec<(usize, Beat)>,
    oc: Vec<(usize, Beat)>,
    oe: Vec<(usize, Beat)>,
    /// accepted by the inner links: (link, beat)
    id: Vec<(usize, Beat)>,
    ib: Vec<(usize, Beat)>,
    a_acc: Vec<usize>,
}

impl Bench {
    fn new(c: XbarCfg) -> Bench {
        let (ni, no) = (c.n_in, c.n_out);
        let mut b = Bench { x: Xbar::new(c), ms: vec![MOut { d_ready: true, b_ready: true, ..Default::default() }; ni], ss: vec![SOut { a_ready: true, c_ready: true, e_ready: true, ..Default::default() }; no], oa: Vec::new(), oc: Vec::new(), oe: Vec::new(), id: Vec::new(), ib: Vec::new(), a_acc: Vec::new() };
        b.x.clock(true, &b.ms, &b.ss);
        b.step();
        b
    }

    fn step(&mut self) {
        for j in 0..self.x.cfg.n_out {
            if self.x.outs[j].a.valid && self.ss[j].a_ready {
                self.oa.push((j, self.x.outs[j].a.beat.clone()));
            }
            if self.x.outs[j].c.valid && self.ss[j].c_ready {
                self.oc.push((j, self.x.outs[j].c.beat.clone()));
            }
            if self.x.outs[j].e.valid && self.ss[j].e_ready {
                self.oe.push((j, self.x.outs[j].e.beat.clone()));
            }
        }
        for i in 0..self.x.cfg.n_in {
            if self.x.ins[i].d.valid && self.ms[i].d_ready {
                self.id.push((i, self.x.ins[i].d.beat.clone()));
            }
            if self.x.ins[i].b.valid && self.ms[i].b_ready {
                self.ib.push((i, self.x.ins[i].b.beat.clone()));
            }
            if self.ms[i].a.valid && self.x.ins[i].a_ready {
                self.a_acc.push(i);
            }
        }
        // outer D / B beats offered by the slaves are taken when the crossbar shows ready: the bench clears them after the clock
        let (d_ready, b_ready): (Vec<bool>, Vec<bool>) = (self.x.outs.iter().map(|o| o.d_ready).collect(), self.x.outs.iter().map(|o| o.b_ready).collect());
        self.x.clock(false, &self.ms, &self.ss);
        for j in 0..self.x.cfg.n_out {
            if self.ss[j].d.valid && d_ready[j] {
                self.ss[j].d = Out::default();
            }
            if self.ss[j].b.valid && b_ready[j] {
                self.ss[j].b = Out::default();
            }
        }
        for i in 0..self.x.cfg.n_in {
            // a beat the crossbar took is withdrawn
            let (a, c, e) = (self.ms[i].a.valid, self.ms[i].c.valid, self.ms[i].e.valid);
            let _ = (a, c, e);
        }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    /// Offer `beat` on channel A of inner link `i` until it is accepted.
    fn send_a(&mut self, i: usize, beat: Beat) {
        self.ms[i].a = Out { valid: true, beat };
        for _ in 0..50 {
            let ready = self.x.ins[i].a_ready;
            self.step();
            if ready {
                self.ms[i].a = Out::default();
                return;
            }
        }
        panic!("A beat never accepted");
    }

    fn send_c(&mut self, i: usize, beat: Beat) {
        self.ms[i].c = Out { valid: true, beat };
        for _ in 0..50 {
            let ready = self.x.ins[i].c_ready;
            self.step();
            if ready {
                self.ms[i].c = Out::default();
                return;
            }
        }
        panic!("C beat never accepted");
    }

    fn send_e(&mut self, i: usize, beat: Beat) {
        self.ms[i].e = Out { valid: true, beat };
        for _ in 0..50 {
            let ready = self.x.ins[i].e_ready;
            self.step();
            if ready {
                self.ms[i].e = Out::default();
                return;
            }
        }
        panic!("E beat never accepted");
    }
}

#[test]
fn prefix_widths_follow_the_port_counts() {
    for (n, bits) in [(1usize, 0u32), (2, 1), (3, 2), (4, 2), (5, 3), (7, 3), (8, 3), (9, 4), (16, 4), (17, 5)] {
        let c = cfg(n, n);
        assert_eq!((c.src_prefix_bits(), c.sink_prefix_bits()), (bits, bits), "n {n}");
    }
}

#[test]
fn default_configuration() {
    let c = XbarCfg::new(TlCfg::new(Level::C, 4), 2, 2, Vec::new());
    assert_eq!((c.seed, c.valid_pct, c.ready_pct, c.depth, c.decode_error, c.fault.is_none()), (7, 85, 85, 10, true, true));
}

#[test]
fn outer_link_parameters() {
    let c = cfg(3, 2);
    let o = c.outer();
    assert_eq!((o.source_bits, o.sink_bits, o.agent_shift), (4 + 2, 4 - 1, 4), "an agent-less inner link: the agent is the master prefix of the source");
    // an inner link that already carries several agents keeps its own shift; one at 31 is below the 32 that means "one agent"
    for sh in [2u32, 8, 31] {
        let mut c = cfg(3, 2);
        c.inner.agent_shift = sh;
        assert_eq!(c.outer().agent_shift, sh);
    }
    let mut c = cfg(3, 2);
    c.inner.agent_shift = 32;
    assert_eq!(c.outer().agent_shift, 4);
    c.inner.agent_shift = 40;
    assert_eq!(c.outer().agent_shift, 4);
    // the sink width cannot go below zero
    let mut c = cfg(2, 8);
    c.inner.sink_bits = 2;
    assert_eq!(c.outer().sink_bits, 0);
    let mut c = cfg(2, 4);
    c.inner.sink_bits = 2;
    assert_eq!(c.outer().sink_bits, 0);
    c.inner.sink_bits = 3;
    assert_eq!(c.outer().sink_bits, 1);
}

#[test]
fn source_and_sink_mapping_round_trips_exactly() {
    let c = cfg(3, 2);
    for m in 0..3usize {
        for s in 0..16u32 {
            let o = c.remap_source(m, s);
            assert_eq!(o, ((m as u32) << 4) | s);
            assert_eq!(c.unmap_source(o), (m, s));
        }
    }
    // the sink: outer width is 3 here
    assert_eq!(c.outer().sink_bits, 3);
    for sl in 0..2usize {
        for k in 0..8u32 {
            let i = c.remap_sink(sl, k);
            assert_eq!(i, ((sl as u32) << 3) | k);
            assert_eq!(c.unmap_sink(i), (sl, k));
        }
    }
    // other widths
    let mut c = cfg(4, 4);
    c.inner.source_bits = 3;
    c.inner.sink_bits = 5;
    assert_eq!(c.remap_source(3, 5), 0b11_101);
    assert_eq!(c.unmap_source(0b10_011), (2, 3));
    assert_eq!(c.outer().sink_bits, 3);
    assert_eq!(c.remap_sink(2, 5), 0b10_101);
    assert_eq!(c.unmap_sink(0b11_010), (3, 2));
    // route: the first window that covers the address, the bounds are [lo, hi)
    let c = cfg(2, 3);
    assert_eq!((c.route(0), c.route(0xfff), c.route(0x1000), c.route(0x2fff), c.route(0x3000)), (Some(0), Some(0), Some(1), Some(2), None));
}

#[test]
fn requests_are_routed_by_address_and_the_source_gets_the_master_prefix() {
    let mut b = Bench::new(cfg(3, 2));
    b.send_a(0, a_get(0x0100, 2, 5));
    b.send_a(1, a_get(0x1100, 2, 6));
    b.send_a(2, a_get(0x1ffc, 2, 7));
    b.send_a(2, a_get(0x0ffc, 2, 8));
    b.run(10);
    assert_eq!(b.oa.iter().map(|(j, x)| (*j, x.address, x.source)).collect::<Vec<_>>(), vec![(0, 0x0100, 5), (1, 0x1100, (1 << 4) | 6), (1, 0x1ffc, (2 << 4) | 7), (0, 0x0ffc, (2 << 4) | 8)]);
    assert!(b.oa.iter().all(|(_, x)| x.opcode == A_GET && x.size == 2 && x.mask == 0xf));
    assert_eq!(b.x.stats.routed[0], 4);
    assert_eq!((b.x.stats.unmapped, b.x.stats.decode_errors), (0, 0));
    assert!(b.x.idle());
}

#[test]
fn responses_return_to_the_master_named_by_the_source_prefix_with_the_slave_in_the_sink() {
    let mut b = Bench::new(cfg(3, 2));
    // a Grant (TL-C) from slave 1 for master 2 source 7 with sink 5; an AccessAckData from slave 0 for master 1 source 3; a probe (B) from slave 1 for master 0
    b.ss[1].d = Out { valid: true, beat: Beat { opcode: D_GRANT, size: 6, source: (2 << 4) | 7, sink: 5, address: 0, ..Default::default() } };
    b.run(1);
    b.ss[0].d = Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK_DATA, size: 2, source: (1 << 4) | 3, data: vec![9; 4], ..Default::default() } };
    b.run(1);
    b.ss[1].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: (1 << 4) | 3, address: 0x1040, mask: 0xf, ..Default::default() } };
    b.run(12);
    let mut d: Vec<(usize, u8, u32, u32)> = b.id.iter().map(|(i, x)| (*i, x.opcode, x.source, x.sink)).collect();
    d.sort();
    assert_eq!(d, vec![(1, D_ACCESS_ACK_DATA, 3, 0), (2, D_GRANT, 7, (1 << 3) | 5)]);
    assert_eq!(b.ib.iter().map(|(i, x)| (*i, x.source, x.address)).collect::<Vec<_>>(), vec![(1, 3, 0x1040)]);
    assert_eq!((b.x.stats.routed[3], b.x.stats.routed[1]), (2, 1));
}

#[test]
fn channel_c_and_e_routing() {
    let mut b = Bench::new(cfg(2, 2));
    // C (a Release) by address, and to link 0 when the address is not mapped
    let rel = |addr: u64, source: u32| Beat { opcode: C_RELEASE, param: PRUNE_TTON, size: 6, source, address: addr, data: vec![0; 4], ..Default::default() };
    b.send_c(1, Beat { opcode: C_PROBE_ACK, param: REPORT_TTOT, size: 6, source: 3, address: 0x1040, ..Default::default() });
    b.send_c(0, Beat { opcode: C_PROBE_ACK, param: REPORT_TTOT, size: 6, source: 4, address: 0x9040, ..Default::default() });
    let _ = rel(0, 0);
    b.run(10);
    assert_eq!(b.oc.iter().map(|(j, x)| (*j, x.address, x.source)).collect::<Vec<_>>(), vec![(1, 0x1040, (1 << 4) | 3), (0, 0x9040, 4)]);
    assert_eq!(b.x.stats.routed[2], 2);
    // E (a GrantAck): by the slave number in the inner sink, the outer sink loses it; the source is not used
    let mut b = Bench::new(cfg(2, 2));
    let w = b.x.cfg.outer().sink_bits;
    b.send_e(0, Beat { opcode: 0, sink: (1 << w) | 5, ..Default::default() });
    b.send_e(1, Beat { opcode: 0, sink: (0 << w) | 6, ..Default::default() });
    b.run(10);
    assert_eq!(b.oe.iter().map(|(j, x)| (*j, x.sink)).collect::<Vec<_>>(), vec![(1, 5), (0, 6)]);
    assert_eq!(b.x.stats.routed[4], 2);
}

#[test]
fn unmapped_requests_are_answered_by_the_crossbar_with_a_denied_response() {
    let mut b = Bench::new(cfg(2, 2));
    // a Get of 8 bytes (2 beats on a 4-byte bus), a Put, an Intent, an atomic: AccessAckData denied+corrupt per beat / AccessAck denied / HintAck denied
    b.send_a(1, a_get(0x8000, 3, 9));
    b.send_a(1, Beat { opcode: A_PUT_FULL, size: 2, source: 10, address: 0x9000, mask: 0xf, data: vec![1; 4], ..Default::default() });
    b.send_a(1, Beat { opcode: A_INTENT, size: 2, source: 11, address: 0xa000, mask: 0xf, ..Default::default() });
    b.send_a(1, Beat { opcode: A_ARITH, param: ARITH_ADD, size: 2, source: 12, address: 0xb000, mask: 0xf, data: vec![1; 4], ..Default::default() });
    b.run(20);
    assert!(b.oa.is_empty(), "nothing is forwarded");
    assert!(b.id.iter().all(|(i, _)| *i == 1));
    assert_eq!(b.id.iter().map(|(_, x)| (x.opcode, x.source, x.size, x.denied, x.corrupt)).collect::<Vec<_>>(), vec![(D_ACCESS_ACK_DATA, 9, 3, true, true), (D_ACCESS_ACK_DATA, 9, 3, true, true), (D_ACCESS_ACK, 10, 2, true, false), (D_HINT_ACK, 11, 2, true, false), (D_ACCESS_ACK_DATA, 12, 2, true, true)]);
    assert!(b.id.iter().all(|(_, x)| x.data == vec![0; 4]));
    assert_eq!((b.x.stats.decode_errors, b.x.stats.unmapped), (4, 0));
    assert!(b.x.idle());
    // a multi-beat Put to an unmapped address: one response after the last beat (2 beats: the answer only when the whole request is in)
    let mut b = Bench::new(cfg(2, 2));
    let put = |k: u8| Beat { opcode: A_PUT_FULL, size: 3, source: 2, address: 0x8000, mask: 0xf, data: vec![k; 4], ..Default::default() };
    b.send_a(0, put(1));
    b.run(6);
    assert!(b.id.is_empty(), "no answer before the last beat");
    b.send_a(0, put(2));
    b.run(10);
    assert_eq!(b.id.len(), 1);
    assert_eq!((b.id[0].1.opcode, b.id[0].1.denied), (D_ACCESS_ACK, true));
    assert_eq!(b.x.stats.decode_errors, 1, "counted once per request");
    // a TL-C Acquire to an unmapped address goes to link 0, counted as unmapped
    let mut b = Bench::new(cfg(2, 2));
    b.send_a(0, Beat { opcode: A_ACQUIRE_BLOCK, param: GROW_NTOB, size: 6, source: 1, address: 0x7000, mask: 0xf, ..Default::default() });
    b.run(10);
    assert_eq!(b.oa.iter().map(|(j, x)| (*j, x.opcode)).collect::<Vec<_>>(), vec![(0, A_ACQUIRE_BLOCK)]);
    assert_eq!((b.x.stats.unmapped, b.x.stats.decode_errors), (1, 0));
    // without decode_error every unmapped request goes to link 0
    let mut c = cfg(2, 2);
    c.decode_error = false;
    let mut b = Bench::new(c);
    b.send_a(0, a_get(0x8000, 2, 1));
    b.send_a(1, a_get(0x9000, 2, 2));
    b.run(10);
    assert_eq!(b.oa.iter().map(|(j, _)| *j).collect::<Vec<_>>(), vec![0, 0]);
    assert_eq!((b.x.stats.unmapped, b.x.stats.decode_errors), (2, 0));
    // the multi-beat unmapped request of a master does not stop another master's mapped request
    let mut b = Bench::new(cfg(2, 2));
    b.send_a(0, a_get(0x0100, 2, 3));
    b.send_a(1, a_get(0x8000, 2, 3));
    b.run(10);
    assert_eq!(b.oa.len(), 1);
    assert_eq!(b.id.len(), 1);
}

#[test]
fn fifo_depth_and_registered_ready() {
    for depth in [1usize, 3, 10] {
        let mut c = cfg(2, 2);
        c.depth = depth;
        let mut b = Bench::new(c);
        // the outer link takes nothing: the inner FIFO fills, A_READY drops when it holds `depth` beats
        b.ss[0].a_ready = false;
        let mut accepted = 0;
        for k in 0..30u64 {
            b.ms[0].a = Out { valid: true, beat: a_get(0x100 + 4 * k, 2, (k % 16) as u32) };
            let ready = b.x.ins[0].a_ready;
            b.step();
            if ready {
                accepted += 1;
            }
        }
        // the beat at the output register is still the head of the FIFO: `depth` beats in all
        assert_eq!(accepted, depth, "depth {depth}");
        assert!(!b.x.ins[0].a_ready);
        // the same for C and E
        let mut c = cfg(2, 2);
        c.depth = depth;
        let mut b = Bench::new(c);
        b.ss[0].c_ready = false;
        b.ss[0].e_ready = false;
        let (mut ac, mut ae) = (0, 0);
        for k in 0..30u64 {
            b.ms[0].c = Out { valid: true, beat: Beat { opcode: C_PROBE_ACK, param: REPORT_TTOT, size: 6, source: 1, address: 0x40 * k, ..Default::default() } };
            b.ms[0].e = Out { valid: true, beat: Beat { opcode: 0, sink: 1, ..Default::default() } };
            let (rc, re) = (b.x.ins[0].c_ready, b.x.ins[0].e_ready);
            b.step();
            ac += usize::from(rc);
            ae += usize::from(re);
        }
        assert_eq!((ac, ae), (depth, depth), "depth {depth}");
        // outer D and B readies
        let mut c = cfg(2, 2);
        c.depth = depth;
        let mut b = Bench::new(c);
        b.ms[0].d_ready = false;
        let mut taken = 0;
        for k in 0..30u32 {
            let ready = b.x.outs[0].d_ready;
            b.ss[0].d = Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK, size: 2, source: k % 16, ..Default::default() } };
            b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: 0, address: 0x40, mask: 0xf, ..Default::default() } };
            let rb = b.x.outs[0].b_ready;
            let (d, bb) = (b.ss[0].d.valid && ready, b.ss[0].b.valid && rb);
            b.x.clock(false, &b.ms, &b.ss);
            taken += usize::from(d);
            let _ = bb;
        }
        assert_eq!(taken, depth, "depth {depth}: D");
        assert!(!b.x.outs[0].d_ready);
        // outer B ready: the same limit
        let mut c = cfg(2, 2);
        c.depth = depth;
        let mut b = Bench::new(c);
        b.ms[0].b_ready = false;
        let mut taken_b = 0;
        for _ in 0..30 {
            let rb = b.x.outs[0].b_ready;
            b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: 0, address: 0x40, mask: 0xf, ..Default::default() } };
            let t = b.ss[0].b.valid && rb;
            b.x.clock(false, &b.ms, &b.ss);
            taken_b += usize::from(t);
        }
        assert_eq!(taken_b, depth, "depth {depth}: B");
        assert!(!b.x.outs[0].b_ready);
    }
}

#[test]
fn every_defect_is_hit_only_after_it_is_armed_and_the_reset_keeps_it_armed() {
    for fault in [XbarFault::Misroute, XbarFault::SourceNoPrefix, XbarFault::AddrAltered, XbarFault::RespWrongMaster, XbarFault::SinkNoPrefix, XbarFault::ProbeWrongMaster, XbarFault::DecodeRouted, XbarFault::DecodeNotDenied] {
        let mk = || {
            let mut c = cfg(2, 2);
            c.fault = Some(fault);
            Bench::new(c)
        };
        let traffic = |b: &mut Bench| {
            b.send_a(1, a_get(0x1100, 2, 5));
            b.send_a(1, a_get(0x8100, 2, 6));
            b.ss[1].d = Out { valid: true, beat: Beat { opcode: D_GRANT, size: 6, source: (1 << 4) | 3, sink: 2, ..Default::default() } };
            b.run(2);
            b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: (1 << 4) | 2, address: 0x40, mask: 0xf, ..Default::default() } };
            b.run(12);
        };
        // not armed: nothing happens
        let mut b = mk();
        traffic(&mut b);
        assert!(!b.x.fault_done, "{fault:?} hit while not armed");
        assert_eq!(b.oa.iter().map(|(j, _)| *j).collect::<Vec<_>>(), vec![1], "unarmed routing is correct");
        // armed: the fault is hit
        let mut b = mk();
        b.x.arm_fault();
        traffic(&mut b);
        assert!(b.x.fault_done, "{fault:?} never hit");
        // a reset keeps the arming (the fault is an attribute of the test, not of the state)
        let mut b = mk();
        b.x.arm_fault();
        b.x.clock(true, &b.ms, &b.ss);
        assert!(!b.x.fault_done);
        traffic(&mut b);
        assert!(b.x.fault_done, "{fault:?}: the reset dropped the arming");
    }
    // no fault configured: never hit, armed or not
    let mut b = Bench::new(cfg(2, 2));
    b.x.arm_fault();
    b.send_a(1, a_get(0x1100, 2, 5));
    b.run(6);
    assert!(!b.x.fault_done);
}

#[test]
fn the_defects_change_what_they_say_they_change() {
    // Misroute: the next slave; SourceNoPrefix: the source as given; AddrAltered: bit `size` of the address flipped
    let run = |fault| {
        let mut c = cfg(2, 2);
        c.fault = Some(fault);
        let mut b = Bench::new(c);
        b.x.arm_fault();
        b.send_a(1, a_get(0x0100, 2, 5));
        b.run(8);
        b.oa.clone()
    };
    let o = run(XbarFault::Misroute);
    assert_eq!(o.iter().map(|(j, x)| (*j, x.source)).collect::<Vec<_>>(), vec![(1, (1 << 4) | 5)]);
    let o = run(XbarFault::SourceNoPrefix);
    assert_eq!(o.iter().map(|(j, x)| (*j, x.source)).collect::<Vec<_>>(), vec![(0, 5)]);
    let o = run(XbarFault::AddrAltered);
    assert_eq!(o.iter().map(|(j, x)| (*j, x.address)).collect::<Vec<_>>(), vec![(0, 0x0100 ^ (1 << 2))]);
    // DecodeNotDenied: the crossbar's answer is not marked denied
    let mut c = cfg(2, 2);
    c.fault = Some(XbarFault::DecodeNotDenied);
    let mut b = Bench::new(c);
    b.x.arm_fault();
    b.send_a(0, a_get(0x8000, 2, 1));
    b.run(8);
    assert_eq!(b.id.iter().map(|(_, x)| (x.denied, x.corrupt)).collect::<Vec<_>>(), vec![(false, false)]);
    // DecodeRouted: an unmapped request goes to link 0 (and counts as unmapped)
    let mut c = cfg(2, 2);
    c.fault = Some(XbarFault::DecodeRouted);
    let mut b = Bench::new(c);
    b.x.arm_fault();
    b.send_a(0, a_get(0x8000, 2, 1));
    b.run(8);
    assert_eq!((b.oa.len(), b.x.stats.unmapped, b.x.stats.decode_errors), (1, 1, 0));
    // RespWrongMaster / ProbeWrongMaster: the next master; SinkNoPrefix: the sink as given
    let mut c = cfg(2, 2);
    c.fault = Some(XbarFault::RespWrongMaster);
    let mut b = Bench::new(c);
    b.x.arm_fault();
    b.ss[0].d = Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK, size: 2, source: (1 << 4) | 2, ..Default::default() } };
    b.run(8);
    assert_eq!(b.id.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0]);
    let mut c = cfg(2, 2);
    c.fault = Some(XbarFault::ProbeWrongMaster);
    let mut b = Bench::new(c);
    b.x.arm_fault();
    b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: (1 << 4) | 2, address: 0x40, mask: 0xf, ..Default::default() } };
    b.run(8);
    assert_eq!(b.ib.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0]);
    let mut c = cfg(2, 2);
    c.fault = Some(XbarFault::SinkNoPrefix);
    let mut b = Bench::new(c);
    b.x.arm_fault();
    b.ss[1].d = Out { valid: true, beat: Beat { opcode: D_GRANT, size: 6, source: 2, sink: 5, ..Default::default() } };
    b.run(8);
    assert_eq!(b.id.iter().map(|(_, x)| x.sink).collect::<Vec<_>>(), vec![5]);
}

#[test]
fn idle_sees_every_queue_even_when_nothing_is_registered_yet() {
    // valid_pct 0: accepted beats stay in their queue and never reach an output register
    for part in 0..5 {
        let mut c = cfg(2, 2);
        c.valid_pct = 0;
        let mut b = Bench::new(c);
        assert!(b.x.idle());
        match part {
            0 => b.send_a(0, a_get(0x100, 2, 1)),
            1 => b.send_c(0, Beat { opcode: C_PROBE_ACK, param: REPORT_TTOT, size: 6, source: 1, address: 0x40, ..Default::default() }),
            2 => b.send_e(0, Beat { opcode: 0, sink: 1, ..Default::default() }),
            3 => {
                b.ss[0].d = Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK, size: 2, source: 1, ..Default::default() } };
                b.run(3);
            }
            _ => {
                b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: 1, address: 0x40, mask: 0xf, ..Default::default() } };
                b.run(3);
            }
        }
        assert!(!b.x.idle(), "part {part}");
        assert!(b.x.ins.iter().all(|s| !s.d.valid && !s.b.valid) && b.x.outs.iter().all(|m| !m.a.valid && !m.c.valid && !m.e.valid), "part {part}: nothing registered");
    }
}

#[test]
fn idle_and_reset() {
    let mut b = Bench::new(cfg(2, 2));
    assert!(b.x.idle());
    for part in 0..6 {
        let mut b = Bench::new(cfg(2, 2));
        match part {
            0 => {
                b.ss[0].a_ready = false;
                b.send_a(0, a_get(0x100, 2, 1));
            }
            1 => {
                b.ss[0].c_ready = false;
                b.send_c(0, Beat { opcode: C_PROBE_ACK, param: REPORT_TTOT, size: 6, source: 1, address: 0x40, ..Default::default() });
            }
            2 => {
                b.ss[0].e_ready = false;
                b.send_e(0, Beat { opcode: 0, sink: 1, ..Default::default() });
            }
            3 => {
                b.ms[0].d_ready = false;
                b.ss[0].d = Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK, size: 2, source: 1, ..Default::default() } };
                b.run(4);
            }
            4 => {
                b.ms[0].b_ready = false;
                b.ss[0].b = Out { valid: true, beat: Beat { opcode: B_PROBE_BLOCK, size: 6, source: 1, address: 0x40, mask: 0xf, ..Default::default() } };
                b.run(4);
            }
            _ => {
                b.ms[0].d_ready = false;
                b.send_a(0, a_get(0x8000, 2, 1));
                b.run(4);
            }
        }
        assert!(!b.x.idle(), "part {part}");
        b.x.clock(true, &b.ms, &b.ss);
        assert!(b.x.idle(), "part {part}: reset");
        assert!(b.x.ins.iter().all(|s| !s.d.valid && !s.b.valid) && b.x.outs.iter().all(|m| !m.a.valid && !m.c.valid && !m.e.valid), "part {part}");
    }
    let _ = &mut b;
}
