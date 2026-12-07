// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A host TL and a device TLX (AFU) exchanging commands, responses and credits over the two DL endpoints: the host issues memory, partial and configuration commands against
//! its VC / DCP credits, the AFU executes them on a small memory and answers (reads possibly split into several dPart responses), both sides return credits as they consume
//! packets. `TlLink` runs the pair with the DL link underneath and feeds the TL checker. Fault knobs (`TlFault`) break exactly one `OC-TL-*` rule each.
//!
//! Defined here: initial credits are granted by a `return_tl_credits` / `return_tlx_credits` at start (VC 12, DCP 40, or what the scenario asks), a response is answered by the
//! AFU in command order, the AFU answers a command only when it has the TLX credits; the host pads the control flit rate gap with null control flits.

use crate::ep::TlFrame;
use crate::link::Link;
use crate::tlchk::*;
use crate::tlpkt::*;
use crate::tlspec::*;
use periph::{Ps, Rng};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlFault {
    None,
    Opcode,
    Slots,
    Template,
    Reserved,
    CreditSlot,
    VcCredit,
    DcpCredit,
    CreditMax,
    CreditPool,
    DataRun,
    TagMatch,
    TagReuse,
    Dlength,
    Rate,
}

#[derive(Clone, Debug)]
pub enum Req {
    Read { pa: u64, bytes: u32 },
    Write { pa: u64, data: Vec<u8> },
    PrRead { pa: u64, len: u32 },
    PrWrite { pa: u64, data: Vec<u8> },
    CfgRead { pa: u64, len: u32 },
    CfgWrite { pa: u64, data: Vec<u8> },
}

impl Req {
    fn parts(&self) -> u8 {
        match self {
            Req::Read { bytes, .. } => (bytes / 64) as u8,
            Req::Write { data, .. } => (data.len() / 64) as u8,
            _ => 1,
        }
    }
    fn is_read(&self) -> bool {
        matches!(self, Req::Read { .. } | Req::PrRead { .. } | Req::CfgRead { .. })
    }
}

/// Assign packets (in order) to locations of a template: the credit return to the location at slot 0.
fn assign(tmpl: u8, pkts: &[Pkt]) -> Option<Vec<u8>> {
    let l = locs(tmpl);
    let mut at = vec![];
    let mut cursor = 0;
    for p in pkts {
        let i = (cursor..l.len()).find(|&i| {
            let c = l[i];
            p.op.slots <= c.size && (!p.op.is_credit_return() || c.start == 0) && (c.kind == LocKind::Pkt || p.op.is_credit_return())
        })?;
        at.push(l[i].start);
        cursor = i + 1;
    }
    Some(at)
}

/// A control flit from packets and their data flits: the first template of `order` (that `mask` allows) that holds all packets in order.
pub fn assemble(pkts: &[(Pkt, Vec<[u8; 64]>)], order: &[u8], mask: u16) -> Option<TlFrame> {
    let ps: Vec<Pkt> = pkts.iter().map(|x| x.0).collect();
    for &id in order {
        if mask >> id & 1 == 0 {
            continue;
        }
        if let Some(at) = assign(id, &ps) {
            let mut ctl = [0u8; 56];
            let mut data = vec![];
            for (k, (p, d)) in pkts.iter().enumerate() {
                place(&mut ctl, at[k], p);
                data.extend(d.iter().copied());
            }
            return Some(TlFrame { tmpl: id, ctl: ctl.to_vec(), bad: 0, data });
        }
    }
    None
}

fn credit_pkts(c: &mut Credits, tlx: bool) -> Option<Pkt> {
    if c.vc.iter().chain(c.dcp.iter()).all(|&x| x == 0) {
        return None;
    }
    let mut out = Credits::default();
    for i in 0..4 {
        let v = c.vc[i].min(15);
        out.vc[i] = v;
        c.vc[i] -= v;
        let d = c.dcp[i].min(63);
        out.dcp[i] = d;
        c.dcp[i] -= d;
    }
    Some(Pkt::credits(&out, tlx))
}

// ---------------------------------------------------------------- host

