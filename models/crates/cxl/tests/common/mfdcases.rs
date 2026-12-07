// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A bench and the cases of the Multi-Function Device rules (CXL-AC15 .. AC18, and CXL-AC9 for the violations of a Function): a device of three Functions with BAR 0 at
//! D000_0000h + 1000h * n, Memory Space Enable set, checked event by event, 1000 ps apart from 1 us.
#![allow(dead_code)]

use cxl::Rule;
use cxl::mfd::*;
use cxl::swref::acs::*;
use periph::Ps;

pub const FN_BASE: u64 = 0xD000_0000;

pub struct MBench {
    pub m: Mfd,
    pub c: MfdChecker,
    pub t: Ps,
    pub strict: bool,
    pub bad: Vec<String>,
}

pub struct MCase {
    pub fault: &'static str,
    pub rule: Rule,
    pub arm: fn(&mut MBench),
    pub setup: fn(&mut MBench),
    pub event: fn(&mut MBench),
}

impl MBench {
    /// `n` Functions with BAR 0 and Memory Space Enable.
    pub fn new(n: usize) -> MBench {
        let mut b = MBench { m: Mfd::new(n), c: MfdChecker::new(n), t: 1_000_000, strict: true, bad: vec![] };
        for g in 0..n {
            b.wr(g, 0x10, (FN_BASE + 0x1000 * g as u64) as u32);
            b.wr(g, 0x04, 6);
        }
        b
    }

    pub fn tick(&mut self) -> Ps {
        self.t += 1000;
        self.t
    }

    pub fn wr(&mut self, g: usize, off: u16, v: u32) {
        self.m.write32(g, off, v);
        self.c.feed(MfdEv::Wr { g, off, val: v });
    }

    pub fn rd(&mut self, g: usize, off: u16) -> u32 {
        let val = self.m.read32(g, off);
        let t = self.tick();
        self.c.feed_at(t, MfdEv::Rd { g, off, val });
        val
    }

    pub fn acs(&mut self, g: usize, ctl: u16) {
        self.wr(g, OFF + 4, (ctl as u32) << 16);
    }

    pub fn ecv(&mut self, g: usize, v: u32) {
        self.wr(g, OFF + 8, v);
    }

    pub fn req(&mut self, src: usize, addr: u64, at: u8, posted: bool) -> MfdDid {
        let did = self.m.request(src, addr, at, posted);
        let t = self.tick();
        self.c.feed_at(t, MfdEv::Req { src, addr, at, posted, did });
        did
    }

    pub fn cpl(&mut self, src: usize, dest: usize, ro: bool) -> MfdDid {
        let did = self.m.completion(src, dest, ro);
        let t = self.tick();
        self.c.feed_at(t, MfdEv::Cpl { src, dest, ro, did });
        did
    }

