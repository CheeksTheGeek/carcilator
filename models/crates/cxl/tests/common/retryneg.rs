// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative scenarios of the 256B flit retry rules (CXL-XF15 .. XF19): two full ports run CXL.io traffic over standard 256B flits with the monitor attached; one port carries
//! the defect or the channel corrupts flits beyond what the FEC can correct.
#![allow(dead_code)]

use cxl::Rule;
use cxl::flex::*;
use cxl::port::*;
use pcie_flit::tlp::FmTlp;

pub fn pair256() -> PortPair {
    let caps = bits::IO | bits::MEM | bits::CACHE | bits::CXL68;
    let ctx = Ctx { pcie_flit: true, ..Ctx::default() };
    PortPair::new(PortCfg::new(Dir::Dn, caps, ctx), PortCfg::new(Dir::Up, caps, ctx))
}

/// Queue `n` memory writes at the host and run until the device received them all (or `cycles` passed). Returns how many arrived.
pub fn traffic(p: &mut PortPair, n: u16, cycles: usize) -> usize {
    for i in 0..n {
        let t = FmTlp::mem_write(0x0100, i, 0x1_0000_0000 + 64 * i as u64, &[i as u8; 32], 0xF, 0xF);
        p.dn.send_tlp(&t);
    }
    let mut got = 0;
    for _ in 0..cycles / 100 {
        p.run(100);
        while p.up.recv_tlp().is_some() {
            got += 1;
        }
    }
    got
}

pub fn retry_neg(rule: Rule) -> Vec<&'static str> {
    let mut p = pair256();
    match rule {
        Rule::FlitSeq => {
            p.dn.pf.retry.skip_seq = Some(7);
            assert!(p.run_until(20000, |p| p.link_active()));
            traffic(&mut p, 30, 20000);
        }
        Rule::AckNakFlit => {
            p.up.pf.retry.ack_stale = true;
            assert!(p.run_until(20000, |p| p.link_active()));
            traffic(&mut p, 30, 20000);
        }
        Rule::NakOwed => {
            p.up.pf.retry.no_nak = true;
            assert!(p.run_until(20000, |p| p.link_active()));
            p.run(2000);
            let f = p.frames_sent(0);
            p.corrupt_hard[0].insert(f + 2);
            p.corrupt_hard[0].insert(f + 3);
            traffic(&mut p, 30, 20000);
        }
        Rule::ReplayFlits => {
            p.dn.pf.retry.replay_wrong_order = true;
            assert!(p.run_until(20000, |p| p.link_active()));
            p.run(2000);
            let f = p.frames_sent(0);
            p.corrupt_hard[0].insert(f + 2);
            p.corrupt_hard[0].insert(f + 3);
            traffic(&mut p, 30, 20000);
        }
        Rule::AckOwed => {
            p.up.pf.retry.no_ack = true;
            assert!(p.run_until(20000, |p| p.link_active()));
            traffic(&mut p, 30, 20000);
        }
        _ => unreachable!("not a 256B retry rule: {rule:?}"),
    }
    if std::env::var("CXL_DEBUG").is_ok() {
        for v in p.mon.violations() {
            eprintln!("DBG {} {}", v.0.id(), v.2);
        }
    }
    p.mon.ids()
}