pub struct HostCfg {
    pub rev: Rev,
    pub order: Vec<u8>,
    pub mask: u16,
    /// control flit rate capability of the AFU receiver: null control flits fill the gap
    pub rate: u8,
    pub batch: usize,
    pub seed: u64,
}

impl HostCfg {
    pub fn new(rev: Rev) -> HostCfg {
        HostCfg { rev, order: vec![0, 1, 3, 2], mask: template_ids(rev).iter().fold(0, |m, i| m | 1 << i), rate: 0, batch: 2, seed: 1 }
    }
}

struct HOut {
    tag: u16,
    req: Req,
    data: Vec<u8>,
    mask: u8,
    /// what a read must return: the bytes written before it was issued (commands execute in order)
    expect: Vec<u8>,
}

pub struct Host {
    pub cfg: HostCfg,
    pub fault: TlFault,
    pub after: Ps,
    fired: bool,
    pend: VecDeque<Req>,
    out: Vec<HOut>,
    next_tag: u16,
    last_tag: u16,
    pub tl_vc: [i64; 4],
    pub tl_dcp: [i64; 4],
    ret: Credits,
    shadow: HashMap<u64, u8>,
    pub completed: u32,
    pub mismatches: u32,
    /// what the first mismatching read looked like (debug)
    pub mismatch_info: Option<String>,
    pub rng: Rng,
    max_returned: u64,
    inject: VecDeque<TlFrame>,
    sent_cmds: u32,
}

impl Host {
    pub fn new(cfg: HostCfg) -> Host {
        let rng = Rng::new(cfg.seed);
        let mut ret = Credits::default();
        ret.vc[0] = 12;
        ret.dcp[0] = 40;
        Host {
            cfg,
            fault: TlFault::None,
            after: 0,
            fired: false,
            pend: VecDeque::new(),
            out: vec![],
            next_tag: 1,
            last_tag: 0,
            tl_vc: [0; 4],
            tl_dcp: [0; 4],
            ret,
            shadow: HashMap::new(),
            completed: 0,
            mismatches: 0,
            mismatch_info: None,
            rng,
            max_returned: 0,
            inject: VecDeque::new(),
            sent_cmds: 0,
        }
    }

    pub fn submit(&mut self, r: Req) {
        self.pend.push_back(r);
    }

    pub fn idle(&self) -> bool {
        self.pend.is_empty() && self.out.is_empty()
    }

    pub fn outstanding(&self) -> usize {
        self.out.len()
    }

    fn knob(&mut self, f: TlFault, t: Ps) -> bool {
        if self.fault == f && t >= self.after && !self.fired {
            self.fired = true;
            return true;
        }
        false
    }

    fn cmd_pkt(&mut self, tag: u16, r: &Req) -> (Pkt, Vec<[u8; 64]>) {
        let rev = self.cfg.rev;
        let (name, f, data): (&str, Fields, Vec<[u8; 64]>) = match r {
            Req::Read { pa, bytes } => ("rd_mem", Fields { tag, pa: *pa, dl: (bytes / 64).trailing_zeros() as u8 + 1, ..Default::default() }, vec![]),
            Req::Write { pa, data } => ("write_mem", Fields { tag, pa: *pa, dl: (data.len() as u32 / 64).trailing_zeros() as u8 + 1, ..Default::default() }, data.chunks(64).map(|c| c.try_into().unwrap()).collect()),
            Req::PrRead { pa, len } => ("pr_rd_mem", Fields { tag, pa: *pa, pl: len.trailing_zeros() as u8, ..Default::default() }, vec![]),
            Req::PrWrite { pa, data } => ("pr_wr_mem", Fields { tag, pa: *pa, pl: (data.len() as u32).trailing_zeros() as u8, ..Default::default() }, vec![place_bytes(*pa, data)]),
            Req::CfgRead { pa, len } => ("config_read", Fields { tag, pa: *pa, pl: len.trailing_zeros() as u8, ..Default::default() }, vec![]),
            Req::CfgWrite { pa, data } => ("config_write", Fields { tag, pa: *pa, pl: (data.len() as u32).trailing_zeros() as u8, ..Default::default() }, vec![place_bytes(*pa, data)]),
        };
        (Pkt::encode(rev, by_name(rev, name).unwrap(), &f), data)
    }

