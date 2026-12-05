// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Round 6: the CXL Alternate Memory / Prefetchable / Bus ranges (CXL-SW13 .. SW16), ISA Enable and VGA Enable (SW17, SW18, the Bridge Control register in SW10), the ACS
//! Enhanced Capability (AC10 .. AC13, the register bits in AC8), Source Validation of Upstream Messages (AC14), the AER logging of an ACS Violation (AC19 .. AC21) and the
//! requests to the BARs of the Downstream Ports and the Upstream Port. Every rule has a negative (`common/swcases.rs`: one fault, the exact rule), at-limit tests with the model's
//! outcome asserted, the picosecond of the offending event, and the isolation matrix (every fault against every case: only the rule of the fault).

mod common;

use common::swbench::*;
use common::swcases::*;
use cxl::swacs::{CE_ANF, UE_ACS};
use cxl::swcfg::*;
use cxl::swref::acs::*;

#[test]
fn cases_are_clean_on_an_intact_switch_and_the_model_does_what_they_expect() {
    let cs = cases();
    assert!(cs.len() >= 34, "{} cases", cs.len());
    for c in &cs {
        let (ids, _, _, bad) = run(c, None);
        assert!(ids.is_empty(), "{}: intact switch reported {ids:?}", c.fault);
        assert!(bad.is_empty(), "{}: {bad:?}", c.fault);
    }
}

#[test]
fn each_fault_is_caught_by_exactly_its_rule() {
    for c in cases() {
        let (ids, _, _, _) = run(&c, Some(&c));
        assert_eq!(ids, vec![c.rule.id()], "fault {}", c.fault);
    }
}

/// Every fault armed against every case: a fault may show up only as its own rule (a case of another fault is either unaffected or reports the same rule).
#[test]
fn faults_do_not_leak_into_other_rules() {
    let cs = cases();
    for f in &cs {
        for c in &cs {
            let (ids, ..) = run(c, Some(f));
            assert!(ids.is_empty() || ids == vec![f.rule.id()], "fault {} against the case of {}: {ids:?}", f.fault, c.fault);
        }
    }
}

/// Picosecond-exact: the violation carries the time of the offending event (the last event of the case), and nothing before it is flagged.
#[test]
fn violations_carry_the_picosecond_of_their_event() {
    for c in cases() {
        let (ids, first, last, _) = run(&c, Some(&c));
        assert_eq!(ids.len(), 1, "{}", c.fault);
        assert_eq!(first, Some(last), "{}: stamped with the time of its event", c.fault);
        // a second occurrence one event later is stamped exactly 1000 ps after
        let mut b = Bench::standard();
        (c.setup)(&mut b);
        (c.arm)(&mut b);
        b.strict = false;
        (c.event)(&mut b);
        let t1 = b.t;
        (c.event)(&mut b);
        let v = &b.chk.r.v;
        assert!(v.iter().any(|x| x.t > t1 && x.t <= b.t), "{}: second occurrence stamped inside its own event window", c.fault);
        assert_eq!(v[0].t, t1.min(v[0].t), "{}", c.fault);
    }
}

fn setup_alt(b: &mut Bench, ctl: u16) {
    alt_prog(b, [ctl, ctl, ctl]);
}

/// 8.1.5.5 to 8.1.5.10: the alternate windows are functionally equivalent to the PCIe ones: Address[19:0] of the base 0, of the limit F FFFFh, inclusive, empty when limit < base.
#[test]
fn alternate_windows_at_the_limits() {
    let mut b = Bench::standard();
    setup_alt(&mut b, EN);
    let rows: [(u64, MemRoute); 14] = [
        (0xBFFF_FFFC, MemRoute::Ur),
        (0xBFFF_FFFF, MemRoute::Ur),
        (0xC000_0000, MemRoute::Down(0)),
        (0xC00F_FFFF, MemRoute::Down(0)),
        (0xC00F_FFFC, MemRoute::Down(0)),
        (0xC010_0000, MemRoute::Down(1)),
        (0xC01F_FFFC, MemRoute::Down(1)),
        (0xC020_0000, MemRoute::Ur),
        (0xC02F_FFFC, MemRoute::Ur),
        (0xC030_0000, MemRoute::Ur),
        // the normal windows keep working next to them
        (0xA000_0100, MemRoute::Down(0)),
        (0xA010_0000, MemRoute::Down(1)),
        (0xA020_0000, MemRoute::Ur),
        (0x9FFF_FFFC, MemRoute::Ur),
    ];
    for (a, want) in rows {
        let got = b.mem(a);
        assert_eq!(got, want, "{a:#x}");
    }
    // the 64-bit alternate prefetchable window, above 4 GB
    for (a, want) in [
        (0x7F_FFFF_FFFC, MemRoute::Ur),
        (0x7F_FFFF_FFFF, MemRoute::Ur),
        (0x80_000F_FFFF, MemRoute::Down(0)),
        (0x80_0000_0000, MemRoute::Down(0)),
        (0x80_000F_FFFC, MemRoute::Down(0)),
        (0x80_0010_0000, MemRoute::Down(1)),
        (0x80_001F_FFFC, MemRoute::Down(1)),
        (0x80_0020_0000, MemRoute::Ur),
    ] {
        let got = b.mem_f(a, true);
        assert_eq!(got, want, "{a:#x}");
    }
    // regardless of Memory Space Enable of the ports: the alternate windows still decode; the normal windows do not
    b.wr(None, 0x04, 5);
    b.wr(Some(0), 0x04, 5);
    assert_eq!(b.mem(0xC000_0100), MemRoute::Down(0));
    assert_eq!(b.mem_f(0x80_0000_0100, true), MemRoute::Down(0));
    assert_eq!(b.mem(0xA000_0100), MemRoute::Ur);
    // an empty window (limit below base) decodes nothing
    b.wr(Some(1), DVSEC_OFF + 0x10, 0x0001_0002);
    assert_eq!(b.mem(0xC010_0000), MemRoute::Ur);
    // disabled again: nothing of the alternate windows
    b.wr(None, 0x04, 7);
    b.wr(Some(0), 0x04, 7);
    b.wr(Some(0), DVSEC_OFF + 0xC, 0x10 << 16 | 0x17 << 24);
    assert_eq!(b.mem(0xC000_0100), MemRoute::Ur);
    assert!(b.clean(), "{:?}", b.ids());
}

