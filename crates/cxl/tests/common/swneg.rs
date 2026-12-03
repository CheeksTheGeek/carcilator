// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Switch scenarios (CXL-SW*): the checker is fed the events at a switch with one 2-way interleaved decoder (ports 1 and 2).
#![allow(dead_code)]

use cxl::Rule;
use cxl::switch::*;

pub fn sw_neg(rule: Rule) -> Vec<&'static str> {
    let mut sw = Switch::new(vec![1, 2]);
    sw.dec.push(SwDecoder { base: 0x1000_0000, size: 0x1000_0000, ig: 0, iw: 1, targets: [1, 2, 0, 0, 0, 0, 0, 0], committed: true });
    let mut c = SwChecker::new(sw);
    // a clean forward first: chunk 1 of the range goes to port 2
    c.feed(SwEv::UspReq { tag: 1, hpa: 0x1000_0100 });
    c.feed(SwEv::DspReq { tag: 1, port: 2 });
    c.feed(SwEv::DspRsp { tag: 1, port: 2 });
    c.feed(SwEv::UspRsp { tag: 1 });
    assert!(c.r.is_clean(), "{:?}", c.r.ids());
    match rule {
        Rule::SwForwardRoute => {
            c.feed(SwEv::UspReq { tag: 2, hpa: 0x1000_0100 });
            c.feed(SwEv::DspReq { tag: 2, port: 1 });
        }
        Rule::SwResponseTag => {
            c.feed(SwEv::UspReq { tag: 3, hpa: 0x1000_0000 });
            c.feed(SwEv::DspReq { tag: 3, port: 1 });
            c.feed(SwEv::DspRsp { tag: 3, port: 1 });
            c.feed(SwEv::UspRsp { tag: 1003 });
        }
        Rule::SwNoForwardMiss => {
            c.feed(SwEv::UspReq { tag: 4, hpa: 0x9000_0000 });
            c.feed(SwEv::DspReq { tag: 4, port: 1 });
        }
        Rule::SwCfgRoute => {
            use cxl::swcfg::*;
            let mut k = SwCfgChecker::new(2);
            k.feed(SwCfgEv::Program(None, Type1 { pri: 0, sec: 1, sub: 3, ..Default::default() }));
            k.feed(SwCfgEv::Program(Some(0), Type1 { pri: 1, sec: 2, sub: 2, ..Default::default() }));
            k.feed(SwCfgEv::Program(Some(1), Type1 { pri: 1, sec: 3, sub: 3, ..Default::default() }));
            k.feed(SwCfgEv::Req { type1: true, bus: 2, dev: 0, did: CfgRoute::Down(0, true) });
            k.feed(SwCfgEv::Req { type1: true, bus: 3, dev: 0, did: CfgRoute::Down(1, true) });
            assert!(k.r.is_clean(), "{:?}", k.r.ids());
            // bus 5 is in no range: forwarded on port 0 (the defect)
            k.feed(SwCfgEv::Req { type1: true, bus: 5, dev: 0, did: CfgRoute::Down(0, false) });
            return k.r.ids();
        }
        Rule::SwMemRoute | Rule::SwMemMiss => {
            use cxl::swcfg::*;
            let mut k = SwCfgChecker::new(2);
            let t1 = |cmd, base, limit| Type1 { cmd, mem_base: base, mem_limit: limit, ..Default::default() };
            k.feed(SwCfgEv::Program(None, Type1 { bar0: 0xA020_0000, has_bar: true, ..t1(2, 0xA000, 0xA010) }));
            k.feed(SwCfgEv::Program(Some(0), t1(2, 0xA000, 0xA000)));
            k.feed(SwCfgEv::Program(Some(1), t1(2, 0xA010, 0xA010)));
            k.feed(SwCfgEv::MemReq { addr: 0xA000_0100, did: MemRoute::Down(0) });
            k.feed(SwCfgEv::MemReq { addr: 0xA01F_FFFC, did: MemRoute::Down(1) });
            k.feed(SwCfgEv::MemReq { addr: 0xA020_0040, did: MemRoute::Usp });
            k.feed(SwCfgEv::MemReq { addr: 0xB000_0000, did: MemRoute::Ur });
            assert!(k.r.is_clean(), "{:?}", k.r.ids());
            if rule == Rule::SwMemRoute {
                // the window of port 0 contains the address, the switch used port 1
                k.feed(SwCfgEv::MemReq { addr: 0xA000_0100, did: MemRoute::Down(1) });
            } else {
                // in no window: forwarded on port 0 (the defect)
                k.feed(SwCfgEv::MemReq { addr: 0xB000_0000, did: MemRoute::Down(0) });
            }
            return k.r.ids();
        }
        _ => unreachable!("not a switch rule: {rule:?}"),
    }
    c.r.ids()
}