    /// The control flits (frames) the host sends now.
    pub fn tick(&mut self, t: Ps) -> Vec<TlFrame> {
        let mut frames = vec![];
        while let Some(f) = self.inject.pop_front() {
            frames.push(f);
        }
        // fault frames
        if self.fault != TlFault::None && t >= self.after && !self.fired {
            if let Some(f) = self.fault_frame(t) {
                frames.push(f);
            }
        }
        if self.fault == TlFault::CreditMax && t >= self.after && self.max_returned <= MAX_CREDITS as u64 + 63 {
            // keep returning data credits beyond the 16-bit counter
            let mut c = Credits::default();
            c.dcp[0] = 63;
            self.max_returned += 63;
            let p = Pkt::credits(&c, true);
            frames.push(assemble(&[(p, vec![])], &[0], 1).unwrap());
        }
        while !self.pend.is_empty() {
            let mut pkts: Vec<(Pkt, Vec<[u8; 64]>)> = vec![];
            let mut taken: Vec<(Req, u16)> = vec![];
            let mut vc_use = [0i64; 4];
            let mut dcp_use = [0i64; 4];
            if let Some(p) = credit_pkts(&mut self.ret, true) {
                pkts.push((p, vec![]));
            }
            let mut flits = 0usize;
            while !self.pend.is_empty() && taken.len() < self.cfg.batch {
                let r = self.pend[0].clone();
                let tag = self.pick_tag(t);
                let (p, d) = self.cmd_pkt(tag, &r);
                let vc = p.op.vc as usize;
                let ok_vc = self.fault == TlFault::VcCredit || self.tl_vc[vc] - vc_use[vc] > 0;
                let ok_dcp = d.is_empty() || self.fault == TlFault::DcpCredit || self.tl_dcp[p.op.dcp as usize] - dcp_use[p.op.dcp as usize] >= d.len() as i64;
                if !(ok_vc && ok_dcp) || flits + d.len() > 8 {
                    self.revert_tag(tag);
                    break;
                }
                let mut trial = pkts.clone();
                trial.push((p, d.clone()));
                if assemble(&trial, &self.cfg.order, self.cfg.mask).is_none() {
                    self.revert_tag(tag);
                    break;
                }
                vc_use[vc] += 1;
                if !d.is_empty() {
                    dcp_use[p.op.dcp as usize] += d.len() as i64;
                }
                flits += d.len();
                pkts = trial;
                taken.push((r, tag));
                self.pend.pop_front();
            }
            if taken.is_empty() && pkts.is_empty() {
                break;
            }
            if taken.is_empty() {
                // only a credit return
                if let Some(f) = assemble(&pkts, &self.cfg.order, self.cfg.mask) {
                    frames.push(f);
                }
                break;
            }
            let mut f = assemble(&pkts, &self.cfg.order, self.cfg.mask).unwrap();
            if self.knob(TlFault::DataRun, t) && !f.data.is_empty() {
                f.data.pop();
            }
            for (r, tag) in taken {
                self.after_issue(&r, tag);
            }
            for k in 0..4 {
                self.tl_vc[k] -= vc_use[k];
                self.tl_dcp[k] -= dcp_use[k];
            }
            let n = f.data.len() as u8;
            frames.push(f);
            // null control flits fill the rest of the control flit rate gap
            if self.fault != TlFault::Rate || t < self.after {
                for _ in 0..self.cfg.rate.saturating_sub(n) {
                    frames.push(TlFrame::nop());
                }
            }
            self.sent_cmds += 1;
            if frames.len() > 12 {
                break;
            }
        }
        // credits returned for processed responses
        if let Some(p) = credit_pkts(&mut self.ret, true) {
            frames.push(assemble(&[(p, vec![])], &[0], 1).unwrap());
        }
        frames
    }

