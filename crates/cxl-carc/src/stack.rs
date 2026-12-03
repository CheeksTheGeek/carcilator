// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Program 2: the whole stack over the link. The host role plays system software (PCIe/CXL enumeration with configuration TLPs, BAR assignment, component register block
//! over memory TLPs, HDM decoder programming and commit, memory reads and writes through the decoders with the data checked, a mailbox command) and a CXL.cache home agent;
//! the device role plays a CXL Type 2 device (configuration space `CxlCfg`, component registers `CompRegs`, HDM memory, a cache agent). Every register value the software
//! side sees crossed the link as a TLP; the checkers of `cxl` judge it (`Monitor::io`, `Monitor::hdm`) next to the link, CXL.cache and CXL.mem checkers.

use crate::scenario::line_of;
use cxl::cfg::*;
use cxl::flex::Dir;
use cxl::hdm::*;
use cxl::iochk::IoEv;
use cxl::msg::*;
use cxl::port::*;
use cxl::tl::opc::*;
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit::typetab::ty;
use periph::Ps;
use std::collections::{HashMap, VecDeque};

const RID: u16 = 0x0000;
const DEV: u16 = 0x0100;
pub const BAR: u64 = 0xD000_0000;
const HPA0: u64 = 0x1000_0000;
const SIZE0: u64 = 0x1000_0000;
const HPA1: u64 = 0x4000_0000;
const SIZE1: u64 = 0x3000_0000;
const POLL_PS: Ps = 100_000;

/// Send / receive a CXL.cachemem message through the link layer of the negotiated flit mode.
fn lsend(h: &mut HostSide, m: Msg, d: Option<[u8; 64]>) {
    if h.port.f256() { h.port.ll256.send(m, d) } else { h.port.ll68.send(m, d) }
}

fn lrecv(h: &mut HostSide) -> Option<(Msg, Option<[u8; 64]>)> {
    if h.port.f256() { h.port.ll256.recv() } else { h.port.ll68.recv() }
}

/// Device memory content before anything is written: a function of the DPA, so the host can tell which DPA a read reached.
fn dpa_line(dpa: u64) -> [u8; 64] {
    line_of(dpa ^ 0x5A5A_0000)
}

/// Expected DPA of an HPA under the two decoders the host programs (2-way at 256 B; 3-way at 512 B behind it, DPA base 128 MB): every HPA of a decoder range decodes.
pub fn expected_dpa(hpa: u64) -> Option<u64> {
    if (HPA0..HPA0 + SIZE0).contains(&hpa) {
        return hpa_to_dpa(hpa, HPA0, 0, 2, 1, 0);
    }
    if (HPA1..HPA1 + SIZE1).contains(&hpa) {
        return hpa_to_dpa(hpa, HPA1, 1, 3, 0, 0x800_0000);
    }
    None
}

#[derive(Clone, Debug)]
enum Op {
    CfgRd(u16),
    CfgWr(u16, u32),
    MmioRd(u16),
    MmioWr(u16, u32),
    DevRd(u32),
    DevWr(u32, u32),
    /// Poll the Control register of a decoder (register offset, decoder number) until Committed or Error Not Committed.
    MmioRdPoll(u16, u16),
    Wait(Ps),
    Walk(u16),
    Dispatch(u16),
    Enumerated,
    CapDispatch,
    /// Program 3: the decoders are programmed by the software model against a local register model (no CXL.io: the RTL device has none) and the checker sees the accesses.
    StaticHdm,
}

/// One item of the memory phase.
#[derive(Clone, Copy, Debug)]
enum Item {
    Mem(u64, bool),
    Poison(bool),
    Mailbox,
}

#[derive(Default, Clone, Debug)]
pub struct Faults {
    pub io: CfgFaults,
    pub hdm: HdmFaults,
    /// device: the NDR / DRS answer carries the wrong tag.
    pub cm_tag: bool,
    /// device: Cmp is replaced by an opcode that does not exist.
    pub cm_ndr_opcode: bool,
    /// device: two CXL.cache requests with the same CQID.
    pub ca_dup_cqid: bool,
    /// host: the GO of a RdShared carries state M.
    pub ca_go_state: bool,
    /// host: a second snoop is sent while the first is in flight.
    pub ca_snoop_twice: bool,
    /// Device type 1, 2 or 3 (0: 2).
    pub devtype: u8,
    /// device: a Type 3 device (no CXL.cache) issues CXL.cache requests.
    pub cache_on_t3: bool,
    /// host: the GPF Phase 2 request goes out together with the Phase 1 request (GP2).
    pub gpf_phase2_early: bool,
    /// device: no response to the GPF Phase 2 request (GP3).
    pub gpf_no_rsp2: bool,
    /// device: a CXL.cache read after the GPF Phase 1 request (GP4).
    pub gpf_d2h_after: bool,
    /// device: a CREDIT_RTN message answers the GPF request (GP5).
    pub gpf_credit_rtn: bool,
    /// device: the GPF response carries a reserved Parameter bit (GP1).
    pub gpf_bad_param: bool,
    /// Every memory read the host program issues is followed at once by a second read of the next register (its completion is not waited for): two non-posted requests
    /// are outstanding, so the device has two TLPs in flight (the replay of both after a Nak is what CXL-DL6 judges); every CXL.mem read is followed by a second one
    /// for the next 256 B (two flits in flight: CXL-XF18).
    pub pipe_mmio: bool,
}

