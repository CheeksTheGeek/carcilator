// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A single-level switch with two Type 3 devices as a Carcilator foreign module: host <-> Upstream Switch Port, Downstream Switch Port 0 <-> device 0, port 1 <-> device 1,
//! each link a pair of full 256B-flit ports (Flex Bus training, ARB/MUX, link layer, CXL.io) with every checker of `cxl` attached. The switch routes
//!   * CXL.io configuration requests by bus number (`cxl::swcfg`): the host program enumerates through it (Upstream Port, Downstream Ports, devices behind them: bus numbers
//!     programmed, vendor / device IDs and the DVSEC for CXL Devices read through the switch), and
//!   * CXL.io memory requests by the Type 1 memory windows (`cxl::swcfg`): enumeration assigns BAR 0 of each device and of the Upstream Port, programs the Memory Base / Limit
//!     windows of the Downstream Ports and of the Upstream Port and sets Memory Space Enable; the HDM decoder of the Upstream Port and the decoders of the devices are then
//!     programmed with memory writes that the windows route (the Upstream Port's own BAR is served by the switch), and committed (polled), and
//!   * CXL.mem by the HDM decoder of the Upstream Port (`cxl::switch`: 2-way interleave at 256 B, Target List = ports 1, 2) as the memory writes programmed it; the devices decode
//!     the same range with their own decoders.
//!
//! Plusarg `+CXL_SW_FAULT=<names>` arms switch faults: `wrong_way` (CXL-SW1), `tag_changed` (SW2), `forward_miss` (SW3), `cfg_out_of_range` (SW4), `mem_wrong_port` (SW5),
//! `mem_forward_miss` (SW6). Output lines as `CxlHost`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use cxl::cfg::*;
use cxl::flex::*;
use cxl::hdm::{C_COMMIT, C_COMMITTED, C_IW_SHIFT, C_LOC, CompRegs, Decode, HDM_BASE, HdmFaults};
use cxl::msg::*;
use cxl::port::*;
use cxl::swcfg::*;
use cxl::switch::*;
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit::typetab::ty;
use std::collections::{HashMap, VecDeque};

const CAPS: u32 = bits::IO | bits::MEM | bits::CXL68 | bits::LOPT;
const HPA0: u64 = 0x1000_0000;
const SIZE: u64 = 0x2000_0000;
const RID: u16 = 0x0000;
/// BAR 0 of device 0 / 1 and of the Upstream Port, as the enumeration assigns them (each device window is 1 MB aligned).
const DEV_BAR: [u64; 2] = [0xA000_0000, 0xA010_0000];
const USP_BAR: u64 = 0xA020_0000;

fn line(addr: u64, salt: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = ((addr >> 6) as u8).wrapping_mul(0x9E).wrapping_add(i as u8 * 7).wrapping_add(salt);
    }
    d
}

struct Dev {
    cfg: CxlCfg,
    regs: CompRegs,
    mem: HashMap<u64, [u8; 64]>,
    reads: u32,
    writes: u32,
    inited: bool,
}

impl Dev {
    fn new() -> Dev {
        let cfg = CxlCfg::new(CxlCfgParams::new(DevType::Type3), CfgFaults::default());
        // the decoders are programmed by the host's memory writes through the switch
        let regs = CompRegs::new(4, HdmFaults::default());
        Dev { cfg, regs, mem: HashMap::new(), reads: 0, writes: 0, inited: false }
    }