    fn pick_tag(&mut self, t: Ps) -> u16 {
        if self.fault == TlFault::TagReuse && t >= self.after && !self.fired && !self.out.is_empty() {
            self.fired = true;
            return self.out[0].tag;
        }
        let t = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1).max(1);
        self.last_tag = t;
        t
    }

    fn revert_tag(&mut self, tag: u16) {
        if tag == self.last_tag && self.next_tag == tag.wrapping_add(1).max(1) {
            self.next_tag = tag;
        }
    }

    fn after_issue(&mut self, r: &Req, tag: u16) {
        match r {
            Req::Write { pa, data } | Req::PrWrite { pa, data } => {
                for (i, b) in data.iter().enumerate() {
                    self.shadow.insert(pa + i as u64, *b);
                }
            }
            _ => {}
        }
        let expect: Vec<u8> = match r {
            Req::Read { pa, bytes } => (0..*bytes as u64).map(|i| self.shadow.get(&(pa + i)).copied().unwrap_or(0)).collect(),
            Req::PrRead { pa, len } => (0..*len as u64).map(|i| self.shadow.get(&(pa + i)).copied().unwrap_or(0)).collect(),
            _ => vec![],
        };
        self.out.push(HOut { tag, req: r.clone(), data: vec![0; if let Req::Read { bytes, .. } = r { *bytes as usize } else { 64 }], mask: 0, expect });
    }

    fn fault_frame(&mut self, t: Ps) -> Option<TlFrame> {
        let rev = self.cfg.rev;
        let f = match self.fault {
            TlFault::Opcode => {
                let mut ctl = [0u8; 56];
                ctl[0] = 0xFE;
                Some(TlFrame { tmpl: 1, ctl: ctl.to_vec(), bad: 0, data: vec![] })
            }
            TlFault::Slots => {
                let p = Pkt::encode(rev, by_name(rev, "rd_mem").unwrap(), &Fields { tag: 0x7777, pa: 0x1000, dl: 1, ..Default::default() });
                let mut ctl = [0u8; 56];
                place(&mut ctl, 0, &p);
                Some(TlFrame { tmpl: 2, ctl: ctl.to_vec(), bad: 0, data: vec![] })
            }
            TlFault::Template => Some(TlFrame { tmpl: 0x0F, ctl: vec![0; 56], bad: 0, data: vec![] }),
            TlFault::Reserved => {
                let mut ctl = [0u8; 56];
                ctl[7] = 1;
                Some(TlFrame { tmpl: 0, ctl: ctl.to_vec(), bad: 0, data: vec![] })
            }
            TlFault::CreditSlot => {
                let p = Pkt::credits(&Credits::default(), true);
                let mut ctl = [0u8; 56];
                place(&mut ctl, 4, &p);
                Some(TlFrame { tmpl: 1, ctl: ctl.to_vec(), bad: 0, data: vec![] })
            }
            TlFault::CreditPool => {
                let mut b = Credits::default().encode(true);
                b |= 1 << 12;
                let p = Pkt { op: by_name(rev, "return_tlx_credits").unwrap(), bits: b };
                let mut ctl = [0u8; 56];
                place(&mut ctl, 0, &p);
                Some(TlFrame { tmpl: 0, ctl: ctl.to_vec(), bad: 0, data: vec![] })
            }
            _ => return None,
        };
        let _ = t;
        self.fired = true;
        f
    }

    /// Frames delivered by the DL: responses and credit returns of the AFU.
    pub fn on_frame(&mut self, fr: &TlFrame) {
        let rev = self.cfg.rev;
        let p = parse(rev, DEV, fr.tmpl, &fr.ctl, 0xFFFF);
        let mut pos = 0;
        for (_, pk) in &p.pkts {
            let n = pk.data_flits(rev) as usize;
            let data: Vec<[u8; 64]> = fr.data.iter().skip(pos).take(n).copied().collect();
            pos += n;
            match pk.op.name {
                "return_tl_credits" => {
                    let c = Credits::decode(pk.bits, false);
                    for k in 0..4 {
                        self.tl_vc[k] += c.vc[k] as i64;
                        self.tl_dcp[k] += c.dcp[k] as i64;
                    }
                }
                "mem_rd_response" | "mem_rd_fail" | "mem_wr_response" | "mem_wr_fail" => {
                    self.response(pk, &data);
                    self.ret.vc[0] += 1;
                    self.ret.dcp[0] += n as u8;
                }
                _ => {}
            }
        }
    }

    fn response(&mut self, pk: &Pkt, data: &[[u8; 64]]) {
        let rev = self.cfg.rev;
        let f = pk.decode(rev);
        let read = pk.op.name.contains("rd");
        let Some(i) = self.out.iter().position(|o| o.tag == f.tag && o.req.is_read() == read) else { return };
        let o = &mut self.out[i];
        let rp = 1u8 << (f.dl.max(1) - 1);
        if read && pk.op.name == "mem_rd_response" {
            for (k, d) in data.iter().enumerate() {
                let base = (f.dp as usize + k) * 64;
                if base + 64 <= o.data.len() {
                    o.data[base..base + 64].copy_from_slice(d);
                }
            }
        }
        o.mask |= (((1u16 << rp) - 1) as u8) << f.dp;
        let total = o.req.parts();
        let done = o.mask as u16 == (1u16 << total) - 1 || !matches!(o.req, Req::Read { .. } | Req::Write { .. });
        if done {
            let o = self.out.remove(i);
            self.completed += 1;
            // verify what a read returned against what was written
            let got: Option<Vec<u8>> = match &o.req {
                Req::Read { .. } => Some(o.data.clone()),
                Req::PrRead { pa, len } => Some(o.data[(*pa % 64) as usize..(*pa % 64) as usize + *len as usize].to_vec()),
                _ => None,
            };
            if let Some(got) = got {
                if got != o.expect {
                    self.mismatches += 1;
                    if self.mismatch_info.is_none() {
                        self.mismatch_info = Some(format!("{:?}: got {:02x?}.. expected {:02x?}..", o.req, &got[..got.len().min(8)], &o.expect[..o.expect.len().min(8)]));
                    }
                }
            }
        }
    }
}

