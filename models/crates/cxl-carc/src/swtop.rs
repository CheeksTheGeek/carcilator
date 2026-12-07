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
//!     address that aliases it above 4 GB, 32-bit and 16-bit I/O windows with probes at their edges, the window registers read back,
//!   * the phases of round 6 (always on; each leaves the switch as it found it, apart from the Downstream Ports' BAR 0 and the alternate windows): (a) the alternate ranges of the CXL
//!     DVSEC for Ports at 200h of the Upstream Port and both Downstream Ports (nothing decoded while Alt Memory and ID Space Enable = 0, then the Alternate Memory / Prefetchable
//!     windows regardless of Memory Space Enable, the Type 1 forwarding of the Alternate Bus range counted by the devices, Alt BME for a requester inside the range), (b) ISA Enable,
//!     VGA Enable and VGA 16-bit Decode of the Bridge Control register (host I/O and memory reads, requests of a device at the secondary side), (c) the ACS Enhanced Capability
//!     (BAR 0 of the Downstream Ports served by the switch, I/O Request Blocking, DSP / USP Memory Target Access, Unclaimed Request Redirect), (d) Upstream Messages (Source
//!     Validation covers them, Bus Master Enable does not stop them), (e) the AER logging of the ACS Violations of Downstream Port 0 read back (status, mask, severity, First Error
//!     Pointer, Header Log, write-1-to-clear), (f) a request of a device for BAR 0 of the Upstream Port (served: the data comes back on its link, a posted write lands in the
//!     registers), an unsolicited Completion forwarded Upstream by Upstream Forwarding, the 64-bit-format read below 4 GB and the other cases the specification leaves undefined,
//!     (g) the Upstream Port's device: NFN = 3 Functions (build parameter `NFN`) with the ACS capability of a Multi-Function Device read / written through Type 0 requests with the
//!     Function Number, Function-originated Requests and Completions injected into the switch node (`Step::Mfd`) and judged by `cxl::mfd`; NFN = 1 (config `sw1`): a Null Extended
//!     Capability at 100h and no ACS registers.
//!
//! Time: every event the checkers see (`SwCfgEv`, `SwEv`, `MfdEv`, the link monitors' `t`) is stamped with `io.time()` (ps) of the evaluation in progress; the clock of `tb_sw.sv` has its
//! posedges at 500 + k * 1000 ps, so a stamp is 500 mod 1000 (`run_all.sh` checks every violation line of a FAIL run). The only remaining `cycles * 1000` is `now` of the HDM register
//! blocks (commit delays / timers of `CompRegs`: a model-internal clock, not an observation), the cycle counters of the program (`cycles`, pauses, waits) and the watchdog.
//!
//! Every switch decision is also sent as a query to the SystemVerilog switch decode reference `cxl_swdec.sv` (ports q_*, reply r_*): by default the Rust model decides and the
//! reply is compared with what the checker prescribes (a difference is reported as `REF-DIV`, not as a rule); with `+CXL_SW_DUT=1` the SystemVerilog decode IS the switch
//! (its registers, its decisions; the Rust model is not consulted) and the checker judges it.
//!
//! Plusarg `+CXL_SW_FAULT=<names>` arms faults of the Rust model: `wrong_way` (CXL-SW1), `tag_changed` (SW2), `forward_miss` (SW3), `cfg_out_of_range` (SW4), `mem_wrong_port`
//! (SW5), `mem_forward_miss` (SW6), and the field names of `SwCfgFaults` / `AcsFaults` (SW7 .. SW18, AC1 .. AC14, AC18 .. AC21); the faults of the Multi-Function Device model
//! `MfdFaults` are named `mfd_<field>` (CXL-AC15 .. AC17, AC9). `+SEED=n` moves the windows, the I/O windows, the alternate ranges, the Downstream Ports' BARs, the Functions' BARs,
//! requester IDs, data and the order of the ACS phases. Output lines as `CxlHost`; the PASS line prints each feature counter as `name=done/planned`.
//!
//! No verdict (the specification leaves the handling undefined; the checkers give none, the SV reference answers class 254, the program completes without asserting what the
//! switch did and counts them in `undef`): a memory read of the host with the 64-bit header format at an address below 4 GB (2.2.4.1), a VGA address received at the secondary side
//! of a port with VGA Enable, a request or Completion that targets the ingress port's own egress without Upstream Forwarding, a Function's request for its own BAR.

use carcilator_rt::foreign::{Foreign, Init, Io};
use cxl::cfg::*;
use cxl::flex::*;
use cxl::hdm::{C_COMMIT, C_COMMITTED, C_IW_SHIFT, C_LOC, CompRegs, Decode, HDM_BASE, HdmFaults};
use cxl::mfd::{Mfd, MfdChecker, MfdDid, MfdEv};
use cxl::msg::*;
use cxl::port::*;
use cxl::swacs::AcsRegs;
use cxl::swcfg::*;
use cxl::swref::acs;
use cxl::switch::*;
use pcie_flit::ohc::OhcA;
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
/// The Message Code of the Upstream Messages the devices send (Vendor_Defined Type 0, routed to the Root Complex).
const MSG_CODE: u8 = 0x7E;
/// A wait longer than the settle time (4000 clocks) of a run that found a violation: a defect whose first finding is followed by findings of other rules (the state it left behind)
/// is reported with its own rule only, because the run ends before the later phase starts.
const GAP: u64 = 4500;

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
    /// Alternate Bus Base of the Upstream Port (its range is 16 buses; Downstream Port 0 the lower 8, port 1 the upper 8)
    alt_bus: u8,
    /// 16 MB aligned base of the Alternate Memory windows (3 MB: port 0, port 1 and a megabyte only the Upstream Port claims), Alternate Prefetchable window base (above 512 GB)
    alt_np: u64,
    alt_pf: u64,
    /// BAR 0 of Downstream Port 0 / 1 (64 KB aligned, inside the Downstream Port's own memory window)
    dbar: [u64; 2],
    /// the Functions' BAR 0 base of the Multi-Function Device (Functions 1 and 2 at +1000h, +2000h)
    fn_base: u64,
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
            alt_bus: (0x10 + r.below(0x60)) as u8,
            alt_np: 0xC000_0000 + (r.below(0x20) << 24),
            alt_pf: (0x80 + r.below(0x40)) << 32,
            dbar: [0xA000_0000 | (1 + r.below(15)) << 16, 0xA010_0000 | (1 + r.below(15)) << 16],
            fn_base: 0xE000_0000 + (r.below(0x80) << 20),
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
    /// the first data DWORD of each Completion with data, by tag
    rx_data: HashMap<u16, u32>,
    io_seen: u32,
    /// Type 1 configuration requests received (the switch forwards them only by the bus-number rules), and every request (memory, I/O, configuration) received
    t1_seen: u32,
    seen: u32,
}

impl Dev {
    fn new(i: usize) -> Dev {
        let cfg = CxlCfg::new(CxlCfgParams::new(DevType::Type3), CfgFaults::default());
        // the decoders are programmed by the host's memory writes through the switch
        let regs = CompRegs::new(4, HdmFaults::default());
        Dev { cfg, regs, mem: HashMap::new(), reads: 0, writes: 0, inited: false, id: dev_id(i), cpl_ro: false, rx_req: vec![], rx_cpl: vec![], rx_data: HashMap::new(), io_seen: 0, t1_seen: 0, seen: 0 }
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
                    if t.payload.len() >= 4 {
                        self.rx_data.insert(tag, u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]));
                    }
                }
                Base::Io { rid, tag, .. } => {
                    self.seen += 1;
                    self.io_seen += 1;
                    self.rx_req.push(tag);
                    // no I/O space: Unsupported Request
                    p.send_tlp(&self.cpl(rid, tag, 1, &[]));
                }
                Base::Mem { rid, tag, addr, .. } => {
                    self.seen += 1;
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
                        self.seen += 1;
                        let v = self.cfg.read32(reg << 2);
                        p.send_tlp(&self.cpl(RID, tag, 0, &v.to_le_bytes()));
                    }
                    ty::CFGWR0 => {
                        self.seen += 1;
                        let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                        self.cfg.write32(reg << 2, v, 0xF);
                        p.send_tlp(&self.cpl(RID, tag, 0, &[]));
                    }
                    _ => {
                        self.seen += 1;
                        self.t1_seen += 1;
                        p.send_tlp(&self.cpl(RID, tag, 1, &[]))
                    }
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
    /// A request of the host whose outcome is judged on the host side (what came back, which device saw it) and counted in a feature counter.
    X(Xk, Want, Ctr),
    /// A configuration read of Function `g` (Type 0, the Upstream Port's bus, Device 0) or of any Type 1 / Type 0 target: (type1, bus, dev, function, offset, expected data, counter).
    Rc(bool, u8, u8, u8, u16, Option<u32>, Ctr),
    /// The same for a write: Successful Completion is the expectation.
    Wc(bool, u8, u8, u8, u16, u32, Ctr),
}

/// The request kind of an `Op::X`.
#[derive(Clone, Copy, Debug)]
enum Xk {
    /// a memory read (3 DW header below 4 GB, 4 DW above)
    Mem(u64),
    /// a memory read with the 64-bit header format whatever the address
    Mem64(u64),
    Io(u32),
    /// a Type 1 / Type 0 configuration read of (bus, device) at offset 0
    Cfg(bool, u8, u8),
}

/// What the host expects of an `Op::X`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// the switch answers Unsupported Request itself: no device saw the request
    Ur,
    /// the request reached device `j` and only it (whatever the device answered)
    Fwd(usize),
    /// Successful Completion with this data, no device saw the request (the switch served it)
    Data(u32),
    /// the request completes, no verdict on how
    Any,
}

/// The feature counters of the new phases (the PASS line prints each; the program plans how many operations of each kind it contains and every one must succeed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctr {
    None = 0,
    AltReg,
    AltMem,
    AltBus,
    AltBme,
    BrCtl,
    Isa,
    Vga,
    DspBar,
    Iob,
    DspMta,
    UspMta,
    Urr,
    Msg,
    Aer,
    UspSrv,
    UfCpl,
    Undef,
    Mfd,
    NullCap,
}

const NCTR: usize = 20;
const CTR_NAMES: [&str; NCTR] = ["none", "alt_reg", "alt_mem", "alt_bus", "alt_bme", "brctl", "isa", "vga", "dsp_bar", "iob", "dsp_mta", "usp_mta", "urr", "msg", "aer", "usp_srv", "uf_cpl", "undef", "mfd", "null_cap"];

/// Where a device's request must arrive / where the Completion for it must arrive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rq {
    Dev(usize),
    Host,
    Nowhere,
    /// the specification leaves the handling undefined: not judged
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cp {
    /// at this device with this Completion status
    At(usize, u8),
    Host,
    Nowhere,
    /// not judged
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dk {
    Wr,
    Rd,
    Io,
    /// an Upstream Message with implicit routing to the Root Complex (code 7Eh, the tag in DW2)
    Msg,
    /// an unsolicited Completion for the Requester ID `rid`
    Cpl,
}

/// The kind of outcome, for the counters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cls {
    Direct,
    Redirect,
    Violation,
    Ur,
    /// the switch itself served the request (a BAR 0 of the switch)
    Served,
    /// no verdict
    Undef,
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
    /// the data of a write (default: the plan's data xor the tag) and the data the Completion at the device must carry
    data: Option<u32>,
    want: Option<u32>,
    ctr: Ctr,
}