    fn serve(&mut self, p: &mut Port, now: u64) {
        if !self.inited {
            self.inited = true;
            self.cfg.conventional_reset(now);
            self.cfg.link_up(now);
            self.cfg.set_negotiated(false, true, true, false);
        }
        self.cfg.now = now;
        self.regs.now = now;
        self.regs.tick(now);
        // configuration requests the switch forwarded (Type 0 only: a Type 1 request reaching an endpoint is answered Unsupported Request), memory requests the switch forwarded
        while let Some(t) = p.recv_tlp() {
            if let Base::Mem { tag, addr, .. } = t.base {
                let bar = self.cfg.bar0_base();
                let off = addr.wrapping_sub(bar);
                let hit = self.cfg.mem_space_enabled() && bar != 0 && off < 0x1_0000;
                match t.typ {
                    ty::MRD32 | ty::MRD64 => {
                        let v = if hit { self.regs.read32(off as u16) } else { 0xFFFF_FFFF };
                        p.send_tlp(&FmTlp::completion(0x0200, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                    }
                    ty::MWR32 | ty::MWR64 if hit && t.payload.len() >= 4 => {
                        let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                        self.regs.write32(off as u16, v);
                    }
                    _ => {}
                }
            }
            if let Base::Cfg { tag, reg, .. } = t.base {
                match t.typ {
                    ty::CFGRD0 => {
                        let v = self.cfg.read32(reg << 2);
                        p.send_tlp(&FmTlp::completion(0x0200, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                    }
                    ty::CFGWR0 => {
                        let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                        self.cfg.write32(reg << 2, v, 0xF);
                        p.send_tlp(&FmTlp::completion(0x0200, RID, tag, 0, 0, 4, &[]));
                    }
                    _ => p.send_tlp(&FmTlp::completion(0x0200, RID, tag, 1, 0, 0, &[])),
                }
            }
        }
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

#[derive(Clone, Copy)]
enum Op {
    Rd(bool, u8, u8, u16, Option<u32>),
    Wr(bool, u8, u8, u16, u32),
    /// A memory write (posted).
    MWr(u64, u32),
    /// Read a memory register until the bits of the mask are set (a commit).
    MPoll(u64, u32),
    /// A memory read of an address no window claims: it must be answered Unsupported Request.
    MUr(u64),
}

pub struct CxlSwitch {
    rst: usize,
    done_out: usize,
    host: PortPair,
    links: [PortPair; 2],
    sw: Switch,
    chk: SwChecker,
    cfgsw: SwCfg,
    cfgchk: SwCfgChecker,
    usp_regs: CompRegs,
    usp_synced: bool,
    last_op: Option<Op>,
    pause_until: u64,
    prog_ok: u32,
    mem_ur: u32,
    dev: [Dev; 2],
    got: Vec<(u16, Msg, Option<[u8; 64]>)>,
    cycles: u64,
    watch: u64,
    settle: u64,
    first_violation_at: Option<u64>,
    done: bool,
    printed: usize,
    quiet: bool,
    // the program
    started_at: Option<u64>,
    q: VecDeque<Op>,
    inflight: Option<(u16, Option<u32>)>,
    tag: u16,
    enum_ok: u32,
    enum_bad: u32,
    mem_stage: u32,
    mem_wait: u64,
    mem_sent: u32,
    mem_ok: u32,
    mem_bad: u32,
    miss_ok: u32,
    cfg_ur: u32,
}

fn io_ids(c: &CxlSwitch) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for r in [&c.chk.r, &c.cfgchk.r] {
        v.extend(r.ids());
    }
    for p in [&c.host, &c.links[0], &c.links[1]] {
        v.extend(p.mon.ids());
    }
    v.sort_unstable();
    v.dedup();
    v
}

impl Foreign for CxlSwitch {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut sf = SwFaults::default();
        let mut cf = SwCfgFaults::default();
        if let Some(names) = init.plusarg("CXL_SW_FAULT=") {
            for n in names.split(',') {
                match n {
                    "wrong_way" => sf.wrong_way = true,
                    "tag_changed" => sf.tag_changed = true,
                    "forward_miss" => sf.forward_miss = true,
                    "cfg_out_of_range" => cf.forward_out_of_range = true,
                    "mem_wrong_port" => cf.mem_wrong_port = true,
                    "mem_forward_miss" => cf.mem_forward_miss = true,
                    "" => {}
                    _ => panic!("unknown switch fault {n}"),
                }
            }
        }
        let mk = || {
            let ctx = Ctx { pcie_flit: true, ..Ctx::default() };
            PortPair::new(PortCfg::new(Dir::Dn, CAPS, ctx), PortCfg::new(Dir::Up, CAPS, ctx))
        };
        // no decoder yet: the host programs the Upstream Port's decoder through the switch's own BAR
        let mut sw = Switch::new(vec![1, 2]);
        let chk = SwChecker::new(sw.clone());
        sw.f = sf;
        let mut cfgsw = SwCfg::new(2);
        cfgsw.f = cf;
        let mut q = VecDeque::new();
        // enumeration: the Upstream Port, then bus numbers, the Downstream Ports, the devices behind them and the DVSEC walk of each device
        q.push_back(Op::Rd(false, 0, 0, 0x00, Some(0x1E98 | 0x0A00 << 16)));
        q.push_back(Op::Wr(false, 0, 0, 0x18, 1 << 8 | 3 << 16));
        q.push_back(Op::Rd(true, 1, 0, 0x00, Some(0x1E98 | 0x0A10 << 16)));
        q.push_back(Op::Rd(true, 1, 1, 0x00, Some(0x1E98 | 0x0A11 << 16)));
        q.push_back(Op::Wr(true, 1, 0, 0x18, 1 | 2 << 8 | 2 << 16));
        q.push_back(Op::Wr(true, 1, 1, 0x18, 1 | 3 << 8 | 3 << 16));
        q.push_back(Op::Rd(true, 2, 0, 0x00, Some(0x1D0F | 0x0CC1 << 16)));
        q.push_back(Op::Rd(true, 3, 0, 0x00, Some(0x1D0F | 0x0CC1 << 16)));
        q.push_back(Op::Rd(true, 2, 0, 0x100, None));
        q.push_back(Op::Rd(true, 3, 0, 0x100, None));
        // memory enumeration: size the BARs, assign them, program the windows of the Downstream Ports (one per device) and of the Upstream Port, enable memory
        for (i, bar) in DEV_BAR.iter().enumerate() {
            let bus = 2 + i as u8;
            q.push_back(Op::Wr(true, bus, 0, 0x10, 0xFFFF_FFFF));
            q.push_back(Op::Wr(true, bus, 0, 0x14, 0xFFFF_FFFF));
            q.push_back(Op::Rd(true, bus, 0, 0x10, None));
            q.push_back(Op::Rd(true, bus, 0, 0x14, Some(0xFFFF_FFFF)));
            q.push_back(Op::Wr(true, bus, 0, 0x10, *bar as u32));
            q.push_back(Op::Wr(true, bus, 0, 0x14, 0));
        }
        q.push_back(Op::Wr(false, 0, 0, 0x10, 0xFFFF_FFFF));
        q.push_back(Op::Rd(false, 0, 0, 0x10, Some(0xFFFF_0000)));
        q.push_back(Op::Wr(false, 0, 0, 0x10, USP_BAR as u32));
        let win = |lo: u64, hi: u64| ((lo >> 16) as u32 & 0xFFF0) | ((hi >> 16) as u32 & 0xFFF0) << 16;
        q.push_back(Op::Wr(true, 1, 0, 0x20, win(DEV_BAR[0], DEV_BAR[0])));
        q.push_back(Op::Wr(true, 1, 1, 0x20, win(DEV_BAR[1], DEV_BAR[1])));
        q.push_back(Op::Wr(false, 0, 0, 0x20, win(DEV_BAR[0], DEV_BAR[1])));
        q.push_back(Op::Rd(true, 1, 1, 0x20, Some(win(DEV_BAR[1], DEV_BAR[1]))));
        for (t1, b, d) in [(true, 1u8, 0u8), (true, 1, 1), (false, 0, 0), (true, 2, 0), (true, 3, 0)] {
            q.push_back(Op::Wr(t1, b, d, 0x04, 2));
        }
        // HDM decoders by memory writes: the switch's own (Upstream Port BAR 0) with its Target List, then each device's through its Downstream Port window
        for (bar, targets) in [(USP_BAR, Some(0x0201u32)), (DEV_BAR[0], None), (DEV_BAR[1], None)] {
            let hb = bar + HDM_BASE as u64;
            q.push_back(Op::MWr(hb + 4, 2));
            q.push_back(Op::MWr(hb + 0x10, HPA0 as u32));
            q.push_back(Op::MWr(hb + 0x14, 0));
            q.push_back(Op::MWr(hb + 0x18, SIZE as u32 & 0xF000_0000));
            q.push_back(Op::MWr(hb + 0x1C, (SIZE >> 32) as u32));
            if let Some(t) = targets {
                q.push_back(Op::MWr(hb + 0x24, t));
                q.push_back(Op::MWr(hb + 0x28, 0));
            }
            q.push_back(Op::MWr(hb + 0x20, C_LOC | 1 << C_IW_SHIFT | C_COMMIT));
            q.push_back(Op::MPoll(hb + 0x20, C_COMMITTED));
        }
        // a request to bus 5: in no range, the switch must not forward it (Unsupported Request); a memory read in no window likewise
        q.push_back(Op::Rd(true, 5, 0, 0x00, None));
        q.push_back(Op::MUr(0xB000_0000));
        let mut s = CxlSwitch {
            rst: init.input_index("rst_n").unwrap_or(0),
            done_out: init.output_index("done").unwrap_or(0),
            host: mk(),
            links: [mk(), mk()],
            sw,
            chk,
            cfgsw,
            cfgchk: SwCfgChecker::new(2),
            usp_regs: CompRegs::new(2, HdmFaults::default()),
            usp_synced: false,
            last_op: None,
            pause_until: 0,
            prog_ok: 0,
            mem_ur: 0,
            dev: [Dev::new(), Dev::new()],
            got: vec![],
            cycles: 0,
            watch: init.param_int("WATCH").unwrap_or(1_500_000) as u64,
            settle: init.param_int("SETTLE").unwrap_or(4000) as u64,
            first_violation_at: None,
            done: false,
            printed: 0,
            quiet: init.test_plusarg("CXL_QUIET"),
            started_at: None,
            q,
            inflight: None,
            tag: 0,
            enum_ok: 0,
            enum_bad: 0,
            mem_stage: 0,
            mem_wait: 0,
            mem_sent: 0,
            mem_ok: 0,
            mem_bad: 0,
            miss_ok: 0,
            cfg_ur: 0,
        };
        s.chk_mon_init();
        s
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.done_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        io.set_output(self.done_out, u64::from(self.done));
        if self.done || io.input_has_x(self.rst) || io.input_u64(self.rst) & 1 == 0 {
            return;
        }
        self.cycles += 1;
        self.step();
        let ids = io_ids(self);
        if self.first_violation_at.is_none() && !ids.is_empty() {
            self.first_violation_at = Some(self.cycles);
        }
        if !self.quiet {
            let mut v: Vec<(cxl::Rule, u64, String)> = vec![];
            for r in [&self.chk.r, &self.cfgchk.r] {
                v.extend(r.v.iter().map(|x| (x.rule, x.t, x.msg.clone())));
            }
            for p in [&self.host, &self.links[0], &self.links[1]] {
                v.extend(p.mon.violations());
            }
            while self.printed < v.len().min(40) {
                let (r, t, m) = &v[self.printed];
                io.print(&format!("CXL VIOLATION [tb.sw] {} {:?} t={} ps: {}\n", r.id(), r, t, m));
                self.printed += 1;
            }
        }
        let finished = self.enum_done() && self.mem_stage >= 4;
        let end_violation = self.first_violation_at.is_some_and(|c| self.cycles >= c + self.settle);
        if finished || end_violation || self.cycles >= self.watch {
            self.finish(io, finished);
        }
    }
}

impl CxlSwitch {
    fn chk_mon_init(&mut self) {}

    fn enum_done(&self) -> bool {
        self.q.is_empty() && self.inflight.is_none()
    }

    fn links_up(&self) -> bool {
        self.host.link_active() && self.links[0].link_active() && self.links[1].link_active()
    }

    fn step(&mut self) {
        self.host.step();
        self.links[0].step();
        self.links[1].step();
        let now = self.cycles * 1000;
        // ---- the switch, CXL.io: configuration requests from the Upstream Port
        self.usp_regs.now = now;
        self.usp_regs.tick(now);
        self.sync_usp_decoder();
        while let Some(t) = self.host.up.recv_tlp() {
            if let Base::Mem { tag, addr, .. } = t.base {
                let read = matches!(t.typ, ty::MRD32 | ty::MRD64);
                let route = self.cfgsw.forward_mem(addr);
                self.cfgchk.feed(SwCfgEv::MemReq { addr, did: route });
                match route {
                    MemRoute::Usp => {
                        let off = addr - self.cfgsw.usp.bar0 as u64;
                        if read {
                            let v = self.usp_regs.read32(off as u16);
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if t.payload.len() >= 4 {
                            let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                            self.usp_regs.write32(off as u16, v);
                        }
                    }
                    MemRoute::Down(i) => self.links[i].dn.send_tlp(&t),
                    MemRoute::Ur => {
                        if read {
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 1, 0, 0, &[]));
                        }
                    }
                }
                continue;
            }
            let Base::Cfg { tag, dest, reg, .. } = t.base else { continue };
            let type1 = matches!(t.typ, ty::CFGRD1 | ty::CFGWR1);
            let (bus, dev) = ((dest >> 8) as u8, ((dest >> 3) & 31) as u8);
            let route = self.cfgsw.forward(type1, bus, dev);
            self.cfgchk.feed(SwCfgEv::Req { type1, bus, dev, did: route });
            let write = matches!(t.typ, ty::CFGWR0 | ty::CFGWR1);
            match route {
                CfgRoute::Usp | CfgRoute::DspHdr(_) => {
                    if write {
                        let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                        self.cfgsw.write_hdr(route, reg << 2, v);
                        if matches!(reg << 2, 0x04 | 0x10 | 0x18 | 0x20) {
                            match route {
                                CfgRoute::Usp => self.cfgchk.feed(SwCfgEv::Program(None, self.cfgsw.usp)),
                                CfgRoute::DspHdr(i) => self.cfgchk.feed(SwCfgEv::Program(Some(i), self.cfgsw.dsp[i])),
                                _ => {}
                            }
                        }
                        self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &[]));
                    } else {
                        let v = self.cfgsw.read_hdr(route, reg << 2);
                        self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                    }
                }
                CfgRoute::Down(i, as_type0) => {
                    let mut f = FmTlp::cfg_request(RID, tag, dest, reg, !as_type0, if write { Some(0) } else { None }, 0xF, None);
                    f.payload = t.payload.clone();
                    self.links[i].dn.send_tlp(&f);
                }
                CfgRoute::Ur => {
                    self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 1, 0, 0, &[]));
                }
            }
        }
        // completions from the devices go up
        for i in 0..2 {
            while let Some(c) = self.links[i].dn.recv_tlp() {
                self.host.up.send_tlp(&c);
            }
        }
        // ---- the switch, CXL.mem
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
        for i in 0..2 {
            while let Some((m, d)) = self.links[i].dn.ll256.recv() {
                let port = self.sw.dsp_ports[i];
                self.chk.feed(SwEv::DspRsp { tag: m.id, port });
                let mut m2 = m;
                if self.sw.f.tag_changed && m.kind == Kind::S2mDrs {
                    m2.id ^= 1;
                }
                self.chk.feed(SwEv::UspRsp { tag: m2.id });
                self.host.up.ll256.send(m2, d);
            }
        }
        for i in 0..2 {
            let (d, l) = (&mut self.dev[i], &mut self.links[i]);
            d.serve(&mut l.up, now);
        }
        // ---- the host program
        while let Some((m, d)) = self.host.dn.ll256.recv() {
            self.got.push((m.id, m, d));
        }
        if !self.links_up() {
            return;
        }
        let t0 = *self.started_at.get_or_insert(self.cycles);
        if self.cycles < t0 + 4000 {
            return;
        }
        self.host_cfg();
        if self.enum_done() {
            self.host_mem();
        }
    }

    fn host_cfg(&mut self) {
        while let Some(c) = self.host.dn.recv_tlp() {
            let Base::Cpl { tag, .. } = c.base else { continue };
            let Some((itag, expect)) = self.inflight else { continue };
            if itag != tag {
                continue;
            }
            self.inflight = None;
            let status = c.ohc_a.map_or(0, |o| if let pcie_flit::ohc::OhcA::A5(a) = o { a.status } else { 0 });
            let v = if c.payload.len() >= 4 { u32::from_le_bytes([c.payload[0], c.payload[1], c.payload[2], c.payload[3]]) } else { 0 };
            if let Some(op) = self.last_op.take() {
                match op {
                    Op::MPoll(a, m) => {
                        if status == 0 && v & m == m {
                            self.prog_ok += 1;
                        } else {
                            // not committed yet: read again after a pause
                            self.q.push_front(op);
                            self.pause_until = self.cycles + 400;
                            let _ = a;
                        }
                        continue;
                    }
                    Op::MUr(_) => {
                        if status == 1 {
                            self.mem_ur += 1;
                        } else {
                            self.enum_bad += 1;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            if status == 1 {
                self.cfg_ur += 1;
            } else if let Some(e) = expect {
                if v == e {
                    self.enum_ok += 1;
                } else {
                    self.enum_bad += 1;
                }
            } else if v != 0 && v != 0xFFFF_FFFF {
                self.enum_ok += 1;
            }
        }
        if self.inflight.is_some() || self.cycles < self.pause_until {
            return;
        }
        let Some(op) = self.q.pop_front() else { return };
        self.tag = (self.tag + 1) & 0x3FF;
        let (type1, bus, dev, off, wr, expect) = match op {
            Op::Rd(t1, b, d, o, e) => (t1, b, d, o, None, e),
            Op::Wr(t1, b, d, o, v) => (t1, b, d, o, Some(v), None),
            Op::MWr(a, v) => {
                self.host.dn.send_tlp(&FmTlp::mem_write(RID, self.tag, a, &v.to_le_bytes(), 0xF, 0));
                self.pause_until = self.cycles + 60;
                return;
            }
            Op::MPoll(a, _) | Op::MUr(a) => {
                self.host.dn.send_tlp(&FmTlp::mem_read(RID, self.tag, a, 1, 0xF, 0));
                self.last_op = Some(op);
                self.inflight = Some((self.tag, None));
                return;
            }
        };
        let dest = (bus as u16) << 8 | (dev as u16) << 3;
        let mut f = FmTlp::cfg_request(RID, self.tag, dest, off >> 2, type1, wr.map(|_| 0), 0xF, None);
        if let Some(v) = wr {
            f.payload = v.to_le_bytes().to_vec();
        }
        self.host.dn.send_tlp(&f);
        // a write is acknowledged by a completion without data: the expectation is "any"
        self.inflight = Some((self.tag, if wr.is_some() { None } else { expect }));
    }

    fn host_mem(&mut self) {
        // stage 0: 16 writes, one in flight at a time; stage 1: 16 reads and a miss; stage 3: wait for the last answers; stage 4: done
        if self.cycles < self.mem_wait {
            return;
        }
        match self.mem_stage {
            0 | 1 => {
                let k0 = self.mem_sent as u64;
                if k0 < 16 {
                    // reads go in pairs: two requests are outstanding together (a switch that swaps tags then swaps two valid ones)
                    let n = if self.mem_stage == 0 { 1 } else { 2 };
                    for k in k0..k0 + n {
                        let addr = HPA0 + 256 * k;
                        let mut m = if self.mem_stage == 0 { Msg::new(Kind::M2sRwd) } else { Msg::new(Kind::M2sReq) };
                        if self.mem_stage == 0 {
                            m.op = cxl::tl::opc::MEM_WR;
                            m.snp = cxl::tl::opc::SNP_NOOP;
                        } else {
                            m.op = cxl::tl::opc::MEM_RD;
                            m.snp = cxl::tl::opc::SNPT_CUR;
                        }
                        m.mf = cxl::tl::opc::MF_NOOP;
                        m.id = if self.mem_stage == 0 { k as u16 + 1 } else { 100 + k as u16 };
                        m.addr = addr;
                        self.host.dn.ll256.send(m, if self.mem_stage == 0 { Some(line(addr, 5)) } else { None });
                    }
                    self.mem_sent += n as u32;
                    self.mem_wait = self.cycles + 300;
                } else {
                    self.mem_sent = 0;
                    self.mem_stage += 1;
                    self.mem_wait = self.cycles + 600;
                    if self.mem_stage == 2 {
                        // outside every decoder: the switch answers itself
                        let mut m = Msg::new(Kind::M2sReq);
                        m.op = cxl::tl::opc::MEM_RD;
                        m.mf = cxl::tl::opc::MF_NOOP;
                        m.snp = cxl::tl::opc::SNPT_CUR;
                        m.id = 500;
                        m.addr = 0x9000_0000;
                        self.host.dn.ll256.send(m, None);
                        self.mem_wait = self.cycles + 3000;
                    }
                }
            }
            _ => {
                if self.mem_stage == 2 {
                    for k in 0..16u64 {
                        let want = line(HPA0 + 256 * k, 5);
                        if self.got.iter().find(|(id, m, _)| *id == 100 + k as u16 && m.kind == Kind::S2mDrs).and_then(|x| x.2) == Some(want) {
                            self.mem_ok += 1;
                        } else {
                            self.mem_bad += 1;
                        }
                    }
                    if self.got.iter().find(|(id, ..)| *id == 500).and_then(|x| x.2) == Some([0xFF; 64]) {
                        self.miss_ok += 1;
                    }
                    self.mem_stage = 4;
                }
            }
        }
    }

    /// The Upstream Port's HDM decoder 0 as the memory writes programmed it: once committed, the switch routes CXL.mem by it (and the checker is told).
    fn sync_usp_decoder(&mut self) {
        if self.usp_synced || !self.usp_regs.committed(0) {
            return;
        }
        self.usp_synced = true;
        let (base, size, ctrl, tl) = self.usp_regs.dec_view(0);
        let mut targets = [0u8; 8];
        for (i, t) in targets.iter_mut().enumerate() {
            *t = (tl >> (8 * i)) as u8;
        }
        let d = SwDecoder { base, size, ig: ctrl & 0xF, iw: (ctrl >> 4) & 0xF, targets, committed: true };
        self.sw.dec = vec![d];
        self.chk.program(vec![d]);
    }

    fn ok(&self) -> bool {
        // 9 identity / bus-number reads and the DVSEC walk heads, 2 programs of Downstream Ports and 1 of the Upstream Port are acknowledged but not counted
        self.enum_bad == 0 && self.enum_ok >= 7 && self.cfg_ur == 1 && self.mem_ur == 1 && self.prog_ok == 3 && self.usp_synced && self.mem_bad == 0 && self.mem_ok == 16 && self.miss_ok == 1 && self.dev[0].writes == 8 && self.dev[1].writes == 8
    }

    fn finish(&mut self, io: &mut Io<'_>, finished: bool) {
        self.done = true;
        let ids = io_ids(self);
        let ok = ids.is_empty() && finished && self.ok();
        let counters = format!("enum_ok={} cfg_ur={} mem_wr={} mem_rd={} miss={} dev0_wr={} dev1_wr={} prog={} mem_ur={}", self.enum_ok, self.cfg_ur, self.dev[0].writes + self.dev[1].writes, self.mem_ok, self.miss_ok, self.dev[0].writes, self.dev[1].writes, self.prog_ok, self.mem_ur);
        if ok {
            io.print(&format!("CXL E2E PASS [tb.sw] {counters}\n"));
        } else {
            let why = if !ids.is_empty() {
                "rule violations".to_string()
            } else if !finished {
                format!("watchdog after {} clocks: {counters}", self.cycles)
            } else {
                format!("scenario failed: {counters} enum_bad={} mem_bad={}", self.enum_bad, self.mem_bad)
            };
            io.print(&format!("CXL E2E FAIL [tb.sw]: {why}\n"));
        }
        io.print(&format!("CXL RULES [tb.sw] {}\n", ids.join(" ")));
        io.set_output(self.done_out, 1);
        io.finish();
    }
}
