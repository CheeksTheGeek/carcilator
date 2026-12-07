// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The cases of the round-6 switch rules (CXL-SW13 .. SW18, CXL-AC10 .. AC14, CXL-AC19 .. AC21): each case is ONE injected fault of the model, a clean `setup` and the
//! `event` whose (wrong) outcome the checker must report with exactly the rule of the case and with the picosecond of that event. The same table drives the negatives
//! (`sw_neg2`), the fault isolation matrix (every fault against every case: only its own rule) and the picosecond tests (`tests/swnew.rs`).
#![allow(dead_code)]

use super::swbench::*;
use cxl::Rule;
use cxl::swacs::{CE_ANF, UE_ACS};
use cxl::swcfg::*;
use cxl::swref::acs::{self, *};

pub struct Case {
    pub fault: &'static str,
    pub rule: Rule,
    pub arm: fn(&mut Bench),
    pub setup: fn(&mut Bench),
    pub event: fn(&mut Bench),
}

pub const ALT_NP: [(u64, u64); 3] = [(0xC000_0000, 0xC02F_FFFF), (0xC000_0000, 0xC00F_FFFF), (0xC010_0000, 0xC01F_FFFF)];
pub const ALT_PF: [(u64, u64); 3] = [(0x80_0000_0000, 0x80_002F_FFFF), (0x80_0000_0000, 0x80_000F_FFFF), (0x80_0010_0000, 0x80_001F_FFFF)];
pub const ALT_BUS: [(u8, u8); 3] = [(0x10, 0x1F), (0x10, 0x17), (0x18, 0x1F)];

/// Program the DVSEC for Ports of the Upstream Port and both Downstream Ports (alternate windows and bus ranges); `ctl`: Port Control Extensions.
pub fn alt_prog(b: &mut Bench, ctl: [u16; 3]) {
    for (k, port) in [None, Some(0), Some(1)].into_iter().enumerate() {
        b.alt(port, ctl[k], ALT_BUS[k], ALT_NP[k], ALT_PF[k]);
    }
}

pub const EN: u16 = EXT_ALT_EN;
const R0: u16 = 0x1200; // a requester inside the alternate bus range of port 0 (bus 0x12)
const OUT_BUS: u16 = 0x0200; // device 0's own bus (2)

fn io_win(b: &mut Bench, port: Option<usize>, base: u32, limit: u32) {
    b.io(port, base, limit);
}

/// VGA: the Upstream Port and Downstream Port 0 with VGA Enable (and 16-bit decode if `v16`).
fn vga_prog(b: &mut Bench, v16: bool) {
    let bc = (BC_VGA | if v16 { BC_VGA16 } else { 0 }) as u32;
    b.wr(None, 0x3C, bc << 16);
    b.wr(Some(0), 0x3C, bc << 16);
}

fn isa_prog(b: &mut Bench) {
    b.wr(None, 0x3C, (BC_ISA as u32) << 16);
    b.wr(Some(0), 0x3C, (BC_ISA as u32) << 16);
}

fn viol_setup(b: &mut Bench) {
    b.acs(0, SV);
}

fn viol(b: &mut Bench, posted: bool) -> UpDid {
    b.up(0, 0x5000_0000, 0, RID1, posted)
}

