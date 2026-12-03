//! Exploration: which rules does each named fault trip when the faulty side is the device / the host (printed, not asserted).
use cxl::faults::*;
use cxl::flex::*;
use cxl::msg::*;
use cxl::port::*;

fn run(name: &str, on_dev: bool, f256: bool) -> Vec<&'static str> {
    let caps = bits::IO | bits::MEM | bits::CACHE | bits::CXL68;
    let ctx = Ctx { pcie_flit: f256, ..Ctx::default() };
    let mut dn = PortCfg::new(Dir::Dn, caps, ctx);
    let mut up = PortCfg::new(Dir::Up, caps, ctx);
    if on_dev {
        apply_cfg(name, &mut up);
    } else {
        apply_cfg(name, &mut dn);
    }
    let mut p = PortPair::new(dn, up);
    if on_dev {
        apply_port(name, &mut p.up);
    } else {
        apply_port(name, &mut p.dn);
    }
    let _ = p.run_until(20000, |p| p.link_active());
    p.run(3000);
    let mut sent = 0u16;
    for _ in 0..20000 {
        if sent < 32 && p.dn.am.can_send(1) {
            let mut m = Msg::new(Kind::M2sReq);
            m.op = cxl::tl::opc::MEM_RD;
            m.mf = cxl::tl::opc::MF_NOOP;
            m.snp = cxl::tl::opc::SNPT_CUR;
            m.id = sent;
            m.addr = 0x1000 + 64 * sent as u64;
            if f256 {
                p.dn.ll256.send(m, None)
            } else {
                p.dn.ll68.send(m, None)
            }
            sent += 1;
        }
        p.step();
        loop {
            let r = if f256 { p.up.ll256.recv() } else { p.up.ll68.recv() };
            let Some((m, _)) = r else { break };
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            if f256 {
                p.up.ll256.send(d, Some([1; 64]))
            } else {
                p.up.ll68.send(d, Some([1; 64]))
            }
        }
        loop {
            let r = if f256 { p.dn.ll256.recv() } else { p.dn.ll68.recv() };
            if r.is_none() {
                break;
            }
        }
    }
    p.run(2000);
    p.mon.ids()
}

#[test]
fn scan() {
    for n in NAMES {
        for on_dev in [true, false] {
            for f256 in [false, true] {
                println!("SCAN {n} dev={on_dev} f256={f256}: {:?}", run(n, on_dev, f256));
            }
        }
    }
}