impl Faults {
    pub fn dt(&self) -> u8 {
        if self.devtype == 0 { 2 } else { self.devtype }
    }

    /// Arm the knobs named `io_*`, `dv_*`, `cm_*`, `ca_*`; false when `name` is none of them.
    pub fn arm(&mut self, name: &str) -> bool {
        match name {
            "io_locator_wrong_id" => self.io.locator_wrong_id = true,
            "io_wrong_dvsec_vendor" => self.io.wrong_dvsec_vendor = true,
            "io_wrong_dvsec_length" => self.io.wrong_dvsec_length = true,
            "io_hdm_count_zero" => self.io.hdm_count_zero = true,
            "io_flex_rev_zero" => self.io.flex_rev_zero = true,
            "io_locator_duplicate" => self.io.locator_duplicate = true,
            "dv_count_12" => self.hdm.decoder_count_12 = true,
            "dv_wrong_dpa" => self.hdm.wrong_dpa = true,
            "dv_miss_zero" => self.hdm.miss_returns_zero = true,
            "dv_nxm_clear" => self.hdm.nxm_cap_clear = true,
            "dv_array_header" => self.hdm.bad_array_header = true,
            "dv_no_hdm" => self.hdm.no_hdm_capability = true,
            "dv_mailbox_type" => self.hdm.bad_mailbox_type = true,
            "pipe_mmio" => self.pipe_mmio = true,
            "devtype_1" => self.devtype = 1,
            "devtype_3" => self.devtype = 3,
            "cache_on_t3" => self.cache_on_t3 = true,
            "gpf_phase2_early" => self.gpf_phase2_early = true,
            "gpf_no_rsp2" => self.gpf_no_rsp2 = true,
            "gpf_d2h_after" => self.gpf_d2h_after = true,
            "gpf_credit_rtn" => self.gpf_credit_rtn = true,
            "gpf_bad_param" => self.gpf_bad_param = true,
            "cm_tag" => self.cm_tag = true,
            "cm_ndr_opcode" => self.cm_ndr_opcode = true,
            "ca_dup_cqid" => self.ca_dup_cqid = true,
            "ca_go_state" => self.ca_go_state = true,
            "ca_snoop_twice" => self.ca_snoop_twice = true,
            _ => return false,
        }
        true
    }
}

pub struct Stack {
    seed: u64,
    stat: bool,
    pub faults: Faults,
    host: Option<Host>,
    dev: Option<Dev>,
    done: bool,
    ok: bool,
}

struct Host {
    q: VecDeque<Op>,
    inflight: Option<(u16, Op, Ps)>,
    mem_inflight: Option<(u64, bool, u16)>,
    wait_until: Ps,
    tag: u16,
    vals: HashMap<u32, u32>,
    cap: Vec<(u16, u16)>,
    hdm_base: u16,
    started: bool,
    cfg_ops: u32,
    mmio_ops: u32,
    pipe: bool,
    mem_wr: u32,
    mem_rd: u32,
    miss: u32,
    bad: u32,
    cache_done: u32,
    snoop_sent: bool,
    written: HashMap<u64, [u8; 64]>,
    mem_script: Vec<Item>,
    mailbox_ok: bool,
    mailbox_started: bool,
    mem_phase_done: bool,
    finish: bool,
    cache_addr: HashMap<u16, u64>,
    mem_tag: u16,
    seed: u64,
    stat: bool,
    dt: u8,
    t_end: Ps,
    gpf_state: u8,
    gpf_rsp: u8,
    gpf_t0: Ps,
}

struct Dev {
    gpf_n: u8,
    dt: u8,
    cfg: CxlCfg,
    regs: CompRegs,
    mem: HashMap<u64, [u8; 64]>,
    inited: bool,
    link_seen: bool,
    cache_step: u32,
    cache_wait: bool,
    cache_t0: Ps,
    cstate_s: bool,
}

impl Stack {
    pub fn new(seed: u64) -> Stack {
        Stack { seed, stat: false, faults: Faults::default(), host: None, dev: None, done: false, ok: false }
    }

    /// Program 3: the decoders are programmed by the software model against a local register model; only CXL.mem crosses the link.
    pub fn new_static(seed: u64) -> Stack {
        Stack { stat: true, ..Stack::new(seed) }
    }

    pub fn status(&self) -> String {
        match &self.host {
            Some(h) => format!(
                "queue {} inflight {:?} mem {:?} script {} cfg {} mmio {} wr {} rd {} cache {} bad {}",
                h.q.len(),
                h.inflight.as_ref().map(|x| &x.1),
                h.mem_inflight,
                h.mem_script.len(),
                h.cfg_ops,
                h.mmio_ops,
                h.mem_wr,
                h.mem_rd,
                h.cache_done,
                h.bad
            ),
            None => "device".into(),
        }
    }