/// The 64-byte data flit of a partial access: the bytes sit at the offset of the address (TL 5.1.3: data address aligned within the carrier).
fn place_bytes(pa: u64, data: &[u8]) -> [u8; 64] {
    let mut f = [0u8; 64];
    let off = (pa % 64) as usize;
    f[off..off + data.len()].copy_from_slice(data);
    f
}

// ---------------------------------------------------------------- AFU

pub struct AfuCfg {
    pub rev: Rev,
    pub order: Vec<u8>,
    pub mask: u16,
    /// answer reads of 128 / 256 bytes with 64-byte responses in random order
    pub split: bool,
    pub grant_vc: u8,
    pub grant_dcp: u8,
    pub seed: u64,
}

impl AfuCfg {
    pub fn new(rev: Rev) -> AfuCfg {
        AfuCfg { rev, order: vec![2, 1, 0, 3], mask: template_ids(rev).iter().fold(0, |m, i| m | 1 << i), split: true, grant_vc: 12, grant_dcp: 40, seed: 2 }
    }
}

pub struct Afu {
    pub cfg: AfuCfg,
    pub fault: TlFault,
    pub after: Ps,
    fired: bool,
    pub mem: HashMap<u64, [u8; 64]>,
    pub cfgspace: HashMap<u64, [u8; 64]>,
    resp: VecDeque<(Pkt, Vec<[u8; 64]>)>,
    pub tlx_vc: [i64; 4],
    pub tlx_dcp: [i64; 4],
    ret: Credits,
    rng: Rng,
    pub executed: u32,
}

impl Afu {
    pub fn new(cfg: AfuCfg) -> Afu {
        let mut ret = Credits::default();
        ret.vc[1] = cfg.grant_vc;
        ret.dcp[1] = cfg.grant_dcp;
        let rng = Rng::new(cfg.seed);
        Afu { cfg, fault: TlFault::None, after: 0, fired: false, mem: HashMap::new(), cfgspace: HashMap::new(), resp: VecDeque::new(), tlx_vc: [0; 4], tlx_dcp: [0; 4], ret, rng, executed: 0 }
    }

