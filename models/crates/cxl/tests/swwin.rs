// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Type 1 windows of a switch (PCIe 6.0 7.5.1.3.6 to 7.5.1.3.11, 2.2.4.1), the Command register gates (7.5.1.1.3) and the Upstream routing of requests and completions
//! without an ACS action: CXL-SW5 .. SW12. Each window family has the edges of its decode as at-limit pairs (base - 1, base, limit, limit + 1), fault runs that must each be
//! caught by exactly their own rule, and picosecond-exact violation times.

mod common;

use common::swbench::*;
use cxl::Rule;
use cxl::swcfg::*;

type Sc = fn(&mut Bench);
type Case = (&'static str, Sc, Sc, &'static str);

fn expect(b: &mut Bench, addr: u64, want: MemRoute) {
    let got = b.mem(addr);
    if b.strict {
        assert_eq!(got, want, "memory request for {addr:#x}");
    }
}

fn expect_io(b: &mut Bench, addr: u32, want: IoRoute) {
    let got = b.io_req(addr);
    if b.strict {
        assert_eq!(got, want, "I/O request for {addr:#x}");
    }
}

/// Non-prefetchable window edges: Address[31:20] granularity (base is 1 MB aligned, limit is the last byte of its megabyte).
fn sc_np(b: &mut Bench) {
    for (a, w) in [
        (0x9FFF_FFFF, MemRoute::Ur),
        (0xA000_0000, MemRoute::Down(0)),
        (0xA000_0004, MemRoute::Down(0)),
        (0xA00F_FFFF, MemRoute::Down(0)),
        (0xA010_0000, MemRoute::Down(1)),
        (0xA01F_FFFF, MemRoute::Down(1)),
        (0xA020_0000, MemRoute::Ur),
    ] {
        expect(b, a, w);
    }
}

/// Prefetchable 64-bit window edges: the upper 32 bits registers extend base and limit.
fn sc_pf(b: &mut Bench) {
    for (a, w) in [
        (0x3F_FFFF_FFFF, MemRoute::Ur),
        (0x40_0000_0000, MemRoute::Down(0)),
        (0x40_000F_FFFF, MemRoute::Down(0)),
        (0x40_0010_0000, MemRoute::Down(1)),
        (0x40_001F_FFFF, MemRoute::Down(1)),
        (0x40_0020_0000, MemRoute::Ur),
        // the same low 32 bits, other upper bits: no aliasing (2.2.4.1)
        (0x41_0000_0000, MemRoute::Ur),
        (0x0000_0000, MemRoute::Ur),
    ] {
        expect(b, a, w);
    }
}

/// Prefetchable windows below 4 GB (upper registers 0) and a request above 4 GB with the same low 32 bits.
fn sc_pf_low(b: &mut Bench) {
    b.pf(None, 0x8000_0000, 0x40_001F_FFFF);
    b.pf(Some(0), 0x8000_0000, 0x800F_FFFF);
    b.pf(Some(1), 0x8010_0000, 0x801F_FFFF);
    for (a, w) in [(0x7FFF_FFFF, MemRoute::Ur), (0x8000_0000, MemRoute::Down(0)), (0x800F_FFFF, MemRoute::Down(0)), (0x8010_0000, MemRoute::Down(1)), (0x1_8000_0000, MemRoute::Ur), (0x1_8010_0000, MemRoute::Ur)] {
        expect(b, a, w);
    }
}

/// I/O windows (Address[15:12] from the registers, 4 KB granularity), then 32-bit I/O addressing with the upper 16 bits registers.
fn sc_io(b: &mut Bench) {
    for (a, w) in [(0x0FFF, IoRoute::Ur), (0x1000, IoRoute::Down(0)), (0x1FFF, IoRoute::Down(0)), (0x2000, IoRoute::Down(1)), (0x2FFF, IoRoute::Down(1)), (0x3000, IoRoute::Ur)] {
        expect_io(b, a, w);
    }
    // 32-bit I/O addressing: the window of port 1 moves above 64 KB
    b.io(None, 0x1000, 0x2_FFFF);
    b.io(Some(1), 0x1_2000, 0x1_2FFF);
    for (a, w) in [(0x1_1FFF, IoRoute::Ur), (0x1_2000, IoRoute::Down(1)), (0x1_2FFF, IoRoute::Down(1)), (0x1_3000, IoRoute::Ur), (0x2000, IoRoute::Ur)] {
        expect_io(b, a, w);
    }
}

