// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A single-level switch with two Type 3 devices: host <-> USP, DSP0 <-> device 0, DSP1 <-> device 1, each link a pair of full ports (Flex Bus training, ARB/MUX, 256B
//! link layer) with every checker attached. The switch routes M2S accesses with its HDM decoder (2-way interleave at 256 B, Target List = ports 1, 2), the devices decode
//! the same range with their own decoders (the interleave bits are removed). Faults: a wrong way (SW1), a forwarded miss (SW3), a changed tag (SW2).

use cxl::flex::*;
use cxl::hdm::{C_COMMIT, C_LOC, C_IW_SHIFT, CompRegs, Decode, HDM_BASE, HdmFaults};
use cxl::msg::*;
use cxl::port::*;
use cxl::switch::*;
use std::collections::HashMap;

pub const SW_CAPS: u32 = bits::IO | bits::MEM | bits::CXL68 | bits::LOPT;
const HPA0: u64 = 0x1000_0000;
const SIZE: u64 = 0x2000_0000;

fn line(addr: u64, salt: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = ((addr >> 6) as u8).wrapping_mul(0x9E).wrapping_add(i as u8 * 7).wrapping_add(salt);
    }
    d
}

struct Dev {
    regs: CompRegs,
    mem: HashMap<u64, [u8; 64]>,
    reads: u32,
    writes: u32,
}

impl Dev {
    fn new() -> Dev {
        let mut regs = CompRegs::new(4, HdmFaults::default());
        let hb = HDM_BASE;
        regs.write32(hb + 4, 2);
        let d = |reg: u16| hb + 0x10 + reg;
        regs.write32(d(0x00), HPA0 as u32);
        regs.write32(d(0x04), 0);
        regs.write32(d(0x08), SIZE as u32 & 0xF000_0000);
        regs.write32(d(0x0C), (SIZE >> 32) as u32);
        regs.write32(d(0x10), C_LOC | 1 << C_IW_SHIFT | C_COMMIT);
        regs.tick(2_000_000_000);
        Dev { regs, mem: HashMap::new(), reads: 0, writes: 0 }
    }

    fn serve(&mut self, p: &mut Port) {
        while let Some((m, d)) = p.ll256.recv() {
            let dpa = match self.regs.decode(m.addr).0 {
                Decode::Dpa(x) => Some(x),
                Decode::Miss => None,
            };
            match m.kind {
                Kind::M2sReq => {
                    self.reads += 1;
                    let mut r = Msg::new(Kind::S2mDrs);
                    r.id = m.id;
                    let data = dpa.and_then(|x| self.mem.get(&x).copied()).unwrap_or([0xFF; 64]);
                    p.ll256.send(r, Some(data));
                }
                Kind::M2sRwd => {
                    self.writes += 1;
                    if let (Some(x), Some(d)) = (dpa, d) {
                        self.mem.insert(x, d);
                    }
                    let mut r = Msg::new(Kind::S2mNdr);
                    r.op = cxl::tl::opc::CMP;
                    r.id = m.id;
                    p.ll256.send(r, None);
                }
                _ => {}
            }
        }
    }
}

struct Topo {
    host: PortPair,
    links: [PortPair; 2],
    sw: Switch,
    chk: SwChecker,
    dev: [Dev; 2],
    got: Vec<(u16, Msg, Option<[u8; 64]>)>,
}

impl Topo {
    fn new(f: SwFaults) -> Topo {
        let mk = || {
            let ctx = Ctx { pcie_flit: true, ..Ctx::default() };
            PortPair::new(PortCfg::new(Dir::Dn, SW_CAPS, ctx), PortCfg::new(Dir::Up, SW_CAPS, ctx))
        };
        let mut sw = Switch::new(vec![1, 2]);
        sw.dec.push(SwDecoder { base: HPA0, size: SIZE, ig: 0, iw: 1, targets: [1, 2, 0, 0, 0, 0, 0, 0], committed: true });
        let chk = SwChecker::new(sw.clone());
        sw.f = f;
        let mut t = Topo { host: mk(), links: [mk(), mk()], sw, chk, dev: [Dev::new(), Dev::new()], got: vec![] };
        for _ in 0..30000 {
            t.step();
            if t.host.link_active() && t.links[0].link_active() && t.links[1].link_active() {
                break;
            }
        }
        assert!(t.host.link_active() && t.links[0].link_active() && t.links[1].link_active(), "links did not come up");
        for _ in 0..4000 {
            t.step();
        }
        t
    }

