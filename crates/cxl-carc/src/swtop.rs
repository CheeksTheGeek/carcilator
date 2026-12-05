// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A single-level switch with two Type 3 devices as a Carcilator foreign module: host <-> Upstream Switch Port, Downstream Switch Port 0 <-> device 0, port 1 <-> device 1,
//! each link a pair of full 256B-flit ports (Flex Bus training, ARB/MUX, link layer, CXL.io) with every checker of `cxl` attached. The switch routes
//!   * CXL.io configuration requests by bus number (`cxl::swcfg`): the host program enumerates through it (Upstream Port, Downstream Ports, devices behind them: bus numbers
//!     programmed, vendor / device IDs and the DVSEC for CXL Devices read through the switch), and
//!   * CXL.io memory requests by the Type 1 windows (`cxl::swcfg`): enumeration assigns BAR 0 of each device and of the Upstream Port, programs the Memory Base / Limit
//!     windows of the Downstream Ports and of the Upstream Port and sets Memory Space Enable; the HDM decoder of the Upstream Port and the decoders of the devices are then
//!     programmed with memory writes that the windows route (the Upstream Port's own BAR is served by the switch), and committed (polled),
//!   * CXL.mem by the HDM decoder of the Upstream Port (`cxl::switch`: 2-way interleave at 256 B, Target List = ports 1, 2) as the memory writes programmed it; the devices decode
//!     the same range with their own decoders, and then, from `ACS phases` on:
//!   * the devices originate requests and completions (DMA, peer-to-peer, spoofed Requester IDs, Address Types, I/O) and the Downstream Ports route them under the ACS
//!     controls the host programs (Source Validation, Translation Blocking, Request / Completion Redirect, Upstream Forwarding, Egress Control, Direct Translated P2P,
//!     Bus Master Enable), every outcome checked against the specification's table by the program (delivered to the peer, redirected to the host, Completer Abort / UR
//!     Completion, dropped), the violation status read back through Secondary Status,
//!   * a 64-bit prefetchable window above 4 GB (the device's BAR 0 moved into it, an access at both ends, probes just outside), a prefetchable window below 4 GB with an
//!     address that aliases it above 4 GB, 32-bit and 16-bit I/O windows with probes at their edges, the window registers read back.
//!
//! Every switch decision is also sent as a query to the SystemVerilog switch decode reference `cxl_swdec.sv` (ports q_*, reply r_*): by default the Rust model decides and the
//! reply is compared with what the checker prescribes (a difference is reported as `REF-DIV`, not as a rule); with `+CXL_SW_DUT=1` the SystemVerilog decode IS the switch
//! (its registers, its decisions; the Rust model is not consulted) and the checker judges it.
//!
//! Plusarg `+CXL_SW_FAULT=<names>` arms faults of the Rust model: `wrong_way` (CXL-SW1), `tag_changed` (SW2), `forward_miss` (SW3), `cfg_out_of_range` (SW4), `mem_wrong_port`
//! (SW5), `mem_forward_miss` (SW6), and the field names of `SwCfgFaults` / `AcsFaults` (SW7 .. SW12, AC1 .. AC9). `+SEED=n` moves the windows, the I/O windows, requester IDs,
//! data and the order of the ACS phases. Output lines as `CxlHost`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use cxl::cfg::*;
use cxl::flex::*;
use cxl::hdm::{C_COMMIT, C_COMMITTED, C_IW_SHIFT, C_LOC, CompRegs, Decode, HDM_BASE, HdmFaults};
use cxl::msg::*;
use cxl::port::*;
use cxl::swcfg::*;
use cxl::swref::acs;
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
/// Tags of the devices' own requests start here (the host's wrap at 0x3FF).
const DMA_TAG: u16 = 0x2000;

fn line(addr: u64, salt: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = ((addr >> 6) as u8).wrapping_mul(0x9E).wrapping_add(i as u8 * 7).wrapping_add(salt);
    }
    d
}