/// A 16-bit I/O bridge (port 1: the upper 16 bits registers are read-only 0, Address[31:16] must be 0000h): a request above 64 KB with the low bits in the window is not claimed.
fn sc_io16(b: &mut Bench) {
    b.sw.dsp[1].io32 = false;
    b.chk.port_mut(Some(1)).io32 = false;
    b.io(None, 0x1000, 0x1_FFFF);
    b.io(Some(1), 0x2000, 0x2FFF);
    for (a, w) in [(0x2000, IoRoute::Down(1)), (0x2FFF, IoRoute::Down(1)), (0x1_2000, IoRoute::Ur), (0x1_2FFF, IoRoute::Ur), (0x3000, IoRoute::Ur)] {
        expect_io(b, a, w);
    }
}

/// The window registers read as 7.5.1.3 defines: capability nibbles, 1 MB / 4 KB granularity, upper registers.
fn sc_regs(b: &mut Bench) {
    assert_eq!(b.rd(Some(0), 0x24) & 0x000F_000F, 0x0001_0001, "Prefetchable Base / Limit read the 64-bit capability nibble");
    assert_eq!(b.rd(Some(0), 0x1C) & 0x0F0F, 0x0101, "I/O Base / Limit read the 32-bit I/O nibble");
    assert_eq!(b.rd(Some(1), 0x28), 0x40);
    b.wr(Some(1), 0x20, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(1), 0x20), 0xFFF0_FFF0, "the bottom four bits of Memory Base / Limit are read-only zero");
    b.wr(Some(1), 0x1C, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(1), 0x1C) & 0xFFFF, 0xF1F1, "Address[15:12] writable, low nibble reads 1h");
}

/// A bridge without prefetchable and I/O registers (7.5.1.3.6, 7.5.1.3.9): they read 0 and ignore writes; a 16-bit-I/O bridge's upper registers read 0.
fn sc_regs16(b: &mut Bench) {
    b.sw.dsp[0].io32 = false;
    b.chk.port_mut(Some(0)).io32 = false;
    b.wr(Some(0), 0x30, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(0), 0x30), 0, "I/O upper 16 bits registers are read-only 0 under 16-bit I/O addressing");
    // the I/O Base / Limit of a 16-bit bridge: Address[15:12] writable, the low nibble reads 0
    b.wr(Some(0), 0x1C, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(0), 0x1C) & 0xFFFF, 0xF0F0);
    b.sw.dsp[1].pf_impl = false;
    b.sw.dsp[1].io_impl = false;
    b.chk.port_mut(Some(1)).pf_impl = false;
    b.chk.port_mut(Some(1)).io_impl = false;
    b.wr(Some(1), 0x24, 0xFFFF_FFFF);
    b.wr(Some(1), 0x28, 0xFFFF_FFFF);
    b.wr(Some(1), 0x1C, 0xFFFF_FFFF);
    assert_eq!((b.rd(Some(1), 0x24), b.rd(Some(1), 0x28), b.rd(Some(1), 0x1C) & 0xFFFF), (0, 0, 0));
}