pub fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = vec![];
    macro_rules! case {
        ($fault:expr, $rule:expr, $arm:expr, $setup:expr, $event:expr) => {
            v.push(Case { fault: $fault, rule: $rule, arm: $arm, setup: $setup, event: $event })
        };
    }
    // ---- CXL-SW13: the alternate memory windows
    case!("alt_ignore_enable", Rule::SwAltMem, |b| b.sw.f.alt_ignore_enable = true, |b| alt_prog(b, [0, 0, 0]), |b| {
        let d = b.mem(0xC000_0100);
        b.exp("alternate windows decode nothing while disabled", d, MemRoute::Ur);
    });
    case!("alt_needs_mse", Rule::SwAltMem, |b| b.sw.f.alt_needs_mse = true, |b| {
        alt_prog(b, [EN, EN, EN]);
        b.wr(None, 0x04, 5);
        b.wr(Some(0), 0x04, 5);
    }, |b| {
        let d = b.mem(0xC000_0100);
        b.exp("alternate window decodes regardless of Memory Space Enable", d, MemRoute::Down(0));
    });
    case!("alt_wrong_port", Rule::SwAltMem, |b| b.sw.f.alt_wrong_port = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.mem(0xC000_0100);
        b.exp("alternate hit on its port", d, MemRoute::Down(0));
    });
    case!("alt_limit_exclusive", Rule::SwAltMem, |b| b.sw.f.alt_limit_exclusive = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.mem(0xC00F_FFFC);
        b.exp("Address[19:0] of the alternate limit are F FFFFh", d, MemRoute::Down(0));
    });
    // ---- CXL-SW14: the alternate bus range
    case!("alt_bus_ignore_enable", Rule::SwAltBus, |b| b.sw.f.alt_bus_ignore_enable = true, |b| alt_prog(b, [0, 0, 0]), |b| {
        let d = b.cfg_req(true, 0x12, 0);
        b.exp("the alternate bus decoder is disabled", d, CfgRoute::Ur);
    });
    case!("alt_bus_exclusive", Rule::SwAltBus, |b| b.sw.f.alt_bus_exclusive = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.cfg_req(true, 0x17, 0);
        b.exp("the alternate bus limit is inclusive", d, CfgRoute::Down(0, false));
    });
    case!("alt_bus_as_type0", Rule::SwAltBus, |b| b.sw.f.alt_bus_as_type0 = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.cfg_req(true, 0x12, 0);
        b.exp("forwarded as a Type 1 request", d, CfgRoute::Down(0, false));
    });
    // ---- CXL-SW15: Alt BME
    case!("alt_bme_ignored", Rule::SwAltBme, |b| b.sw.f.alt_bme_ignored = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.up(0, 0x5000_0000, 0, R0, true);
        b.exp("Alt BME = 0 rejects the requester inside the alternate bus range", d, UpDid::Ur(None));
    });
    case!("alt_bme_everywhere", Rule::SwAltBme, |b| b.sw.f.alt_bme_everywhere = true, |b| alt_prog(b, [EN, EN, EN]), |b| {
        let d = b.up(0, 0x5000_0000, 0, RID0, true);
        b.exp("a requester outside the alternate bus range follows Bus Master Enable", d, UpDid::Up);
    });
    // ---- CXL-SW16: the DVSEC for Ports registers
    case!("alt_ctl_stuck", Rule::SwAltRegs, |b| b.sw.f.alt_ctl_stuck = true, |_| {}, |b| {
        b.wr(Some(0), DVSEC_OFF + 0xC, (EXT_ALT_EN | EXT_ALT_BME) as u32);
        let r = b.rd(Some(0), DVSEC_OFF + 0xC);
        b.exp("Port Control Extensions bits 2 and 3 are read-write", r, (EXT_ALT_EN | EXT_ALT_BME) as u32);
    });
    case!("alt_nibble_rw", Rule::SwAltRegs, |b| b.sw.f.alt_nibble_rw = true, |_| {}, |b| {
        b.wr(Some(0), DVSEC_OFF + 0x10, 0xFFFF_FFFF);
        let r = b.rd(Some(0), DVSEC_OFF + 0x10);
        b.exp("the low nibble of the alternate base is RsvdP", r, 0xFFF0_FFF0);
    });
    // ---- CXL-SW10: Bridge Control, CXL-SW5: a Downstream Port's BAR
    case!("bridge_ctl_stuck", Rule::SwWinRegs, |b| b.sw.f.bridge_ctl_stuck = true, |_| {}, |b| {
        b.wr(Some(0), 0x3C, 0x001F << 16);
        let r = b.rd(Some(0), 0x3C);
        b.exp("Bridge Control bits 0..4 are read-write", r, 0x001F << 16);
    });
    case!("dsp_bar_forwards", Rule::SwMemRoute, |b| b.sw.f.dsp_bar_forwards = true, |b| b.bar(Some(0), 0xA002_0000), |b| {
        let d = b.mem(0xA002_0040);
        b.exp("a request in the BAR of a Downstream Port is its own", d, MemRoute::Dsp(0));
    });
    // ---- CXL-SW17: ISA Enable, CXL-SW18: VGA Enable
    case!("isa_ignored", Rule::SwIsaRoute, |b| b.sw.f.isa_ignored = true, isa_prog, |b| {
        let d = b.io_req(0x1500);
        b.exp("ISA Enable blocks the last 768 bytes of each 1 KB downstream", d, IoRoute::Ur);
    });
    case!("isa_blocks_low", Rule::SwIsaRoute, |b| b.sw.f.isa_blocks_low = true, isa_prog, |b| {
        let d = b.io_req(0x1004);
        b.exp("ISA Enable forwards the first 256 bytes of each 1 KB", d, IoRoute::Down(0));
    });
    case!("isa_up_ignored", Rule::SwIsaRoute, |b| b.sw.f.isa_up_ignored = true, |b| {
        isa_prog(b);
        io_win(b, Some(1), 0x2000, 0x2FFF);
    }, |b| {
        let d = b.up_io(0, 0x2500, RID0, false);
        b.exp("ISA addresses are forwarded Upstream from the secondary side", d, UpDid::Up);
    });
    case!("vga_ignored", Rule::SwVgaRoute, |b| b.sw.f.vga_ignored = true, |b| vga_prog(b, false), |b| {
        let d = b.mem(0xA_0040);
        b.exp("VGA Enable forwards the legacy video memory", d, MemRoute::Down(0));
    });
    case!("vga_ignores_mse", Rule::SwVgaRoute, |b| b.sw.f.vga_ignores_mse = true, |b| {
        vga_prog(b, false);
        b.wr(Some(0), 0x04, 5);
    }, |b| {
        let d = b.mem(0xA_0040);
        b.exp("VGA forwarding is qualified by Memory Space Enable", d, MemRoute::Ur);
    });
    case!("vga16_ignored", Rule::SwVgaRoute, |b| b.sw.f.vga16_ignored = true, |b| vga_prog(b, true), |b| {
        let d = b.io_req(0x07B4);
        b.exp("VGA 16-bit Decode requires Address[15:10] = 0", d, IoRoute::Ur);
    });
    // ---- CXL-AC10 .. AC14: ACS Enhanced Capability, Messages
    case!("iob_ignored", Rule::AcsIoBlock, |b| b.sw.fa.iob_ignored = true, |b| {
        b.enhance(0, true, true);
        b.acs(0, IOB);
    }, |b| {
        let d = b.up_io(0, 0x5000, RID0, false);
        b.exp("I/O Request Blocking", d, UpDid::Viol(Some(4)));
    });
    case!("dsp_mta_ignored", Rule::AcsDspMta, |b| b.sw.fa.dsp_mta_ignored = true, |b| {
        b.enhance(1, true, true);
        b.bar(Some(0), 0xA002_0000);
        b.acs(1, 1 << 8);
    }, |b| {
        let d = b.up(1, 0xA002_0040, 0, RID1, true);
        b.exp("DSP Memory Target Access: blocked", d, UpDid::Viol(None));
    });
    case!("dsp_mta_ignored", Rule::AcsDspMta, |b| b.sw.fa.dsp_mta_ignored = true, |b| {
        b.enhance(1, true, true);
        b.bar(Some(0), 0xA002_0000);
        b.acs(1, 2 << 8);
    }, |b| {
        let d = b.up(1, 0xA002_0040, 0, RID1, true);
        b.exp("DSP Memory Target Access: redirected", d, UpDid::Up);
    });
    case!("dsp_mta_block_redirects", Rule::AcsDspMta, |b| b.sw.fa.dsp_mta_block_redirects = true, |b| {
        b.enhance(1, true, true);
        b.bar(Some(0), 0xA002_0000);
        b.acs(1, 1 << 8);
    }, |b| {
        let d = b.up(1, 0xA002_0040, 0, RID1, true);
        b.exp("DSP Memory Target Access: blocked is a violation", d, UpDid::Viol(None));
    });
    case!("usp_mta_ignored", Rule::AcsUspMta, |b| b.sw.fa.usp_mta_ignored = true, |b| {
        b.enhance(0, true, true);
        b.wr(None, 0x10, 0xB000_0000);
        b.acs(0, 2 << 10);
    }, |b| {
        let d = b.up(0, 0xB000_0040, 0, RID0, true);
        b.exp("USP Memory Target Access: redirected", d, UpDid::Up);
    });
    case!("usp_mta_ignored", Rule::AcsUspMta, |b| b.sw.fa.usp_mta_ignored = true, |b| {
        b.enhance(0, true, true);
        b.wr(None, 0x10, 0xB000_0000);
        b.acs(0, 1 << 10);
    }, |b| {
        let d = b.up(0, 0xB000_0040, 0, RID0, true);
        b.exp("USP Memory Target Access: blocked", d, UpDid::Viol(None));
    });
    case!("urr_ignored", Rule::AcsUnclaimed, |b| b.sw.fa.urr_ignored = true, |b| {
        b.np(None, 0xA000_0000, 0xA02F_FFFF);
        b.enhance(0, true, true);
    }, |b| {
        let d = b.up(0, 0xA020_0040, 0, RID0, false);
        b.exp("Unclaimed Request Redirect clear: Unsupported Request", d, UpDid::Ur(Some(1)));
    });
    case!("urr_always_ur", Rule::AcsUnclaimed, |b| b.sw.fa.urr_always_ur = true, |b| {
        b.np(None, 0xA000_0000, 0xA02F_FFFF);
        b.enhance(0, true, true);
        b.acs(0, URR);
    }, |b| {
        let d = b.up(0, 0xA020_0040, 0, RID0, false);
        b.exp("Unclaimed Request Redirect set: forwarded Upstream", d, UpDid::Up);
    });
    case!("msg_sv_ignored", Rule::AcsMsgSrcVal, |b| b.sw.fa.msg_sv_ignored = true, viol_setup, |b| {
        let d = b.msg(0, RID1);
        b.exp("Source Validation covers Upstream Messages", d, UpDid::Viol(None));
    });
    // ---- CXL-AC19 .. AC21: AER logging of the ACS Violation
    case!("aer_no_ues", Rule::AerStatus, |b| b.sw.fa.aer_no_ues = true, viol_setup, |b| {
        viol(b, true);
        let r = b.rd(Some(0), AER_OFF + 4);
        b.exp("ACS Violation Status", r, UE_ACS);
    });
    case!("aer_np_no_ces", Rule::AerStatus, |b| b.sw.fa.aer_np_no_ces = true, viol_setup, |b| {
        viol(b, false);
        let r = b.rd(Some(0), AER_OFF + 0x10);
        b.exp("Advisory Non-Fatal Error Status", r, CE_ANF);
    });
    case!("aer_ignores_cem", Rule::AerStatus, |b| b.sw.fa.aer_ignores_cem = true, viol_setup, |b| {
        viol(b, false);
        let r = b.rd(Some(0), AER_OFF + 4);
        b.exp("the Advisory Non-Fatal Error Mask stops the processing", r, 0);
    });
    case!("aer_logs_masked", Rule::AerHeader, |b| b.sw.fa.aer_logs_masked = true, |b| {
        viol_setup(b);
        b.wr(Some(0), AER_OFF + 8, UE_ACS);
    }, |b| {
        viol(b, true);
        let r = b.rd(Some(0), AER_OFF + 0x18);
        b.exp("a masked error is not recorded", r, 0);
    });
    case!("aer_hdr_overwrite", Rule::AerHeader, |b| b.sw.fa.aer_hdr_overwrite = true, |b| {
        viol_setup(b);
        viol(b, true);
    }, |b| {
        b.up(0, 0x5000_1000, 0, RID1, true);
        let r = b.rd(Some(0), AER_OFF + 0x24);
        b.exp("the first logged header stays while the First Error Pointer is valid", r, 0x5000_0000);
    });
    case!("aer_hdr_wrong", Rule::AerHeader, |b| b.sw.fa.aer_hdr_wrong = true, viol_setup, |b| {
        viol(b, true);
        let r = b.rd(Some(0), AER_OFF + 0x20);
        b.exp("Header Log DW1 holds the Requester ID", r, (RID1 as u32) << 16 | 0xF);
    });
    case!("aer_w1c_ignored", Rule::AerRegs, |b| b.sw.fa.aer_w1c_ignored = true, |b| {
        viol_setup(b);
        viol(b, true);
    }, |b| {
        b.wr(Some(0), AER_OFF + 4, UE_ACS);
        let r = b.rd(Some(0), AER_OFF + 4);
        b.exp("ACS Violation Status is RW1CS", r, 0);
    });
    case!("aer_mask_stuck", Rule::AerRegs, |b| b.sw.fa.aer_mask_stuck = true, |_| {}, |b| {
        b.wr(Some(0), AER_OFF + 8, UE_ACS);
        let r = b.rd(Some(0), AER_OFF + 8);
        b.exp("ACS Violation Mask is RWS", r, UE_ACS);
    });
    let _ = (acs::OFF, OUT_BUS);
    v
}

/// The negative of a round-6 switch rule: the case with the fault, whose checker must report exactly this rule.
pub fn sw_neg2(rule: Rule) -> Vec<&'static str> {
    let c = cases().into_iter().find(|c| c.rule == rule).unwrap_or_else(|| panic!("no case for {rule:?}"));
    run(&c, Some(&c)).0
}

/// Run the case `c` with the fault of `with` armed (None: intact switch): the ids, the time of the first violation and the time of the last event.
pub fn run(c: &Case, with: Option<&Case>) -> (Vec<&'static str>, Option<periph::Ps>, periph::Ps, Vec<String>) {
    let mut b = Bench::standard();
    (c.setup)(&mut b);
    assert!(b.clean(), "{}: setup is not clean: {:?}", c.fault, b.ids());
    b.strict = with.is_none();
    if let Some(w) = with {
        (w.arm)(&mut b);
    }
    (c.event)(&mut b);
    (b.ids(), b.first_t(), b.t, b.bad.clone())
}