/// Completer / Requester ID of device `i` (bus 2 + i) and of Downstream Port `i` (bus 1, device i).
fn dev_id(i: usize) -> u16 {
    (2 + i as u16) << 8
}
fn dsp_id(i: usize) -> u16 {
    1 << 8 | (i as u16) << 3
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// What the seed decides: the places of the windows, the requester ID a device spoofs, the data, the Egress Control Vector bits that do not matter, the phase order.
#[derive(Clone, Copy, Debug)]
struct Plan {
    seed: u64,
    /// 1 MB aligned base of the 64-bit prefetchable window of device 1 (above 4 GB); device 0's follows
    pf_base: u64,
    /// prefetchable window of device 0 below 4 GB (the alias probe)
    lo_pf: u64,
    /// 4 KB aligned 32-bit I/O window of port 0 (above 1 MB), 16-bit I/O window of port 1
    io0: u32,
    io1: u32,
    data: u32,
    spoof: u16,
    noise: u32,
    rot: usize,
    dst: u64,
}

impl Plan {
    fn new(seed: u64) -> Plan {
        let mut r = Rng::new(seed);
        Plan {
            seed,
            pf_base: (0x40 + r.below(0x30)) << 32 | r.below(0x300) << 20 | 0x1000_0000,
            lo_pf: 0x8000_0000 + (r.below(0x100) << 20),
            io0: ((0x10 + r.below(0x700)) << 16 | r.below(16) << 12) as u32,
            io1: ((1 + r.below(14)) << 12) as u32,
            data: r.next() as u32,
            spoof: ((4 + r.below(200)) << 8 | r.below(256)) as u16,
            noise: (r.next() as u32) & 0xF9,
            rot: r.below(10) as usize,
            dst: 0x5000_0000 + (r.below(0x1000) << 12),
        }
    }
}

struct Dev {
    cfg: CxlCfg,
    regs: CompRegs,
    mem: HashMap<u64, [u8; 64]>,
    reads: u32,
    writes: u32,
    inited: bool,
    /// requester ID of this device and the Relaxed Ordering bit of the Completions it sends
    id: u16,
    cpl_ro: bool,
    /// the TLPs this device received: tags of Memory / I/O requests, (tag, status) of Completions, I/O requests seen
    rx_req: Vec<u16>,
    rx_cpl: Vec<(u16, u8)>,
    io_seen: u32,
}

impl Dev {
    fn new(i: usize) -> Dev {
        let cfg = CxlCfg::new(CxlCfgParams::new(DevType::Type3), CfgFaults::default());
        // the decoders are programmed by the host's memory writes through the switch
        let regs = CompRegs::new(4, HdmFaults::default());
        Dev { cfg, regs, mem: HashMap::new(), reads: 0, writes: 0, inited: false, id: dev_id(i), cpl_ro: false, rx_req: vec![], rx_cpl: vec![], io_seen: 0 }
    }

    fn cpl(&self, rid: u16, tag: u16, status: u8, data: &[u8]) -> FmTlp {
        let mut c = FmTlp::completion(self.id, rid, tag, status, 0, data.len() as u16, data);
        if self.cpl_ro {
            c.attr |= 2;
        }
        c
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
            match t.base {
                Base::Cpl { tag, .. } => {
                    let status = t.ohc_a.map_or(0, |o| if let pcie_flit::ohc::OhcA::A5(a) = o { a.status } else { 0 });
                    self.rx_cpl.push((tag, status));
                }
                Base::Io { rid, tag, .. } => {
                    self.io_seen += 1;
                    self.rx_req.push(tag);
                    // no I/O space: Unsupported Request
                    p.send_tlp(&self.cpl(rid, tag, 1, &[]));
                }
                Base::Mem { rid, tag, addr, .. } => {
                    self.rx_req.push(tag);
                    let bar = self.cfg.bar0_base();
                    let off = addr.wrapping_sub(bar);
                    let hit = self.cfg.mem_space_enabled() && bar != 0 && off < 0x1_0000;
                    match t.typ {
                        ty::MRD32 | ty::MRD64 => {
                            let v = if hit { self.regs.read32(off as u16) } else { 0xFFFF_FFFF };
                            p.send_tlp(&self.cpl(rid, tag, 0, &v.to_le_bytes()));
                        }
                        ty::MWR32 | ty::MWR64 if hit && t.payload.len() >= 4 => {
                            let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                            self.regs.write32(off as u16, v);
                        }
                        _ => {}
                    }
                }
                Base::Cfg { tag, reg, .. } => match t.typ {
                    ty::CFGRD0 => {
                        let v = self.cfg.read32(reg << 2);
                        p.send_tlp(&self.cpl(RID, tag, 0, &v.to_le_bytes()));
                    }
                    ty::CFGWR0 => {
                        let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                        self.cfg.write32(reg << 2, v, 0xF);
                        p.send_tlp(&self.cpl(RID, tag, 0, &[]));
                    }
                    _ => p.send_tlp(&self.cpl(RID, tag, 1, &[])),
                },
                _ => {}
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
    /// A memory read some window claims: any data, Successful Completion.
    MRdAny(u64),
    /// An I/O read: nobody has an I/O register, so a Completion with Unsupported Request status comes back (from the switch or from the device it reached).
    IoRd(u32),
}

/// Where a device's request must arrive / where the Completion for it must arrive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rq {
    Dev(usize),
    Host,
    Nowhere,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cp {
    /// at this device with this Completion status
    At(usize, u8),
    Host,
    Nowhere,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dk {
    Wr,
    Rd,
    Io,
}

/// The kind of outcome, for the counters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cls {
    Direct,
    Redirect,
    Violation,
    Ur,
}

#[derive(Clone, Copy, Debug)]
struct Dma {
    src: usize,
    kind: Dk,
    addr: u64,
    at: u8,
    rid: u16,
    req: Rq,
    cpl: Cp,
    cls: Cls,
}

#[derive(Clone, Copy)]
enum Step {
    Cfg(Op),
    Dma(Dma),
    Wait(u64),
    /// The Relaxed Ordering bit of the Completions device 1 sends.
    Ro(bool),
    Check,
}

/// What a TLP of the switch waits for: its query to the SystemVerilog decode.
enum Pend {
    Cfg { tlp: FmTlp, type1: bool, bus: u8, dev: u8, write: bool, off: u16, val: u32 },
    Mem { tlp: FmTlp, addr: u64, wide: bool },
    Io { tlp: FmTlp, addr: u32 },
    UpReq { i: usize, tlp: FmTlp, addr: u64, at: u8, rid: u16, posted: bool, io: bool },
    UpCpl { i: usize, tlp: FmTlp, dest: u16, ro: bool },
}

/// The decision of the switch, from the Rust model or from the reply of the SystemVerilog one.
#[derive(Clone, Copy, Debug)]
enum Dec {
    Cfg(CfgRoute, u32),
    Mem(MemRoute),
    Io(IoRoute),
    Up(UpDid),
}

/// A query on its way to the SystemVerilog decode and what its reply is compared with (shadow mode) or does (DUT mode).
struct Slot {
    exp: Exp,
    exp_data: Exp,
    /// the bits of a header read the comparison looks at (Signaled Target Abort of the reference follows the reference's own decisions and is judged by the checker, not here)
    mask: u32,
    pend: Option<Pend>,
}

#[derive(Clone, Copy, Default)]
struct Q {
    kind: u8,
    port: u8,
    addr: u64,
    val: u32,
    aux: u16,
}

pub struct CxlSwitch {
    rst: usize,
    done_out: usize,
    q_out: [usize; 6],
    r_in: [usize; 2],
    host: PortPair,
    links: [PortPair; 2],
    sw: Switch,
    chk: SwChecker,
    cfgsw: SwCfg,
    cfgchk: SwCfgChecker,
    usp_regs: CompRegs,
    usp_synced: bool,
    usp_bar: u64,
    dut: bool,
    to_ref: VecDeque<Q>,
    awaiting: VecDeque<Slot>,
    refdiv: u32,
    refev: u32,
    ref_printed: u32,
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
    steps: VecDeque<Step>,
    wait_until: u64,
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
    // ACS / windows / I/O stage
    plan: Plan,
    dma_n: u16,
    sent: Vec<(u16, Dma)>,
    checked: usize,
    host_req: Vec<u16>,
    host_cpl: Vec<u16>,
    acs_ok: u32,
    acs_bad: u32,
    n_direct: u32,
    n_redirect: u32,
    n_viol: u32,
    n_ur: u32,
    any_ok: u32,
    io_ur: u32,
    n_steps: usize,
}

fn io_ids(c: &CxlSwitch) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for r in [&c.chk.r, &c.cfgchk.r] {
        v.extend(r.ids());
    }
    for p in [&c.host, &c.links[0], &c.links[1]] {
        v.extend(p.mon.ids());
    }
    if c.refdiv > 0 {
        v.push("REF-DIV");
    }
    v.sort_unstable();
    v.dedup();
    v
}

fn win_regs(lo: u64, hi: u64) -> u32 {
    ((lo >> 16) as u32 & 0xFFF0) | ((hi >> 16) as u32 & 0xFFF0) << 16
}

/// The register DWORD at 1Ch of a Type 1 header with the I/O window `lo ..= hi` (32-bit I/O addressing) and the Secondary Status bits `sta`.
fn reg1c(io32: bool, lo: u32, hi: u32, sta: bool) -> u32 {
    let n = io32 as u32;
    ((lo >> 8) & 0xF0 | n) | (((hi >> 8) & 0xF0 | n) << 8) | (sta as u32) << 27
}

impl Foreign for CxlSwitch {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut sf = SwFaults::default();
        let mut cf = SwCfgFaults::default();
        let mut af = cxl::swacs::AcsFaults::default();
        if let Some(names) = init.plusarg("CXL_SW_FAULT=") {
            for n in names.split(',') {
                match n {
                    "wrong_way" => sf.wrong_way = true,
                    "tag_changed" => sf.tag_changed = true,
                    "forward_miss" => sf.forward_miss = true,
                    "cfg_out_of_range" => cf.forward_out_of_range = true,
                    "mem_wrong_port" => cf.mem_wrong_port = true,
                    "mem_forward_miss" => cf.mem_forward_miss = true,
                    "pf_wrong_port" => cf.pf_wrong_port = true,
                    "pf_limit_exclusive" => cf.pf_limit_exclusive = true,
                    "pf_ignore_upper" => cf.pf_ignore_upper = true,
                    "io_wrong_port" => cf.io_wrong_port = true,
                    "io_limit_exclusive" => cf.io_limit_exclusive = true,
                    "io_forward_miss" => cf.io_forward_miss = true,
                    "io_ignore_iose" => cf.io_ignore_iose = true,
                    "io16_alias" => cf.io16_alias = true,
                    "pf_nibble_zero" => cf.pf_nibble_zero = true,
                    "io_up_writable" => cf.io_up_writable = true,
                    "bme_ignored" => cf.bme_ignored = true,
                    "up_misroute" => cf.up_misroute = true,
                    "sv_ignored" => af.sv_ignored = true,
                    "sv_limit_exclusive" => af.sv_limit_exclusive = true,
                    "tb_ignored" => af.tb_ignored = true,
                    "rr_ignored" => af.rr_ignored = true,
                    "cr_ignored" => af.cr_ignored = true,
                    "cr_ignores_ro" => af.cr_ignores_ro = true,
                    "uf_ignored" => af.uf_ignored = true,
                    "eg_ignored" => af.eg_ignored = true,
                    "eg_bit_inverted" => af.eg_bit_inverted = true,
                    "dt_ignored" => af.dt_ignored = true,
                    "cap_bits_stuck" => af.cap_bits_stuck = true,
                    "ecv_own_bit_rw" => af.ecv_own_bit_rw = true,
                    "viol_no_cpl" => af.viol_no_cpl = true,
                    "viol_ur_status" => af.viol_ur_status = true,
                    "viol_no_sta" => af.viol_no_sta = true,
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
        cfgsw.fa = af;
        // port 1 is a 16-bit I/O bridge (its I/O Base / Limit Upper 16 Bits registers are read-only 0)
        cfgsw.dsp[1].io32 = false;
        let mut cfgchk = SwCfgChecker::new(2);
        cfgchk.port_mut(Some(1)).io32 = false;
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(init.param_int("SEED").unwrap_or(0) as u64);
        let plan = Plan::new(seed);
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
        q.push_back(Op::Wr(true, 1, 0, 0x20, win_regs(DEV_BAR[0], DEV_BAR[0])));
        q.push_back(Op::Wr(true, 1, 1, 0x20, win_regs(DEV_BAR[1], DEV_BAR[1])));
        q.push_back(Op::Wr(false, 0, 0, 0x20, win_regs(DEV_BAR[0], DEV_BAR[1])));
        q.push_back(Op::Rd(true, 1, 1, 0x20, Some(win_regs(DEV_BAR[1], DEV_BAR[1]))));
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
        let steps = program(&plan);
        let n_steps = steps.len();
        let mut s = CxlSwitch {
            rst: init.input_index("rst_n").unwrap_or(0),
            done_out: init.output_index("done").unwrap_or(0),
            q_out: ["q_v", "q_kind", "q_port", "q_addr", "q_val", "q_aux"].map(|n| init.output_index(n).unwrap_or_else(|| panic!("cxl_switch: no output {n}"))),
            r_in: ["r_v", "r_val"].map(|n| init.input_index(n).unwrap_or_else(|| panic!("cxl_switch: no input {n}"))),
            host: mk(),
            links: [mk(), mk()],
            sw,
            chk,
            cfgsw,
            cfgchk,
            usp_regs: CompRegs::new(2, HdmFaults::default()),
            usp_synced: false,
            usp_bar: 0,
            dut: init.test_plusarg("CXL_SW_DUT"),
            to_ref: VecDeque::new(),
            awaiting: VecDeque::new(),
            refdiv: 0,
            refev: 0,
            ref_printed: 0,
            last_op: None,
            pause_until: 0,
            prog_ok: 0,
            mem_ur: 0,
            dev: [Dev::new(0), Dev::new(1)],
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
            steps,
            wait_until: 0,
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
            plan,
            dma_n: 0,
            sent: vec![],
            checked: 0,
            host_req: vec![],
            host_cpl: vec![],
            acs_ok: 0,
            acs_bad: 0,
            n_direct: 0,
            n_redirect: 0,
            n_viol: 0,
            n_ur: 0,
            any_ok: 0,
            io_ur: 0,
            n_steps,
        };
        s.chk_mon_init();
        s
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.done_out, 0);
        io.set_output(self.q_out[0], 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        io.set_output(self.done_out, u64::from(self.done));
        let live = !(self.done || io.input_has_x(self.rst) || io.input_u64(self.rst) & 1 == 0);
        if !live {
            io.set_output(self.q_out[0], 0);
            return;
        }
        self.cycles += 1;
        // the reply of the SystemVerilog decode to the query of two clocks ago
        if !io.input_has_x(self.r_in[0]) && io.input_u64(self.r_in[0]) & 1 != 0 {
            let r = io.input_u64(self.r_in[1]);
            self.on_reply(r);
        }
        self.step();
        // the next query
        if let Some(q) = self.to_ref.pop_front() {
            io.set_output(self.q_out[0], 1);
            io.set_output(self.q_out[1], q.kind as u64);
            io.set_output(self.q_out[2], q.port as u64);
            io.set_output(self.q_out[3], q.addr);
            io.set_output(self.q_out[4], q.val as u64);
            io.set_output(self.q_out[5], q.aux as u64);
        } else {
            io.set_output(self.q_out[0], 0);
        }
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
        let finished = self.enum_done() && self.mem_stage >= 4 && self.steps.is_empty() && self.to_ref.is_empty() && self.awaiting.is_empty() && self.cycles >= self.wait_until;
        let end_violation = self.first_violation_at.is_some_and(|c| self.cycles >= c + self.settle);
        if finished || end_violation || self.cycles >= self.watch {
            self.finish(io, finished);
        }
    }
}

/// The ACS phases, the 64-bit prefetchable window, the I/O windows and the register read-backs, as a program of steps.
fn program(p: &Plan) -> VecDeque<Step> {
    let mut v: Vec<Vec<Step>> = vec![];
    let ctl = |port: u8, c: u16| Step::Cfg(Op::Wr(true, 1, port, acs::OFF + 4, (c as u32) << 16));
    let ecv = |port: u8, e: u32| Step::Cfg(Op::Wr(true, 1, port, acs::OFF + 8, e));
    let cmd = |port: u8, c: u32| Step::Cfg(Op::Wr(true, 1, port, 0x04, c));
    let d = |kind, addr, at, rid, req, cpl, cls| Step::Dma(Dma { src: 0, kind, addr, at, rid, req, cpl, cls });
    let peer = DEV_BAR[1] + 0x40;
    let own = DEV_BAR[0] + 0x40;
    let nobody = p.dst;
    let r0 = dev_id(0);
    let sta_read = |sta: bool| Step::Cfg(Op::Rd(true, 1, 0, 0x1C, Some(reg1c(true, 0, 0, sta))));
    let sta_clear = Step::Cfg(Op::Wr(true, 1, 0, 0x1C, 1 << 27));
    let ph = |steps: Vec<Step>| -> Vec<Step> {
        let mut s = steps;
        s.push(Step::Wait(700));
        s.push(Step::Check);
        s
    };
    let send = |s: Step| [s, Step::Wait(260)];
    let allow = (p.noise & !4) | 2;
    let block = p.noise | 4 | 2;
    // no ACS: peer-to-peer is routed directly, the rest goes Upstream
    v.push(ph([
        vec![ctl(0, 0)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Dev(1), Cp::Nowhere, Cls::Direct)).to_vec(),
        send(d(Dk::Rd, peer, 0, r0, Rq::Dev(1), Cp::At(0, 0), Cls::Direct)).to_vec(),
        send(d(Dk::Wr, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct)).to_vec(),
        send(d(Dk::Rd, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct)).to_vec(),
    ].concat()));
    // P2P Request Redirect
    v.push(ph([
        vec![ctl(0, acs::RR)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
        send(d(Dk::Rd, peer, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
    ].concat()));
    // Egress Control: the bit of port 1's egress (Port Number 2) blocks, the bit for another port does not
    v.push(ph([
        vec![ctl(0, acs::EG)],
        vec![ecv(0, block)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Violation)).to_vec(),
        send(d(Dk::Rd, peer, 0, r0, Rq::Nowhere, Cp::At(0, 4), Cls::Violation)).to_vec(),
        vec![sta_read(true), sta_clear, sta_read(false)],
        vec![ecv(0, allow)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Dev(1), Cp::Nowhere, Cls::Direct)).to_vec(),
    ].concat()));
    // Egress Control and Request Redirect together: the bit redirects, the clear bit routes directly
    v.push(ph([
        vec![ctl(0, acs::EG | acs::RR)],
        vec![ecv(0, block)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
        vec![ecv(0, allow)],
        send(d(Dk::Wr, peer, 0, r0, Rq::Dev(1), Cp::Nowhere, Cls::Direct)).to_vec(),
    ].concat()));
    // Direct Translated P2P over Request Redirect: only AT = 10b is exempt
    v.push(ph([
        vec![ctl(0, acs::RR | acs::DT)],
        send(d(Dk::Wr, peer, 2, r0, Rq::Dev(1), Cp::Nowhere, Cls::Direct)).to_vec(),
        send(d(Dk::Wr, peer, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
        send(d(Dk::Wr, peer, 1, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
        send(d(Dk::Wr, peer, 3, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec(),
    ].concat()));
    // Source Validation: a device that claims another bus' Requester ID
    v.push(ph([
        vec![ctl(0, acs::SV)],
        send(d(Dk::Wr, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct)).to_vec(),
        send(d(Dk::Wr, nobody, 0, p.spoof, Rq::Nowhere, Cp::Nowhere, Cls::Violation)).to_vec(),
        send(d(Dk::Rd, nobody, 0, p.spoof, Rq::Nowhere, Cp::At(0, 4), Cls::Violation)).to_vec(),
        send(d(Dk::Rd, nobody, 0, 0x0300, Rq::Nowhere, Cp::At(0, 4), Cls::Violation)).to_vec(),
        vec![sta_read(true), sta_clear, sta_read(false)],
    ].concat()));
    // Translation Blocking: AT != 0 on an Upstream memory request
    v.push(ph([
        vec![ctl(0, acs::TB)],
        send(d(Dk::Wr, nobody, 2, r0, Rq::Nowhere, Cp::Nowhere, Cls::Violation)).to_vec(),
        send(d(Dk::Wr, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct)).to_vec(),
        vec![sta_clear],
    ].concat()));
    // Upstream Forwarding: a request that targets the port's own egress (as one redirected by a switch below would) goes Upstream
    v.push(ph([vec![ctl(0, acs::UF)], send(d(Dk::Wr, own, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)).to_vec()].concat()));
    // Bus Master Enable clear: Memory Requests are Unsupported Requests
    v.push(ph([
        vec![ctl(0, 0), cmd(0, 3)],
        send(d(Dk::Wr, nobody, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Ur)).to_vec(),
        send(d(Dk::Rd, nobody, 0, r0, Rq::Nowhere, Cp::At(0, 1), Cls::Ur)).to_vec(),
        vec![cmd(0, 7)],
        send(d(Dk::Wr, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct)).to_vec(),
    ].concat()));
    // P2P Completion Redirect on port 1 (device 1's Completions): the non-RO one goes Upstream, the RO one directly
    v.push(ph([
        vec![ctl(0, 0), ctl(1, acs::CR), Step::Ro(false)],
        send(d(Dk::Rd, peer, 0, r0, Rq::Dev(1), Cp::Host, Cls::Redirect)).to_vec(),
        vec![Step::Wait(300), Step::Ro(true)],
        send(d(Dk::Rd, peer, 0, r0, Rq::Dev(1), Cp::At(0, 0), Cls::Direct)).to_vec(),
        vec![Step::Ro(false), ctl(1, 0)],
    ].concat()));
    // the ACS Extended Capability registers
    v.push(vec![
        ctl(0, 0),
        ecv(0, 0),
        Step::Cfg(Op::Rd(true, 1, 0, acs::OFF, Some(0x0001_000D))),
        Step::Cfg(Op::Rd(true, 1, 0, acs::OFF + 4, Some(0x0000_087F))),
        Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 4, 0xFFFF_FFFF)),
        Step::Cfg(Op::Rd(true, 1, 0, acs::OFF + 4, Some(0x007F_087F))),
        ctl(0, 0),
        Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 8, 0xFFFF_FFFF)),
        Step::Cfg(Op::Rd(true, 1, 0, acs::OFF + 8, Some(0xFD))),
        Step::Cfg(Op::Wr(true, 1, 1, acs::OFF + 8, 0xFFFF_FFFF)),
        Step::Cfg(Op::Rd(true, 1, 1, acs::OFF + 8, Some(0xFB))),
        ecv(0, 0),
        ecv(1, 0),
    ]);
    // order of the ACS phases: the seed rotates them (each programs its own controls)
    let n = v.len();
    let mut out: VecDeque<Step> = VecDeque::new();
    // I/O, Memory and Bus Master Enable on the Upstream Port and both Downstream Ports (enumeration enabled Memory Space only)
    out.push_back(Step::Cfg(Op::Wr(false, 0, 0, 0x04, 7)));
    out.push_back(cmd(0, 7));
    out.push_back(cmd(1, 7));
    for k in 0..n - 1 {
        out.extend(v[(k + p.rot) % (n - 1)].iter().copied());
    }
    out.extend(v[n - 1].iter().copied());
    // ---- 64-bit prefetchable window: port 1 owns [pf, pf + 1 MB), port 0 the next megabyte, the Upstream Port four around them
    let pf = p.pf_base;
    let pfops = |t1: bool, b: u8, dv: u8, lo: u64, hi: u64| {
        [Step::Cfg(Op::Wr(t1, b, dv, 0x24, win_regs(lo, hi))), Step::Cfg(Op::Wr(t1, b, dv, 0x28, (lo >> 32) as u32)), Step::Cfg(Op::Wr(t1, b, dv, 0x2C, (hi >> 32) as u32))]
    };
    out.extend(pfops(false, 0, 0, pf - 0x10_0000, pf + 0x2F_FFFF));
    out.extend(pfops(true, 1, 1, pf, pf + 0xF_FFFF));
    out.extend(pfops(true, 1, 0, pf + 0x10_0000, pf + 0x1F_FFFF));
    // device 1's BAR 0 moves into its prefetchable window (a 64-bit BAR: both DWORDs)
    out.push_back(Step::Cfg(Op::Wr(true, 3, 0, 0x10, pf as u32)));
    out.push_back(Step::Cfg(Op::Wr(true, 3, 0, 0x14, (pf >> 32) as u32)));
    out.push_back(Step::Cfg(Op::MPoll(pf + HDM_BASE as u64 + 0x20, C_COMMITTED)));
    out.push_back(Step::Cfg(Op::MWr(pf + HDM_BASE as u64 + 4, 2)));
    for a in [pf + 0xF_FFFC, pf + 0x10_0000, pf + 0x1F_FFFC] {
        out.push_back(Step::Cfg(Op::MRdAny(a)));
    }
    for a in [pf - 4, pf + 0x20_0000, pf - 0x10_0000] {
        out.push_back(Step::Cfg(Op::MUr(a)));
    }
    // a prefetchable window below 4 GB (port 0), port 1's window empty (limit below base): the same low 32 bits above 4 GB are nobody's
    out.extend(pfops(false, 0, 0, p.lo_pf, p.lo_pf + 0xF_FFFF));
    out.extend(pfops(true, 1, 0, p.lo_pf, p.lo_pf + 0xF_FFFF));
    out.extend(pfops(true, 1, 1, 0x10_0000, 0));
    out.push_back(Step::Cfg(Op::MRdAny(p.lo_pf + 8)));
    out.push_back(Step::Cfg(Op::MRdAny(p.lo_pf + 0xF_FFFC)));
    out.push_back(Step::Cfg(Op::MUr(p.lo_pf + 0x1_0000_0000 + 8)));
    out.push_back(Step::Cfg(Op::MUr(p.lo_pf + 0x10_0000)));
    for (port, lo, hi) in [(0u8, p.lo_pf, p.lo_pf + 0xF_FFFF)] {
        let (a, b) = (win_regs(lo, hi) & 0xFFFF | 1, win_regs(lo, hi) >> 16 | 1);
        out.push_back(Step::Cfg(Op::Rd(true, 1, port, 0x24, Some(a | b << 16))));
        out.push_back(Step::Cfg(Op::Rd(true, 1, port, 0x28, Some(0))));
    }
    // ---- I/O: port 0 has a 32-bit I/O window (above 1 MB), port 1 a 16-bit one; the Upstream Port's window spans both and a megabyte more above port 0's
    let (io0, io1) = (p.io0, p.io1);
    let ioops = |t1: bool, b: u8, dv: u8, lo: u32, hi: u32, up: bool| -> Vec<Step> {
        let mut s = vec![Step::Cfg(Op::Wr(t1, b, dv, 0x1C, (lo >> 8) & 0xF0 | ((hi >> 8) & 0xF0) << 8))];
        s.push(Step::Cfg(Op::Wr(t1, b, dv, 0x30, if up { (lo >> 16) | (hi >> 16) << 16 } else { 0xFFFF_FFFF })));
        s
    };
    out.extend(ioops(false, 0, 0, io1, io0 + 0x1FFF, true));
    out.extend(ioops(true, 1, 0, io0, io0 + 0xFFF, true));
    // the 16-bit bridge's upper 16 bits registers ignore this write and read 0
    out.extend(ioops(true, 1, 1, io1, io1 + 0xFFF, false));
    out.push_back(Step::Cfg(Op::Rd(true, 1, 1, 0x30, Some(0))));
    out.push_back(Step::Cfg(Op::Rd(true, 1, 1, 0x1C, Some(reg1c(false, io1, io1 + 0xFFF, false)))));
    out.push_back(Step::Cfg(Op::Rd(true, 1, 0, 0x30, Some((io0 >> 16) | ((io0 + 0xFFF) >> 16) << 16))));
    for a in [io0 + 4, io0 + 0xFFC, io1 + 8, io1 + 0xFFC] {
        out.push_back(Step::Cfg(Op::IoRd(a)));
    }
    // outside every window of the switch: Unsupported Request from the switch itself
    for a in [io0 + 0x1000, io1 + 0x1000, io1 + 0x1_0000, io1 - 1] {
        out.push_back(Step::Cfg(Op::IoRd(a)));
    }
    // I/O Space Enable of port 0 clear: its window forwards nothing
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, 0x04, 6)));
    out.push_back(Step::Cfg(Op::IoRd(io0 + 4)));
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, 0x04, 7)));
    // a peer-to-peer I/O request (device 0 to port 1's window) is routed directly, or redirected
    out.push_back(Step::Dma(Dma { src: 0, kind: Dk::Io, addr: io1 as u64 + 8, at: 0, rid: r0, req: Rq::Dev(1), cpl: Cp::At(0, 1), cls: Cls::Direct }));
    out.push_back(Step::Wait(500));
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 4, (acs::RR as u32) << 16)));
    out.push_back(Step::Dma(Dma { src: 0, kind: Dk::Io, addr: io1 as u64 + 8, at: 0, rid: r0, req: Rq::Host, cpl: Cp::Nowhere, cls: Cls::Redirect }));
    out.push_back(Step::Wait(500));
    out.push_back(Step::Check);
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 4, 0)));
    out
}

