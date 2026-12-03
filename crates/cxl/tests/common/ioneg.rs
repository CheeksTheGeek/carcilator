// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io scenarios: the host enumerates a configuration-space model of a CXL device and the CXL.io checker judges the reads and writes.
#![allow(dead_code)]

use cxl::cfg::*;
use cxl::flex::{Dir, bits};
use cxl::iochk::*;
use cxl::{Reporter, Rule};
use pcie_flit::tlp::FmTlp;

pub const T0: u64 = 1_000_000;
pub const MS: u64 = 1_000_000_000;

pub struct Host {
    pub cfg: CxlCfg,
    pub chk: IoChecker,
    pub t: u64,
}

impl Host {
    pub fn new(ty: DevType, f: CfgFaults) -> Host {
        let cfg = CxlCfg::new(CxlCfgParams::new(ty), f);
        let mut h = Host { cfg, chk: IoChecker::new(), t: T0 };
        h.chk.cm_function = true;
        h.reset();
        h
    }

    fn sync(&mut self) {
        self.cfg.now = self.t;
        self.chk.r.now = self.t;
    }

    pub fn reset(&mut self) {
        self.sync();
        self.cfg.conventional_reset(self.t);
        self.chk.feed(IoEv::Reset(true));
    }

    pub fn rd(&mut self, off: u16) -> u32 {
        self.sync();
        let v = self.cfg.read32(off);
        self.chk.feed(IoEv::CfgRd(off, v));
        v
    }

    pub fn wr(&mut self, off: u16, v: u32, be: u8) {
        self.sync();
        self.cfg.write32(off, v, be);
        self.chk.feed(IoEv::CfgWr(off, v, be));
    }

    /// Walk the extended capability list of function 0 and read every register the checker judges.
    pub fn enumerate(&mut self) {
        self.rd(0x00);
        self.rd(0x08);
        let mut at = 0x100u16;
        let mut guard = 0;
        while at != 0 && guard < 8 {
            let h = self.rd(at);
            self.rd(at + 4);
            self.rd(at + 8);
            let next = (h >> 20) as u16;
            let id = self.cfg.read32(at + 8) & 0xFFFF;
            match id as u16 {
                DVSEC_ID_DEVICE => {
                    for r in [0x0C, 0x10, 0x14, 0x18, 0x1C] {
                        self.rd(at + r);
                    }
                }
                DVSEC_ID_FLEXBUS => {
                    self.rd(at + 0x0C);
                }
                DVSEC_ID_LOCATOR => {
                    // BAR sizing first so the block-in-BAR rule has the size
                    self.wr(0x10, 0xFFFF_FFFF, 0xF);
                    self.wr(0x14, 0xFFFF_FFFF, 0xF);
                    self.rd(0x10);
                    self.rd(0x14);
                    self.wr(0x10, 0, 0xF);
                    self.wr(0x14, 0, 0xF);
                    for k in 0..3u16 {
                        self.rd(at + 0x0C + 8 * k);
                        self.rd(at + 0x10 + 8 * k);
                    }
                }
                _ => {}
            }
            at = next;
            guard += 1;
        }
        self.chk.feed(IoEv::Enumerated);
    }

    pub fn advance(&mut self, ps: u64) {
        self.t += ps;
    }
}

pub fn adv_of(ctrl: u16) -> u32 {
    let mut a = 0;
    if ctrl & flex::CTL_CACHE != 0 {
        a |= bits::CACHE;
    }
    if ctrl & flex::CTL_MEM != 0 {
        a |= bits::MEM;
    }
    if ctrl & flex::CTL_68B_VH != 0 {
        a |= bits::CXL68;
    }
    if ctrl & flex::CTL_LOPT != 0 {
        a |= bits::LOPT;
    }
    if ctrl & flex::CTL_PBR != 0 {
        a |= bits::PBR;
    }
    a
}

pub fn ids(h: &Host) -> Vec<&'static str> {
    h.chk.r.ids()
}