/// Command register gates: Memory Space Enable of the port and of the Upstream Port, I/O Space Enable.
fn sc_gates(b: &mut Bench) {
    b.wr(Some(0), 0x04, 5); // MSE of port 0 clear
    expect(b, 0xA000_0100, MemRoute::Ur);
    expect(b, 0x40_0000_0100, MemRoute::Ur);
    expect(b, 0xA010_0100, MemRoute::Down(1));
    b.wr(Some(0), 0x04, 6); // IOSE of port 0 clear
    expect_io(b, 0x1100, IoRoute::Ur);
    expect(b, 0xA000_0100, MemRoute::Down(0));
    b.wr(Some(0), 0x04, 7);
    b.wr(None, 0x04, 5); // MSE of the Upstream Port clear: nothing is forwarded
    expect(b, 0xA000_0100, MemRoute::Ur);
    expect(b, 0x40_0010_0100, MemRoute::Ur);
    expect_io(b, 0x1100, IoRoute::Down(0));
    b.wr(None, 0x04, 6);
    expect_io(b, 0x1100, IoRoute::Ur);
    expect(b, 0xA000_0100, MemRoute::Down(0));
}

/// A window whose limit is below its base is empty (7.5.1.3.8, 7.5.1.3.9, 7.5.1.3.6).
fn sc_empty(b: &mut Bench) {
    b.np(Some(1), 0xA010_0000, 0xA00F_FFFF);
    expect(b, 0xA010_0000, MemRoute::Ur);
    expect(b, 0xA01F_FFFF, MemRoute::Ur);
    b.pf(Some(0), 0x40_0010_0000, 0x40_000F_FFFF);
    expect(b, 0x40_0000_0000, MemRoute::Ur);
    expect(b, 0x40_0010_0000, MemRoute::Down(1));
    b.io(Some(1), 0x3000, 0x2FFF);
    expect_io(b, 0x2100, IoRoute::Ur);
    expect_io(b, 0x3100, IoRoute::Ur);
}

/// BAR 0 of the Upstream Port (64 KB): the switch serves it itself.
fn sc_bar(b: &mut Bench) {
    b.wr(None, 0x10, 0xFFFF_FFFF);
    assert_eq!(b.rd(None, 0x10), 0xFFFF_0000, "BAR 0 of the Upstream Port is 64 KB");
    b.wr(None, 0x10, 0xA020_0000);
    for (a, w) in [(0xA01F_FFFF, MemRoute::Down(1)), (0xA020_0000, MemRoute::Usp), (0xA020_FFFF, MemRoute::Usp), (0xA021_0000, MemRoute::Ur)] {
        expect(b, a, w);
    }
}

fn sc_bme(b: &mut Bench) {
    let (p, a) = (0xA010_0040, 0x5000_0000);
    // Bus Master Enable set: a peer request is routed, one for nobody goes Upstream
    assert_eq!(b.up(0, p, 0, RID0, true), UpDid::Peer(1));
    assert_eq!(b.up(0, a, 0, RID0, false), UpDid::Up);
    b.wr(Some(0), 0x04, 3); // Bus Master Enable clear on port 0
    assert_eq!(b.up(0, p, 0, RID0, false), UpDid::Ur(Some(1)), "a Non-Posted request is answered Unsupported Request");
    assert_eq!(b.up(0, a, 0, RID0, true), UpDid::Ur(None), "a Posted one is dropped");
    assert_eq!(b.up_io(0, 0x1100, RID0, false), UpDid::Ur(Some(1)));
    // Completions are not affected
    assert_eq!(b.cpl(0, RID1, false), UpDid::Peer(1));
    assert_eq!(b.cpl(0, 0x0100, false), UpDid::Up);
    // the other port is unaffected
    assert_eq!(b.up(1, 0xA000_0040, 0, RID1, true), UpDid::Peer(0));
}

/// The Upstream target of a TLP honours the Command gates and the bus numbers of the ports: a port with Memory Space Enable clear, I/O Space Enable clear or no bus
/// numbers claims nothing.
fn sc_up_gates(b: &mut Bench) {
    b.wr(Some(1), 0x04, 5); // port 1: Memory Space Enable clear
    assert_eq!(b.up(0, 0xA010_0040, 0, RID0, true), UpDid::Up);
    b.wr(Some(1), 0x04, 6); // I/O Space Enable clear
    assert_eq!(b.up_io(0, 0x2100, RID0, false), UpDid::Up);
    assert_eq!(b.up(0, 0xA010_0040, 0, RID0, true), UpDid::Peer(1));
    b.wr(Some(1), 0x18, 0); // no bus numbers: a Completion for bus 0 is nobody's
    assert_eq!(b.cpl(0, 0x0000, false), UpDid::Up);
}