impl CxlSwitch {
    fn chk_mon_init(&mut self) {}

    fn enum_done(&self) -> bool {
        self.q.is_empty() && self.inflight.is_none()
    }

    fn links_up(&self) -> bool {
        self.host.link_active() && self.links[0].link_active() && self.links[1].link_active()
    }

    fn feed(&mut self, ev: SwCfgEv) {
        self.cfgchk.feed_at(self.cycles * 1000, ev);
    }

    // ---- the decisions: the Rust model, or the reply of the SystemVerilog decode --------------------------------------------------------------------------------

    fn class_of(r: u64) -> (u8, usize, Option<u8>, bool, u32) {
        let c = r as u32;
        let st = (c >> 16) as u8;
        (c as u8, (c >> 8) as u8 as usize, if st == 0xFF { None } else { Some(st) }, c >> 24 & 1 != 0, (r >> 32) as u32)
    }

    fn dec_of(p: &Pend, r: u64) -> Dec {
        let (cls, port, st, t0, data) = Self::class_of(r);
        match p {
            Pend::Cfg { .. } => Dec::Cfg(
                match cls {
                    1 => CfgRoute::Usp,
                    5 => CfgRoute::DspHdr(port),
                    2 => CfgRoute::Down(port, t0),
                    _ => CfgRoute::Ur,
                },
                data,
            ),
            Pend::Mem { .. } => Dec::Mem(match cls {
                1 => MemRoute::Usp,
                2 => MemRoute::Down(port),
                _ => MemRoute::Ur,
            }),
            Pend::Io { .. } => Dec::Io(if cls == 2 { IoRoute::Down(port) } else { IoRoute::Ur }),
            Pend::UpReq { .. } | Pend::UpCpl { .. } => Dec::Up(match cls {
                1 => UpDid::Usp,
                2 => UpDid::Peer(port),
                3 => UpDid::Up,
                4 => UpDid::Viol(st),
                _ => UpDid::Ur(st),
            }),
        }
    }