    pub fn exp<T: std::fmt::Debug + PartialEq>(&mut self, label: &str, got: T, want: T) {
        if self.strict && got != want {
            self.bad.push(format!("{label}: got {got:?}, wanted {want:?}"));
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.c.r.ids()
    }

    pub fn clean(&self) -> bool {
        self.c.r.is_clean()
    }

    pub fn first_t(&self) -> Option<Ps> {
        self.c.r.v.first().map(|v| v.t)
    }
}

/// The address of Function `g`'s BAR (+ `off`).
pub fn fa(g: usize, off: u64) -> u64 {
    FN_BASE + 0x1000 * g as u64 + off
}

pub fn mcases() -> Vec<MCase> {
    let mut v: Vec<MCase> = vec![];
    macro_rules! case {
        ($fault:expr, $rule:expr, $arm:expr, $setup:expr, $event:expr) => {
            v.push(MCase { fault: $fault, rule: $rule, arm: $arm, setup: $setup, event: $event })
        };
    }
    case!("rr_ignored", Rule::AcsMfdReq, |b| b.m.f.rr_ignored = true, |b| b.acs(0, RR), |b| {
        let d = b.req(0, fa(1, 0x40), 0, true);
        b.exp("Request Redirect", d, MfdDid::Up);
    });
    case!("eg_ignored", Rule::AcsMfdReq, |b| b.m.f.eg_ignored = true, |b| {
        b.acs(0, EG);
        b.ecv(0, 1 << 1);
    }, |b| {
        let d = b.req(0, fa(1, 0x40), 0, true);
        b.exp("Egress Control: the bit of Function 1 blocks", d, MfdDid::Viol(None));
    });
    case!("dt_ignored", Rule::AcsMfdReq, |b| b.m.f.dt_ignored = true, |b| b.acs(0, RR | DT), |b| {
        let d = b.req(0, fa(1, 0x40), 2, true);
        b.exp("Direct Translated P2P", d, MfdDid::Fn(1));
    });
    case!("miss_to_fn0", Rule::AcsMfdReq, |b| b.m.f.miss_to_fn0 = true, |_| {}, |b| {
        let d = b.req(1, 0x5000_0000, 0, true);
        b.exp("a Request no Function claims leaves the device", d, MfdDid::Up);
    });
    case!("cr_ignored", Rule::AcsMfdCpl, |b| b.m.f.cr_ignored = true, |b| b.acs(1, CR), |b| {
        let d = b.cpl(1, 2, false);
        b.exp("Completion Redirect", d, MfdDid::Up);
    });
    case!("cr_ignores_ro", Rule::AcsMfdCpl, |b| b.m.f.cr_ignores_ro = true, |b| b.acs(1, CR), |b| {
        let d = b.cpl(1, 2, true);
        b.exp("an RO Completion is routed to the Function", d, MfdDid::Fn(2));
    });
    case!("sv_implemented", Rule::AcsMfdRegs, |b| b.m.f.sv_implemented = true, |_| {}, |b| {
        b.wr(0, OFF + 4, 0xFFFF_0000);
        let r = b.rd(0, OFF + 4);
        b.exp("Source Validation, Translation Blocking and Upstream Forwarding are not implemented", r, 0x006C_086C);
    });
    case!("ecv_own_bit_rw", Rule::AcsMfdRegs, |b| b.m.f.ecv_own_bit_rw = true, |_| {}, |b| {
        b.wr(1, OFF + 8, 0xFF);
        let r = b.rd(1, OFF + 8);
        b.exp("the Function's own bit of the vector is hardwired 0", r, 0xFD);
    });
    case!("viol_no_cpl", Rule::AcsViolation, |b| b.m.f.viol_no_cpl = true, |b| {
        b.acs(0, EG);
        b.ecv(0, 1 << 1);
    }, |b| {
        let d = b.req(0, fa(1, 0x40), 0, false);
        b.exp("Completer Abort", d, MfdDid::Viol(Some(4)));
    });
    case!("viol_no_sta", Rule::AcsViolation, |b| b.m.f.viol_no_sta = true, |b| {
        b.acs(0, EG);
        b.ecv(0, 1 << 1);
    }, |b| {
        b.req(0, fa(1, 0x40), 0, true);
        let r = b.rd(0, 0x04);
        b.exp("Signaled Target Abort", r >> 27 & 1, 1);
    });
    v
}

/// The single-function case (CXL-AC18) has its own bench: a device of one Function.
pub fn single_function_fault_ids() -> Vec<&'static str> {
    let mut b = MBench::new(1);
    b.m.f.single_has_acs = true;
    b.rd(0, OFF);
    b.ids()
}

pub fn mfd_neg(rule: Rule) -> Vec<&'static str> {
    if rule == Rule::AcsSingleFn {
        return single_function_fault_ids();
    }
    let c = mcases().into_iter().find(|c| c.rule == rule).unwrap_or_else(|| panic!("no MFD case for {rule:?}"));
    mrun(&c, Some(&c)).0
}

pub fn mrun(c: &MCase, with: Option<&MCase>) -> (Vec<&'static str>, Option<Ps>, Ps, Vec<String>) {
    let mut b = MBench::new(3);
    (c.setup)(&mut b);
    assert!(b.clean(), "{}: setup is not clean: {:?}", c.fault, b.ids());
    b.strict = with.is_none();
    if let Some(w) = with {
        (w.arm)(&mut b);
    }
    (c.event)(&mut b);
    (b.ids(), b.first_t(), b.t, b.bad.clone())
}