fn sc_up(b: &mut Bench) {
    assert_eq!(b.up(0, 0xA010_0040, 0, RID0, true), UpDid::Peer(1));
    assert_eq!(b.up(1, 0xA000_0040, 0, RID1, false), UpDid::Peer(0));
    assert_eq!(b.up(0, 0x40_0010_0040, 0, RID0, true), UpDid::Peer(1));
    assert_eq!(b.up_io(1, 0x1100, RID1, false), UpDid::Peer(0));
    assert_eq!(b.up(0, 0x5000_0000, 0, RID0, true), UpDid::Up, "an address no window claims goes Upstream");
    assert_eq!(b.up_io(0, 0x5000, RID0, false), UpDid::Up);
    assert_eq!(b.cpl(0, RID1, false), UpDid::Peer(1), "a Completion for the requester behind port 1 is routed by bus number");
    assert_eq!(b.cpl(0, 0x0000, false), UpDid::Up);
    // BAR 0 of the Upstream Port
    b.wr(None, 0x10, 0xB000_0000);
    assert_eq!(b.up(0, 0xB000_0040, 0, RID0, true), UpDid::Usp);
    assert_eq!(b.up(0, 0xB001_0000, 0, RID0, true), UpDid::Up);
}

/// A switch with the standard programming and `f` applied, running `sc`.
fn run(sc: Sc, fault: fn(&mut Bench), strict: bool) -> Vec<&'static str> {
    let mut b = Bench::standard();
    b.strict = strict;
    fault(&mut b);
    sc(&mut b);
    b.ids()
}

fn clean(_: &mut Bench) {}

#[test]
fn clean_windows_forward_and_reject_exactly() {
    for (n, sc) in [
        ("np", sc_np as Sc),
        ("pf", sc_pf),
        ("pf_low", sc_pf_low),
        ("io", sc_io),
        ("io16", sc_io16),
        ("regs", sc_regs),
        ("regs16", sc_regs16),
        ("gates", sc_gates),
        ("empty", sc_empty),
        ("bar", sc_bar),
        ("bme", sc_bme),
        ("up", sc_up),
        ("up_gates", sc_up_gates),
    ] {
        assert_eq!(run(sc, clean, true), Vec::<&str>::new(), "scenario {n} with no fault must be clean");
    }
}

/// At-limit pairs written out: the last address of a window is forwarded and the next one is not, the first address is forwarded and the one before is not, for the
/// three window kinds, and the Upstream Port's window bounds what a Downstream Port forwards.
#[test]
fn window_edges_are_exact() {
    let mut b = Bench::standard();
    // the window of the Upstream Port ends a megabyte after port 1's: port 1 forwards up to its own limit only
    b.np(None, 0xA000_0000, 0xA02F_FFFF);
    b.np(Some(1), 0xA010_0000, 0xA02F_FFFF);
    expect(&mut b, 0xA02F_FFFF, MemRoute::Down(1));
    expect(&mut b, 0xA030_0000, MemRoute::Ur);
    b.np(None, 0xA000_0000, 0xA01F_FFFF);
    expect(&mut b, 0xA020_0000, MemRoute::Ur);
    expect(&mut b, 0xA01F_FFFF, MemRoute::Down(1));
    // a 4 KB I/O window with Address[11:0] = 000h / FFFh
    b.io(None, 0x0000, 0xFFFF);
    b.io(Some(0), 0x5000, 0x5000);
    expect_io(&mut b, 0x4FFF, IoRoute::Ur);
    expect_io(&mut b, 0x5000, IoRoute::Down(0));
    expect_io(&mut b, 0x5FFF, IoRoute::Down(0));
    expect_io(&mut b, 0x6000, IoRoute::Ur);
    // the highest prefetchable limit
    b.pf(None, 0xFFFF_FFFF_FFF0_0000, 0xFFFF_FFFF_FFFF_FFFF);
    b.pf(Some(1), 0xFFFF_FFFF_FFF0_0000, 0xFFFF_FFFF_FFFF_FFFF);
    expect(&mut b, 0xFFFF_FFFF_FFEF_FFFF, MemRoute::Ur);
    expect(&mut b, 0xFFFF_FFFF_FFF0_0000, MemRoute::Down(1));
    expect(&mut b, 0xFFFF_FFFF_FFFF_FFFF, MemRoute::Down(1));
    assert!(b.clean(), "{:?}", b.ids());
}