    /// The model's decision (it also performs a header write / read on its registers).
    fn model_dec(&mut self, p: &Pend) -> Dec {
        match p {
            Pend::Cfg { type1, bus, dev, write, off, val, .. } => {
                let route = self.cfgsw.forward(*type1, *bus, *dev);
                let mut data = 0;
                if matches!(route, CfgRoute::Usp | CfgRoute::DspHdr(_)) {
                    if *write {
                        self.cfgsw.write_hdr(route, *off, *val);
                    } else {
                        data = self.cfgsw.read_hdr(route, *off);
                    }
                }
                Dec::Cfg(route, data)
            }
            Pend::Mem { addr, .. } => Dec::Mem(self.cfgsw.forward_mem(*addr)),
            Pend::Io { addr, .. } => Dec::Io(self.cfgsw.forward_io(*addr)),
            Pend::UpReq { i, addr, at, rid, posted, io, .. } => Dec::Up(self.cfgsw.up_request(*i, *io, *addr, *at, *rid, *posted)),
            Pend::UpCpl { i, dest, ro, .. } => Dec::Up(self.cfgsw.up_completion(*i, *dest, *ro)),
        }
    }

    fn query_of(p: &Pend) -> Q {
        match p {
            Pend::Cfg { type1, bus, dev, write, off, val, .. } => Q { kind: 1, port: 0, addr: (*bus as u64) | (*dev as u64) << 8 | (*type1 as u64) << 16 | (*write as u64) << 17 | (*off as u64) << 32, val: *val, aux: 0 },
            Pend::Mem { addr, wide, .. } => Q { kind: 2, port: 0, addr: *addr, val: 0, aux: *wide as u16 },
            Pend::Io { addr, .. } => Q { kind: 3, port: 0, addr: *addr as u64, val: 0, aux: 0 },
            Pend::UpReq { i, addr, at, rid, posted, io, .. } => Q { kind: 4, port: *i as u8, addr: *addr, val: *rid as u32, aux: (*at as u16) | (*io as u16) << 2 | (*posted as u16) << 3 },
            Pend::UpCpl { i, dest, ro, .. } => Q { kind: 5, port: *i as u8, addr: 0, val: *dest as u32, aux: *ro as u16 },
        }
    }