impl Dma {
    #[allow(clippy::too_many_arguments)]
    fn new(src: usize, kind: Dk, addr: u64, at: u8, rid: u16, req: Rq, cpl: Cp, cls: Cls) -> Dma {
        Dma { src, kind, addr, at, rid, req, cpl, cls, data: None, want: None, ctr: Ctr::None }
    }
    fn ctr(mut self, c: Ctr) -> Dma {
        self.ctr = c;
        self
    }
    fn data(mut self, d: u32) -> Dma {
        self.data = Some(d);
        self
    }
    fn want(mut self, d: u32) -> Dma {
        self.want = Some(d);
        self
    }
}

/// A Function of the Multi-Function Device of the Upstream Port sends a Request or a Completion to its peers (injected into the switch node; the result is checked by the program).
#[derive(Clone, Copy, Debug)]
struct MfdX {
    src: usize,
    /// `Ok(addr, at, posted)`: a Memory Request; `Err(dest, ro)`: a Completion for Function `dest`
    what: Result<(u64, u8, bool), (usize, bool)>,
    exp: Mx,
}

/// What an operation of a Function must do: delivered to Function `g`, left the device Upstream, ACS Violation (Completer Abort Completion for a Non-Posted Request), no verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mx {
    Fn(usize),
    Up,
    Viol,
    Undef,
}

#[derive(Clone, Copy)]
enum Step {
    Cfg(Op),
    Dma(Dma),
    Mfd(MfdX),
    Wait(u64),
    /// The Relaxed Ordering bit of the Completions device 1 sends.
    Ro(bool),
    Check,
}

/// What a TLP of the switch waits for: its query to the SystemVerilog decode.
enum Pend {
    Cfg { tlp: FmTlp, type1: bool, bus: u8, dev: u8, func: u8, write: bool, off: u16, val: u32 },
    Mem { tlp: FmTlp, addr: u64, wide: bool },
    Io { tlp: FmTlp, addr: u32 },
    /// A Request (memory, I/O or Message) received on the secondary side of Downstream Port `i`, with the header fields the Header Log records.
    UpReq { i: usize, tlp: FmTlp, ut: UpTlp },
    UpCpl { i: usize, tlp: FmTlp, dest: u16, ro: bool },
    /// Function `src` of the Multi-Function Device sends a Request / Completion to its peers.
    MfdReq { src: usize, addr: u64, at: u8, posted: bool, tag: u16 },
    MfdCpl { src: usize, dest: usize, ro: bool, tag: u16 },
}

/// The decision of the switch, from the Rust model or from the reply of the SystemVerilog one.
#[derive(Clone, Copy, Debug)]
enum Dec {
    Cfg(CfgRoute, u32),
    Mem(MemRoute),
    Io(IoRoute),
    Up(UpDid),
    Mfd(MfdDid),
}

/// What the checkers see for a decided TLP.
enum Ev {
    Sw(SwCfgEv),
    Mfd(MfdEv),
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
    /// BAR 0 of the Downstream Ports as the DUT's header writes assigned it (the model's own in shadow mode), and the registers the switch serves there
    dsp_bar: [u64; 2],
    dsp_regs: [HashMap<u16, u32>; 2],
    /// the Functions of the Upstream Port's device (NFN of them) and their checker
    nfn: usize,
    mfd: Mfd,
    mchk: MfdChecker,
    mfd_sent: Vec<(u16, MfdX)>,
    mfd_did: HashMap<u16, MfdDid>,
    mfd_checked: usize,
    n_served: u32,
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
    /// simulation time (ps, `io.time()`) of the evaluation in progress: the stamp of every checker event
    ts: u64,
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
    // the feature counters of the new phases: done / planned, and the host's view of the operation in flight
    ctr: [u32; NCTR],
    plan_ctr: [u32; NCTR],
    plan_io: [u32; 2],
    plan_t1: [u32; 2],
    x_snap: [u32; 2],
    cfg_x_bad: u32,
}