    pub fn counters(&self) -> String {
        match &self.host {
            Some(h) => format!("cfg={} mmio={} mem_wr={} mem_rd={} miss={} cache_flows={} mailbox={} gpf={}", h.cfg_ops, h.mmio_ops, h.mem_wr, h.mem_rd, h.miss, h.cache_done, h.mailbox_ok as u8, h.gpf_rsp),
            None => String::new(),
        }
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn ok(&self) -> bool {
        self.ok
    }

    pub fn step(&mut self, h: &mut HostSide, now: Ps) {
        if h.port.role == Dir::Dn {
            let seed = self.seed;
            let stat = self.stat;
            let host = self.host.get_or_insert_with(|| Host::new(seed, stat));
            host.step(h, now, &self.faults);
            if host.finish && !self.done {
                self.done = true;
                self.ok = host.bad == 0 && (host.stat || ((host.dt == 1 || host.mailbox_ok) && (host.dt == 3 || host.cache_done >= 3)));
            }
        } else {
            let f = self.faults.clone();
            let dev = self.dev.get_or_insert_with(|| Dev::new(&f));
            dev.step(h, now, &f);
        }
    }
}

fn mem_pattern_for(hpa: u64, seed: u64) -> [u8; 64] {
    line_of(hpa ^ 0x1234_5678 ^ seed.wrapping_mul(0x9E37_79B9) << 12)
}

impl Host {
    fn new(seed: u64, stat: bool) -> Host {
        let mut q = VecDeque::new();
        if stat {
            q.push_back(Op::StaticHdm);
        } else {
            q.extend([Op::CfgRd(0x00), Op::CfgRd(0x08), Op::Walk(0x100)]);
        }
        Host {
            q,
            inflight: None,
            mem_inflight: None,
            wait_until: 0,
            tag: 0,
            vals: HashMap::new(),
            cap: vec![],
            hdm_base: 0,
            started: false,
            cfg_ops: 0,
            mmio_ops: 0,
            pipe: false,
            mem_wr: 0,
            mem_rd: 0,
            miss: 0,
            bad: 0,
            cache_done: 0,
            snoop_sent: false,
            written: HashMap::new(),
            mem_script: vec![],
            mailbox_ok: false,
            mailbox_started: false,
            mem_phase_done: false,
            finish: false,
            cache_addr: HashMap::new(),
            mem_tag: 0,
            seed,
            stat,
            dt: 2,
            t_end: 0,
            gpf_state: 0,
            gpf_rsp: 0,
            gpf_t0: 0,
        }
    }

    fn send_tlp(h: &mut HostSide, t: &FmTlp) {
        if let Ok(b) = t.encode() {
            h.mon.io.feed(IoEv::Tlp(Dir::Dn, b));
        }
        h.port.send_tlp(t);
    }

    fn push_front_all(&mut self, v: Vec<Op>) {
        for (i, o) in v.into_iter().enumerate() {
            self.q.insert(i, o);
        }
    }

    fn build_mem_script(&mut self) {
        let mut s = vec![];
        // the seed moves the chunks that are used and the order of the writes
        let sk = self.seed % 11;
        // writes then reads of lines the device owns under decoder 0 (odd 256 B chunks) and decoder 1 (every third 512 B chunk)
        for k in 0..6u64 {
            s.push(Item::Mem(HPA0 + 256 * (2 * (k + sk) + 1), true));
            s.push(Item::Mem(HPA1 + 512 * (3 * (k + sk)), true));
        }
        for k in 0..6u64 {
            s.push(Item::Mem(HPA0 + 256 * (2 * (k + sk) + 1), false));
            s.push(Item::Mem(HPA1 + 512 * (3 * (k + sk)), false));
        }
        // lines nobody wrote: their content is a function of the DPA
        s.push(Item::Mem(HPA0 + 256 * (31 + 2 * sk), false));
        s.push(Item::Mem(HPA1 + 512 * (300 + 3 * sk), false));
        // misses: addresses outside every decoder (a device translates every HPA of a decoder range; the way is not its business); reads return all ones, then (Poison On Decode Error Enable) poison
        s.push(Item::Mem(0x2800_0000, false));
        s.push(Item::Mem(0x2800_0000, true));
        s.push(Item::Mem(0x9000_0000, false));
        s.push(Item::Poison(true));
        s.push(Item::Mem(0x9000_0000, false));
        s.push(Item::Mem(0x3000_0000, false));
        s.push(Item::Mailbox);
        if self.stat {
            s.retain(|i| matches!(i, Item::Mem(..)));
        }
        s.reverse();
        self.mem_script = s;
    }