/// 2.2.4.1: the Receiver's behaviour for a 64-bit-format request below 4 GB is not specified: the checker gives no verdict, whatever the switch did.
#[test]
fn wide_request_below_4g_is_not_judged() {
    let mut b = Bench::standard();
    b.sw.f.mem_wrong_port = true;
    b.mem_f(0xA000_0100, true);
    b.mem_f(0xB000_0000, true);
    assert!(b.clean(), "{:?}", b.ids());
    // the same request in the 32-bit format is judged
    b.mem_f(0xA000_0100, false);
    assert_eq!(b.ids(), vec!["CXL-SW5"]);
}

/// Every fault of the model is caught by exactly its own rule (the scenario passes clean without it).
#[test]
fn each_fault_is_caught_by_exactly_its_rule() {
    let cases: Vec<Case> = vec![
        ("mem_wrong_port", sc_np, |b| b.sw.f.mem_wrong_port = true, "CXL-SW5"),
        ("mem_forward_miss", sc_np, |b| b.sw.f.mem_forward_miss = true, "CXL-SW6"),
        ("pf_wrong_port", sc_pf, |b| b.sw.f.pf_wrong_port = true, "CXL-SW7"),
        ("pf_limit_exclusive", sc_pf, |b| b.sw.f.pf_limit_exclusive = true, "CXL-SW7"),
        ("pf_ignore_upper", sc_pf_low, |b| b.sw.f.pf_ignore_upper = true, "CXL-SW6"),
        ("io_wrong_port", sc_io, |b| b.sw.f.io_wrong_port = true, "CXL-SW8"),
        ("io_limit_exclusive", sc_io, |b| b.sw.f.io_limit_exclusive = true, "CXL-SW8"),
        ("io_forward_miss", sc_io, |b| b.sw.f.io_forward_miss = true, "CXL-SW9"),
        ("io_ignore_iose", sc_gates, |b| b.sw.f.io_ignore_iose = true, "CXL-SW9"),
        ("io16_alias", sc_io16, |b| b.sw.f.io16_alias = true, "CXL-SW9"),
        ("pf_nibble_zero", sc_regs_ids, |b| b.sw.f.pf_nibble_zero = true, "CXL-SW10"),
        ("io_up_writable", sc_regs_ids, |b| b.sw.f.io_up_writable = true, "CXL-SW10"),
        ("bme_ignored", sc_bme_ids, |b| b.sw.f.bme_ignored = true, "CXL-SW11"),
        ("up_misroute", sc_up_ids, |b| b.sw.f.up_misroute = true, "CXL-SW12"),
    ];
    for (name, sc, f, rule) in cases {
        assert_eq!(run(sc, f, false), vec![rule], "fault {name}");
        // and the scenario of the fault is clean without it
        assert_eq!(run(sc, clean, false), Vec::<&str>::new(), "scenario of fault {name} with the switch intact");
    }
}

// the scenarios whose own assertions would trip on a faulty switch: the same traffic without the asserts (the checker alone judges)
fn sc_regs_ids(b: &mut Bench) {
    b.sw.dsp[0].io32 = false;
    b.chk.port_mut(Some(0)).io32 = false;
    b.rd(Some(0), 0x24);
    b.wr(Some(0), 0x30, 0xFFFF_FFFF);
    b.rd(Some(0), 0x30);
    b.rd(Some(1), 0x28);
}