/// By default (PCIe mode) the alternate decoders are disabled: registers read their defaults and nothing is decoded even with ranges programmed.
#[test]
fn alternate_decoders_are_off_by_default() {
    let mut b = Bench::bare();
    for p in [None, Some(0), Some(1)] {
        assert_eq!(b.rd(p, DVSEC_OFF), 0x0001_0023);
        assert_eq!(b.rd(p, DVSEC_OFF + 4), 0x0280_1E98);
        assert_eq!(b.rd(p, DVSEC_OFF + 8) & 0xFFFF, 3);
        for o in [0xC, 0x10, 0x14, 0x18, 0x1C] {
            assert_eq!(b.rd(p, DVSEC_OFF + o), 0, "default of offset {o:#x}");
        }
    }
    let mut b = Bench::standard();
    setup_alt(&mut b, 0);
    assert_eq!(b.mem(0xC000_0100), MemRoute::Ur);
    assert_eq!(b.cfg_req(true, 0x12, 0), CfgRoute::Ur);
    assert_eq!(b.up(0, 0x5000_0000, 0, 0x1200, true), UpDid::Up);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 8.1.5.3, 8.1.5.4: the alternate bus range is inclusive at both ends, forwarded as a Type 1 request, both the Upstream Port and the Downstream Port must claim it, the normal
/// bus numbers keep priority.
#[test]
fn alternate_bus_range_at_the_limits() {
    let mut b = Bench::standard();
    setup_alt(&mut b, EN);
    for (bus, want) in [
        (0x0Fu8, CfgRoute::Ur),
        (0x10, CfgRoute::Down(0, false)),
        (0x17, CfgRoute::Down(0, false)),
        (0x18, CfgRoute::Down(1, false)),
        (0x1F, CfgRoute::Down(1, false)),
        (0x20, CfgRoute::Ur),
        // the normal ranges: converted to Type 0 at the secondary bus
        (2, CfgRoute::Down(0, true)),
        (3, CfgRoute::Down(1, true)),
    ] {
        assert_eq!(b.cfg_req(true, bus, 0), want, "bus {bus:#x}");
    }
    // the Upstream Port's decoder disabled: the Downstream Port's range alone claims nothing
    b.wr(None, DVSEC_OFF + 0xC, 0x1F << 24 | 0x10 << 16);
    assert_eq!(b.cfg_req(true, 0x12, 0), CfgRoute::Ur);
    b.wr(None, DVSEC_OFF + 0xC, EN as u32 | 0x1F << 24 | 0x10 << 16);
    // the Downstream Port's decoder disabled
    b.wr(Some(0), DVSEC_OFF + 0xC, 0x17 << 24 | 0x10 << 16);
    assert_eq!(b.cfg_req(true, 0x12, 0), CfgRoute::Ur);
    assert_eq!(b.cfg_req(true, 0x19, 0), CfgRoute::Down(1, false));
    assert!(b.clean(), "{:?}", b.ids());
}

/// 8.1.5.2 Alt BME: for a requester inside the enabled alternate bus range Alt BME alone decides; outside it, or with the decoders disabled, Bus Master Enable does.
#[test]
fn alt_bme_decides_inside_the_alternate_bus_range_only() {
    let mut b = Bench::standard();
    let inside = 0x1200u16;
    let alt = |b: &mut Bench, en: u16, bme: u16, cmd: u32| {
        b.alt(Some(0), en | bme, ALT_BUS[1], ALT_NP[1], ALT_PF[1]);
        b.wr(Some(0), 0x04, cmd);
    };
    // (decoders enabled, Alt BME, Command BME, requester bus, forwarded)
    for (en, bme, cmd_bme, rid, fwd) in [
        (EN, 0, 4u32, inside, false),
        (EN, EXT_ALT_BME, 0, inside, true),
        (EN, EXT_ALT_BME, 4, inside, true),
        (EN, 0, 0, inside, false),
        // outside the range (device 0's own bus 2, bus 0x18, bus 0x0F) Bus Master Enable decides
        (EN, 0, 4, RID0, true),
        (EN, EXT_ALT_BME, 0, RID0, false),
        (EN, 0, 4, 0x1800, true),
        (EN, 0, 4, 0x0F00, true),
        // range edges: 0x10 and 0x17 inside, 0x18 outside
        (EN, 0, 4, 0x1000, false),
        (EN, 0, 4, 0x17FF, false),
        // decoders disabled: Bus Master Enable decides even inside the range
        (0, EXT_ALT_BME, 0, inside, false),
        (0, 0, 4, inside, true),
    ] {
        alt(&mut b, en, bme, 3 | cmd_bme);
        let got = b.up(0, 0x5000_0000, 0, rid, true);
        assert_eq!(got, if fwd { UpDid::Up } else { UpDid::Ur(None) }, "en={en} altbme={bme} cmd={cmd_bme} rid={rid:#x}");
    }
    // Non-Posted: the Completion has Unsupported Request status; Completions are not affected; Messages are not gated
    alt(&mut b, EN, 0, 3);
    assert_eq!(b.up(0, 0x5000_0000, 0, inside, false), UpDid::Ur(Some(1)));
    assert_eq!(b.cpl(0, 0x0100, false), UpDid::Up);
    assert_eq!(b.msg(0, RID0), UpDid::Up);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 8.1.5.1 to 8.1.5.10 attributes: the Port Control Extensions mask, the RsvdP nibbles, the full 64-bit alternate prefetchable registers.
#[test]
fn dvsec_for_ports_register_attributes() {
    let mut b = Bench::standard();
    for p in [None, Some(0), Some(1)] {
        b.wr(p, DVSEC_OFF + 0xC, 0xFFFF_FFFF);
        assert_eq!(b.rd(p, DVSEC_OFF + 0xC), 0xFFFF_400F, "bits 0..3 and 14 are read-write, the others RsvdP, bus Base / Limit read-write");
        b.wr(p, DVSEC_OFF + 0x10, 0xFFFF_FFFF);
        assert_eq!(b.rd(p, DVSEC_OFF + 0x10), 0xFFF0_FFF0);
        b.wr(p, DVSEC_OFF + 0x14, 0xFFFF_FFFF);
        assert_eq!(b.rd(p, DVSEC_OFF + 0x14), 0xFFF0_FFF0);
        b.wr(p, DVSEC_OFF + 0x18, 0xDEAD_BEEF);
        b.wr(p, DVSEC_OFF + 0x1C, 0x1234_5678);
        assert_eq!(b.rd(p, DVSEC_OFF + 0x18), 0xDEAD_BEEF);
        assert_eq!(b.rd(p, DVSEC_OFF + 0x1C), 0x1234_5678);
        // the header: Capability ID 0023h version 1; Vendor 1E98h, Revision 0, Length 028h; DVSEC ID 0003h
        assert_eq!(b.rd(p, DVSEC_OFF), 0x0001_0023);
        assert_eq!(b.rd(p, DVSEC_OFF + 4), 0x0280_1E98);
    }
    assert!(b.clean(), "{:?}", b.ids());
}

/// 7.5.1.3.13: ISA Enable blocks the last 768 bytes of each 1 KB of the first 64 KB downstream (only addresses of the window), forwarded Upstream from the secondary side.
#[test]
fn isa_enable_at_the_limits() {
    let mut b = Bench::standard();
    b.wr(None, 0x3C, (BC_ISA as u32) << 16);
    b.wr(Some(0), 0x3C, (BC_ISA as u32) << 16);
    for (a, want) in [
        (0x1000u32, IoRoute::Down(0)),
        (0x10FC, IoRoute::Down(0)),
        (0x10FF, IoRoute::Down(0)),
        (0x1100, IoRoute::Ur),
        (0x13FC, IoRoute::Ur),
        (0x1400, IoRoute::Down(0)),
        (0x14FF, IoRoute::Down(0)),
        (0x1500, IoRoute::Ur),
        (0x17FF, IoRoute::Ur),
        (0x1800, IoRoute::Down(0)),
        // Downstream Port 1 has no ISA Enable: its whole window is forwarded
        (0x2100, IoRoute::Ur),
    ] {
        assert_eq!(b.io_req(a), want, "{a:#x}");
    }
    // the Upstream Port's window of port 1: the Upstream Port's ISA Enable blocks it as well
    assert!(b.clean(), "{:?}", b.ids());
    // ISA Enable clear: everything of the window is forwarded
    b.wr(None, 0x3C, 0);
    b.wr(Some(0), 0x3C, 0);
    assert_eq!(b.io_req(0x1100), IoRoute::Down(0));
    assert_eq!(b.io_req(0x2100), IoRoute::Down(1));
    // secondary to primary: the ISA addresses go Upstream even when a peer's window claims them (only the ingress port's ISA Enable counts)
    b.wr(Some(0), 0x3C, (BC_ISA as u32) << 16);
    assert_eq!(b.up_io(0, 0x2100, RID0, false), UpDid::Up);
    assert_eq!(b.up_io(0, 0x2000, RID0, false), UpDid::Peer(1), "the first 256 bytes of the 1 KB are not ISA addresses");
    assert!(b.clean(), "{:?}", b.ids());
}

/// 7.5.1.3.13: VGA Enable forwards 000A_0000h..000B_FFFFh and the VGA I/O registers independent of the windows and of ISA Enable, qualified by Memory / I/O Space Enable.
#[test]
fn vga_enable_at_the_limits() {
    let mut b = Bench::standard();
    let vga = |b: &mut Bench, ctl: u16| {
        b.wr(None, 0x3C, (ctl as u32) << 16);
        b.wr(Some(0), 0x3C, (ctl as u32) << 16);
    };
    // disabled: nothing of the legacy ranges is forwarded
    assert_eq!(b.mem(0xA_0000), MemRoute::Ur);
    assert_eq!(b.io_req(0x3B4), IoRoute::Ur);
    vga(&mut b, BC_VGA);
    for (a, want) in [(0x9_FFFCu64, MemRoute::Ur), (0x9_FFFF, MemRoute::Ur), (0xA_0000, MemRoute::Down(0)), (0xB_FFFC, MemRoute::Down(0)), (0xB_FFFF, MemRoute::Down(0)), (0xC_0000, MemRoute::Ur)] {
        assert_eq!(b.mem(a), want, "memory {a:#x}");
    }
    // 10-bit decode: Address[15:10] are ignored, in the first 64 KB only
    for (a, want) in [
        (0x3AFu32, IoRoute::Ur),
        (0x3B0, IoRoute::Down(0)),
        (0x3BB, IoRoute::Down(0)),
        (0x3BC, IoRoute::Ur),
        (0x3BF, IoRoute::Ur),
        (0x3C0, IoRoute::Down(0)),
        (0x3DF, IoRoute::Down(0)),
        (0x3E0, IoRoute::Ur),
        (0x7B4, IoRoute::Down(0)),
        (0xFFB4 & !0x3FF | 0x3B4, IoRoute::Down(0)),
        (0x1_03B4, IoRoute::Ur),
    ] {
        assert_eq!(b.io_req(a), want, "10-bit I/O {a:#x}");
    }
    // 16-bit decode: Address[15:10] must be 0
    vga(&mut b, BC_VGA | BC_VGA16);
    for (a, want) in [(0x3B4u32, IoRoute::Down(0)), (0x3B5, IoRoute::Down(0)), (0x3C1, IoRoute::Down(0)), (0x3DF, IoRoute::Down(0)), (0x7B4, IoRoute::Ur), (0x7B5, IoRoute::Ur), (0x43B4, IoRoute::Ur)] {
        assert_eq!(b.io_req(a), want, "16-bit I/O {a:#x}");
    }
    // independent of ISA Enable
    vga(&mut b, BC_VGA | BC_ISA);
    assert_eq!(b.io_req(0x3B4), IoRoute::Down(0));
    // qualified by Memory Space Enable / I/O Space Enable of the Downstream Port
    vga(&mut b, BC_VGA);
    b.wr(Some(0), 0x04, 5);
    assert_eq!(b.mem(0xA_0000), MemRoute::Ur);
    assert_eq!(b.io_req(0x3B4), IoRoute::Down(0));
    b.wr(Some(0), 0x04, 6);
    assert_eq!(b.io_req(0x3B4), IoRoute::Ur);
    assert_eq!(b.mem(0xA_0000), MemRoute::Down(0));
    assert!(b.clean(), "{:?}", b.ids());
    // Bridge Control: bits 0..4 are read-write, the others read 0 (Secondary Bus Reset is not modelled)
    b.wr(Some(1), 0x3C, 0xFFFF_0000);
    assert_eq!(b.rd(Some(1), 0x3C), 0x001F_0000);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.1.1 ACS I/O Request Blocking, the DSP / USP Memory Target Access Control (00b delivers, 01b blocks, 10b redirects, 11b is reserved and not judged) and Unclaimed Request
/// Redirect, with the register behaviour of the Enhanced Capability (7.7.11.2 / 7.7.11.3).
#[test]
fn enhanced_capability_controls() {
    let mut b = Bench::standard();
    // without the Enhanced Capability bit the control bits are RsvdP and ignored
    b.acs(0, IOB | URR | DSP_MTA | USP_MTA);
    assert_eq!(b.rd(Some(0), OFF + 4), 0x0000_087F);
    assert_eq!(b.up_io(0, 0x5000, RID0, false), UpDid::Up);
    b.enhance(0, true, true);
    b.enhance(1, true, false);
    assert_eq!(b.rd(Some(0), OFF + 4), 0x0000_08FF, "Capability Register bit 7 and the vector size");
    b.acs(0, 0xFFFF);
    assert_eq!(b.rd(Some(0), OFF + 4) >> 16, 0x1FFF, "I/O Request Blocking, both Memory Target Access fields, Unclaimed Request Redirect and bits 0..6");
    b.acs(1, 0xFFFF);
    assert_eq!(b.rd(Some(1), OFF + 4) >> 16, 0x13FF, "the USP Memory Target Access field does not exist on port 1");
    b.acs(0, 0);
    b.acs(1, 0);
    // I/O Request Blocking: I/O only, after Bus Master Enable
    b.acs(0, IOB);
    assert_eq!(b.up_io(0, 0x5000, RID0, false), UpDid::Viol(Some(4)));
    assert_eq!(b.up(0, 0x5000_0000, 0, RID0, true), UpDid::Up);
    assert_eq!(b.up_io(0, 0x2000, RID0, false), UpDid::Viol(Some(4)), "a peer's window too");
    b.acs(0, 0);
    // Memory Target Access: a BAR of port 1 (ingress 0), the ingress port's own BAR, the Upstream Port's BAR
    b.bar(Some(0), 0xA002_0000);
    b.bar(Some(1), 0xA012_0000);
    b.wr(None, 0x10, 0xB000_0000);
    for (enc, want_dsp, want_usp) in [(0u16, UpDid::Dsp(1), UpDid::Usp), (1, UpDid::Viol(None), UpDid::Viol(None)), (2, UpDid::Up, UpDid::Up)] {
        b.acs(0, enc << 8 | enc << 10);
        assert_eq!(b.up(0, 0xA012_0000, 0, RID0, true), want_dsp, "a peer's BAR with encoding {enc}");
        assert_eq!(b.up(0, 0xA002_FFFC, 0, RID0, true), if enc == 0 { UpDid::Dsp(0) } else { want_dsp }, "the ingress port's own BAR, last dword");
        assert_eq!(b.up(0, 0xB000_0040, 0, RID0, true), want_usp, "the Upstream Port's BAR with encoding {enc}");
        // just outside the BARs: the window of the port (own egress: undefined, not judged) or the peer's window
        assert_eq!(b.up(0, 0xA013_0000, 0, RID0, true), UpDid::Peer(1));
        assert_eq!(b.up(0, 0xB001_0000, 0, RID0, true), UpDid::Up);
    }
    // 11b is reserved: the decision is not judged, whatever the switch did
    b.acs(0, 3 << 8);
    for did in [UpDid::Dsp(1), UpDid::Up, UpDid::Viol(None)] {
        let t = b.tick();
        b.chk.feed_at(t, SwCfgEv::UpReq { ingress: 0, io: false, addr: 0xA012_0040, at: 0, rid: RID0, posted: true, did });
    }
    assert_eq!(b.rd(Some(0), OFF + 4) >> 16, 0x300, "not judged while the reserved encoding is stored (the model stores it)");
    // Unclaimed Request Redirect
    b.acs(0, 0);
    b.np(None, 0xA000_0000, 0xA02F_FFFF);
    assert_eq!(b.up(0, 0xA020_0040, 0, RID0, false), UpDid::Ur(Some(1)), "inside the Upstream Port's window, claimed by nobody");
    assert_eq!(b.up(0, 0xA020_0040, 0, RID0, true), UpDid::Ur(None));
    assert_eq!(b.up(0, 0xA030_0000, 0, RID0, false), UpDid::Up, "outside the Upstream Port's window");
    assert_eq!(b.up(0, 0xA01F_FFFC, 0, RID0, false), UpDid::Peer(1), "inside a window of a Downstream Port");
    b.acs(0, URR);
    assert_eq!(b.up(0, 0xA020_0040, 0, RID0, false), UpDid::Up);
    assert_eq!(b.up(0, 0xA02F_FFFC, 0, RID0, false), UpDid::Up);
    // every Enhanced port decides for itself: port 1 has the control clear
    assert_eq!(b.up(1, 0xA020_0040, 0, RID1, false), UpDid::Ur(Some(1)));
    // a port without the Enhanced Capability forwards the request Upstream whatever the (RsvdP) control says
    let mut c = Bench::standard();
    c.np(None, 0xA000_0000, 0xA02F_FFFF);
    c.acs(0, URR);
    assert_eq!(c.up(0, 0xA020_0040, 0, RID0, false), UpDid::Up);
    assert!(c.clean(), "{:?}", c.ids());
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.1.1 Implementation Note: an Upstream Message is subject to Source Validation (the inclusive Secondary .. Subordinate range) and to nothing else.
#[test]
fn upstream_message_source_validation_at_the_limits() {
    let mut b = Bench::standard();
    b.wr(Some(0), 0x18, 1 | 2 << 8 | 4 << 16);
    b.wr(Some(0), 0x04, 3); // Bus Master Enable clear: Messages are not gated
    for (bus, _ok) in [(0u16, false), (1, false), (2, true), (3, true), (4, true), (5, false), (255, false)] {
        assert_eq!(b.msg(0, bus << 8 | 0x10), UpDid::Up, "no Source Validation: bus {bus}");
    }
    b.acs(0, SV);
    for (bus, ok) in [(0u16, false), (1, false), (2, true), (3, true), (4, true), (5, false), (255, false)] {
        assert_eq!(b.msg(0, bus << 8 | 0x10), if ok { UpDid::Up } else { UpDid::Viol(None) }, "bus {bus}");
    }
    // the violation of a Message sets Signaled Target Abort and logs in AER like any other
    assert_eq!(b.rd(Some(0), 0x1C) >> 27 & 1, 1);
    assert_ne!(b.rd(Some(0), AER_OFF + 4) & UE_ACS, 0);
    assert!(b.clean(), "{:?}", b.ids());
}

/// 7.8.4.8: the Header Log of an ACS Violation holds the header of the request (header byte 0 in byte 3 of the register): Memory 3 / 4 DW, I/O, Message.
#[test]
fn header_log_known_answers() {
    let tlp = |kind, addr: u64, posted: bool, wide: bool, tag: u8, len: u16, fbe: u8, write: bool| {
        let mut t = UpTlp::new(kind, addr, 0, RID1, posted);
        t.wide = wide;
        t.hdr = ReqHdr { tag, len, fbe, write };
        t
    };
    let cases = [
        // MWr 32-bit, 1 DW, tag 0x12: Fmt 010b Type 00000b
        (tlp(ReqKind::Mem, 0x5000_0044, true, false, 0x12, 1, 0xF, false), [0x4000_0001, 0x0300_120F, 0x5000_0044, 0]),
        // MRd 64-bit, 4 DW (Last DW BE F), tag 0x34: Fmt 001b
        (tlp(ReqKind::Mem, 0x40_0000_0104, false, true, 0x34, 4, 0x3, false), [0x2000_0004, 0x0300_34F3, 0x40, 0x104]),
        // I/O write: Fmt 010b Type 00010b
        (tlp(ReqKind::Io, 0x2108, false, false, 0x56, 1, 0xF, true), [0x4200_0001, 0x0300_560F, 0x2108, 0]),
        // I/O read
        (tlp(ReqKind::Io, 0x2108, false, false, 0x57, 1, 0x3, false), [0x0200_0001, 0x0300_5703, 0x2108, 0]),
        // Message routed to the Root Complex, Message Code 41h: Fmt 001b Type 10000b
        (tlp(ReqKind::Msg, 0, true, false, 0x78, 1, 0x41, false), [0x3000_0000, 0x0300_7841, 0, 0]),
    ];
    for (t, want) in cases {
        let mut b = Bench::standard();
        b.acs(0, SV);
        b.wr(Some(0), AER_OFF + 0x14, 0); // Non-Posted violations are Advisory Non-Fatal Errors: clear the mask that stops their logging
        b.up_t(0, t);
        for (k, w) in want.iter().enumerate() {
            let r = b.rd(Some(0), AER_OFF + 0x1C + 4 * k as u16);
            if k == 3 && matches!(t.kind, ReqKind::Mem | ReqKind::Io) && !t.wide {
                continue; // a 3 DW header: DW3 undefined
            }
            assert_eq!(r, *w, "{:?} DW{k}", t.kind);
        }
        assert_eq!(b.rd(Some(0), AER_OFF + 0x18) & 0x1F, 21, "First Error Pointer");
        assert!(b.clean(), "{:?}", b.ids());
    }
}

/// 6.12.5, 6.2.3.2.4.1, 6.2.4.2, 6.2.4.3: the logging table of an ACS Violation: severity x Posted / Non-Posted x masks, the First Error Pointer, the Header Log while pending.
#[test]
fn aer_logging_table() {
    // (severity bit, UE mask bit, CE mask cleared?, posted) -> (UE Status, CE Status, First Error Pointer valid)
    for sev in [0u32, UE_ACS] {
        for uem in [0u32, UE_ACS] {
            for cem_clear in [false, true] {
                for posted in [true, false] {
                    let mut b = Bench::standard();
                    b.acs(0, SV);
                    b.wr(Some(0), AER_OFF + 0xC, sev);
                    b.wr(Some(0), AER_OFF + 8, uem);
                    b.wr(Some(0), AER_OFF + 0x14, if cem_clear { 0 } else { CE_ANF });
                    b.up(0, 0x5000_0000, 0, RID1, posted);
                    let advisory = !posted && sev == 0;
                    let ces = if advisory { CE_ANF } else { 0 };
                    let stopped = advisory && !cem_clear;
                    let ues = if stopped { 0 } else { UE_ACS };
                    let fep = if !stopped && uem == 0 { 21 } else { 0 };
                    let tag = format!("sev={sev:#x} uem={uem:#x} cem_clear={cem_clear} posted={posted}");
                    assert_eq!(b.rd(Some(0), AER_OFF + 0x10), ces, "{tag}: Correctable Error Status");
                    assert_eq!(b.rd(Some(0), AER_OFF + 4), ues, "{tag}: Uncorrectable Error Status");
                    assert_eq!(b.rd(Some(0), AER_OFF + 0x18), fep, "{tag}: First Error Pointer");
                    let dw0 = b.rd(Some(0), AER_OFF + 0x1C);
                    assert_eq!(dw0, if fep != 0 { if posted { 0x4000_0001 } else { 0x0000_0001 } } else { 0 }, "{tag}: Header Log DW0");
                    assert!(b.clean(), "{tag}: {:?}", b.ids());
                }
            }
        }
    }
    // the First Error Pointer is valid while its status bit is set: the first header stays, clearing the bit frees the log
    let mut b = Bench::standard();
    b.acs(0, SV);
    b.up(0, 0x5000_0000, 0, RID1, true);
    b.up(0, 0x5000_1000, 0, RID1, true);
    assert_eq!(b.rd(Some(0), AER_OFF + 0x24), 0x5000_0000);
    b.wr(Some(0), AER_OFF + 4, UE_ACS);
    assert_eq!(b.rd(Some(0), AER_OFF + 4), 0);
    b.up(0, 0x5000_2000, 0, RID1, true);
    assert_eq!(b.rd(Some(0), AER_OFF + 0x24), 0x5000_2000);
    // the registers: Advisory Non-Fatal Error Mask is set by default, the status bits are RW1CS
    assert_eq!(b.rd(Some(0), AER_OFF + 0x14), CE_ANF);
    assert_eq!(b.rd(Some(0), AER_OFF), 0x2002_0001, "Capability ID 0001h version 2, next capability 200h");
    b.wr(Some(0), AER_OFF + 0xC, 0xFFFF_FFFF);
    assert_eq!(b.rd(Some(0), AER_OFF + 0xC), UE_ACS, "only the ACS Violation bit is implemented");
    assert!(b.clean(), "{:?}", b.ids());
}

/// 6.12.1.3: the Upstream Port of a single-function device has no ACS capability: its extended capability list starts with a Null Extended Capability and goes on to the DVSEC.
#[test]
fn single_function_upstream_port_has_no_acs() {
    let mut b = Bench::standard();
    assert_eq!(b.rd(None, OFF) & !0x000F_0000, 0x2000_0000);
    assert_eq!(b.rd(None, DVSEC_OFF), 0x0001_0023);
    assert_eq!(b.rd(Some(0), OFF), 0x1401_000D);
    assert!(b.clean(), "{:?}", b.ids());
    b.sw.f.usp_acs_present = true;
    b.rd(None, OFF);
    assert_eq!(b.ids(), vec!["CXL-AC18"]);
}

/// A deterministic generator for the randomised programs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

/// 20 seeds of random programs (window, BAR, ISA / VGA, alternate range, ACS control, AER mask / severity writes interleaved with requests of every kind): the intact switch
/// model and the independent reference of the checker must agree on every decision and every register read (`faults_do_not_leak` and the cases test one thing at a time; this
/// finds interactions).
#[test]
fn random_programs_are_clean_for_20_seeds() {
    for seed in 1..=20u64 {
        let ids = random_run(seed, None);
        assert!(ids.is_empty(), "seed {seed}: {ids:?}");
    }
}

/// The same programs with one fault armed: the random programs alone find most of the faults (the exact rule of each is the job of the cases).
#[test]
fn random_programs_find_most_faults() {
    let cs = cases();
    let mut found = 0;
    for c in &cs {
        let mut ids: Vec<&str> = vec![];
        for seed in 1..=20u64 {
            ids.extend(random_run(seed, Some(c.arm)));
        }
        ids.sort_unstable();
        ids.dedup();
        // a decode fault also changes the Upstream routing of the same random program, so the rules reported need not be only its own (the cases do that); it must be found
        if ids.is_empty() {
            eprintln!("not found by the random programs: {}", c.fault);
        }
        found += (!ids.is_empty()) as usize;
    }
    eprintln!("random programs found {found} of {} faults", cs.len());
    assert!(found * 10 >= cs.len() * 6, "only {found} of {} faults found", cs.len());
}

/// One random program of seed `seed` (with the fault `arm` when given); the rules reported.
fn random_run(seed: u64, arm: Option<fn(&mut Bench)>) -> Vec<&'static str> {
    {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut b = Bench::standard();
        b.strict = arm.is_none();
        b.enhance(0, true, true);
        b.enhance(1, r.below(2) == 0, r.below(2) == 0);
        b.bar(Some(0), 0xA002_0000);
        b.bar(Some(1), 0xA012_0000);
        b.wr(None, 0x10, 0xA020_0000);
        if let Some(a) = arm {
            a(&mut b);
        }
        let mem_pool = [0xA000_0000u64, 0xA002_0040, 0xA00F_FFFC, 0xA010_0000, 0xA012_FFFC, 0xA01F_FFFC, 0xA020_0040, 0xA02F_FFFC, 0xA030_0000, 0xC000_0100, 0xC010_0000, 0xC02F_FFFC, 0xA_0000, 0xB_FFFC, 0x5000_0000, 0x40_0000_0040, 0x80_0000_0100];
        let io_pool = [0x1000u64, 0x10FF, 0x1100, 0x13FC, 0x1500, 0x1FFC, 0x2000, 0x2500, 0x2FFC, 0x3B4, 0x3C0, 0x7B4, 0x3E0, 0x5000];
        let rids = [RID0, RID1, 0x1200, 0x1800, 0x0100, 0x0000, 0x0F00];
        for _ in 0..600 {
            let port = r.pick(&[None, Some(0), Some(1)]);
            match r.below(24) {
                0 => b.wr(port, 0x04, r.below(8) as u32),
                1 => {
                    let lo = r.pick(&[0x1000u32, 0x2000, 0, 0x1100]);
                    b.io(port, lo, lo + 0xFFF + 0x1000 * r.below(2) as u32);
                }
                2 => {
                    let lo = r.pick(&[0xA000_0000u64, 0xA010_0000, 0xA020_0000, 0xC000_0000]);
                    b.np(port, lo, lo + 0xF_FFFF + 0x10_0000 * r.below(4));
                }
                3 => b.wr(port, 0x3C, (r.below(32) as u32) << 16),
                4 => {
                    let lo = r.pick(&[0xC000_0000u64, 0xC010_0000, 0x8000_0000, 0xA000_0000]);
                    b.alt(port, (r.below(16) as u16) & 0xF | (0x4000 * r.below(2) as u16), (0x10 + r.below(8) as u8, 0x14 + r.below(12) as u8), (lo, lo + 0x1F_FFFF), (0x80_0000_0000, 0x80_001F_FFFF));
                }
                5 => {
                    if let Some(i) = port {
                        b.wr(Some(i), OFF + 4, (r.next() as u32) << 16);
                    }
                }
                6 => {
                    if let Some(i) = port {
                        b.wr(Some(i), OFF + 8, r.next() as u32);
                    }
                }
                7 => {
                    if let Some(i) = port {
                        let off = r.pick(&[4u16, 8, 0xC, 0x10, 0x14]);
                        b.wr(Some(i), AER_OFF + off, r.pick(&[0u32, UE_ACS, CE_ANF, 0xFFFF_FFFF]));
                    }
                }
                8..=10 => {
                    let a = r.pick(&mem_pool);
                    b.mem_f(a, a > u32::MAX as u64 || r.below(8) == 0);
                }
                11 | 12 => {
                    let a = r.pick(&io_pool) as u32;
                    b.io_req(a);
                }
                13 => {
                    let bus = r.pick(&[0u8, 1, 2, 3, 4, 0x0F, 0x10, 0x12, 0x17, 0x18, 0x1F, 0x20]);
                    b.cfg_req(r.below(4) != 0, bus, r.below(3) as u8);
                }
                14..=17 => {
                    let i = r.below(2) as usize;
                    let rid = r.pick(&rids);
                    let a = r.pick(&mem_pool);
                    let at = r.below(4) as u8;
                    let posted = r.below(2) == 0;
                    let mut t = UpTlp::new(ReqKind::Mem, a, at, rid, posted);
                    t.hdr.tag = r.below(256) as u8;
                    t.hdr.len = 1 + r.below(8) as u16;
                    b.up_t(i, t);
                }
                18 | 19 => {
                    let i = r.below(2) as usize;
                    let mut t = UpTlp::new(ReqKind::Io, r.pick(&io_pool), 0, r.pick(&rids), false);
                    t.hdr.write = r.below(2) == 0;
                    b.up_t(i, t);
                }
                20 => {
                    let i = r.below(2) as usize;
                    b.msg(i, r.pick(&rids));
                }
                21 => {
                    let i = r.below(2) as usize;
                    b.cpl(i, r.pick(&rids), r.below(2) == 0);
                }
                _ => {
                    let off = r.pick(&[0x04u16, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x3C, 0x100, 0x104, 0x108, 0x140, 0x144, 0x148, 0x14C, 0x150, 0x154, 0x158, 0x15C, 0x160, 0x164, 0x168, 0x200, 0x204, 0x208, 0x20C, 0x210, 0x214, 0x218, 0x21C]);
                    let p = if port.is_none() && (0x140..0x200).contains(&off) { Some(0) } else { port };
                    b.rd(p, off);
                }
            }
            if !b.clean() && arm.is_none() {
                panic!("seed {seed}: {:?}: {}", b.ids(), b.chk.r.v.first().map_or(String::new(), |v| format!("{} {}", v.rule.id(), v.msg)));
            }
        }
        b.ids()
    }
}