    /// The events the checker sees for a decided TLP (a configuration request also gives the header write / read).
    fn events(p: &Pend, d: Dec) -> Vec<SwCfgEv> {
        match (p, d) {
            (Pend::Cfg { type1, bus, dev, write, off, val, .. }, Dec::Cfg(route, data)) => {
                let mut v = vec![SwCfgEv::Req { type1: *type1, bus: *bus, dev: *dev, did: route }];
                let port = match route {
                    CfgRoute::Usp => Some(None),
                    CfgRoute::DspHdr(i) => Some(Some(i)),
                    _ => None,
                };
                if let Some(port) = port {
                    v.push(if *write { SwCfgEv::Wr { port, off: *off, val: *val } } else { SwCfgEv::Rd { port, off: *off, val: data } });
                }
                v
            }
            (Pend::Mem { addr, wide, .. }, Dec::Mem(r)) => vec![SwCfgEv::MemReqF { addr: *addr, wide: *wide, did: r }],
            (Pend::Io { addr, .. }, Dec::Io(r)) => vec![SwCfgEv::IoReq { addr: *addr, did: r }],
            (Pend::UpReq { i, addr, at, rid, posted, io, .. }, Dec::Up(u)) => vec![SwCfgEv::UpReq { ingress: *i, io: *io, addr: *addr, at: *at, rid: *rid, posted: *posted, did: u }],
            (Pend::UpCpl { i, dest, ro, .. }, Dec::Up(u)) => vec![SwCfgEv::UpCpl { ingress: *i, dest: *dest, ro: *ro, did: u }],
            _ => vec![],
        }
    }