    pub fn tick(&mut self) -> Vec<TlFrame> {
        let mut frames = vec![];
        let rev = self.cfg.rev;
        // credit returns first, then as many responses as the TLX credits allow
        loop {
            let mut pkts: Vec<(Pkt, Vec<[u8; 64]>)> = vec![];
            if let Some(p) = credit_pkts(&mut self.ret, false) {
                pkts.push((p, vec![]));
            }
            let (mut vc, mut dcp, mut n) = (0i64, 0i64, 0);
            while let Some((p, d)) = self.resp.front() {
                if self.tlx_vc[0] - vc < 1 || self.tlx_dcp[0] - dcp < d.len() as i64 || n >= 4 {
                    break;
                }
                let mut trial = pkts.clone();
                trial.push((*p, d.clone()));
                if trial.iter().map(|x| x.1.len()).sum::<usize>() > 8 || assemble(&trial, &self.cfg.order, self.cfg.mask).is_none() {
                    break;
                }
                vc += 1;
                dcp += d.len() as i64;
                n += 1;
                pkts = trial;
                self.resp.pop_front();
            }
            if pkts.is_empty() {
                break;
            }
            self.tlx_vc[0] -= vc;
            self.tlx_dcp[0] -= dcp;
            frames.push(assemble(&pkts, &self.cfg.order, self.cfg.mask).unwrap());
            if frames.len() > 12 {
                break;
            }
        }
        let _ = rev;
        frames
    }

    fn block(&mut self, a: u64) -> &mut [u8; 64] {
        self.mem.entry(a & !63).or_insert([0; 64])
    }

    /// Frames delivered by the DL: commands and credit returns of the host.
    pub fn on_frame(&mut self, fr: &TlFrame, t: Ps) {
        let rev = self.cfg.rev;
        let p = parse(rev, HOST, fr.tmpl, &fr.ctl, 0xFFFF);
        let mut pos = 0;
        for (_, pk) in &p.pkts {
            let n = pk.data_flits(rev) as usize;
            let data: Vec<[u8; 64]> = fr.data.iter().skip(pos).take(n).copied().collect();
            pos += n;
            if pk.op.name == "return_tlx_credits" {
                let c = Credits::decode(pk.bits, true);
                for k in 0..4 {
                    self.tlx_vc[k] += c.vc[k] as i64;
                    self.tlx_dcp[k] += c.dcp[k] as i64;
                }
                continue;
            }
            if self.exec(pk, &data, t) {
                // the host's resources are free again
                if pk.op.vc >= 0 {
                    self.ret.vc[pk.op.vc as usize] += 1;
                }
                if pk.op.dcp >= 0 {
                    self.ret.dcp[pk.op.dcp as usize] += n as u8;
                }
            }
        }
    }

    fn respond(&mut self, name: &str, f: Fields, data: Vec<[u8; 64]>) {
        let rev = self.cfg.rev;
        let p = Pkt::encode(rev, by_name(rev, name).unwrap(), &f);
        self.resp.push_back((p, data));
    }

