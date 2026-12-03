// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDM decoder / component register scenarios: the host programs the register model; the checker judges register reads and decode results.
#![allow(dead_code)]

use cxl::Rule;
use cxl::hdm::*;

pub const MS: u64 = 1_000_000_000;
pub const GB: u64 = 1 << 30;

pub struct H {
    pub regs: CompRegs,
    pub chk: HdmChecker,
    pub t: u64,
}

impl H {
    pub fn new(f: HdmFaults) -> H {
        let mut regs = CompRegs::new(4, f);
        regs.coherency = 3;
        H { regs, chk: HdmChecker::new(), t: 1_000 }
    }

    fn sync(&mut self) {
        self.regs.tick(self.t);
        self.chk.r.now = self.t;
    }

    pub fn rd(&mut self, off: u16) -> u32 {
        self.sync();
        let v = self.regs.read32(off);
        self.chk.feed(HdmEv::Rd(off, v));
        v
    }

    pub fn wr(&mut self, off: u16, v: u32) {
        self.sync();
        self.regs.write32(off, v);
        self.chk.feed(HdmEv::Wr(off, v));
    }

    /// Walk the capability array and the HDM capability.
    pub fn walk(&mut self, type3: bool) {
        let h = self.rd(CAP_ARRAY);
        let n = h >> 24;
        for k in 1..=n as u16 {
            self.rd(CAP_ARRAY + 4 * k);
        }
        self.chk.feed(HdmEv::ArrayDone { type3 });
        self.rd(HDM_BASE);
        self.rd(HDM_BASE + 4);
    }

    pub fn dec_off(n: u16, reg: u16) -> u16 {
        HDM_BASE + 0x10 + 0x20 * n + reg
    }

    #[allow(clippy::too_many_arguments)]
    pub fn program(&mut self, n: u16, base: u64, size: u64, ig: u32, iw: u32, isp: u32, loc: bool) {
        self.wr(Self::dec_off(n, 0x00), base as u32 & 0xF000_0000);
        self.wr(Self::dec_off(n, 0x04), (base >> 32) as u32);
        self.wr(Self::dec_off(n, 0x08), size as u32 & 0xF000_0000);
        self.wr(Self::dec_off(n, 0x0C), (size >> 32) as u32);
        let ctrl = ig | iw << C_IW_SHIFT | isp << C_ISP_SHIFT | if loc { C_LOC } else { 0 };
        self.wr(Self::dec_off(n, 0x10), ctrl);
        self.wr(Self::dec_off(n, 0x10), ctrl | C_COMMIT);
    }

    pub fn read_back(&mut self, n: u16) -> u32 {
        for reg in [0x00, 0x04, 0x08, 0x0C] {
            self.rd(Self::dec_off(n, reg));
        }
        self.rd(Self::dec_off(n, 0x10))
    }

    pub fn enable(&mut self) {
        self.wr(HDM_BASE + 4, 2);
    }

    /// A CXL.mem access: the device decodes it, the checker sees HPA, DPA and the miss response.
    pub fn access(&mut self, hpa: u64, write: bool, miss: Option<(bool, bool, bool)>) {
        self.sync();
        let (d, via) = self.regs.decode(hpa);
        let dpa = match d {
            Decode::Dpa(x) => Some(x),
            Decode::Miss => None,
        };
        self.chk.feed(HdmEv::Access { hpa, write, dpa, via_hdm: via, miss_resp: if dpa.is_none() { miss } else { None } });
    }
}