pub fn io_neg(rule: Rule) -> Vec<&'static str> {
    let ty = DevType::Type2;
    let mut f = CfgFaults::default();
    let late = 1_500 * MS;
    match rule {
        Rule::DevDvsecHeader => f.wrong_dvsec_vendor = true,
        Rule::IoCapable => f.io_capable_zero = true,
        Rule::HdmCount => f.hdm_count_zero = true,
        Rule::ViralCapable => f.viral_capable_zero = true,
        Rule::CacheWbInvCapable => f.wb_inv_missing = true,
        Rule::FlexDvsecHeader => f.flex_rev_zero = true,
        Rule::LocatorHeader => f.locator_wrong_id = true,
        Rule::LocatorBlockOnce => f.locator_duplicate = true,
        Rule::LocatorFields => f.locator_reserved_bits = true,
        Rule::LocatorEmpty => f.locator_empty_nonzero = true,
        Rule::BlockInBar => f.block_outside_bar = true,
        Rule::Func0Dvsecs => f.no_func0_locator = true,
        Rule::ClassHwInit => f.bad_class_hwinit = true,
        _ => {}
    }
    let mut h = Host::new(if rule == Rule::ClassHwInit { DevType::Type3 } else { ty }, f);
    match rule {
        Rule::DevDvsecHeader
        | Rule::IoCapable
        | Rule::HdmCount
        | Rule::ViralCapable
        | Rule::CacheWbInvCapable
        | Rule::FlexDvsecHeader
        | Rule::LocatorHeader
        | Rule::LocatorBlockOnce
        | Rule::LocatorFields
        | Rule::LocatorEmpty
        | Rule::BlockInBar
        | Rule::Func0Dvsecs
        | Rule::ClassHwInit => {
            h.advance(10 * MS);
            h.enumerate();
        }
        Rule::IoEnableReadsOne => {
            h.cfg.f.io_enable_writable = true;
            h.advance(MS);
            h.enumerate();
            h.wr(OFF_DEV_DVSEC + dev::CTRL, 0, 0x3);
            h.rd(OFF_DEV_DVSEC + dev::CTRL);
        }
        Rule::ConfigLock => {
            h.cfg.f.lock_ignored = true;
            h.advance(MS);
            h.enumerate();
            h.wr(OFF_DEV_DVSEC + dev::CTRL, dev::CTL_CACHE_EN as u32 | 2, 0x3);
            h.rd(OFF_DEV_DVSEC + dev::CTRL);
            h.wr(OFF_DEV_DVSEC + dev::LOCK, 1, 0x3);
            h.wr(OFF_DEV_DVSEC + dev::CTRL, dev::CTL_MEM_EN as u32 | 2, 0x3);
            h.rd(OFF_DEV_DVSEC + dev::CTRL);
        }
        Rule::LockReset => {
            h.cfg.f.lock_survives_reset = true;
            h.advance(MS);
            h.enumerate();
            h.wr(OFF_DEV_DVSEC + dev::LOCK, 1, 0x3);
            h.rd(OFF_DEV_DVSEC + dev::LOCK);
            h.reset();
            h.rd(OFF_DEV_DVSEC + dev::LOCK);
        }
        Rule::Control2Strobes => {
            h.cfg.f.strobe_reads_one = true;
            h.advance(MS);
            h.enumerate();
        }
        Rule::CacheInvalidRead => {
            h.cfg.f.cache_invalid_stuck = true;
            h.advance(MS);
            h.enumerate();
        }
        Rule::ResetStatusClear => {
            h.cfg.f.reset_status_not_cleared = true;
            h.advance(MS);
            h.enumerate();
            h.wr(OFF_DEV_DVSEC + dev::CTRL2, dev::C2_RESET as u32, 0x3);
            h.cfg.cxl_reset_done();
            h.wr(OFF_DEV_DVSEC + dev::CTRL2, 0, 0x3);
            h.wr(OFF_DEV_DVSEC + dev::CTRL2, dev::C2_RESET as u32, 0x3);
            h.rd(OFF_DEV_DVSEC + dev::CTRL2);
        }
        Rule::InfoValid1s => {
            h.cfg.f.info_valid_late = true;
            h.advance(late);
            h.enumerate();
        }
        Rule::PmInit100ms => {
            h.cfg.f.pm_init_late = true;
            h.advance(MS);
            h.enumerate();
            h.cfg.link_up(h.t);
            h.chk.feed(IoEv::LinkUp);
            h.advance(150 * MS);
            h.rd(OFF_DEV_DVSEC + dev::CTRL2);
        }
        Rule::FlexControlSampled => {
            h.cfg.f.flex_ctrl_live = true;
            h.advance(MS);
            h.enumerate();
            h.wr(OFF_FLEX_DVSEC + flex::CTRL, flex::CTL_MEM as u32, 0x3);
            h.cfg.leave_detect();
            h.chk.feed(IoEv::DetectExit);
            // software changes the register after Detect; the device's physical layer must not follow
            h.wr(OFF_FLEX_DVSEC + flex::CTRL, (flex::CTL_MEM | flex::CTL_68B_VH) as u32, 0x3);
            h.chk.feed(IoEv::Detect { adv: adv_of(h.cfg.flex_ctrl_effective()) });
        }
        Rule::FlexStatusMatches => {
            h.cfg.f.flex_status_wrong = true;
            h.advance(MS);
            h.enumerate();
            h.cfg.set_negotiated(true, true, true, false);
            h.chk.feed(IoEv::Negotiated { cache: true, io: true, mem: true, vh68: false });
            h.rd(OFF_FLEX_DVSEC + flex::CTRL);
        }
        Rule::NoIntx => {
            let t = FmTlp::message(0x0200, 0x20, 4, &[], 0, 0);
            h.chk.feed(IoEv::Tlp(Dir::Up, t.encode().expect("tlp")));
        }
        Rule::PmVdmFormat => {
            // a CXL PM message with a payload of 8 bytes
            let t = FmTlp::message(0x0200, 0x7E, 4, &[1, 2, 3, 4, 5, 6, 7, 8], 0x1E98_0000, 0x0000_0068);
            h.chk.feed(IoEv::Tlp(Dir::Up, t.encode().expect("tlp")));
        }
        Rule::GpfFormat | Rule::GpfBarrier | Rule::GpfResponds | Rule::GpfNoCredit => {
            let gpf = |op: u8, param: u16, gtype: u8| {
                let mut pl = [0u8; 16];
                pl[0] = op;
                pl[2] = param as u8;
                pl[3] = (param >> 8) as u8;
                pl[4] = gtype;
                FmTlp::message(0x0200, 0x7E, 4, &pl, 0x1E98_0000, 0x0000_0068).encode().expect("tlp")
            };
            match rule {
                // a reserved Parameter bit; the same Phase 1 request without it is clean
                Rule::GpfFormat => {
                    let mut ok = IoChecker::new();
                    ok.feed(IoEv::Tlp(Dir::Dn, gpf(6, 1, 2)));
                    assert!(ok.r.is_clean());
                    h.chk.feed(IoEv::Tlp(Dir::Dn, gpf(6, 3, 2)));
                }
                Rule::GpfBarrier => {
                    h.chk.feed(IoEv::Tlp(Dir::Dn, gpf(6, 1, 2)));
                    h.chk.feed(IoEv::Tlp(Dir::Dn, gpf(6, 1, 0)));
                }
                Rule::GpfResponds => {
                    h.chk.r.now = 100;
                    h.chk.feed(IoEv::Tlp(Dir::Dn, gpf(6, 1, 2)));
                    h.chk.r.now = 100 + GPF_TIMEOUT_PS;
                    h.chk.feed(IoEv::Tick);
                    assert!(h.chk.r.is_clean(), "at the timeout");
                    h.chk.r.now = 101 + GPF_TIMEOUT_PS;
                    h.chk.feed(IoEv::Tick);
                }
                _ => {
                    h.chk.feed(IoEv::Tlp(Dir::Dn, gpf(6, 1, 2)));
                    h.chk.feed(IoEv::Tlp(Dir::Up, gpf(0xFE, 0, 0)));
                }
            }
        }
        _ => unreachable!("not a CXL.io rule: {rule:?}"),
    }
    let _ = Reporter::new();
    ids(&h)
}