fn sc_bme_ids(b: &mut Bench) {
    b.wr(Some(0), 0x04, 3);
    b.up(0, 0xA010_0040, 0, RID0, false);
    b.up(0, 0x5000_0000, 0, RID0, true);
}

fn sc_up_ids(b: &mut Bench) {
    b.up(0, 0xA010_0040, 0, RID0, true);
    b.up(1, 0xA000_0040, 0, RID1, false);
    b.up(0, 0x5000_0000, 0, RID0, true);
}

/// The reads of 7.5.1.3 with a faulty switch are judged by the checker alone (CXL-SW10).
#[test]
fn window_registers_read_as_defined() {
    let mut b = Bench::standard();
    sc_regs(&mut b);
    sc_regs16(&mut b);
    assert!(b.clean(), "{:?}", b.ids());
    // the model's window registers and the checker's agree after arbitrary writes (the masks are applied twice, independently)
    let mut b = Bench::standard();
    let mut x = 0x1234_5678u32;
    for _ in 0..400 {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        let off = [0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30][(x >> 24) as usize % 6];
        let port = [None, Some(0), Some(1)][(x >> 20) as usize % 3];
        b.wr(port, off, x ^ (x << 13));
        b.rd(port, off);
    }
    assert!(b.clean(), "{:?}", b.ids());
}

/// Picosecond-exact: a violation carries the time of the event that caused it, and the event one microsecond-thousandth earlier (clean) is not flagged.
#[test]
fn violations_carry_the_exact_picosecond_of_their_event() {
    type F = fn(&mut Bench);
    type E = fn(&mut Bench);
    let cases: Vec<(Rule, F, E)> = vec![
        (Rule::SwMemRoute, |b| b.sw.f.mem_wrong_port = true, |b| {
            let _ = b.mem(0xA000_0100);
        }),
        (Rule::SwMemMiss, |b| b.sw.f.mem_forward_miss = true, |b| {
            let _ = b.mem(0x9000_0000);
        }),
        (Rule::SwPfRoute, |b| b.sw.f.pf_wrong_port = true, |b| {
            let _ = b.mem(0x40_0000_0100);
        }),
        (Rule::SwIoRoute, |b| b.sw.f.io_wrong_port = true, |b| {
            let _ = b.io_req(0x1100);
        }),
        (Rule::SwIoMiss, |b| b.sw.f.io_forward_miss = true, |b| {
            let _ = b.io_req(0x3100);
        }),
        (Rule::SwWinRegs, |b| b.sw.f.pf_nibble_zero = true, |b| {
            let _ = b.rd(Some(0), 0x24);
        }),
        (Rule::SwBme, |b| b.sw.f.bme_ignored = true, |b| {
            let _ = b.up(0, 0x5000_0000, 0, RID0, false);
        }),
        (Rule::SwUpRoute, |b| b.sw.f.up_misroute = true, |b| {
            let _ = b.up(0, 0xA010_0040, 0, RID0, true);
        }),
    ];
    for (rule, fault, ev) in cases {
        let mut b = Bench::standard();
        if rule == Rule::SwBme {
            b.wr(Some(0), 0x04, 3);
        }
        // a clean event first, with the fault not yet armed
        b.mem(0xA000_0100);
        assert!(b.clean());
        fault(&mut b);
        let at = b.t + 1000;
        ev(&mut b);
        assert_eq!(b.ids(), vec![rule.id()], "{rule:?}");
        assert_eq!(b.first_t(), Some(at), "{rule:?}: the violation is stamped with the picosecond of its event");
        // and the event after it, 1000 ps later, is stamped 1000 ps later
        let n = b.chk.r.v.len();
        ev(&mut b);
        assert_eq!(b.chk.r.v[n].t, at + 1000, "{rule:?}");
    }
}