    fn exec(&mut self, pk: &Pkt, data: &[[u8; 64]], t: Ps) -> bool {
        let rev = self.cfg.rev;
        let f = pk.decode(rev);
        let mut tag = f.tag;
        let take = |a: &mut Afu| -> bool {
            if a.fault == TlFault::TagMatch && t >= a.after && !a.fired {
                a.fired = true;
                return true;
            }
            false
        };
        match pk.op.name {
            "rd_mem" => {
                let bytes = 64u64 << (f.dl.max(1) - 1);
                let base = f.pa & !(bytes - 1);
                let parts = (bytes / 64) as usize;
                if take(self) {
                    tag ^= 0x8000;
                }
                let blocks: Vec<[u8; 64]> = (0..parts).map(|i| *self.block(base + 64 * i as u64)).collect();
                if self.fault == TlFault::Dlength && t >= self.after && !self.fired && parts == 2 {
                    // the same 64 bytes twice: dPart 0 both times
                    self.fired = true;
                    for _ in 0..2 {
                        self.respond("mem_rd_response", Fields { tag, dl: 1, dp: 0, ..Default::default() }, vec![blocks[0]]);
                    }
                } else if self.cfg.split && parts > 1 && self.rng.below(2) == 0 {
                    let mut order: Vec<usize> = (0..parts).collect();
                    for i in (1..parts).rev() {
                        order.swap(i, self.rng.below(i as u64 + 1) as usize);
                    }
                    for i in order {
                        self.respond("mem_rd_response", Fields { tag, dl: 1, dp: i as u8, ..Default::default() }, vec![blocks[i]]);
                    }
                } else {
                    self.respond("mem_rd_response", Fields { tag, dl: f.dl, dp: 0, ..Default::default() }, blocks);
                }
            }
            "write_mem" => {
                let bytes = 64u64 << (f.dl.max(1) - 1);
                let base = f.pa & !(bytes - 1);
                for (i, d) in data.iter().enumerate() {
                    *self.block(base + 64 * i as u64) = *d;
                }
                if take(self) {
                    tag ^= 0x8000;
                }
                self.respond("mem_wr_response", Fields { tag, dl: f.dl, dp: 0, ..Default::default() }, vec![]);
            }
            "pr_rd_mem" | "config_read" => {
                let cfgs = pk.op.name == "config_read";
                let a = f.pa & !63;
                let b = if cfgs { *self.cfgspace.entry(a).or_insert([0; 64]) } else { *self.block(a) };
                if take(self) {
                    tag ^= 0x8000;
                }
                self.respond("mem_rd_response", Fields { tag, dl: 1, dp: 0, ..Default::default() }, vec![b]);
            }
            "pr_wr_mem" | "config_write" => {
                let len = 1usize << f.pl.min(5);
                let off = (f.pa % 64) as usize;
                if let Some(d) = data.first() {
                    let a = f.pa & !63;
                    let blk = if pk.op.name == "config_write" { self.cfgspace.entry(a).or_insert([0; 64]) } else { self.block(a) };
                    blk[off..off + len].copy_from_slice(&d[off..off + len]);
                }
                if take(self) {
                    tag ^= 0x8000;
                }
                self.respond("mem_wr_response", Fields { tag, dl: 1, dp: 0, ..Default::default() }, vec![]);
            }
            _ => return false,
        }
        self.executed += 1;
        true
    }
}

// ---------------------------------------------------------------- the pair over a DL link

pub struct TlLink {
    pub link: Link,
    pub host: Host,
    pub afu: Afu,
    pub chk: TlChecker,
    fed: [usize; 2],
    pub rev: Rev,
}

impl TlLink {
    pub fn new(rev: Rev) -> TlLink {
        TlLink::with(HostCfg::new(rev), AfuCfg::new(rev))
    }

    pub fn with(h: HostCfg, a: AfuCfg) -> TlLink {
        let rev = h.rev;
        let mut cfg = TlCfg::new(rev);
        cfg.rate[HOST] = h.rate;
        TlLink { link: Link::new(rev.cat()), chk: TlChecker::new(cfg), host: Host::new(h), afu: Afu::new(a), fed: [0; 2], rev }
    }

    /// Run the exchange for `slots` more flit slots in steps of a few slots (the TL reacts between the steps).
    pub fn run(&mut self, slots: u64) {
        let end = self.link.now() + slots * crate::flit::SLOT_PS;
        self.link.train(5_000_000);
        while self.link.now() < end {
            let t = self.link.now();
            let step = t + 2 * crate::flit::SLOT_PS;
            if self.link.ep[0].queued() < 4 {
                for f in self.host.tick(t) {
                    self.link.submit(0, f);
                }
            }
            if self.link.ep[1].queued() < 4 {
                for f in self.afu.tick() {
                    self.link.submit(1, f);
                }
            }
            self.link.run_until(step);
            for s in 0..2 {
                while self.fed[s] < self.link.ep[s].sent.len() {
                    let (ft, fr) = self.link.ep[s].sent[self.fed[s]].clone();
                    self.chk.frame(s, ft, &fr);
                    self.fed[s] += 1;
                }
            }
            while let Some(f) = self.link.poll(1) {
                self.afu.on_frame(&f, t);
            }
            while let Some(f) = self.link.poll(0) {
                self.host.on_frame(&f);
            }
        }
        self.chk.finish(self.link.now());
    }

    pub fn dl_clean(&self) -> bool {
        self.link.chk.violations().is_empty()
    }
}