    fn step(&mut self, h: &mut HostSide, now: Ps, f: &Faults) {
        self.pipe = f.pipe_mmio;
        h.mon.io.r.now = now;
        h.mon.hdm.r.now = now;
        h.mon.io.feed(IoEv::Tick);
        self.dt = f.dt();
        if !self.started && self.stat {
            self.started = true;
        }
        if !self.started {
            self.started = true;
            h.mon.io.cm_function = true;
            h.mon.io.feed(IoEv::Reset(true));
            h.mon.io.feed(IoEv::LinkUp);
            if let Some(m) = h.port.mode {
                h.mon.io.feed(IoEv::Negotiated { cache: m.cache, io: m.io, mem: m.mem, vh68: !m.flit.is_256() });
            }
        }
        while let Some((m, d)) = lrecv(h) {
            if m.kind.cache() {
                self.on_cache(h, m, d, f);
            } else {
                self.on_mem_msg(h, m, d);
            }
        }
        while let Some(t) = h.port.recv_tlp() {
            if let Ok(b) = t.encode() {
                h.mon.io.feed(IoEv::Tlp(Dir::Up, b));
            }
            self.on_cpl(h, t);
        }
        if !self.snoop_sent && self.cache_done >= 2 {
            self.snoop_sent = true;
            let mut s = Msg::new(Kind::H2dReq);
            s.op = SNP_INV;
            s.id = 9;
            s.addr = 0x2000;
            lsend(h, s, None);
            if f.ca_snoop_twice {
                let mut s2 = s;
                s2.id = 10;
                lsend(h, s2, None);
            }
        }
        if let Some((_, _, t0)) = self.inflight {
            if now > t0 + 50_000_000 {
                self.bad += 1;
                self.inflight = None;
            }
            return;
        }
        if self.mem_inflight.is_some() || now < self.wait_until {
            return;
        }
        let Some(op) = self.q.pop_front() else {
            if self.t_end == 0 && self.mem_phase_done && (self.dt == 1 || self.mailbox_ok) {
                self.t_end = now;
            }
            if !self.mem_phase_done {
                match self.mem_script.pop() {
                    Some(Item::Mem(hpa, wr)) => self.issue_mem(h, hpa, wr),
                    Some(Item::Poison(on)) => {
                        let hb = self.hdm_base;
                        // the read back orders the register write before the CXL.mem traffic that follows (different channels)
                        self.q.push_back(Op::MmioWr(hb + 4, if on { 3 } else { 2 }));
                        self.q.push_back(Op::MmioRd(hb + 4));
                    }
                    Some(Item::Mailbox) => {
                        self.mailbox_started = true;
                        let mb = MBOX_BASE;
                        self.q.extend([Op::DevRd(mb), Op::DevWr(mb + 8, 0x4000), Op::DevWr(mb + 4, 1), Op::Wait(50_000), Op::DevRd(mb + 4), Op::DevRd(mb + 0x14), Op::DevRd(MBOX_PAYLOAD + 16)]);
                    }
                    None => self.mem_phase_done = true,
                }
            } else if self.stat {
                self.finish = true;
            } else if (self.dt == 1 || self.mailbox_ok) && (self.cache_done >= 3 || self.dt == 3 && now > self.t_end + 30_000_000) {
                self.gpf(h, now, f);
            }
            return;
        };
        self.exec(h, op, now);
    }

    /// A GPF PM VDM (Table 3-1): PM Logical Opcode 06h, Parameter bit 0 REQUEST, GPFType in payload byte 4.
    fn gpf_tlp(opcode: u8, param: u16, gtype: u8) -> FmTlp {
        let mut pl = [0u8; 16];
        pl[0] = opcode;
        pl[2] = param as u8;
        pl[3] = (param >> 8) as u8;
        pl[4] = gtype;
        FmTlp::message(RID, 0x7E, 4, &pl, 0x1E98_0000, 0x0000_0068)
    }

    /// Global Persistent Flush (9.8.1): Phase 1 request (flush caches when the device has one), wait for the response, Phase 2 request, wait; then the program ends.
    fn gpf(&mut self, h: &mut HostSide, now: Ps, f: &Faults) {
        match self.gpf_state {
            0 => {
                Self::send_tlp(h, &Self::gpf_tlp(6, 1, if self.dt != 3 { 2 } else { 0 }));
                self.gpf_state = 1;
                self.gpf_t0 = now;
                if f.gpf_phase2_early {
                    Self::send_tlp(h, &Self::gpf_tlp(6, 1, 0));
                    self.gpf_state = 2;
                }
            }
            1 if self.gpf_rsp >= 1 => {
                Self::send_tlp(h, &Self::gpf_tlp(6, 1, 0));
                self.gpf_state = 2;
            }
            2 if self.gpf_rsp >= 2 => {
                self.gpf_state = 3;
                self.finish = true;
            }
            _ => {}
        }
        if now > self.gpf_t0 + 60_000_000 && (self.gpf_state == 1 || self.gpf_state == 2) {
            self.finish = true;
        }
    }