pub fn hdm_neg(rule: Rule) -> Vec<&'static str> {
    let mut f = HdmFaults::default();
    match rule {
        Rule::DecoderCountLimit => f.decoder_count_12 = true,
        Rule::Type3HasHdm | Rule::DevTypeHdm => f.no_hdm_capability = true,
        Rule::DevTypeProtocols => {}
        Rule::CommitChecks => f.commit_ignores_checks = true,
        Rule::CommitTime => f.commit_late = true,
        Rule::LockOnCommit => f.lock_ignored = true,
        Rule::CommitOrder => f.commit_out_of_order = true,
        Rule::ZeroSizeDecoder => f.zero_size_decodes = true,
        Rule::HpaToDpa => f.wrong_dpa = true,
        Rule::LegalInterleave => f.iw_any = true,
        Rule::HdmRsvdBits => f.rsvd_bits_writable = true,
        Rule::DecodeErrorRead => f.miss_returns_zero = true,
        Rule::DecodeErrorWrite => f.miss_write_no_ndr = true,
        Rule::HdmEnableSelects => f.enable_ignored = true,
        Rule::NxmCapable => f.nxm_cap_clear = true,
        Rule::CapArrayHeader => f.bad_array_header = true,
        Rule::MailboxType => f.bad_mailbox_type = true,
        Rule::TargetRangeType => f.wrong_trt = true,
        _ => unreachable!("not a device / HDM rule: {rule:?}"),
    }
    let mut h = H::new(f);
    match rule {
        Rule::DecoderCountLimit | Rule::NxmCapable | Rule::CapArrayHeader => h.walk(true),
        Rule::Type3HasHdm => h.walk(true),
        Rule::DevTypeHdm => {
            h.chk.dev_type = 2;
            h.walk(false);
        }
        Rule::DevTypeProtocols => {
            h.chk.dev_type = 1;
            h.chk.feed(HdmEv::Proto(cxl::msg::Kind::D2hReq));
            h.chk.feed(HdmEv::Proto(cxl::msg::Kind::M2sReq));
        }
        Rule::MailboxType => {
            let v = h.regs.dev_read32(MBOX_BASE);
            h.chk.feed(HdmEv::DevRd(MBOX_BASE, v));
        }
        Rule::CommitChecks => {
            h.walk(true);
            h.program(0, 0x1000_0000, 0x2000_0000, 0, 0, 0, true);
            h.t += MS;
            h.read_back(0);
            // decoder 1 overlaps decoder 0 (base below its limit) with Lock On Commit
            h.program(1, 0x2000_0000, 0x1000_0000, 0, 0, 0, true);
            h.t += MS;
            h.read_back(1);
        }
        Rule::CommitTime => {
            h.walk(true);
            h.program(0, 0x1000_0000, 0x1000_0000, 0, 0, 0, false);
            h.t += 11 * MS;
            h.read_back(0);
        }
        Rule::LockOnCommit => {
            h.walk(true);
            h.program(0, 0x1000_0000, 0x1000_0000, 0, 0, 0, true);
            h.t += MS;
            h.read_back(0);
            // a locked decoder takes a new base
            h.wr(H::dec_off(0, 0x00), 0x4000_0000);
            h.read_back(0);
        }
        Rule::CommitOrder => {
            h.walk(true);
            // decoder 1 committed (Lock On Commit) while decoder 0 never was
            h.program(1, 0x1000_0000, 0x1000_0000, 0, 0, 0, true);
            h.t += MS;
            h.read_back(1);
        }
        Rule::ZeroSizeDecoder => {
            h.walk(true);
            h.enable();
            h.program(0, 0x1000_0000, 0, 0, 0, 0, false);
            h.t += MS;
            h.read_back(0);
            h.access(0x1000_0000, false, None);
        }
        Rule::HpaToDpa => {
            h.walk(true);
            h.enable();
            h.program(0, 0x1000_0000, 0x1000_0000, 1, 1, 0, false);
            h.t += MS;
            h.read_back(0);
            h.access(0x1000_0000 + 0x40, false, None);
        }
        Rule::LegalInterleave => {
            h.walk(true);
            h.program(0, 0x1000_0000, 0x1000_0000, 0, 5, 0, false);
            h.t += MS;
            h.read_back(0);
        }
        Rule::HdmRsvdBits => {
            h.walk(true);
            h.wr(H::dec_off(0, 0x00), 0x1000_0040);
            h.rd(H::dec_off(0, 0x00));
        }
        Rule::DecodeErrorRead => {
            h.walk(true);
            h.enable();
            h.access(0x9000_0000, false, Some((false, false, false)));
        }
        Rule::DecodeErrorWrite => {
            h.walk(true);
            h.enable();
            h.access(0x9000_0000, true, Some((false, false, false)));
        }
        Rule::HdmEnableSelects => {
            h.walk(true);
            h.regs.legacy = Some((0x1000_0000, 0x1000_0000));
            h.enable();
            h.access(0x1000_0000, false, None);
        }
        Rule::TargetRangeType => {
            h.regs.coherency = 1;
            h.walk(true);
            h.wr(H::dec_off(0, 0x10), C_TRT);
            h.wr(H::dec_off(0, 0x10), C_TRT | C_COMMIT);
            h.t += MS;
            h.read_back(0);
        }
        _ => {}
    }
    h.chk.r.ids()
}
