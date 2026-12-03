// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two ports back to back at the Flex Bus link interface: training, ARB/MUX Active, link layer initialisation and traffic in 68B, standard 256B and LOpt 256B flit modes,
//! every checker attached (zero violations).

use cxl::flex::*;
use cxl::msg::*;
use cxl::port::*;
use pcie_flit::tlp::FmTlp;

const CAPS: u32 = bits::IO | bits::MEM | bits::CACHE | bits::CXL68 | bits::LOPT;

fn pair(pcie_flit: bool, lopt: bool) -> PortPair {
    let mut caps = CAPS;
    if !lopt {
        caps &= !bits::LOPT;
    }
    let ctx = Ctx { pcie_flit, ..Ctx::default() };
    PortPair::new(PortCfg::new(Dir::Dn, caps, ctx), PortCfg::new(Dir::Up, caps, ctx))
}

fn data(seed: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = seed.wrapping_mul(13).wrapping_add(i as u8);
    }
    d
}

fn clean(p: &PortPair) {
    let v = p.mon.violations();
    assert!(v.is_empty(), "{:?}", &v[..v.len().min(6)]);
}

#[test]
fn trains_and_activates_in_every_flit_mode() {
    for (pf, lo) in [(false, false), (true, false), (true, true)] {
        let mut p = pair(pf, lo);
        assert!(p.run_until(20000, |p| p.link_active()), "pcie_flit={pf} lopt={lo}: dn {:?} up {:?} am {:?} {:?}", p.dn.st, p.up.st, p.dn.am.v, p.up.am.v);
        p.run(500);
        clean(&p);
        let m = p.dn.mode.expect("mode");
        assert_eq!(m.flit.is_256(), pf);
        assert_eq!(m.flit == FlitMode::Lopt256, lo);
    }
}

#[test]
fn cachemem_traffic_in_every_flit_mode() {
    for (pf, lo) in [(false, false), (true, false), (true, true)] {
        let mut p = pair(pf, lo);
        assert!(p.run_until(20000, |p| p.link_active()));
        // wait for the link layers to initialise (credits)
        p.run(3000);
        let f256 = pf;
        let mut got = vec![];
        let mut sent = 0u16;
        for _ in 0..40000 {
            if sent < 64 && p.dn.am.can_send(1) {
                let mut m = Msg::new(Kind::M2sReq);
                m.op = cxl::tl::opc::MEM_RD;
                m.mf = cxl::tl::opc::MF_NOOP;
                m.snp = cxl::tl::opc::SNPT_CUR;
                m.id = sent;
                m.addr = 0x1000 + 64 * sent as u64;
                if f256 { p.dn.ll256.send(m, None) } else { p.dn.ll68.send(m, None) }
                sent += 1;
            }
            p.step();
            loop {
                let r = if f256 { p.up.ll256.recv() } else { p.up.ll68.recv() };
                let Some((m, _)) = r else { break };
                let mut d = Msg::new(Kind::S2mDrs);
                d.id = m.id;
                if f256 { p.up.ll256.send(d, Some(data(m.id as u8))) } else { p.up.ll68.send(d, Some(data(m.id as u8))) }
            }
            loop {
                let r = if f256 { p.dn.ll256.recv() } else { p.dn.ll68.recv() };
                let Some((m, dd)) = r else { break };
                got.push((m.id, dd.expect("data")));
            }
            if got.len() == 64 {
                break;
            }
        }
        assert_eq!(got.len(), 64, "pcie_flit={pf} lopt={lo}");
        for (id, d) in &got {
            assert_eq!(*d, data(*id as u8));
        }
        p.run(2000);
        clean(&p);
    }
}

#[test]
fn cxl_io_tlps_over_256b_flits() {
    let mut p = pair(true, false);
    assert!(p.run_until(20000, |p| p.link_active()));
    let t = FmTlp::cfg_request(0x0100, 5, 0x0200, 0x40, false, None, 0xF, None);
    p.dn.send_tlp(&t);
    let w = FmTlp::mem_write(0x0100, 9, 0x1_0000_0040, &[1, 2, 3, 4, 5, 6, 7, 8], 0xF, 0xF);
    p.dn.send_tlp(&w);
    p.run(2000);
    let a = p.up.recv_tlp().expect("cfg read");
    assert_eq!(a.encode().unwrap(), t.encode().unwrap());
    let b = p.up.recv_tlp().expect("mem write");
    assert_eq!(b.encode().unwrap(), w.encode().unwrap());
    clean(&p);
}