    fn exec(&mut self, h: &mut HostSide, op: Op, now: Ps) {
        match op {
            Op::CfgRd(off) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::cfg_request(RID, self.tag, DEV, off >> 2, false, None, 0xF, None);
                Self::send_tlp(h, &t);
                self.inflight = Some((self.tag, Op::CfgRd(off), now));
            }
            Op::CfgWr(off, v) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let mut t = FmTlp::cfg_request(RID, self.tag, DEV, off >> 2, false, Some(v), 0xF, None);
                // PCIe 6.0 2.2: the data payload is little endian (byte 0 = bits 7:0); `cfg_request` packs the DWORD big endian, so the payload is rewritten here
                t.payload = v.to_le_bytes().to_vec();
                Self::send_tlp(h, &t);
                h.mon.io.feed(IoEv::CfgWr(off, v, 0xF));
                self.cfg_ops += 1;
                self.inflight = Some((self.tag, Op::CfgWr(off, v), now));
            }
            Op::MmioRd(off) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::mem_read(RID, self.tag, BAR + off as u64, 1, 0xF, 0);
                Self::send_tlp(h, &t);
                if self.pipe {
                    let t2 = FmTlp::mem_read(RID, self.tag ^ 0x200, BAR + off as u64 + 4, 1, 0xF, 0);
                    Self::send_tlp(h, &t2);
                }
                self.inflight = Some((self.tag, Op::MmioRd(off), now));
            }
            Op::MmioRdPoll(off, n) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::mem_read(RID, self.tag, BAR + off as u64, 1, 0xF, 0);
                Self::send_tlp(h, &t);
                self.inflight = Some((self.tag, Op::MmioRdPoll(off, n), now));
            }
            Op::MmioWr(off, v) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::mem_write(RID, self.tag, BAR + off as u64, &v.to_le_bytes(), 0xF, 0);
                Self::send_tlp(h, &t);
                h.mon.hdm.feed(HdmEv::Wr(off, v));
                self.mmio_ops += 1;
                self.wait_until = now + 10_000;
            }
            Op::DevRd(off) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::mem_read(RID, self.tag, BAR + off as u64, 1, 0xF, 0);
                Self::send_tlp(h, &t);
                self.inflight = Some((self.tag, Op::DevRd(off), now));
            }
            Op::DevWr(off, v) => {
                self.tag = self.tag.wrapping_add(1) & 0x3FF;
                let t = FmTlp::mem_write(RID, self.tag, BAR + off as u64, &v.to_le_bytes(), 0xF, 0);
                Self::send_tlp(h, &t);
                self.mmio_ops += 1;
                self.wait_until = now + 10_000;
            }
            Op::Wait(ps) => self.wait_until = now + ps,
            Op::Walk(at) => self.push_front_all(vec![Op::CfgRd(at), Op::CfgRd(at + 4), Op::CfgRd(at + 8), Op::Dispatch(at)]),
            Op::Dispatch(at) => {
                let hdr = self.vals.get(&(at as u32)).copied().unwrap_or(0);
                let id = (self.vals.get(&(at as u32 + 8)).copied().unwrap_or(0) & 0xFFFF) as u16;
                let next = (hdr >> 20) as u16;
                let mut v: Vec<Op> = vec![];
                match id {
                    DVSEC_ID_DEVICE => v.extend([0x0C, 0x10, 0x14, 0x18, 0x1C].map(|r| Op::CfgRd(at + r))),
                    DVSEC_ID_FLEXBUS => v.push(Op::CfgRd(at + 0x0C)),
                    DVSEC_ID_LOCATOR => {
                        v.extend([Op::CfgWr(0x10, 0xFFFF_FFFF), Op::CfgWr(0x14, 0xFFFF_FFFF), Op::CfgRd(0x10), Op::CfgRd(0x14), Op::CfgWr(0x10, BAR as u32), Op::CfgWr(0x14, (BAR >> 32) as u32)]);
                        for k in 0..3u16 {
                            v.push(Op::CfgRd(at + 0x0C + 8 * k));
                            v.push(Op::CfgRd(at + 0x10 + 8 * k));
                        }
                        v.push(Op::CfgWr(0x04, 0x0006));
                    }
                    _ => {}
                }
                if next != 0 && next != at {
                    v.push(Op::Walk(next));
                } else {
                    v.push(Op::Enumerated);
                }
                self.push_front_all(v);
            }
            Op::Enumerated => {
                h.mon.io.feed(IoEv::Enumerated);
                let mut v = vec![Op::MmioRd(CAP_ARRAY)];
                for k in 1..=3u16 {
                    v.push(Op::MmioRd(CAP_ARRAY + 4 * k));
                }
                v.push(Op::CapDispatch);
                self.push_front_all(v);
            }
            Op::StaticHdm => {
                // the software model programs the same two decoders as program 2 into a local register model; the checker sees every access
                let mut r = CompRegs::new(4, HdmFaults::default());
                let mut tnow = now;
                r.now = now;
                h.mon.hdm.dev_type = 2;
                for off in [CAP_ARRAY, CAP_ARRAY + 4, CAP_ARRAY + 8, CAP_ARRAY + 12] {
                    h.mon.hdm.feed(HdmEv::Rd(off, r.read32(off)));
                }
                h.mon.hdm.feed(HdmEv::ArrayDone { type3: false });
                let hb = HDM_BASE;
                self.hdm_base = hb;
                h.mon.hdm.feed(HdmEv::Rd(hb, r.read32(hb)));
                h.mon.hdm.feed(HdmEv::Rd(hb + 4, r.read32(hb + 4)));
                fn wr(r: &mut CompRegs, h: &mut HostSide, off: u16, v: u32) {
                    r.write32(off, v);
                    h.mon.hdm.feed(HdmEv::Wr(off, v));
                }
                wr(&mut r, h, hb + 4, 2);
                let d = |n: u16, reg: u16| hb + 0x10 + 0x20 * n + reg;
                for (n, base, size, ctrl, skip) in [(0u16, HPA0, SIZE0, C_LOC | 1 << C_IW_SHIFT | 1 << C_ISP_SHIFT, 0u64), (1, HPA1, SIZE1, C_LOC | 1 | 8 << C_IW_SHIFT, 0x800_0000)] {
                    wr(&mut r, h, d(n, 0x00), base as u32 & 0xF000_0000);
                    wr(&mut r, h, d(n, 0x04), (base >> 32) as u32);
                    wr(&mut r, h, d(n, 0x08), size as u32 & 0xF000_0000);
                    wr(&mut r, h, d(n, 0x0C), (size >> 32) as u32);
                    wr(&mut r, h, d(n, 0x14), skip as u32);
                    wr(&mut r, h, d(n, 0x18), (skip >> 32) as u32);
                    wr(&mut r, h, d(n, 0x10), ctrl);
                    wr(&mut r, h, d(n, 0x10), ctrl | C_COMMIT);
                    tnow += 2_000_000;
                    r.tick(tnow);
                    for reg in [0x10u16, 0x00, 0x04, 0x08, 0x0C] {
                        h.mon.hdm.feed(HdmEv::Rd(d(n, reg), r.read32(d(n, reg))));
                    }
                }
                self.build_mem_script();
            }
            Op::CapDispatch => {
                self.cap.clear();
                let n = self.vals.get(&(CAP_ARRAY as u32)).copied().unwrap_or(0) >> 24;
                for k in 1..=n as u16 {
                    let v = self.vals.get(&(CAP_ARRAY as u32 + 4 * k as u32)).copied().unwrap_or(0);
                    self.cap.push(((v & 0xFFFF) as u16, (v >> 20) as u16 + CACHEMEM_BASE));
                }
                h.mon.hdm.dev_type = self.dt;
                h.mon.hdm.feed(HdmEv::ArrayDone { type3: false });
                let Some(&(_, hb)) = self.cap.iter().find(|(id, _)| *id == CAP_ID_HDM) else {
                    // a Type 1 device has no HDM: only CXL.cache is exercised
                    if self.dt == 1 {
                        self.mem_phase_done = true;
                    } else {
                        self.bad += 1;
                        self.finish = true;
                    }
                    return;
                };
                self.hdm_base = hb;
                let mut v = vec![Op::MmioRd(hb), Op::MmioRd(hb + 4), Op::MmioWr(hb + 4, 2)];
                let d = |n: u16, reg: u16| hb + 0x10 + 0x20 * n + reg;
                let prog = |n: u16, base: u64, size: u64, ctrl: u32, skip: u64, out: &mut Vec<Op>| {
                    out.push(Op::MmioWr(d(n, 0x00), base as u32 & 0xF000_0000));
                    out.push(Op::MmioWr(d(n, 0x04), (base >> 32) as u32));
                    out.push(Op::MmioWr(d(n, 0x08), size as u32 & 0xF000_0000));
                    out.push(Op::MmioWr(d(n, 0x0C), (size >> 32) as u32));
                    out.push(Op::MmioWr(d(n, 0x14), skip as u32));
                    out.push(Op::MmioWr(d(n, 0x18), (skip >> 32) as u32));
                    out.push(Op::MmioWr(d(n, 0x10), ctrl));
                    out.push(Op::MmioWr(d(n, 0x10), ctrl | C_COMMIT));
                    out.push(Op::MmioRdPoll(d(n, 0x10), n));
                };
                prog(0, HPA0, SIZE0, C_LOC | 1 << C_IW_SHIFT | 1 << C_ISP_SHIFT, 0, &mut v);
                prog(1, HPA1, SIZE1, C_LOC | 1 | 8 << C_IW_SHIFT, 0x800_0000, &mut v);
                self.push_front_all(v);
                self.build_mem_script();
            }
        }
    }

    fn issue_mem(&mut self, h: &mut HostSide, hpa: u64, wr: bool) {
        self.mem_tag = self.mem_tag.wrapping_add(1);
        let tag = self.mem_tag;
        if wr {
            let d = mem_pattern_for(hpa, self.seed);
            self.written.insert(hpa, d);
            let mut m = Msg::new(Kind::M2sRwd);
            m.op = MEM_WR;
            m.mf = MF_NOOP;
            m.snp = SNP_NOOP;
            m.id = tag;
            m.addr = hpa;
            lsend(h, m, Some(d));
        } else {
            let mut m = Msg::new(Kind::M2sReq);
            m.op = MEM_RD;
            m.mf = MF_NOOP;
            m.snp = SNPT_CUR;
            m.id = tag;
            m.addr = hpa;
            lsend(h, m, None);
            if self.pipe {
                // a second read at once (its answer is not waited for): the device answers two requests back to back, two flits in flight
                let mut m2 = m;
                m2.id = tag ^ 0x400;
                m2.addr = hpa + 256;
                lsend(h, m2, None);
            }
        }
        self.mem_inflight = Some((hpa, wr, tag));
    }

    fn on_mem_msg(&mut self, h: &mut HostSide, m: Msg, d: Option<[u8; 64]>) {
        let Some((hpa, wr, tag)) = self.mem_inflight else { return };
        if tag != m.id {
            return;
        }
        let exp_dpa = expected_dpa(hpa);
        if wr {
            if m.kind == Kind::S2mNdr {
                self.mem_wr += 1;
                if exp_dpa.is_none() {
                    self.miss += 1;
                }
                let miss = if exp_dpa.is_none() { Some((false, false, true)) } else { None };
                h.mon.hdm.feed(HdmEv::Access { hpa, write: true, dpa: exp_dpa, via_hdm: true, miss_resp: miss });
                self.mem_inflight = None;
            }
            return;
        }
        if m.kind != Kind::S2mDrs {
            return;
        }
        let data = d.unwrap_or([0; 64]);
        self.mem_rd += 1;
        // which DPA did the device reach? Infer it from the data it returned
        let (dpa, miss): (Option<u64>, Option<(bool, bool, bool)>) = match exp_dpa {
            Some(dpa) => {
                let want = self.written.get(&hpa).copied().unwrap_or_else(|| dpa_line(dpa));
                if data == want && !m.poison {
                    (Some(dpa), None)
                } else {
                    self.bad += 1;
                    (Some(u64::MAX - 1), None)
                }
            }
            None => {
                self.miss += 1;
                let ones = data == [0xFF; 64];
                if ones || m.poison || data == [0; 64] {
                    (None, Some((ones, m.poison, true)))
                } else {
                    (Some(u64::MAX - 2), None)
                }
            }
        };
        h.mon.hdm.feed(HdmEv::Access { hpa, write: false, dpa, via_hdm: true, miss_resp: miss });
        self.mem_inflight = None;
    }

    fn on_cpl(&mut self, h: &mut HostSide, t: FmTlp) {
        if let Base::Msg { code: 0x7E, .. } = t.base {
            if t.payload.len() >= 16 && t.payload[0] == 6 && t.payload[2] & 1 == 0 {
                self.gpf_rsp += 1;
            }
            return;
        }
        let Base::Cpl { tag, .. } = t.base else { return };
        let Some((itag, op, _)) = self.inflight.clone() else { return };
        if itag != tag {
            return;
        }
        self.inflight = None;
        let v = if t.payload.len() >= 4 { u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]) } else { 0 };
        match op {
            Op::CfgRd(off) => {
                self.vals.insert(off as u32, v);
                self.cfg_ops += 1;
                h.mon.io.feed(IoEv::CfgRd(off, v));
            }
            Op::MmioRd(off) => {
                self.vals.insert(off as u32, v);
                self.mmio_ops += 1;
                h.mon.hdm.feed(HdmEv::Rd(off, v));
            }
            Op::MmioRdPoll(off, n) => {
                self.vals.insert(off as u32, v);
                self.mmio_ops += 1;
                h.mon.hdm.feed(HdmEv::Rd(off, v));
                if v & (C_COMMITTED | C_ERR) == 0 {
                    self.push_front_all(vec![Op::Wait(POLL_PS), Op::MmioRdPoll(off, n)]);
                } else {
                    let base = off - 0x10;
                    self.push_front_all([0x00, 0x04, 0x08, 0x0C].map(|r| Op::MmioRd(base + r)).to_vec());
                }
            }
            Op::DevRd(off) => {
                self.vals.insert(off, v);
                h.mon.hdm.feed(HdmEv::DevRd(off, v));
                if off == MBOX_PAYLOAD + 16 && self.mailbox_started {
                    let doorbell = self.vals.get(&(MBOX_BASE + 4)).copied().unwrap_or(1);
                    let rc = self.vals.get(&(MBOX_BASE + 0x14)).copied().unwrap_or(99);
                    self.mailbox_ok = doorbell & 1 == 0 && rc == 0 && v == 1; // 256 MB of capacity in units of 256 MB
                    if !self.mailbox_ok {
                        self.bad += 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn on_cache(&mut self, h: &mut HostSide, m: Msg, d: Option<[u8; 64]>, f: &Faults) {
        match m.kind {
            Kind::D2hReq if m.op == RD_SHARED => {
                self.cache_addr.insert(m.id, m.addr);
                let mut go = Msg::new(Kind::H2dRsp);
                go.op = GO;
                go.id = m.id;
                go.rsp_data = if f.ca_go_state { ST_M } else { ST_S };
                lsend(h, go, None);
                let mut dh = Msg::new(Kind::H2dDh);
                dh.id = m.id;
                lsend(h, dh, Some(line_of(m.addr)));
                self.cache_done += 1;
            }
            Kind::D2hReq if m.op == ITOMWR => {
                self.cache_addr.insert(m.id, m.addr);
                let mut r = Msg::new(Kind::H2dRsp);
                r.op = GO_WRITE_PULL;
                r.id = m.id;
                r.rsp_data = 0x40 + m.id;
                lsend(h, r, None);
            }
            Kind::D2hDh => {
                if d == Some(line_of(0x2040)) {
                    self.cache_done += 1;
                } else {
                    self.bad += 1;
                }
            }
            Kind::D2hRsp => self.cache_done += 1,
            _ => {}
        }
    }
}

impl Dev {
    fn new(f: &Faults) -> Dev {
        let dt = f.dt();
        let cfg = CxlCfg::new(CxlCfgParams::new(match dt { 1 => DevType::Type1, 3 => DevType::Type3, _ => DevType::Type2 }), f.io);
        let mut hf = f.hdm;
        hf.no_hdm_capability |= dt == 1;
        let regs = CompRegs::new(4, hf);
        Dev { gpf_n: 0, dt, cfg, regs, mem: HashMap::new(), inited: false, link_seen: false, cache_step: 0, cache_wait: false, cache_t0: 0, cstate_s: false }
    }

    fn step(&mut self, h: &mut HostSide, now: Ps, f: &Faults) {
        if !self.inited {
            self.inited = true;
            self.cfg.conventional_reset(now);
        }
        if !self.link_seen && h.port.am.v == [cxl::armux::Vlsm::Active; 2] {
            self.link_seen = true;
            self.cfg.link_up(now);
            if let Some(m) = h.port.mode {
                self.cfg.set_negotiated(m.cache, m.io, m.mem, !m.flit.is_256());
            }
        }
        self.cfg.now = now;
        self.regs.tick(now);
        while let Some(t) = h.port.recv_tlp() {
            self.on_tlp(h, &t, f);
        }
        while let Some((m, d)) = lrecv(h) {
            if m.kind.cache() {
                self.on_cache(h, m);
            } else {
                self.on_mem(h, m, d, f);
            }
        }
        self.cache_flows(h, now, f);
    }

    fn cpl(h: &mut HostSide, tag: u16, data: &[u8]) {
        let t = FmTlp::completion(DEV, RID, tag, 0, 0, data.len() as u16, data);
        h.port.send_tlp(&t);
    }

    fn on_tlp(&mut self, h: &mut HostSide, t: &FmTlp, f: &Faults) {
        match (&t.base, t.typ) {
            (Base::Cfg { tag, reg, .. }, ty::CFGRD0 | ty::CFGRD1) => {
                let v = self.cfg.read32(reg << 2);
                Self::cpl(h, *tag, &v.to_le_bytes());
            }
            (Base::Cfg { tag, reg, .. }, ty::CFGWR0 | ty::CFGWR1) => {
                let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                self.cfg.write32(reg << 2, v, 0xF);
                let c = FmTlp::completion(DEV, RID, *tag, 0, 0, 4, &[]);
                h.port.send_tlp(&c);
            }
            (Base::Msg { code: 0x7E, .. }, _) if t.payload.len() >= 16 && t.payload[0] == 6 && t.payload[2] & 1 != 0 => {
                self.gpf_n += 1;
                if self.gpf_n == 1 && f.gpf_d2h_after {
                    let mut r = Msg::new(Kind::D2hReq);
                    r.op = RD_SHARED;
                    r.id = 4;
                    r.addr = 0x4000;
                    lsend(h, r, None);
                }
                if !(self.gpf_n == 2 && f.gpf_no_rsp2) {
                    let (op, param) = (if f.gpf_credit_rtn { 0xFE } else { 6 }, if f.gpf_bad_param { 3 } else { 0 });
                    h.port.send_tlp(&Host::gpf_tlp(op, param, 0));
                }
            }
            (Base::Mem { tag, addr, .. }, ty::MRD32 | ty::MRD64) => {
                let bar = self.cfg.bar0_base();
                let off = addr.wrapping_sub(bar);
                let v = if bar != 0 && off < 0x2_0000 {
                    if off >= DEVREG_BASE as u64 { self.regs.dev_read32(off as u32) } else { self.regs.read32(off as u16) }
                } else {
                    0xFFFF_FFFF
                };
                Self::cpl(h, *tag, &v.to_le_bytes());
            }
            (Base::Mem { addr, .. }, ty::MWR32 | ty::MWR64) => {
                let bar = self.cfg.bar0_base();
                let off = addr.wrapping_sub(bar);
                if bar != 0 && off < 0x2_0000 && t.payload.len() >= 4 {
                    let v = u32::from_le_bytes([t.payload[0], t.payload[1], t.payload[2], t.payload[3]]);
                    if off >= DEVREG_BASE as u64 { self.regs.dev_write32(off as u32, v) } else { self.regs.write32(off as u16, v) }
                }
            }
            _ => {}
        }
    }

    fn on_mem(&mut self, h: &mut HostSide, m: Msg, d: Option<[u8; 64]>, f: &Faults) {
        let (dec, _) = self.regs.decode(m.addr);
        let tag = if f.cm_tag { m.id.wrapping_add(1000) } else { m.id };
        match m.kind {
            Kind::M2sReq => {
                let mut r = Msg::new(Kind::S2mDrs);
                r.id = tag;
                let data = match dec {
                    Decode::Dpa(dpa) => self.mem.get(&dpa).copied().unwrap_or_else(|| dpa_line(dpa)),
                    Decode::Miss => {
                        if self.regs.poison_on_error() {
                            r.poison = true;
                            [0; 64]
                        } else if f.hdm.miss_returns_zero {
                            [0; 64]
                        } else {
                            [0xFF; 64]
                        }
                    }
                };
                lsend(h, r, Some(data));
            }
            Kind::M2sRwd => {
                if let (Decode::Dpa(dpa), Some(d)) = (dec, d) {
                    self.mem.insert(dpa, d);
                }
                let mut r = Msg::new(Kind::S2mNdr);
                r.op = if f.cm_ndr_opcode { 5 } else { CMP };
                r.id = tag;
                lsend(h, r, None);
            }
            _ => {}
        }
    }

    fn on_cache(&mut self, h: &mut HostSide, m: Msg) {
        match m.kind {
            Kind::H2dRsp if m.op == GO => {
                self.cache_wait = false;
                self.cstate_s = true;
            }
            Kind::H2dRsp if m.op == GO_WRITE_PULL => {
                let mut dh = Msg::new(Kind::D2hDh);
                dh.id = m.rsp_data;
                lsend(h, dh, Some(line_of(0x2040)));
                self.cache_wait = false;
            }
            Kind::H2dReq => {
                let mut r = Msg::new(Kind::D2hRsp);
                r.op = if self.cstate_s { RSP_IHITSE } else { RSP_IHITI };
                r.id = m.id;
                lsend(h, r, None);
                self.cstate_s = false;
            }
            _ => {}
        }
    }

    fn cache_flows(&mut self, h: &mut HostSide, now: Ps, f: &Faults) {
        if self.cache_step == 0 {
            if self.cache_t0 == 0 {
                self.cache_t0 = now;
            }
            if (self.dt == 3 && !f.cache_on_t3) || now < self.cache_t0 + 2_000_000 || (self.dt != 1 && !self.regs.committed(1)) {
                return;
            }
            let mut r = Msg::new(Kind::D2hReq);
            r.op = RD_SHARED;
            r.id = 1;
            r.addr = 0x2000;
            lsend(h, r, None);
            if f.ca_dup_cqid {
                let mut r2 = r;
                r2.addr = 0x2040;
                lsend(h, r2, None);
            }
            self.cache_wait = true;
            self.cache_step = 1;
        } else if self.cache_step == 1 && !self.cache_wait {
            let mut r = Msg::new(Kind::D2hReq);
            r.op = ITOMWR;
            r.id = 2;
            r.addr = 0x2040;
            lsend(h, r, None);
            self.cache_wait = true;
            self.cache_step = 2;
        }
    }
}