fn io_ids(c: &CxlSwitch) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for r in [&c.chk.r, &c.cfgchk.r, &c.mchk.r] {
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

/// The unwritten DWORD at `off` of the scratch BAR 0 of Downstream Port `i` reads this.
fn dsp_fill(i: usize, off: u16) -> u32 {
    0xD5B0_0000 | (i as u32) << 16 | (off & !3) as u32
}

/// One clock of a link at simulation time `ts` (ps): the monitors' time is the simulation's.
fn step_pair(p: &mut PortPair, ts: u64) {
    p.t = ts.saturating_sub(p.period);
    p.step();
}

/// First DW Byte Enables of a request (OHC-A1 / A2; absent: 1111b, 2.2.5.2).
fn first_be(t: &FmTlp) -> u8 {
    match t.ohc_a {
        Some(OhcA::A1(a)) => a.first_be,
        Some(OhcA::A2(a)) => a.first_be,
        _ => 0xF,
    }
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
        let mut mf = cxl::mfd::MfdFaults::default();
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
                    "alt_ignore_enable" => cf.alt_ignore_enable = true,
                    "alt_needs_mse" => cf.alt_needs_mse = true,
                    "alt_wrong_port" => cf.alt_wrong_port = true,
                    "alt_limit_exclusive" => cf.alt_limit_exclusive = true,
                    "alt_bus_ignore_enable" => cf.alt_bus_ignore_enable = true,
                    "alt_bus_exclusive" => cf.alt_bus_exclusive = true,
                    "alt_bus_as_type0" => cf.alt_bus_as_type0 = true,
                    "alt_bme_ignored" => cf.alt_bme_ignored = true,
                    "alt_bme_everywhere" => cf.alt_bme_everywhere = true,
                    "alt_ctl_stuck" => cf.alt_ctl_stuck = true,
                    "alt_nibble_rw" => cf.alt_nibble_rw = true,
                    "isa_ignored" => cf.isa_ignored = true,
                    "isa_blocks_low" => cf.isa_blocks_low = true,
                    "isa_up_ignored" => cf.isa_up_ignored = true,
                    "vga_ignored" => cf.vga_ignored = true,
                    "vga_ignores_mse" => cf.vga_ignores_mse = true,
                    "vga16_ignored" => cf.vga16_ignored = true,
                    "bridge_ctl_stuck" => cf.bridge_ctl_stuck = true,
                    "dsp_bar_forwards" => cf.dsp_bar_forwards = true,
                    "usp_acs_present" => cf.usp_acs_present = true,
                    "iob_ignored" => af.iob_ignored = true,
                    "dsp_mta_ignored" => af.dsp_mta_ignored = true,
                    "dsp_mta_block_redirects" => af.dsp_mta_block_redirects = true,
                    "usp_mta_ignored" => af.usp_mta_ignored = true,
                    "urr_ignored" => af.urr_ignored = true,
                    "urr_always_ur" => af.urr_always_ur = true,
                    "msg_sv_ignored" => af.msg_sv_ignored = true,
                    "aer_no_ues" => af.aer_no_ues = true,
                    "aer_np_no_ces" => af.aer_np_no_ces = true,
                    "aer_ignores_cem" => af.aer_ignores_cem = true,
                    "aer_logs_masked" => af.aer_logs_masked = true,
                    "aer_hdr_overwrite" => af.aer_hdr_overwrite = true,
                    "aer_hdr_wrong" => af.aer_hdr_wrong = true,
                    "aer_w1c_ignored" => af.aer_w1c_ignored = true,
                    "aer_mask_stuck" => af.aer_mask_stuck = true,
                    "mfd_rr_ignored" => mf.rr_ignored = true,
                    "mfd_eg_ignored" => mf.eg_ignored = true,
                    "mfd_dt_ignored" => mf.dt_ignored = true,
                    "mfd_miss_to_fn0" => mf.miss_to_fn0 = true,
                    "mfd_cr_ignored" => mf.cr_ignored = true,
                    "mfd_cr_ignores_ro" => mf.cr_ignores_ro = true,
                    "mfd_sv_implemented" => mf.sv_implemented = true,
                    "mfd_ecv_own_bit_rw" => mf.ecv_own_bit_rw = true,
                    "mfd_viol_no_cpl" => mf.viol_no_cpl = true,
                    "mfd_viol_no_sta" => mf.viol_no_sta = true,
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
        // the build-time configuration: the ACS Enhanced Capability, the Memory Target Access fields, BAR 0 of the Downstream Ports, the Functions of the Upstream Port's device
        let prm = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let (enh, mta_dsp, mta_usp, dspbar, nfn) = (prm("ENH", 3), prm("MTA_DSP", 1), prm("MTA_USP", 1), prm("DSPBAR", 3), prm("NFN", 3) as usize);
        for i in 0..2 {
            let bit = |m: i64| m >> i & 1 != 0;
            if bit(enh) {
                cfgsw.acs[i] = AcsRegs::new(cfgsw.ports[i]).enhanced(bit(mta_dsp), bit(mta_usp));
                let r = cfgchk.port_mut(Some(i));
                r.acs_cap |= acs::ENH;
                r.mta_dsp = bit(mta_dsp);
                r.mta_usp = bit(mta_usp);
            }
            if bit(dspbar) {
                cfgsw.dsp[i].has_bar = true;
                cfgchk.port_mut(Some(i)).has_bar = true;
            }
        }
        let mut mfd = Mfd::new(nfn);
        mfd.f = mf;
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
        let acs_cfg: [(bool, bool, bool); 2] = std::array::from_fn(|i| (enh >> i & 1 != 0, mta_dsp >> i & 1 != 0, mta_usp >> i & 1 != 0));
        let steps = program(&plan, nfn, acs_cfg);
        let n_steps = steps.len();
        let mut plan_ctr = [0u32; NCTR];
        // the requests each device must have seen: the host's forwarded I/O reads of the old program (2 each), the device-originated I/O requests routed to a peer, the host
        // operations judged as forwarded
        let (mut plan_io, mut plan_t1) = ([2u32; 2], [0u32; 2]);
        for st in &steps {
            match st {
                Step::Dma(Dma { kind: Dk::Io, req: Rq::Dev(j), .. }) => plan_io[*j] += 1,
                Step::Cfg(Op::X(Xk::Io(_), Want::Fwd(j), _)) => plan_io[*j] += 1,
                Step::Cfg(Op::X(Xk::Cfg(true, ..), Want::Fwd(j), _)) => plan_t1[*j] += 1,
                _ => {}
            }
            let c = match st {
                Step::Cfg(Op::X(_, _, c) | Op::Rc(.., c) | Op::Wc(.., c)) => *c,
                Step::Dma(d) => d.ctr,
                Step::Mfd(m) => {
                    if m.exp == Mx::Undef {
                        plan_ctr[Ctr::Undef as usize] += 1;
                    }
                    Ctr::Mfd
                }
                _ => Ctr::None,
            };
            plan_ctr[c as usize] += 1;
        }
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
            dsp_bar: [0; 2],
            dsp_regs: [HashMap::new(), HashMap::new()],
            nfn,
            mchk: MfdChecker::new(nfn),
            mfd,
            mfd_sent: vec![],
            mfd_did: HashMap::new(),
            mfd_checked: 0,
            n_served: 0,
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
            ts: 0,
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
            ctr: [0; NCTR],
            plan_ctr,
            plan_io,
            plan_t1,
            x_snap: [0; 2],
            cfg_x_bad: 0,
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
        self.ts = io.time();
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
            for r in [&self.chk.r, &self.cfgchk.r, &self.mchk.r] {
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
#[allow(clippy::needless_range_loop)]
fn program(p: &Plan, nfn: usize, acs_cfg: [(bool, bool, bool); 2]) -> VecDeque<Step> {
    let mut v: Vec<Vec<Step>> = vec![];
    let ctl = |port: u8, c: u16| Step::Cfg(Op::Wr(true, 1, port, acs::OFF + 4, (c as u32) << 16));
    let ecv = |port: u8, e: u32| Step::Cfg(Op::Wr(true, 1, port, acs::OFF + 8, e));
    let cmd = |port: u8, c: u32| Step::Cfg(Op::Wr(true, 1, port, 0x04, c));
    let d = |kind, addr, at, rid, req, cpl, cls| Step::Dma(Dma::new(0, kind, addr, at, rid, req, cpl, cls));
    let peer = DEV_BAR[1] + 0x40;
    let own = DEV_BAR[0] + 0x40;
    let nobody = p.dst;
    let r0 = dev_id(0);
    // the ACS Capability register of a Downstream Port, and the Control bits that are read-write (with the Enhanced Capability: I/O Request Blocking, Unclaimed Request Redirect and
    // the Memory Target Access fields, here set to 01b / 10b)
    // (Capability register, read-write Control bits) of Downstream Port `i`: controls 0 .. 6; with the Enhanced Capability I/O Request Blocking, Unclaimed Request Redirect and the
    // Memory Target Access fields that exist; the other bits are reserved
    let acs_rw = |i: usize| -> (u32, u16) {
        let (e, md, mu) = acs_cfg[i];
        (0x087F | if e { 0x80 } else { 0 }, 0x7F | if e { 0x1080 | if md { 0x300 } else { 0 } | if mu { 0xC00 } else { 0 } } else { 0 })
    };
    // read the Capability, write every Control bit but the reserved 11b encodings of the fields that exist (the bits of the fields that do not exist and 15:13 included), read back
    let acs_probe = |i: usize| -> Vec<Step> {
        let (cap, rw) = acs_rw(i);
        let (_, md, mu) = acs_cfg[i];
        let w = rw & !0x600 | 0xE000 | if md { 0 } else { 0x300 } | if mu { 0 } else { 0xC00 };
        vec![
            Step::Cfg(Op::Rd(true, 1, i as u8, acs::OFF + 4, Some(cap))),
            Step::Cfg(Op::Wr(true, 1, i as u8, acs::OFF + 4, (w as u32) << 16)),
            Step::Cfg(Op::Rd(true, 1, i as u8, acs::OFF + 4, Some(cap | ((rw & !0x600) as u32) << 16))),
            ctl(i as u8, 0),
        ]
    };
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
    let mut regs = vec![ctl(0, 0), ecv(0, 0), Step::Cfg(Op::Rd(true, 1, 0, acs::OFF, Some(0x0001_000D | (acs::NEXT_DSP as u32) << 20)))];
    regs.extend(acs_probe(0));
    regs.extend(acs_probe(1));
    regs.extend([
        Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 8, 0xFFFF_FFFF)),
        Step::Cfg(Op::Rd(true, 1, 0, acs::OFF + 8, Some(0xFD))),
        Step::Cfg(Op::Wr(true, 1, 1, acs::OFF + 8, 0xFFFF_FFFF)),
        Step::Cfg(Op::Rd(true, 1, 1, acs::OFF + 8, Some(0xFB))),
        ecv(0, 0),
        ecv(1, 0),
    ]);
    v.push(regs);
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
    // the Prefetchable Base / Limit registers of port 0 read the window with the 64-bit capability nibble
    let w = win_regs(p.lo_pf, p.lo_pf + 0xF_FFFF);
    out.push_back(Step::Cfg(Op::Rd(true, 1, 0, 0x24, Some((w & 0xFFFF | 1) | (w >> 16 | 1) << 16))));
    out.push_back(Step::Cfg(Op::Rd(true, 1, 0, 0x28, Some(0))));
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
    out.push_back(Step::Wait(GAP));
    out.push_back(Step::Dma(Dma::new(0, Dk::Io, io1 as u64 + 8, 0, r0, Rq::Dev(1), Cp::At(0, 1), Cls::Direct)));
    out.push_back(Step::Wait(500));
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 4, (acs::RR as u32) << 16)));
    out.push_back(Step::Dma(Dma::new(0, Dk::Io, io1 as u64 + 8, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect)));
    out.push_back(Step::Wait(500));
    out.push_back(Step::Check);
    out.push_back(Step::Cfg(Op::Wr(true, 1, 0, acs::OFF + 4, 0)));
    // ================================================================ the phases of round 6, all always on (the state they find: every ACS control clear, Command 7 on all three ports,
    // the windows and I/O windows of the program above; each phase leaves the switch as it found it, apart from the Downstream Ports' BAR 0 and the alternate windows)
    let ports = [None, Some(0usize), Some(1usize)];
    let pt = |k: Option<usize>| match k {
        None => (false, 0u8, 0u8),
        Some(i) => (true, 1u8, i as u8),
    };
    // a counted write / read of a port's configuration space (Type 0 for the Upstream Port, Type 1 for a Downstream Port)
    let w = |k: Option<usize>, off: u16, v: u32, c: Ctr| {
        let (t, b, dv) = pt(k);
        Step::Cfg(Op::Wc(t, b, dv, 0, off, v, c))
    };
    let r = |k: Option<usize>, off: u16, e: u32, c: Ctr| {
        let (t, b, dv) = pt(k);
        Step::Cfg(Op::Rc(t, b, dv, 0, off, Some(e), c))
    };
    let x = |k: Xk, want: Want, c: Ctr| Step::Cfg(Op::X(k, want, c));
    let xm = |a: u64, want: Want, c: Ctr| x(Xk::Mem(a), want, c);
    let xi = |a: u32, want: Want, c: Ctr| x(Xk::Io(a), want, c);
    let dma = |dm: Dma| [Step::Dma(dm), Step::Wait(260)];
    let seg_end = |v: &mut Vec<Step>| {
        v.push(Step::Wait(700));
        v.push(Step::Check);
    };
    let nd = |v: &VecDeque<Step>, extra: &Vec<Step>| (v.iter().chain(extra.iter()).filter(|s| matches!(s, Step::Dma(_) | Step::Mfd(_))).count()) as u16;
    let reg_ctl = |c: u16| (c as u32) << 16;
    // DSP 0's I/O window registers with Secondary Status: reading / clearing it (a write of 1 to bit 27 rewrites the I/O Base / Limit, so it carries the window)
    let win0 = ((io0 >> 8) & 0xF0) | (((io0 + 0xFFF) >> 8) & 0xF0) << 8;
    let sta_rd = |sta: bool| r(Some(0), 0x1C, reg1c(true, io0, io0 + 0xFFF, sta), Ctr::None);
    let sta_clr = w(Some(0), 0x1C, win0 | 1 << 27, Ctr::None);
    let nobody = p.dst;

    // ---- (a) the alternate ranges of the CXL DVSEC for Ports (offset 200h): nothing decoded while Alt Memory and ID Space Enable = 0, then memory windows regardless of Memory Space
    // Enable, the Type 1 forwarding of the Alternate Bus range, Alt BME for a requester inside it
    let (b0, np, pfw) = (p.alt_bus, p.alt_np, p.alt_pf);
    let abus = [(b0, b0 + 15), (b0, b0 + 7), (b0 + 8, b0 + 15)];
    let anp = [(np, np + 0x2F_FFFF), (np, np + 0xF_FFFF), (np + 0x10_0000, np + 0x1F_FFFF)];
    let apf = [(pfw, pfw + 0x2F_FFFF), (pfw, pfw + 0xF_FFFF), (pfw + 0x10_0000, pfw + 0x1F_FFFF)];
    let busreg = |k: usize, ctl: u16| ctl as u32 | (abus[k].0 as u32) << 16 | (abus[k].1 as u32) << 24;
    let mut v: Vec<Step> = vec![Step::Wait(GAP)];
    for k in 0..3 {
        // the low nibble of the Alternate Memory Base is reserved: write it set, read it back clear
        v.push(w(ports[k], 0x20C, busreg(k, 0), Ctr::None));
        v.push(w(ports[k], 0x210, win_regs(anp[k].0, anp[k].1) | 0xF, Ctr::None));
        v.push(w(ports[k], 0x214, win_regs(apf[k].0, apf[k].1), Ctr::None));
        v.push(w(ports[k], 0x218, (apf[k].0 >> 32) as u32, Ctr::None));
        v.push(w(ports[k], 0x21C, (apf[k].1 >> 32) as u32, Ctr::None));
        v.push(r(ports[k], 0x20C, busreg(k, 0), Ctr::AltReg));
        v.push(r(ports[k], 0x210, win_regs(anp[k].0, anp[k].1), Ctr::AltReg));
        v.push(r(ports[k], 0x214, win_regs(apf[k].0, apf[k].1), Ctr::AltReg));
        v.push(r(ports[k], 0x218, (apf[k].0 >> 32) as u32, Ctr::AltReg));
        v.push(r(ports[k], 0x21C, (apf[k].1 >> 32) as u32, Ctr::AltReg));
    }
    // Port Control Extensions: bits 0 .. 3 and 14 are read-write, the rest reads 0
    v.push(w(Some(1), 0x20C, busreg(2, 0xFFFF), Ctr::None));
    v.push(r(Some(1), 0x20C, busreg(2, 0x400F), Ctr::AltReg));
    v.push(w(Some(1), 0x20C, busreg(2, 0), Ctr::None));
    // the DVSEC header words
    v.push(r(Some(0), 0x200, 0x0001_0023, Ctr::AltReg));
    v.push(r(None, 0x208, 0x0000_0003, Ctr::AltReg));
    // disabled: the windows and the bus range decode nothing
    v.push(xm(np + 0x100, Want::Ur, Ctr::AltMem));
    v.push(xm(np + 0x10_0100, Want::Ur, Ctr::AltMem));
    v.push(xm(pfw + 0x100, Want::Ur, Ctr::AltMem));
    v.push(x(Xk::Cfg(true, b0 + 2, 0), Want::Ur, Ctr::AltBus));
    v.push(x(Xk::Cfg(true, b0 + 10, 0), Want::Ur, Ctr::AltBus));
    // enabled: Memory Space Enable clear on all three ports, the alternate windows still forward
    for k in 0..3 {
        v.push(w(ports[k], 0x20C, busreg(k, EXT_ALT_EN), Ctr::AltReg));
    }
    for k in 0..3 {
        v.push(r(ports[k], 0x20C, busreg(k, EXT_ALT_EN), Ctr::AltReg));
    }
    v.push(Step::Wait(GAP));
    for k in 0..3 {
        v.push(w(ports[k], 0x04, 5, Ctr::None));
    }
    v.push(xm(np + 0x100, Want::Fwd(0), Ctr::AltMem));
    v.push(xm(np + 0xF_FFFC, Want::Fwd(0), Ctr::AltMem));
    v.push(xm(np + 0x10_0100, Want::Fwd(1), Ctr::AltMem));
    v.push(xm(np + 0x1F_FFFC, Want::Fwd(1), Ctr::AltMem));
    v.push(xm(pfw + 0x100, Want::Fwd(0), Ctr::AltMem));
    v.push(xm(pfw + 0x10_0100, Want::Fwd(1), Ctr::AltMem));
    // the Upstream Port's window holds a megabyte no Downstream Port claims, and ends at its limit
    v.push(xm(np + 0x20_0100, Want::Ur, Ctr::AltMem));
    v.push(xm(np + 0x30_0000, Want::Ur, Ctr::AltMem));
    // Memory Space Enable gates the normal windows: the BAR / window address of the enumeration is rejected
    v.push(xm(0xA000_0040, Want::Ur, Ctr::AltMem));
    for k in 0..3 {
        v.push(w(ports[k], 0x04, 7, Ctr::None));
    }
    // the Type 1 forwarding of the Alternate Bus range (inclusive limits, port 0 the lower half, port 1 the upper half), nothing outside
    for (bus, want) in [(b0 + 2, Want::Fwd(0)), (b0 + 7, Want::Fwd(0)), (b0 + 8, Want::Fwd(1)), (b0 + 10, Want::Fwd(1)), (b0 + 15, Want::Fwd(1)), (b0 + 16, Want::Ur), (b0 - 1, Want::Ur)] {
        v.push(x(Xk::Cfg(true, bus, 0), want, Ctr::AltBus));
    }
    seg_end(&mut v);
    // Alt BME: a requester whose bus number is inside Downstream Port 0's alternate range follows Alt BME (clear: rejected although Bus Master Enable is set), anyone else Bus Master Enable
    let rid_in = (b0 as u16 + 2) << 8;
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, rid_in, Rq::Nowhere, Cp::Nowhere, Cls::Ur).ctr(Ctr::AltBme)));
    v.extend(dma(Dma::new(0, Dk::Rd, nobody, 0, rid_in, Rq::Nowhere, Cp::At(0, 1), Cls::Ur).ctr(Ctr::AltBme)));
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::AltBme)));
    v.push(Step::Wait(GAP));
    // Alt BME set and Bus Master Enable clear: the requester inside the range is forwarded, the other one rejected
    v.push(w(Some(0), 0x20C, busreg(1, EXT_ALT_EN | EXT_ALT_BME), Ctr::AltReg));
    v.push(w(Some(0), 0x04, 3, Ctr::None));
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, rid_in, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::AltBme)));
    v.extend(dma(Dma::new(0, Dk::Rd, nobody, 0, rid_in, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::AltBme)));
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Ur).ctr(Ctr::AltBme)));
    v.extend(dma(Dma::new(0, Dk::Rd, nobody, 0, r0, Rq::Nowhere, Cp::At(0, 1), Cls::Ur).ctr(Ctr::AltBme)));
    // restore: Bus Master Enable, the alternate decoders off
    v.push(w(Some(0), 0x04, 7, Ctr::None));
    for k in 0..3 {
        v.push(w(ports[k], 0x20C, busreg(k, 0), Ctr::AltReg));
    }
    v.push(xm(np + 0x100, Want::Ur, Ctr::AltMem));
    seg_end(&mut v);
    out.extend(v);

    // ---- (b) Bridge Control: ISA Enable, VGA Enable, VGA 16-bit Decode
    let (isa_a, plain) = (io1 + 0x104, io1 + 4);
    let mut v: Vec<Step> = vec![Step::Wait(GAP)];
    // the register: bits 0 .. 4 read-write
    v.push(w(Some(0), 0x3C, 0xFFFF_0000, Ctr::None));
    v.push(r(Some(0), 0x3C, 0x001F_0000, Ctr::BrCtl));
    for k in [None, Some(0)] {
        v.push(w(k, 0x3C, reg_ctl(4), Ctr::None));
        v.push(r(k, 0x3C, reg_ctl(4), Ctr::BrCtl));
    }
    v.push(w(Some(1), 0x3C, 0, Ctr::None));
    // ISA Enable: the last 768 bytes of each 1 KB block of the first 64 KB are not forwarded downstream (the first 256 are), and forwarded Upstream from the secondary side
    v.push(xi(isa_a, Want::Ur, Ctr::Isa));
    v.push(xi(isa_a + 0x2F8, Want::Ur, Ctr::Isa));
    v.push(xi(plain, Want::Fwd(1), Ctr::Isa));
    v.push(xi(io1 + 0x400, Want::Fwd(1), Ctr::Isa));
    v.push(Step::Wait(GAP));
    v.extend(dma(Dma::new(0, Dk::Io, isa_a as u64, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Isa)));
    v.extend(dma(Dma::new(0, Dk::Io, plain as u64, 0, r0, Rq::Dev(1), Cp::At(0, 1), Cls::Direct).ctr(Ctr::Isa)));
    v.push(Step::Wait(GAP));
    for k in [None, Some(0)] {
        v.push(w(k, 0x3C, 0, Ctr::None));
    }
    v.push(xi(isa_a, Want::Fwd(1), Ctr::Isa));
    v.extend(dma(Dma::new(0, Dk::Io, isa_a as u64, 0, r0, Rq::Dev(1), Cp::At(0, 1), Cls::Direct).ctr(Ctr::Isa)));
    seg_end(&mut v);
    // VGA Enable on the Upstream Port and Downstream Port 0: legacy video memory and the VGA I/O addresses go to device 0 whatever the windows say (10-bit decode: the 1 KB aliases too)
    for k in [None, Some(0)] {
        v.push(w(k, 0x3C, reg_ctl(8), Ctr::None));
        v.push(r(k, 0x3C, reg_ctl(8), Ctr::BrCtl));
    }
    v.push(xm(0xA_0040, Want::Fwd(0), Ctr::Vga));
    v.push(xm(0xB_FFFC, Want::Fwd(0), Ctr::Vga));
    v.push(xm(0xC_0000, Want::Ur, Ctr::Vga));
    v.push(xi(0x3B4, Want::Fwd(0), Ctr::Vga));
    v.push(xi(0x3C4, Want::Fwd(0), Ctr::Vga));
    v.push(xi(0x7B4, Want::Fwd(0), Ctr::Vga));
    v.push(xi(0x3BC, Want::Ur, Ctr::Vga));
    v.push(xi(0x3AF, Want::Ur, Ctr::Vga));
    v.push(xi(0x3E0, Want::Ur, Ctr::Vga));
    // the forwarding is qualified by Memory Space Enable (memory) and I/O Space Enable (I/O) of the ports
    v.push(Step::Wait(GAP));
    v.push(w(Some(0), 0x04, 5, Ctr::None));
    v.push(xm(0xA_0040, Want::Ur, Ctr::Vga));
    v.push(w(Some(0), 0x04, 6, Ctr::None));
    v.push(xi(0x3B4, Want::Ur, Ctr::Vga));
    v.push(w(Some(0), 0x04, 7, Ctr::None));
    v.push(xm(0xA_0040, Want::Fwd(0), Ctr::Vga));
    // a VGA address received at the secondary side of the port: the handling is undefined (no verdict)
    v.extend(dma(Dma::new(0, Dk::Rd, 0xA_0040, 0, r0, Rq::Any, Cp::Any, Cls::Undef).ctr(Ctr::Undef)));
    // VGA 16-bit Decode: Address[15:10] must be 0
    for k in [None, Some(0)] {
        v.push(w(k, 0x3C, reg_ctl(24), Ctr::None));
        v.push(r(k, 0x3C, reg_ctl(24), Ctr::BrCtl));
    }
    v.push(xi(0x7B4, Want::Ur, Ctr::Vga));
    v.push(xi(0x3B4, Want::Fwd(0), Ctr::Vga));
    // VGA Enable clear: nothing is forwarded
    for k in [None, Some(0)] {
        v.push(w(k, 0x3C, 0, Ctr::None));
    }
    v.push(xm(0xA_0040, Want::Ur, Ctr::Vga));
    v.push(xi(0x3B4, Want::Ur, Ctr::Vga));
    v.extend(dma(Dma::new(0, Dk::Wr, 0xA_0040, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Vga)));
    seg_end(&mut v);
    out.extend(v);

    // ---- (c) the ACS Enhanced Capability: BAR 0 of the Downstream Ports (served by the switch), I/O Request Blocking, DSP / USP Memory Target Access, Unclaimed Request Redirect
    let [d0, d1] = p.dbar;
    let hdm1 = USP_BAR + HDM_BASE as u64 + 0x30;
    let usp_d0 = (HPA0 as u32, USP_BAR + HDM_BASE as u64 + 0x10);
    let wv = (p.data | 0x1000_0000) & 0xF000_0000;
    let mut v: Vec<Step> = vec![Step::Wait(GAP)];
    for (i, dbar) in [d0, d1].into_iter().enumerate() {
        v.push(w(Some(i), 0x10, 0xFFFF_FFFF, Ctr::None));
        v.push(r(Some(i), 0x10, 0xFFFF_0000, Ctr::DspBar));
        v.push(w(Some(i), 0x10, dbar as u32, Ctr::None));
        v.push(r(Some(i), 0x10, dbar as u32, Ctr::DspBar));
    }
    // the host reads its registers, writes one and reads it back (the switch serves BAR 0 of a Downstream Port; nothing reaches the devices)
    v.push(xm(d0 + 0x40, Want::Data(dsp_fill(0, 0x40)), Ctr::DspBar));
    v.push(xm(d1 + 0x80, Want::Data(dsp_fill(1, 0x80)), Ctr::DspBar));
    v.push(Step::Cfg(Op::MWr(d1 + 0x80, p.data)));
    v.push(xm(d1 + 0x80, Want::Data(p.data), Ctr::DspBar));
    // I/O Request Blocking: an I/O request of device 0 is an ACS Violation (Completer Abort), a memory request is not blocked
    v.push(ctl(0, acs::IOB));
    v.extend(dma(Dma::new(0, Dk::Io, io1 as u64 + 8, 0, r0, Rq::Nowhere, Cp::At(0, 4), Cls::Violation).ctr(Ctr::Iob)));
    v.extend(dma(Dma::new(0, Dk::Wr, DEV_BAR[1] + 0x40, 0, r0, Rq::Dev(1), Cp::Nowhere, Cls::Direct).ctr(Ctr::Iob)));
    v.extend([sta_rd(true), sta_clr, sta_rd(false)]);
    // DSP Memory Target Access: a request of device 0 for the BAR 0 of port 1 is served (00b), an ACS Violation (01b), sent Upstream (10b)
    let dsp_rd = d1 + 0x40;
    v.push(ctl(0, 0));
    v.extend(dma(Dma::new(0, Dk::Rd, dsp_rd, 0, r0, Rq::Nowhere, Cp::At(0, 0), Cls::Served).want(dsp_fill(1, 0x40)).ctr(Ctr::DspMta)));
    v.extend(dma(Dma::new(0, Dk::Wr, d1 + 0x44, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Served).data(p.data ^ 0x55).ctr(Ctr::DspMta)));
    v.push(xm(d1 + 0x44, Want::Data(p.data ^ 0x55), Ctr::DspMta));
    v.push(ctl(0, 1 << 8));
    v.extend(dma(Dma::new(0, Dk::Rd, dsp_rd, 0, r0, Rq::Nowhere, Cp::At(0, 4), Cls::Violation).ctr(Ctr::DspMta)));
    v.extend(dma(Dma::new(0, Dk::Wr, dsp_rd, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Violation).ctr(Ctr::DspMta)));
    v.extend([sta_rd(true), sta_clr, sta_rd(false)]);
    v.push(ctl(0, 2 << 8));
    v.extend(dma(Dma::new(0, Dk::Rd, dsp_rd, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect).ctr(Ctr::DspMta)));
    // USP Memory Target Access likewise on the Upstream Port's BAR 0 (its component registers: an HDM decoder's base)
    v.push(ctl(0, 0));
    v.extend(dma(Dma::new(0, Dk::Rd, usp_d0.1, 0, r0, Rq::Nowhere, Cp::At(0, 0), Cls::Served).want(usp_d0.0).ctr(Ctr::UspMta)));
    v.extend(dma(Dma::new(0, Dk::Wr, hdm1, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Served).data(wv).ctr(Ctr::UspSrv)));
    v.push(xm(hdm1, Want::Data(wv), Ctr::UspSrv));
    v.push(ctl(0, 1 << 10));
    v.extend(dma(Dma::new(0, Dk::Rd, usp_d0.1, 0, r0, Rq::Nowhere, Cp::At(0, 4), Cls::Violation).ctr(Ctr::UspMta)));
    v.extend([sta_rd(true), sta_clr, sta_rd(false)]);
    v.push(ctl(0, 2 << 10));
    v.extend(dma(Dma::new(0, Dk::Rd, usp_d0.1, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect).ctr(Ctr::UspMta)));
    // Unclaimed Request Redirect: a read inside the Upstream Port's window that no Downstream Port claims is answered Unsupported Request, or sent Upstream with the control set
    let hole = 0xA024_0040;
    v.push(Step::Cfg(Op::Wr(false, 0, 0, 0x20, win_regs(DEV_BAR[0], 0xA02F_0000))));
    v.push(ctl(0, 0));
    v.extend(dma(Dma::new(0, Dk::Rd, hole, 0, r0, Rq::Nowhere, Cp::At(0, 1), Cls::Ur).ctr(Ctr::Urr)));
    v.extend(dma(Dma::new(0, Dk::Wr, hole, 0, r0, Rq::Nowhere, Cp::Nowhere, Cls::Ur).ctr(Ctr::Urr)));
    v.push(ctl(0, acs::URR));
    v.extend(dma(Dma::new(0, Dk::Rd, hole, 0, r0, Rq::Host, Cp::Nowhere, Cls::Redirect).ctr(Ctr::Urr)));
    v.push(ctl(0, 0));
    v.push(Step::Cfg(Op::Wr(false, 0, 0, 0x20, win_regs(DEV_BAR[0], DEV_BAR[1]))));
    seg_end(&mut v);
    out.extend(v);

    // ---- (d) Messages: Source Validation covers an Upstream Message, Bus Master Enable does not stop one
    let mut v: Vec<Step> = vec![Step::Wait(GAP)];
    v.extend(dma(Dma::new(0, Dk::Msg, 0, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Msg)));
    v.extend(dma(Dma::new(0, Dk::Msg, 0, 0, p.spoof, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Msg)));
    v.push(ctl(0, acs::SV));
    v.extend(dma(Dma::new(0, Dk::Msg, 0, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Msg)));
    v.extend(dma(Dma::new(0, Dk::Msg, 0, 0, p.spoof, Rq::Nowhere, Cp::Nowhere, Cls::Violation).ctr(Ctr::Msg)));
    v.extend([sta_rd(true), sta_clr, sta_rd(false)]);
    v.push(ctl(0, 0));
    v.push(cmd(0, 3));
    v.extend(dma(Dma::new(0, Dk::Msg, 0, 0, r0, Rq::Host, Cp::Nowhere, Cls::Direct).ctr(Ctr::Msg)));
    v.push(cmd(0, 7));
    seg_end(&mut v);
    out.extend(v);

    // ---- (e) AER of Downstream Port 0: the logging of ACS Violations (6.12.5, 6.2.4), expected values computed from what was sent
    const A: u16 = AER_OFF;
    let aer = |off: u16, e: u32| r(Some(0), A + off, e, Ctr::Aer);
    let hdr_rd = |tag: u16, posted: bool| {
        [(if posted { 0x4000_0001 } else { 0x0000_0001 }), (p.spoof as u32) << 16 | ((tag as u8) as u32) << 8 | 0xF, p.dst as u32 & !3, 0]
    };
    let (ue, ce) = (1u32 << 21, 1u32 << 13);
    let mut v: Vec<Step> = vec![Step::Wait(GAP), ctl(0, acs::SV)];
    // a clean start: status cleared (write 1), masks / severity as reset
    v.extend([w(Some(0), A + 4, ue, Ctr::None), w(Some(0), A + 0x10, ce, Ctr::None), w(Some(0), A + 8, 0, Ctr::None), w(Some(0), A + 0xC, 0, Ctr::None), w(Some(0), A + 0x14, ce, Ctr::None)]);
    v.extend([aer(0, 0x2002_0001), aer(4, 0), aer(8, 0), aer(0xC, 0), aer(0x10, 0), aer(0x14, ce)]);
    v.push(Step::Wait(GAP));
    let tg = |v: &Vec<Step>, o: &VecDeque<Step>| DMA_TAG + nd(o, v);
    // a Non-Posted violation: Advisory Non-Fatal Error Status is set and, the mask being set, nothing more
    v.extend(dma(Dma::new(0, Dk::Rd, nobody, 0, p.spoof, Rq::Nowhere, Cp::At(0, 4), Cls::Violation)));
    v.extend([aer(0x10, ce), aer(4, 0)]);
    v.push(Step::Wait(GAP));
    // unmasked: it is logged (UES, First Error Pointer, Header Log)
    v.extend([w(Some(0), A + 0x10, ce, Ctr::None), w(Some(0), A + 0x14, 0, Ctr::None)]);
    let t2 = tg(&v, &out);
    v.extend(dma(Dma::new(0, Dk::Rd, nobody, 0, p.spoof, Rq::Nowhere, Cp::At(0, 4), Cls::Violation)));
    let h2 = hdr_rd(t2, false);
    v.extend([aer(0x10, ce), aer(4, ue), aer(0x18, 21), aer(0x1C, h2[0]), aer(0x20, h2[1]), aer(0x24, h2[2]), aer(0x28, h2[3])]);
    v.push(Step::Wait(GAP));
    // a second one while the First Error Pointer is valid: the first header stays
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, p.spoof, Rq::Nowhere, Cp::Nowhere, Cls::Violation)));
    v.extend([aer(4, ue), aer(0x20, h2[1]), aer(0x1C, h2[0])]);
    v.push(Step::Wait(GAP));
    // write 1 clears the status (RW1CS); the next violation is logged
    v.extend([w(Some(0), A + 4, ue, Ctr::None), aer(4, 0), w(Some(0), A + 0x10, ce, Ctr::None), aer(0x10, 0)]);
    let t4 = tg(&v, &out);
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, p.spoof, Rq::Nowhere, Cp::Nowhere, Cls::Violation)));
    let h4 = hdr_rd(t4, true);
    v.extend([aer(4, ue), aer(0x10, 0), aer(0x18, 21), aer(0x1C, h4[0]), aer(0x20, h4[1]), aer(0x24, h4[2]), aer(0x28, h4[3])]);
    v.push(Step::Wait(GAP));
    // masked: the status bit is set, the header is not recorded
    v.extend([w(Some(0), A + 4, ue, Ctr::None), w(Some(0), A + 8, 0xFFFF_FFFF, Ctr::None), aer(8, ue)]);
    v.push(Step::Wait(GAP));
    v.extend(dma(Dma::new(0, Dk::Wr, nobody, 0, p.spoof, Rq::Nowhere, Cp::Nowhere, Cls::Violation)));
    v.extend([aer(4, ue), aer(0x20, h4[1])]);
    // severity: only the ACS Violation bit exists
    v.extend([w(Some(0), A + 0xC, 0xFFFF_FFFF, Ctr::None), aer(0xC, ue), w(Some(0), A + 0xC, 0, Ctr::None), w(Some(0), A + 8, 0, Ctr::None), w(Some(0), A + 4, ue, Ctr::None), aer(4, 0)]);
    v.extend([sta_rd(true), sta_clr, sta_rd(false), ctl(0, 0)]);
    seg_end(&mut v);
    out.extend(v);

    // ---- (f) what the unit tests showed only on the model: Upstream Forwarding of a Completion, a 64-bit-format read below 4 GB and the other cases without a verdict
    let mut v: Vec<Step> = vec![Step::Wait(GAP), ctl(0, acs::UF)];
    // an unsolicited Completion for a Requester on the port's own bus range reaches the host with Upstream Forwarding
    v.extend(dma(Dma::new(0, Dk::Cpl, 0, 0, r0, Rq::Nowhere, Cp::Host, Cls::Redirect).ctr(Ctr::UfCpl)));
    v.push(ctl(0, 0));
    // without it the handling is undefined, and so is a request that targets the port's own egress
    v.extend(dma(Dma::new(0, Dk::Cpl, 0, 0, r0, Rq::Any, Cp::Any, Cls::Undef).ctr(Ctr::Undef)));
    v.extend(dma(Dma::new(0, Dk::Wr, DEV_BAR[0] + 0x40, 0, r0, Rq::Any, Cp::Any, Cls::Undef).ctr(Ctr::Undef)));
    // the host reads with the 64-bit header format an address below 4 GB inside a window: the specification does not say what the receiver does, the program only completes it
    v.push(x(Xk::Mem64(0xA00F_0100), Want::Any, Ctr::Undef));
    seg_end(&mut v);
    out.extend(v);

    // ---- (g) the Upstream Port's device: a single function has no ACS capability (a Null Extended Capability heads its list), a Multi-Function Device has the Functions' ACS
    let mut v: Vec<Step> = vec![Step::Wait(GAP)];
    if nfn == 1 {
        v.push(Step::Cfg(Op::Rc(false, 0, 0, 0, acs::OFF, Some(0x2000_0000), Ctr::NullCap)));
        v.push(Step::Cfg(Op::Wc(false, 0, 0, 0, acs::OFF + 4, 0xFFFF_FFFF, Ctr::NullCap)));
        v.push(Step::Cfg(Op::Rc(false, 0, 0, 0, acs::OFF + 4, Some(0), Ctr::NullCap)));
        v.push(Step::Cfg(Op::Rc(false, 0, 0, 0, acs::OFF + 8, Some(0), Ctr::NullCap)));
        v.push(Step::Cfg(Op::Rc(false, 0, 0, 0, DVSEC_OFF, Some(0x0001_0023), Ctr::NullCap)));
    } else {
        let (b1, b2) = (p.fn_base + 0x1000, p.fn_base + 0x2000);
        let fb = [USP_BAR, b1, b2];
        let fr = |g: usize, off: u16, e: u32| Step::Cfg(Op::Rc(false, 0, 0, g as u8, off, Some(e), Ctr::Mfd));
        let fw = |g: usize, off: u16, val: u32| Step::Cfg(Op::Wc(false, 0, 0, g as u8, off, val, Ctr::Mfd));
        let mx = |src: usize, addr: u64, at: u8, posted: bool, exp: Mx| [Step::Mfd(MfdX { src, what: Ok((addr, at, posted)), exp }), Step::Wait(120)];
        let mc = |src: usize, dest: usize, ro: bool, exp: Mx| [Step::Mfd(MfdX { src, what: Err((dest, ro)), exp }), Step::Wait(120)];
        // Functions 1 and 2: Memory Space Enable, Bus Master Enable and a 4 KB BAR 0 (Function 0's are the Upstream Port's)
        for g in 1..3 {
            v.extend([fw(g, 0x10, fb[g] as u32), fw(g, 0x04, 6), fr(g, 0x10, fb[g] as u32), fr(g, 0x04, 6)]);
        }
        // the ACS capability of each Function: header, Capability (Request Redirect, Completion Redirect, Egress Control, Direct Translated P2P; vector size 8), Control, vector
        for g in 0..3 {
            v.extend([fr(g, 0x100, 0x0001_000D), fr(g, 0x104, 0x086C), fr(g, 0x108, 0)]);
            // Source Validation, Translation Blocking and Upstream Forwarding are not implemented; the Function's own vector bit is hardwired 0
            v.extend([fw(g, 0x104, 0xFFFF_0000), fr(g, 0x104, 0x006C_086C), fw(g, 0x108, 0xFFFF_FFFF), fr(g, 0x108, 0xFF & !(1u32 << g))]);
            v.extend([fw(g, 0x104, 0), fw(g, 0x108, 0)]);
        }
        let a2 = b2 + 0x40;
        // Function 1 sends Requests for Function 2's BAR: directly (all controls clear), redirected Upstream (Request Redirect), blocked by Egress Control (Completer Abort and
        // Signaled Target Abort in the Status register of the sender), directly again when the vector bit is clear, redirected when both are set
        v.extend(mx(1, a2, 0, false, Mx::Fn(2)));
        v.push(fw(1, 0x104, reg_ctl(acs::RR)));
        v.extend(mx(1, a2, 0, false, Mx::Up));
        v.extend(mx(1, a2, 0, true, Mx::Up));
        v.extend([fw(1, 0x104, reg_ctl(acs::EG)), fw(1, 0x108, 1 << 2)]);
        v.extend(mx(1, a2, 0, false, Mx::Viol));
        v.extend([fr(1, 0x04, 0x0800_0006), fw(1, 0x04, 0x0800_0006), fr(1, 0x04, 6)]);
        v.extend(mx(1, a2, 0, true, Mx::Viol));
        v.extend([fr(1, 0x04, 0x0800_0006), fw(1, 0x04, 0x0800_0006), fr(1, 0x04, 6)]);
        v.push(fw(1, 0x108, 1));
        v.extend(mx(1, a2, 0, false, Mx::Fn(2)));
        v.extend([fw(1, 0x104, reg_ctl(acs::EG | acs::RR)), fw(1, 0x108, 1 << 2)]);
        v.extend(mx(1, a2, 0, false, Mx::Up));
        v.push(fw(1, 0x108, 1));
        v.extend(mx(1, a2, 0, false, Mx::Fn(2)));
        // Direct Translated P2P: only AT = 10b is exempt from the redirect
        v.extend([fw(1, 0x104, reg_ctl(acs::RR | acs::DT)), fw(1, 0x108, 0)]);
        v.extend(mx(1, a2, 2, false, Mx::Fn(2)));
        v.extend(mx(1, a2, 0, false, Mx::Up));
        v.extend(mx(1, a2, 3, false, Mx::Up));
        v.push(fw(1, 0x104, 0));
        // a Request no Function's BAR claims leaves the device; one for the sender's own BAR is not judged; Functions 0 and 2 send as well
        v.extend(mx(1, nobody, 0, false, Mx::Up));
        v.extend(mx(1, b1 + 0x10, 0, false, Mx::Undef));
        v.extend(mx(2, fb[0] + 0x40, 0, false, Mx::Fn(0)));
        v.push(fw(0, 0x104, reg_ctl(acs::RR)));
        v.extend(mx(0, b1 + 0x20, 0, false, Mx::Up));
        v.push(fw(0, 0x104, 0));
        v.extend(mx(0, b1 + 0x20, 0, false, Mx::Fn(1)));
        // Completions: Completion Redirect sends the non-Relaxed-Ordering one Upstream
        v.extend(mc(1, 2, false, Mx::Fn(2)));
        v.push(fw(1, 0x104, reg_ctl(acs::CR)));
        v.extend(mc(1, 2, false, Mx::Up));
        v.extend(mc(1, 2, true, Mx::Fn(2)));
        v.extend(mc(1, 6, false, Mx::Up));
        v.push(fw(1, 0x104, 0));
    }
    seg_end(&mut v);
    out.extend(v);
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
        self.cfgchk.feed_at(self.ts, ev);
    }

    /// Function 0 of the Upstream Port's device takes its Command register and BAR 0 from the Upstream Port's header: tell the Multi-Function Device checker what the checker's
    /// own reference of that header holds.
    fn mirror_fn0(&mut self) {
        let (cmd, bar) = {
            let p = self.cfgchk.port(None);
            (p.cmd, p.bar0)
        };
        self.mchk.set_fn(0, cmd, bar);
    }

    fn feed_mfd(&mut self, ev: MfdEv) {
        self.mirror_fn0();
        self.mchk.feed_at(self.ts, ev);
    }

    /// The configuration access of Function `func` at `off` belongs to the Multi-Function Device model / checker (Functions 1 and up, and Function 0's Command / Status DWORD and ACS
    /// capability when the device has several Functions); the rest is the Upstream Port's Type 1 header.
    fn is_fn_reg(&self, func: u8, off: u16) -> bool {
        self.nfn > 1 && (func != 0 || matches!(off, 0x04 | 0x100 | 0x104 | 0x108))
    }

    /// The model of the Multi-Function Device accesses a Function's registers (Function 0's Command and BAR 0 are the Upstream Port's header).
    fn mfd_sync(&mut self) {
        self.mfd.fns[0].cmd = self.cfgsw.usp.cmd;
        self.mfd.fns[0].bar0 = self.cfgsw.usp.bar0;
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
                6 => MemRoute::Dsp(port),
                _ => MemRoute::Ur,
            }),
            Pend::Io { .. } => Dec::Io(if cls == 2 { IoRoute::Down(port) } else { IoRoute::Ur }),
            Pend::UpReq { .. } | Pend::UpCpl { .. } => Dec::Up(match cls {
                1 => UpDid::Usp,
                2 => UpDid::Peer(port),
                3 => UpDid::Up,
                4 => UpDid::Viol(st),
                6 => UpDid::Dsp(port),
                _ => UpDid::Ur(st),
            }),
            Pend::MfdReq { src, .. } => Dec::Mfd(match cls {
                2 => MfdDid::Fn(port),
                4 => MfdDid::Viol(st),
                254 => MfdDid::Fn(*src),
                _ => MfdDid::Up,
            }),
            Pend::MfdCpl { .. } => Dec::Mfd(if cls == 2 { MfdDid::Fn(port) } else { MfdDid::Up }),
        }
    }

    /// The model's decision (it also performs a header write / read on its registers).
    fn model_dec(&mut self, p: &Pend) -> Dec {
        match p {
            Pend::Cfg { type1, bus, dev, func, write, off, val, .. } => {
                let mut route = self.cfgsw.forward(*type1, *bus, *dev);
                if route == CfgRoute::Usp && *func as usize >= self.nfn {
                    route = CfgRoute::Ur;
                }
                let mut data = 0;
                if matches!(route, CfgRoute::Usp | CfgRoute::DspHdr(_)) {
                    let fnreg = route == CfgRoute::Usp && self.is_fn_reg(*func, *off);
                    if *write {
                        if route != CfgRoute::Usp || *func == 0 {
                            self.cfgsw.write_hdr(route, *off, *val);
                        }
                        if fnreg {
                            self.mfd_sync();
                            self.mfd.write32(*func as usize, *off, *val);
                        }
                    } else if fnreg {
                        self.mfd_sync();
                        data = self.mfd.read32(*func as usize, *off);
                    } else {
                        data = self.cfgsw.read_hdr(route, *off);
                    }
                }
                Dec::Cfg(route, data)
            }
            Pend::Mem { addr, .. } => Dec::Mem(self.cfgsw.forward_mem(*addr)),
            Pend::Io { addr, .. } => Dec::Io(self.cfgsw.forward_io(*addr)),
            Pend::UpReq { i, ut, .. } => Dec::Up(self.cfgsw.up_tlp(*i, ut)),
            Pend::UpCpl { i, dest, ro, .. } => Dec::Up(self.cfgsw.up_completion(*i, *dest, *ro)),
            Pend::MfdReq { src, addr, at, posted, .. } => {
                self.mfd_sync();
                Dec::Mfd(self.mfd.request(*src, *addr, *at, *posted))
            }
            Pend::MfdCpl { src, dest, ro, .. } => {
                self.mfd_sync();
                Dec::Mfd(self.mfd.completion(*src, *dest, *ro))
            }
        }
    }

    fn query_of(p: &Pend) -> Q {
        match p {
            Pend::Cfg { type1, bus, dev, func, write, off, val, .. } => {
                Q { kind: 1, port: 0, addr: (*bus as u64) | (*dev as u64) << 8 | (*func as u64) << 13 | (*type1 as u64) << 16 | (*write as u64) << 17 | (*off as u64) << 32, val: *val, aux: 0 }
            }
            Pend::Mem { addr, wide, .. } => Q { kind: 2, port: 0, addr: *addr, val: 0, aux: *wide as u16 },
            Pend::Io { addr, .. } => Q { kind: 3, port: 0, addr: *addr as u64, val: 0, aux: 0 },
            Pend::UpReq { i, ut, .. } => {
                let msg = ut.kind == ReqKind::Msg;
                let io = ut.kind == ReqKind::Io;
                let lenc = if msg { ut.hdr.fbe as u32 } else { ut.hdr.len as u32 & 0x3FF };
                let val = ut.rid as u32 | (if msg { 0 } else { ut.hdr.fbe as u32 & 0xF }) << 16 | lenc << 20;
                let aux = (ut.at as u16) | (io as u16) << 2 | (ut.posted as u16) << 3 | (msg as u16) << 4 | (ut.wide as u16) << 5 | (ut.hdr.write as u16) << 6 | (ut.hdr.tag as u16) << 7;
                Q { kind: 4, port: *i as u8, addr: ut.addr, val, aux }
            }
            Pend::UpCpl { i, dest, ro, .. } => Q { kind: 5, port: *i as u8, addr: 0, val: *dest as u32, aux: *ro as u16 },
            Pend::MfdReq { src, addr, at, posted, .. } => Q { kind: 6, port: *src as u8, addr: *addr, val: 0, aux: (*at as u16) | (*posted as u16) << 3 },
            Pend::MfdCpl { src, dest, ro, .. } => Q { kind: 7, port: *src as u8, addr: 0, val: *dest as u32, aux: *ro as u16 },
        }
    }

    /// The events the checkers see for a decided TLP (a configuration request also gives the header write / read).
    fn events(&self, p: &Pend, d: Dec) -> Vec<Ev> {
        match (p, d) {
            (Pend::Cfg { type1, bus, dev, func, write, off, val, .. }, Dec::Cfg(route, data)) => {
                let mut v = vec![Ev::Sw(SwCfgEv::Req { type1: *type1, bus: *bus, dev: *dev, did: route })];
                let fnreg = route == CfgRoute::Usp && self.is_fn_reg(*func, *off);
                let port = match route {
                    CfgRoute::Usp => Some(None),
                    CfgRoute::DspHdr(i) => Some(Some(i)),
                    _ => None,
                };
                if let Some(port) = port {
                    // the Type 1 header of the port: not for a Function other than 0, not for the registers the Multi-Function Device owns
                    let own = route != CfgRoute::Usp || (*func == 0 && !(self.nfn > 1 && matches!(*off, 0x100 | 0x104 | 0x108)));
                    if own && (*write || !fnreg) {
                        v.push(Ev::Sw(if *write { SwCfgEv::Wr { port, off: *off, val: *val } } else { SwCfgEv::Rd { port, off: *off, val: data } }));
                    }
                    if fnreg {
                        let g = *func as usize;
                        v.push(Ev::Mfd(if *write { MfdEv::Wr { g, off: *off, val: *val } } else { MfdEv::Rd { g, off: *off, val: data } }));
                    }
                }
                v
            }
            (Pend::Mem { addr, wide, .. }, Dec::Mem(r)) => vec![Ev::Sw(SwCfgEv::MemReqF { addr: *addr, wide: *wide, did: r })],
            (Pend::Io { addr, .. }, Dec::Io(r)) => vec![Ev::Sw(SwCfgEv::IoReq { addr: *addr, did: r })],
            (Pend::UpReq { i, ut, .. }, Dec::Up(u)) => vec![Ev::Sw(SwCfgEv::UpTlpEv { ingress: *i, t: *ut, did: u })],
            (Pend::UpCpl { i, dest, ro, .. }, Dec::Up(u)) => vec![Ev::Sw(SwCfgEv::UpCpl { ingress: *i, dest: *dest, ro: *ro, did: u })],
            (Pend::MfdReq { src, addr, at, posted, .. }, Dec::Mfd(m)) => vec![Ev::Mfd(MfdEv::Req { src: *src, addr: *addr, at: *at, posted: *posted, did: m })],
            (Pend::MfdCpl { src, dest, ro, .. }, Dec::Mfd(m)) => vec![Ev::Mfd(MfdEv::Cpl { src: *src, dest: *dest, ro: *ro, did: m })],
            _ => vec![],
        }
    }

    /// A TLP of the switch needs a decision: ask the SystemVerilog decode; the model decides at once (shadow) or the reply does (DUT).
    fn submit(&mut self, p: Pend) {
        let q = Self::query_of(&p);
        self.mirror_fn0();
        // what the checker prescribes for it (before any of its events is fed)
        let (exp, exp_data) = self.prescribe(&p);
        let mask = match p {
            Pend::Cfg { off: 0x1C, .. } | Pend::Cfg { off: 0x04, .. } => !(1u32 << 27),
            _ => u32::MAX,
        };
        self.to_ref.push_back(q);
        if self.dut {
            self.awaiting.push_back(Slot { exp, exp_data, mask, pend: Some(p) });
        } else {
            let d = self.model_dec(&p);
            self.awaiting.push_back(Slot { exp, exp_data, mask, pend: None });
            self.apply(p, d);
        }
    }

    /// The reply code of a decision of a Function of the Multi-Function Device.
    fn mfd_code(d: MfdDid) -> Exp {
        let (c, port, st) = match d {
            MfdDid::Fn(g) => (2u32, g as u32, 0xFFu32),
            MfdDid::Up => (3, 0, 0xFF),
            MfdDid::Viol(s) => (4, 0, s.map_or(0xFF, |x| x as u32)),
        };
        Exp::Code(c | port << 8 | st << 16)
    }

    /// The reply the checker prescribes for a query (route code, and for a header read the register value).
    fn prescribe(&self, p: &Pend) -> (Exp, Exp) {
        match p {
            Pend::Cfg { type1, bus, dev, func, write, off, .. } => {
                let mut exp = self.cfgchk.want_code(&SwCfgEv::Req { type1: *type1, bus: *bus, dev: *dev, did: CfgRoute::Ur });
                // the Function Number of a Type 0 request to the Upstream Port's device: Functions that exist answer, the others reject
                if let Exp::Code(c) = exp
                    && c as u8 == 1
                {
                    exp = if (*func as usize) < self.nfn { Exp::Code(c | (*func as u32) << 8) } else { Exp::Code(0xFF << 16) };
                }
                let data = match exp {
                    Exp::Code(c) if !*write && matches!(c as u8, 1 | 5) => {
                        if c as u8 == 1 && self.is_fn_reg(*func, *off) {
                            self.mchk.rd(*func as usize, *off).map_or(Exp::Skip, Exp::Code)
                        } else {
                            let port = if c as u8 == 1 { None } else { Some((c >> 8) as u8 as usize) };
                            self.cfgchk.want_code(&SwCfgEv::Rd { port, off: *off, val: 0 })
                        }
                    }
                    _ => Exp::Skip,
                };
                (exp, data)
            }
            Pend::MfdReq { src, addr, at, posted, .. } => (self.mchk.want_req(*src, *addr, *at, *posted).map_or(Exp::Undefined, |w| Self::mfd_code(w.0)), Exp::Skip),
            Pend::MfdCpl { src, dest, ro, .. } => (Self::mfd_code(self.mchk.want_cpl(*src, *dest, *ro)), Exp::Skip),
            _ => (self.want_of_pend(p), Exp::Skip),
        }
    }

    fn want_of_pend(&self, p: &Pend) -> Exp {
        let dummy = match p {
            Pend::Mem { addr, wide, .. } => SwCfgEv::MemReqF { addr: *addr, wide: *wide, did: MemRoute::Ur },
            Pend::Io { addr, .. } => SwCfgEv::IoReq { addr: *addr, did: IoRoute::Ur },
            Pend::UpReq { i, ut, .. } => SwCfgEv::UpTlpEv { ingress: *i, t: *ut, did: UpDid::Up },
            Pend::UpCpl { i, dest, ro, .. } => SwCfgEv::UpCpl { ingress: *i, dest: *dest, ro: *ro, did: UpDid::Up },
            _ => return Exp::Skip,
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

    /// The data a switch-served BAR 0 returns for a read at `off`: a Downstream Port's BAR is a scratch register block whose unwritten DWORDs read `DSP_BAR_FILL`.
    fn dsp_read(&self, i: usize, off: u16) -> u32 {
        self.dsp_regs[i].get(&(off & !3)).copied().unwrap_or_else(|| dsp_fill(i, off))
    }

    /// BAR 0 of Downstream Port `i` as the switch in use has it (the model's header, or what the DUT's header writes assigned).
    fn dsp_bar_base(&self, i: usize) -> u64 {
        if self.dut { self.dsp_bar[i] } else { self.cfgsw.dsp[i].bar0 as u64 }
    }

    fn usp_bar_base(&self) -> u64 {
        if self.dut { self.usp_bar } else { self.cfgsw.usp.bar0 as u64 }
    }

    /// Carry out a decision: feed the checker, forward or answer the TLP.
    fn apply(&mut self, p: Pend, d: Dec) {
        for e in self.events(&p, d) {
            match e {
                Ev::Sw(e) => self.feed(e),
                Ev::Mfd(e) => self.feed_mfd(e),
            }
        }
        match (p, d) {
            (Pend::Cfg { tlp, func, write, off, val, .. }, Dec::Cfg(route, data)) => {
                let Base::Cfg { tag, dest, reg, .. } = tlp.base else { return };
                match route {
                    CfgRoute::Usp | CfgRoute::DspHdr(_) => {
                        if write {
                            if off == 0x10 {
                                match route {
                                    CfgRoute::Usp if func == 0 => self.usp_bar = (val & !0xFFFF) as u64,
                                    CfgRoute::DspHdr(i) => self.dsp_bar[i] = (val & !0xFFFF) as u64,
                                    _ => {}
                                }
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
                        let off = addr.wrapping_sub(self.usp_bar_base());
                        if read {
                            let v = self.usp_regs.read32(off as u16);
                            self.host.up.send_tlp(&FmTlp::completion(0x0000, RID, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if tlp.payload.len() >= 4 {
                            let v = u32::from_le_bytes([tlp.payload[0], tlp.payload[1], tlp.payload[2], tlp.payload[3]]);
                            self.usp_regs.write32(off as u16, v);
                        }
                    }
                    MemRoute::Dsp(i) => {
                        let off = addr.wrapping_sub(self.dsp_bar_base(i)) as u16;
                        if read {
                            let v = self.dsp_read(i, off);
                            self.host.up.send_tlp(&FmTlp::completion(dsp_id(i), RID, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if tlp.payload.len() >= 4 {
                            let v = u32::from_le_bytes([tlp.payload[0], tlp.payload[1], tlp.payload[2], tlp.payload[3]]);
                            self.dsp_regs[i].insert(off & !3, v);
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
            (Pend::UpReq { i, tlp, ut }, Dec::Up(u)) => {
                let tag = match tlp.base {
                    Base::Mem { tag, .. } | Base::Io { tag, .. } => tag,
                    _ => 0,
                };
                let rid = ut.rid;
                let read = !ut.posted;
                match u {
                    UpDid::Peer(j) => self.links[j].dn.send_tlp(&tlp),
                    UpDid::Up => self.host.up.send_tlp(&tlp),
                    // a BAR 0 of the switch is served by the switch: a read is answered with the register's data on the requester's link, a write lands in the register
                    UpDid::Usp => {
                        let off = ut.addr.wrapping_sub(self.usp_bar_base());
                        if read {
                            let v = self.usp_regs.read32(off as u16);
                            self.links[i].dn.send_tlp(&FmTlp::completion(0x0000, rid, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if tlp.payload.len() >= 4 {
                            let v = u32::from_le_bytes([tlp.payload[0], tlp.payload[1], tlp.payload[2], tlp.payload[3]]);
                            self.usp_regs.write32(off as u16, v);
                        }
                    }
                    UpDid::Dsp(j) => {
                        let off = ut.addr.wrapping_sub(self.dsp_bar_base(j)) as u16;
                        if read {
                            let v = self.dsp_read(j, off);
                            self.links[i].dn.send_tlp(&FmTlp::completion(dsp_id(j), rid, tag, 0, 0, 4, &v.to_le_bytes()));
                        } else if tlp.payload.len() >= 4 {
                            let v = u32::from_le_bytes([tlp.payload[0], tlp.payload[1], tlp.payload[2], tlp.payload[3]]);
                            self.dsp_regs[j].insert(off & !3, v);
                        }
                    }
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
            (Pend::MfdReq { src, addr, posted, tag, .. }, Dec::Mfd(m)) => {
                self.mfd_did.insert(tag, m);
                if m == MfdDid::Up {
                    let t = if posted { FmTlp::mem_write(src as u16, tag, addr, &(self.plan.data ^ tag as u32).to_le_bytes(), 0xF, 0) } else { FmTlp::mem_read(src as u16, tag, addr, 1, 0xF, 0) };
                    self.host.up.send_tlp(&t);
                }
            }
            (Pend::MfdCpl { src, dest, tag, .. }, Dec::Mfd(m)) => {
                self.mfd_did.insert(tag, m);
                if m == MfdDid::Up {
                    self.host.up.send_tlp(&FmTlp::completion(src as u16, dest as u16, tag, 0, 0, 4, &(self.plan.data ^ tag as u32).to_le_bytes()));
                }
            }
            _ => {}
        }
    }

    fn step(&mut self) {
        // the link monitors count time in their own `t` (one `period` per step): align it with the simulation time
        step_pair(&mut self.host, self.ts);
        step_pair(&mut self.links[0], self.ts);
        step_pair(&mut self.links[1], self.ts);
        self.chk.r.now = self.ts;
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
                    self.submit(Pend::Cfg { tlp: t.clone(), type1, bus: (dest >> 8) as u8, dev: ((dest >> 3) & 31) as u8, func: (dest & 7) as u8, write, off: reg << 2, val });
                }
                _ => {}
            }
        }
        // ---- TLPs from the devices: Completions and Requests go through the ACS controls of their Downstream Port
        for i in 0..2 {
            while let Some(c) = self.links[i].dn.recv_tlp() {
                match c.base {
                    Base::Cpl { dest, .. } => self.submit(Pend::UpCpl { i, tlp: c.clone(), dest, ro: c.attr & 2 != 0 }),
                    Base::Mem { addr, rid, at, tag, wide, .. } => {
                        let posted = matches!(c.typ, ty::MWR32 | ty::MWR64);
                        let hdr = ReqHdr { tag: tag as u8, len: c.length_dw() as u16, fbe: first_be(&c), write: false };
                        self.submit(Pend::UpReq { i, tlp: c.clone(), ut: UpTlp { kind: ReqKind::Mem, addr, at, rid, posted, wide, hdr } });
                    }
                    Base::Io { addr, rid, tag, .. } => {
                        let hdr = ReqHdr { tag: tag as u8, len: 1, fbe: first_be(&c), write: c.typ == ty::IOWR };
                        self.submit(Pend::UpReq { i, tlp: c.clone(), ut: UpTlp { kind: ReqKind::Io, addr: addr as u64, at: 0, rid, posted: false, wide: false, hdr } });
                    }
                    // an Upstream Message with implicit routing to the Root Complex: its Message Code stands in the First DW BE field of the header
                    Base::Msg { rid, code, .. } => {
                        let hdr = ReqHdr { tag: 0, len: 0, fbe: code, write: false };
                        self.submit(Pend::UpReq { i, tlp: c.clone(), ut: UpTlp { kind: ReqKind::Msg, addr: 0, at: 0, rid, posted: true, wide: false, hdr } });
                    }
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
                // an Upstream Message that reached the host: its identity is in DW2
                Base::Msg { dw2, .. } => {
                    self.host_req.push(dw2 as u16);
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
                    // a request whose outcome the host judges: what came back and which device saw it
                    Op::X(_, w, c) => {
                        let d = [self.dev[0].seen - self.x_snap[0], self.dev[1].seen - self.x_snap[1]];
                        let ok = match w {
                            Want::Ur => status == 1 && d == [0, 0],
                            Want::Fwd(j) => status <= 1 && d[j] == 1 && d[1 - j] == 0,
                            Want::Data(e) => status == 0 && v == e && d == [0, 0],
                            Want::Any => true,
                        };
                        self.op_done(op, ok, c, &format!("status {status} data {v:#010x} devices saw {d:?}"));
                        continue;
                    }
                    Op::Rc(_, _, _, _, _, e, c) => {
                        let ok = status == 0 && e.is_none_or(|e| v == e);
                        self.op_done(op, ok, c, &format!("status {status} data {v:#010x}"));
                        continue;
                    }
                    Op::Wc(.., c) => {
                        self.op_done(op, status == 0, c, &format!("status {status}"));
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
        let (type1, bus, dev, func, off, wr, expect) = match op {
            Op::Rd(t1, b, d, o, e) => (t1, b, d, 0, o, None, e),
            Op::Wr(t1, b, d, o, v) => (t1, b, d, 0, o, Some(v), None),
            Op::Rc(t1, b, d, f, o, e, _) => {
                self.last_op = Some(op);
                (t1, b, d, f, o, None, e)
            }
            Op::Wc(t1, b, d, f, o, v, _) => {
                self.last_op = Some(op);
                (t1, b, d, f, o, Some(v), None)
            }
            Op::X(k, _, _) => {
                let t = match k {
                    Xk::Mem(a) => FmTlp::mem_read(RID, self.tag, a, 1, 0xF, 0),
                    Xk::Mem64(a) => {
                        let mut t = FmTlp::mem_read(RID, self.tag, a, 1, 0xF, 0);
                        t.typ = ty::MRD64;
                        if let Base::Mem { wide, .. } = &mut t.base {
                            *wide = true;
                        }
                        t
                    }
                    Xk::Io(a) => FmTlp::io_request(RID, self.tag, a, None, 0xF),
                    Xk::Cfg(t1, b, d) => FmTlp::cfg_request(RID, self.tag, (b as u16) << 8 | (d as u16) << 3, 0, t1, None, 0xF, None),
                };
                self.x_snap = [self.dev[0].seen, self.dev[1].seen];
                self.host.dn.send_tlp(&t);
                self.last_op = Some(op);
                self.inflight = Some((self.tag, None));
                return;
            }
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
        let dest = (bus as u16) << 8 | (dev as u16) << 3 | func as u16;
        let mut f = FmTlp::cfg_request(RID, self.tag, dest, off >> 2, type1, wr.map(|_| 0), 0xF, None);
        if let Some(v) = wr {
            f.payload = v.to_le_bytes().to_vec();
        }
        self.host.dn.send_tlp(&f);
        // a write is acknowledged by a completion without data: the expectation is "any"
        self.inflight = Some((self.tag, if wr.is_some() { None } else { expect }));
    }

    /// A host operation judged by the host finished: count it in its feature counter or report it.
    fn op_done(&mut self, _op: Op, ok: bool, c: Ctr, what: &str) {
        if ok {
            self.ctr[c as usize] += 1;
        } else {
            self.cfg_x_bad += 1;
            if self.cfg_x_bad <= 16 {
                eprintln!("CXL host operation failed ({}): {what}", CTR_NAMES[c as usize]);
            }
        }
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
                let word = d.data.unwrap_or(self.plan.data ^ tag as u32).to_le_bytes();
                let mut t = match d.kind {
                    Dk::Wr => FmTlp::mem_write(d.rid, tag, d.addr, &word, 0xF, 0),
                    Dk::Rd => FmTlp::mem_read(d.rid, tag, d.addr, 1, 0xF, 0),
                    Dk::Io => FmTlp::io_request(d.rid, tag, d.addr as u32, None, 0xF),
                    Dk::Msg => FmTlp::message(d.rid, MSG_CODE, 0, &[], tag as u32, 0),
                    Dk::Cpl => FmTlp::completion(dev_id(d.src), d.rid, tag, 0, 0, 4, &word),
                };
                if let Base::Mem { at, .. } = &mut t.base {
                    *at = d.at;
                }
                self.links[d.src].up.send_tlp(&t);
                self.sent.push((tag, d));
                self.wait_until = self.cycles + 20;
            }
            Step::Mfd(m) => {
                let tag = DMA_TAG + self.dma_n;
                self.dma_n += 1;
                let pend = match m.what {
                    Ok((addr, at, posted)) => Pend::MfdReq { src: m.src, addr, at, posted, tag },
                    Err((dest, ro)) => Pend::MfdCpl { src: m.src, dest, ro, tag },
                };
                self.mfd_sent.push((tag, m));
                self.submit(pend);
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
                        Rq::Any => true,
                    };
                    let cpl_at = |j: usize, s: u8| self.dev[j].rx_cpl.contains(&(tag, s));
                    let any_dev_cpl = self.dev.iter().any(|v| v.rx_cpl.iter().any(|c| c.0 == tag));
                    let host_cpl = self.host_cpl.contains(&tag);
                    let cpl_ok = match d.cpl {
                        Cp::At(j, s) => {
                            cpl_at(j, s) && !host_cpl && self.dev.iter().map(|v| v.rx_cpl.iter().filter(|c| c.0 == tag).count()).sum::<usize>() == 1 && d.want.is_none_or(|w| self.dev[j].rx_data.get(&tag) == Some(&w))
                        }
                        Cp::Host => host_cpl && !any_dev_cpl,
                        Cp::Nowhere => !host_cpl && !any_dev_cpl,
                        Cp::Any => true,
                    };
                    if req_ok && cpl_ok {
                        self.acs_ok += 1;
                        self.ctr[d.ctr as usize] += 1;
                        match d.cls {
                            Cls::Direct if matches!(d.req, Rq::Dev(_)) => self.n_direct += 1,
                            Cls::Redirect => self.n_redirect += 1,
                            Cls::Violation => self.n_viol += 1,
                            Cls::Ur => self.n_ur += 1,
                            Cls::Served => self.n_served += 1,
                            Cls::Direct | Cls::Undef => {}
                        }
                    } else {
                        self.acs_bad += 1;
                        if self.acs_bad <= 16 {
                            eprintln!("CXL ACS op {tag:#x} {d:?}: request ok={req_ok} completion ok={cpl_ok}");
                        }
                    }
                }
                self.checked = self.sent.len();
                // the operations of the Functions of the Multi-Function Device
                for k in self.mfd_checked..self.mfd_sent.len() {
                    let (tag, m) = self.mfd_sent[k];
                    let did = self.mfd_did.get(&tag).copied();
                    let at_host = self.host_req.contains(&tag) || self.host_cpl.contains(&tag);
                    let ok = match m.exp {
                        Mx::Fn(g) => did == Some(MfdDid::Fn(g)) && !at_host,
                        Mx::Up => did == Some(MfdDid::Up) && at_host,
                        Mx::Viol => matches!(did, Some(MfdDid::Viol(_))) && !at_host,
                        Mx::Undef => did.is_some(),
                    };
                    if ok {
                        self.acs_ok += 1;
                        self.ctr[Ctr::Mfd as usize] += 1;
                        if m.exp == Mx::Undef {
                            self.ctr[Ctr::Undef as usize] += 1;
                        }
                    } else {
                        self.acs_bad += 1;
                        if self.acs_bad <= 16 {
                            eprintln!("CXL MFD op {tag:#x} {m:?}: decision {did:?} at host {at_host}");
                        }
                    }
                }
                self.mfd_checked = self.mfd_sent.len();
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
        let old = base && self.prog_ok == 4 && self.mem_ur == 6 && self.any_ok == 5 && self.io_ur == 9 && self.acs_bad == 0 && self.acs_ok as usize == self.sent.len() + self.mfd_sent.len() && !self.sent.is_empty() && self.refdiv == 0 && self.refev > 0;
        // the new phases: every operation of each feature counter succeeded as planned, the devices saw exactly the requests the switch had to forward
        let new = self.cfg_x_bad == 0
            && self.ctr[1..] == self.plan_ctr[1..]
            && [self.dev[0].io_seen, self.dev[1].io_seen] == self.plan_io
            && [self.dev[0].t1_seen, self.dev[1].t1_seen] == self.plan_t1
            && self.steps.is_empty();
        old && new
    }

    fn finish(&mut self, io: &mut Io<'_>, finished: bool) {
        self.done = true;
        let ids = io_ids(self);
        let ok = ids.is_empty() && finished && self.ok();
        let mut feat = String::new();
        for (k, n) in CTR_NAMES.iter().enumerate().skip(1) {
            feat += &format!(" {}={}/{}", n, self.ctr[k], self.plan_ctr[k]);
        }
        let counters = format!(
            "{feat} served={} nfn={} t1_dev={} enum_ok={} cfg_ur={} mem_wr={} mem_rd={} miss={} dev0_wr={} dev1_wr={} prog={} mem_ur={} acs_ok={} acs_ops={} direct={} redirect={} viol={} ur={} any={} io_ur={} io_dev={} refev={} seed={} pf={:#x} io0={:#x} io1={:#x}",
            self.n_served,
            self.nfn,
            self.dev[0].t1_seen + self.dev[1].t1_seen,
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