    /// A TLP of the switch needs a decision: ask the SystemVerilog decode; the model decides at once (shadow) or the reply does (DUT).
    fn submit(&mut self, p: Pend) {
        let q = Self::query_of(&p);
        // what the checker prescribes for it (before any of its events is fed)
        let (exp, exp_data) = self.prescribe(&p);
        let mask = if matches!(p, Pend::Cfg { off: 0x1C, .. }) { !(1u32 << 27) } else { u32::MAX };
        self.to_ref.push_back(q);
        if self.dut {
            self.awaiting.push_back(Slot { exp, exp_data, mask, pend: Some(p) });
        } else {
            let d = self.model_dec(&p);
            self.awaiting.push_back(Slot { exp, exp_data, mask, pend: None });
            self.apply(p, d);
        }
    }

    /// The reply the checker prescribes for a query (route code, and for a header read the register value).
    fn prescribe(&self, p: &Pend) -> (Exp, Exp) {
        match p {
            Pend::Cfg { type1, bus, dev, write, off, .. } => {
                let exp = self.cfgchk.want_code(&SwCfgEv::Req { type1: *type1, bus: *bus, dev: *dev, did: CfgRoute::Ur });
                let data = match exp {
                    Exp::Code(c) if !*write && matches!(c as u8, 1 | 5) => {
                        let port = if c as u8 == 1 { None } else { Some((c >> 8) as u8 as usize) };
                        self.cfgchk.want_code(&SwCfgEv::Rd { port, off: *off, val: 0 })
                    }
                    _ => Exp::Skip,
                };
                (exp, data)
            }
            _ => (self.want_of_pend(p), Exp::Skip),
        }
    }

    fn want_of_pend(&self, p: &Pend) -> Exp {
        let dummy = match p {
            Pend::Mem { addr, wide, .. } => SwCfgEv::MemReqF { addr: *addr, wide: *wide, did: MemRoute::Ur },
            Pend::Io { addr, .. } => SwCfgEv::IoReq { addr: *addr, did: IoRoute::Ur },
            Pend::UpReq { i, addr, at, rid, posted, io, .. } => SwCfgEv::UpReq { ingress: *i, io: *io, addr: *addr, at: *at, rid: *rid, posted: *posted, did: UpDid::Up },
            Pend::UpCpl { i, dest, ro, .. } => SwCfgEv::UpCpl { ingress: *i, dest: *dest, ro: *ro, did: UpDid::Up },
            Pend::Cfg { .. } => return Exp::Skip,
        };
        self.cfgchk.want_code(&dummy)
    }

    fn on_reply(&mut self, r: u64) {
        let Some(slot) = self.awaiting.pop_front() else {
            self.refdiv += 1;
            return;
        };
        self.refev += 1;
        if let Some(p) = slot.pend {
            // DUT: the reply is the switch's decision
            let d = Self::dec_of(&p, r);
            self.apply(p, d);
            return;
        }
        // shadow: the reply must be what the checker prescribes
        let (cls, _, _, _, data) = Self::class_of(r);
        let mut bad = false;
        match slot.exp {
            Exp::Code(c) => bad |= (r as u32) != c,
            Exp::Undefined => bad |= cls != 254,
            Exp::Skip => {}
        }
        if let Exp::Code(c) = slot.exp_data {
            bad |= (data ^ c) & slot.mask != 0;
        }
        if bad {
            self.refdiv += 1;
            if self.ref_printed < 8 {
                self.ref_printed += 1;
                eprintln!("CXL REFDIV reply {r:#018x} expected {:?} data {:?} (clock {})", slot.exp, slot.exp_data, self.cycles);
            }
        }
    }

