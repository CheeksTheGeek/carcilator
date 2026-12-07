// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative scenarios of the link IDE rules (CXL-ID1 .. ID4): two full ports in 68B Flit mode run CXL.mem reads with IDE on; one transmitter carries the defect. The monitor's
//! decrypting mirrors (`llchk`) judge the stream.
#![allow(dead_code)]

use cxl::Rule;
use cxl::flex::*;
use cxl::ide::IdeMode;
use cxl::msg::*;
use cxl::port::*;

pub fn ide_ids(mode: IdeMode, refresh: Option<u64>, f: impl Fn(&mut PortPair)) -> Vec<&'static str> {
    let caps = bits::IO | bits::MEM | bits::CACHE | bits::CXL68;
    let ctx = Ctx { pcie_flit: false, ..Ctx::default() };
    let mut cd = PortCfg::new(Dir::Dn, caps, ctx);
    let mut cu = PortCfg::new(Dir::Up, caps, ctx);
    cd.ide = Some(mode);
    cu.ide = Some(mode);
    let mut p = PortPair::new(cd, cu);
    p.dn.pf.ide_refresh_after = refresh;
    p.up.pf.ide_refresh_after = refresh;
    f(&mut p);
    assert!(p.run_until(20000, |p| p.link_active()));
    p.run(3000);
    let mut sent = 0u16;
    let mut got = 0;
    for _ in 0..40000 {
        if sent < 64 && p.dn.am.can_send(1) {
            let mut m = Msg::new(Kind::M2sReq);
            m.op = cxl::tl::opc::MEM_RD;
            m.mf = cxl::tl::opc::MF_NOOP;
            m.snp = cxl::tl::opc::SNPT_CUR;
            m.id = sent;
            m.addr = 0x1000 + 64 * sent as u64;
            p.dn.ll68.send(m, None);
            sent += 1;
        }
        p.step();
        while let Some((m, _)) = p.up.ll68.recv() {
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            p.up.ll68.send(d, Some([m.id as u8; 64]));
        }
        while p.dn.ll68.recv().is_some() {
            got += 1;
        }
        if got == 64 || !p.mon.ids().is_empty() && sent == 64 {
            break;
        }
    }
    p.run(3000);
    if std::env::var("CXL_DEBUG").is_ok() {
        for v in p.mon.violations() {
            eprintln!("DBG {} {}", v.0.id(), v.2);
        }
    }
    p.mon.ids()
}

pub fn ide_neg(rule: Rule) -> Vec<&'static str> {
    use cxl::ide::IdeTxFaults;
    match rule {
        Rule::IdeMac => ide_ids(IdeMode::Containment, None, |p| p.up.pf.ide = IdeTxFaults { bad_mac: Some(1), ..Default::default() }),
        Rule::IdeEpoch => ide_ids(IdeMode::Containment, None, |p| p.up.pf.ide = IdeTxFaults { empty_tmac: true, ..Default::default() }),
        Rule::IdeMacWindow => ide_ids(IdeMode::Containment, None, |p| p.up.pf.ide = IdeTxFaults { late_mac: Some(1), ..Default::default() }),
        Rule::IdeKeyRefresh => {
            let a = ide_ids(IdeMode::Containment, Some(12), |p| p.up.pf.ide = IdeTxFaults { no_idle: true, ..Default::default() });
            let b = ide_ids(IdeMode::Containment, Some(12), |p| p.up.pf.ide = IdeTxFaults { start_mid_epoch: true, ..Default::default() });
            assert_eq!(a, b, "both defects are reported as CXL-ID4 alone");
            a
        }
        _ => unreachable!("not a link IDE rule: {rule:?}"),
    }
}