    fn step(&mut self) {
        self.host.step();
        self.links[0].step();
        self.links[1].step();
        // the switch: requests from the Upstream Port
        while let Some((m, d)) = self.host.up.ll256.recv() {
            if !matches!(m.kind, Kind::M2sReq | Kind::M2sRwd) {
                continue;
            }
            self.chk.feed(SwEv::UspReq { tag: m.id, hpa: m.addr });
            match self.sw.forward(m.addr) {
                Some(port) => {
                    let i = self.sw.dsp_ports.iter().position(|p| *p == port).expect("port");
                    self.chk.feed(SwEv::DspReq { tag: m.id, port });
                    self.links[i].dn.ll256.send(m, d);
                }
                None => {
                    // a miss: the switch answers itself (reads all ones, writes complete)
                    let mut r = Msg::new(if m.kind == Kind::M2sReq { Kind::S2mDrs } else { Kind::S2mNdr });
                    r.id = m.id;
                    if m.kind == Kind::M2sRwd {
                        r.op = cxl::tl::opc::CMP;
                    }
                    self.chk.feed(SwEv::UspRsp { tag: m.id });
                    self.host.up.ll256.send(r, if m.kind == Kind::M2sReq { Some([0xFF; 64]) } else { None });
                }
            }
        }
        // responses from the Downstream Ports
        for i in 0..2 {
            while let Some((m, d)) = self.links[i].dn.ll256.recv() {
                let port = self.sw.dsp_ports[i];
                self.chk.feed(SwEv::DspRsp { tag: m.id, port });
                let mut m2 = m;
                if self.sw.f.tag_changed {
                    m2.id = m2.id.wrapping_add(1000);
                }
                self.chk.feed(SwEv::UspRsp { tag: m2.id });
                self.host.up.ll256.send(m2, d);
            }
        }
        // the devices
        for i in 0..2 {
            let (d, l) = (&mut self.dev[i], &mut self.links[i]);
            d.serve(&mut l.up);
        }
        while let Some((m, d)) = self.host.dn.ll256.recv() {
            self.got.push((m.id, m, d));
        }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    fn clean_links(&self) {
        for (i, p) in [&self.host, &self.links[0], &self.links[1]].into_iter().enumerate() {
            let v = p.mon.violations();
            assert!(v.is_empty(), "link {i}: {:?}", &v[..v.len().min(5)]);
        }
    }
}

fn write(t: &mut Topo, id: u16, addr: u64, salt: u8) {
    let mut m = Msg::new(Kind::M2sRwd);
    m.op = cxl::tl::opc::MEM_WR;
    m.mf = cxl::tl::opc::MF_NOOP;
    m.snp = cxl::tl::opc::SNP_NOOP;
    m.id = id;
    m.addr = addr;
    t.host.dn.ll256.send(m, Some(line(addr, salt)));
}

fn read(t: &mut Topo, id: u16, addr: u64) {
    let mut m = Msg::new(Kind::M2sReq);
    m.op = cxl::tl::opc::MEM_RD;
    m.mf = cxl::tl::opc::MF_NOOP;
    m.snp = cxl::tl::opc::SNPT_CUR;
    m.id = id;
    m.addr = addr;
    t.host.dn.ll256.send(m, None);
}

#[test]
fn two_device_topology_routes_by_interleave_way() {
    let mut t = Topo::new(SwFaults::default());
    // 16 chunks: even chunks live on device 0 (port 1), odd chunks on device 1 (port 2)
    for k in 0..16u64 {
        write(&mut t, k as u16 + 1, HPA0 + 256 * k, 5);
        t.run(300);
    }
    for k in 0..16u64 {
        read(&mut t, 100 + k as u16, HPA0 + 256 * k);
        t.run(300);
    }
    t.run(3000);
    assert_eq!((t.dev[0].writes, t.dev[1].writes), (8, 8));
    assert_eq!((t.dev[0].reads, t.dev[1].reads), (8, 8));
    for k in 0..16u64 {
        let want = line(HPA0 + 256 * k, 5);
        let got = t.got.iter().find(|(id, m, _)| *id == 100 + k as u16 && m.kind == Kind::S2mDrs).and_then(|x| x.2);
        assert_eq!(got, Some(want), "chunk {k}");
    }
    // outside every decoder: the switch answers itself (all ones) and nothing reaches the devices
    let before = (t.dev[0].reads + t.dev[1].reads, t.dev[0].writes + t.dev[1].writes);
    read(&mut t, 500, 0x9000_0000);
    t.run(3000);
    assert_eq!((t.dev[0].reads + t.dev[1].reads, t.dev[0].writes + t.dev[1].writes), before);
    assert_eq!(t.got.iter().find(|(id, ..)| *id == 500).and_then(|x| x.2), Some([0xFF; 64]));
    assert!(t.chk.r.is_clean(), "{:?}", t.chk.r.ids());
    t.clean_links();
}

#[test]
fn switch_faults_are_caught_by_their_own_rule() {
    for (name, f, want) in [
        ("wrong way", SwFaults { wrong_way: true, ..Default::default() }, "CXL-SW1"),
        ("forwarded miss", SwFaults { forward_miss: true, ..Default::default() }, "CXL-SW3"),
        ("changed tag", SwFaults { tag_changed: true, ..Default::default() }, "CXL-SW2"),
    ] {
        let mut t = Topo::new(f);
        read(&mut t, 7, HPA0 + 256);
        t.run(1500);
        read(&mut t, 8, 0x9000_0000);
        t.run(3000);
        assert_eq!(t.chk.r.ids(), vec![want], "{name}");
    }
}

#[test]
fn port_binding_decides_reachability() {
    let mut sw = Switch::new(vec![1, 2]);
    assert!(sw.reachable(1) && sw.reachable(2) && !sw.reachable(3));
    sw.bind(1, None);
    assert!(sw.reachable(1) && !sw.reachable(2));
    sw.bind(0, Some(1));
    assert!(!sw.reachable(1) && sw.reachable(2));
}