    /// Carry out a decision: feed the checker, forward or answer the TLP.
    fn apply(&mut self, p: Pend, d: Dec) {
        for e in Self::events(&p, d) {
            self.feed(e);
        }
        match (p, d) {
            (Pend::Cfg { tlp, write, off, val, .. }, Dec::Cfg(route, data)) => {
                let Base::Cfg { tag, dest, reg, .. } = tlp.base else { return };
                match route {
                    CfgRoute::Usp | CfgRoute::DspHdr(_) => {
                        if write {
                            if route == CfgRoute::Usp && off == 0x10 {
                                self.usp_bar = (val & !0xFFFF) as u64;
                            }
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &[]));
                        } else {
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &data.to_le_bytes()));
                        }
                    }
                    CfgRoute::Down(i, as_type0) => {
                        let mut f = FmTlp::cfg_request(RID, tag, dest, reg, !as_type0, if tlp.payload.is_empty() { None } else { Some(0) }, 0xF, None);
                        f.payload = tlp.payload.clone();
                        self.links[i].dn.send_tlp(&f);
                    }
                    CfgRoute::Ur => self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 1, 0, 0, &[])),
                }
            }
            (Pend::Mem { tlp, addr, .. }, Dec::Mem(route)) => {
                let Base::Mem { tag, .. } = tlp.base else { return };
                let read = matches!(tlp.typ, ty::MRD32 | ty::MRD64);
                match route {
                    MemRoute::Usp => {
                        let off = addr.wrapping_sub(if self.dut { self.usp_bar } else { self.cfgsw.usp.bar0 as u64 });
                        if read {
                            let v = self.usp_regs.read32(off as u16);
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if tlp.payload.len() >= 4 {
                            let v = u32::from_le_bytes([tlp.payload[0], tlp.payload[1], tlp.payload[2], tlp.payload[3]]);
                            self.usp_regs.write32(off as u16, v);
                        }
                    }
                    MemRoute::Down(i) => self.links[i].dn.send_tlp(&tlp),
                    MemRoute::Ur => {
                        if read {
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 1, 0, 0, &[]));
                        }
                    }
                }
            }
            (Pend::Io { tlp, .. }, Dec::Io(route)) => {
                let Base::Io { tag, .. } = tlp.base else { return };
                match route {
                    IoRoute::Down(i) => self.links[i].dn.send_tlp(&tlp),
                    IoRoute::Ur => self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 1, 0, 0, &[])),
                }
            }
            (Pend::UpReq { i, tlp, rid, .. }, Dec::Up(u)) => {
                if std::env::var_os("SW_DEBUG").is_some() {
                    eprintln!("clock {} UpReq from port {i} typ {} {:?} -> {u:?}", self.cycles, tlp.typ, tlp.base);
                }
                let tag = match tlp.base {
                    Base::Mem { tag, .. } | Base::Io { tag, .. } => tag,
                    _ => 0,
                };
                match u {
                    UpDid::Peer(j) => self.links[j].dn.send_tlp(&tlp),
                    UpDid::Up => self.host.up.send_tlp(&tlp),
                    UpDid::Usp => {}
                    UpDid::Ur(s) | UpDid::Viol(s) => {
                        if let Some(st) = s {
                            self.links[i].dn.send_tlp(&FmTlp::completion(dsp_id(i), rid, tag, st, 0, 0, &[]));
                        }
                    }
                }
            }
            (Pend::UpCpl { tlp, .. }, Dec::Up(u)) => match u {
                UpDid::Peer(j) => self.links[j].dn.send_tlp(&tlp),
                UpDid::Up => self.host.up.send_tlp(&tlp),
                _ => {}
            },
            _ => {}
        }
    }

    fn step(&mut self) {
        self.host.step();
        self.links[0].step();
        self.links[1].step();
        let now = self.cycles * 1000;
        // ---- the switch, CXL.io: requests from the Upstream Port
        self.usp_regs.now = now;
        self.usp_regs.tick(now);
        self.sync_usp_decoder();
        while let Some(t) = self.host.up.recv_tlp() {
            match t.base {
                Base::Mem { addr, wide, .. } => self.submit(Pend::Mem { tlp: t.clone(), addr, wide }),
                Base::Io { addr, .. } => self.submit(Pend::Io { tlp: t.clone(), addr }),
                Base::Cfg { dest, reg, .. } => {
                    let type1 = matches!(t.typ, ty::CFGRD1 | ty::CFGWR1);
                    let write = matches!(t.typ, ty::CFGWR0 | ty::CFGWR1);
                    let val = if write && t.payload.len() >= 4 { u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]) } else { 0 };
                    self.submit(Pend::Cfg { tlp: t.clone(), type1, bus: (dest >> 8) as u8, dev: ((dest >> 3) & 31) as u8, write, off: reg << 2, val });
                }
                _ => {}
            }
        }
        // ---- TLPs from the devices: Completions and Requests go through the ACS controls of their Downstream Port
        for i in 0..2 {
            while let Some(c) = self.links[i].dn.recv_tlp() {
                match c.base {
                    Base::Cpl { dest, .. } => self.submit(Pend::UpCpl { i, tlp: c.clone(), dest, ro: c.attr & 2 != 0 }),
                    Base::Mem { addr, rid, at, .. } => {
                        let posted = matches!(c.typ, ty::MWR32 | ty::MWR64);
                        self.submit(Pend::UpReq { i, tlp: c.clone(), addr, at, rid, posted, io: false });
                    }
                    Base::Io { addr, rid, .. } => self.submit(Pend::UpReq { i, tlp: c.clone(), addr: addr as u64, at: 0, rid, posted: false, io: true }),
                    _ => self.host.up.send_tlp(&c),
                }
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
        if self.enum_done() && self.mem_stage >= 4 {
            self.host_steps();
        }
    }

    fn host_cfg(&mut self) {
        while let Some(c) = self.host.dn.recv_tlp() {
            match c.base {
                Base::Mem { tag, .. } | Base::Io { tag, .. } => {
                    self.host_req.push(tag);
                    continue;
                }
                Base::Cpl { tag, .. } if tag >= DMA_TAG => {
                    self.host_cpl.push(tag);
                    continue;
                }
                _ => {}
            }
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
                    Op::MPoll(_, m) => {
                        if status == 0 && v & m == m {
                            self.prog_ok += 1;
                        } else {
                            // not committed yet: read again after a pause
                            self.q.push_front(op);
                            self.pause_until = self.cycles + 400;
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
                    Op::MRdAny(_) => {
                        if status == 0 {
                            self.any_ok += 1;
                        } else {
                            self.enum_bad += 1;
                        }
                        continue;
                    }
                    Op::IoRd(_) => {
                        if status == 1 {
                            self.io_ur += 1;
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
            Op::MPoll(a, _) | Op::MUr(a) | Op::MRdAny(a) => {
                self.host.dn.send_tlp(&FmTlp::mem_read(RID, self.tag, a, 1, 0xF, 0));
                self.last_op = Some(op);
                self.inflight = Some((self.tag, None));
                return;
            }
            Op::IoRd(a) => {
                self.host.dn.send_tlp(&FmTlp::io_request(RID, self.tag, a, None, 0xF));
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

    /// The steps after the memory stage: configuration through the host's queue, DMA from the devices, waits, checks.
    fn host_steps(&mut self) {
        if self.cycles < self.wait_until || !self.enum_done() {
            return;
        }
        let Some(s) = self.steps.pop_front() else { return };
        match s {
            Step::Cfg(op) => {
                self.q.push_back(op);
                self.wait_until = self.cycles + 20;
            }
            Step::Wait(n) => self.wait_until = self.cycles + n,
            Step::Ro(b) => self.dev[1].cpl_ro = b,
            Step::Dma(d) => {
                let tag = DMA_TAG + self.dma_n;
                self.dma_n += 1;
                let data = (self.plan.data ^ tag as u32).to_le_bytes();
                let mut t = match d.kind {
                    Dk::Wr => FmTlp::mem_write(d.rid, tag, d.addr, &data, 0xF, 0),
                    Dk::Rd => FmTlp::mem_read(d.rid, tag, d.addr, 1, 0xF, 0),
                    Dk::Io => FmTlp::io_request(d.rid, tag, d.addr as u32, None, 0xF),
                };
                if let Base::Mem { at, .. } = &mut t.base {
                    *at = d.at;
                }
                self.links[d.src].up.send_tlp(&t);
                self.sent.push((tag, d));
                self.wait_until = self.cycles + 20;
            }
            Step::Check => {
                for k in self.checked..self.sent.len() {
                    let (tag, d) = self.sent[k];
                    let at_dev = |j: usize| self.dev[j].rx_req.contains(&tag);
                    let at_host = self.host_req.contains(&tag);
                    let req_ok = match d.req {
                        Rq::Dev(j) => at_dev(j) && !at_dev(1 - j) && !at_host,
                        Rq::Host => at_host && !at_dev(0) && !at_dev(1),
                        Rq::Nowhere => !at_host && !at_dev(0) && !at_dev(1),
                    };
                    let cpl_at = |j: usize, s: u8| self.dev[j].rx_cpl.contains(&(tag, s));
                    let any_dev_cpl = self.dev.iter().any(|v| v.rx_cpl.iter().any(|c| c.0 == tag));
                    let host_cpl = self.host_cpl.contains(&tag);
                    let cpl_ok = match d.cpl {
                        Cp::At(j, s) => cpl_at(j, s) && !host_cpl && self.dev.iter().map(|v| v.rx_cpl.iter().filter(|c| c.0 == tag).count()).sum::<usize>() == 1,
                        Cp::Host => host_cpl && !any_dev_cpl,
                        Cp::Nowhere => !host_cpl && !any_dev_cpl,
                    };
                    if req_ok && cpl_ok {
                        self.acs_ok += 1;
                        match d.cls {
                            Cls::Direct if matches!(d.req, Rq::Dev(_)) => self.n_direct += 1,
                            Cls::Redirect => self.n_redirect += 1,
                            Cls::Violation => self.n_viol += 1,
                            Cls::Ur => self.n_ur += 1,
                            Cls::Direct => {}
                        }
                    } else {
                        self.acs_bad += 1;
                        if self.acs_bad <= 16 {
                            eprintln!("CXL ACS op {tag:#x} {d:?}: request ok={req_ok} completion ok={cpl_ok}");
                        }
                    }
                }
                self.checked = self.sent.len();
            }
        }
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

    /// The expected counters of the whole program (the ACS table, the windows, the I/O probes).
    fn ok(&self) -> bool {
        // 9 identity / bus-number reads and the DVSEC walk heads, 2 programs of Downstream Ports and 1 of the Upstream Port are acknowledged but not counted
        let base = self.enum_bad == 0 && self.enum_ok >= 7 && self.cfg_ur == 1 && self.usp_synced && self.mem_bad == 0 && self.mem_ok == 16 && self.miss_ok == 1 && self.dev[0].writes == 8 && self.dev[1].writes == 8;
        // 4 polls (3 commits and one read through the 64-bit window), UR: the old miss, 3 around the 64-bit window, 2 around the low one; 5 reads claimed by a window; I/O: 4 forwarded
        // (2 to each device, the 5th I/O Space Enable probe and the 2 peer-to-peer ones counted by the devices), 4 + 1 rejected by the switch, and every ACS operation as the table says
        base && self.prog_ok == 4 && self.mem_ur == 6 && self.any_ok == 5 && self.io_ur == 9 && self.dev[0].io_seen == 2 && self.dev[1].io_seen == 3 && self.acs_bad == 0 && self.acs_ok as usize == self.sent.len() && !self.sent.is_empty() && self.refdiv == 0 && self.refev > 0
    }

    fn finish(&mut self, io: &mut Io<'_>, finished: bool) {
        self.done = true;
        let ids = io_ids(self);
        let ok = ids.is_empty() && finished && self.ok();
        let counters = format!(
            "enum_ok={} cfg_ur={} mem_wr={} mem_rd={} miss={} dev0_wr={} dev1_wr={} prog={} mem_ur={} acs_ok={} acs_ops={} direct={} redirect={} viol={} ur={} any={} io_ur={} io_dev={} refev={} seed={} pf={:#x} io0={:#x} io1={:#x}",
            self.enum_ok,
            self.cfg_ur,
            self.dev[0].writes + self.dev[1].writes,
            self.mem_ok,
            self.miss_ok,
            self.dev[0].writes,
            self.dev[1].writes,
            self.prog_ok,
            self.mem_ur,
            self.acs_ok,
            self.sent.len(),
            self.n_direct,
            self.n_redirect,
            self.n_viol,
            self.n_ur,
            self.any_ok,
            self.io_ur,
            self.dev[0].io_seen + self.dev[1].io_seen,
            self.refev,
            self.plan.seed,
            self.plan.pf_base,
            self.plan.io0,
            self.plan.io1
        );
        if ok {
            io.print(&format!("CXL E2E PASS [tb.sw] {counters}\n"));
        } else {
            let why = if !ids.is_empty() {
                "rule violations".to_string()
            } else if !finished {
                format!("watchdog after {} clocks: {counters} steps_left={}/{}", self.cycles, self.steps.len(), self.n_steps)
            } else {
                format!("scenario failed: {counters} enum_bad={} mem_bad={} acs_bad={} refdiv={}", self.enum_bad, self.mem_bad, self.acs_bad, self.refdiv)
            };
            io.print(&format!("CXL E2E FAIL [tb.sw]: {why}\n"));
        }
        io.print(&format!("CXL RULES [tb.sw] {}\n", ids.join(" ")));
        io.set_output(self.done_out, 1);
        io.finish();
    }
}
