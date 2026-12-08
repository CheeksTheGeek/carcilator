// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TL rule checker (`OC-TL-*`). It watches the control flits of both streams (0 = host TL, 1 = device TLX) as TL frames with the start time of the control flit in
//! picoseconds: template, 56 bytes of packet content, the data flits that follow. It keeps the credit pools (a credit returned by a control flit is usable from the end of
//! that flit), the outstanding host commands and the control flit timing. `parse` is shared with the host and device models.

use crate::ep::TlFrame;
use crate::flit::SLOT_PS;
use crate::mutation::{lim, limu, off};
use crate::tlpkt::*;
use crate::tlrules::TlRule;
use crate::tlspec::*;
use periph::Ps;
use periph::rules::Violation;

/// The packets of a control flit and the problems found while placing them.
pub struct Parsed {
    pub pkts: Vec<(u8, Pkt)>,
    pub issues: Vec<(TlRule, String)>,
}

fn ctl56(c: &[u8]) -> [u8; 56] {
    let mut a = [0u8; 56];
    let n = c.len().min(56);
    a[..n].copy_from_slice(&c[..n]);
    a
}

/// Place the packets of a control flit: template, locations, opcodes, slot counts, reserved slots, credit return placement.
pub fn parse(rev: Rev, stream: usize, tmpl: u8, ctl: &[u8], mask: u16) -> Parsed {
    let mut p = Parsed { pkts: vec![], issues: vec![] };
    let ids = template_ids(rev);
    if !ids.contains(&tmpl) || mask >> tmpl & 1 == 0 {
        p.issues.push((TlRule::Template, format!("template x'{tmpl:02X}' not defined or not supported")));
        return p;
    }
    let c = ctl56(ctl);
    for s in reserved_slots(tmpl) {
        if !slot_is_zero(&c, s) {
            p.issues.push((TlRule::Reserved, format!("reserved slot {s} of template x'{tmpl:02X}' is not zero")));
        }
    }
    for loc in locs(tmpl) {
        let opc = opcode_at(&c, loc.start);
        let Some(op) = find(rev, stream, opc) else {
            p.issues.push((TlRule::Opcode, format!("opcode x'{opc:02X}' at slot {} is not defined", loc.start)));
            continue;
        };
        if op.slots as i64 > lim("loc_size", loc.size as i64) {
            p.issues.push((TlRule::Slots, format!("{} needs {} slots, the location at slot {} has {}", op.name, op.slots, loc.start, loc.size)));
            continue;
        }
        if loc.kind == LocKind::Credit && !(op.is_nop() || op.is_credit_return()) {
            p.issues.push((TlRule::CreditSlot, format!("{} in the nop / credit return location of template x'00'", op.name)));
        }
        if op.is_credit_return() && loc.start != 0 {
            p.issues.push((TlRule::CreditSlot, format!("{} at slot {}", op.name, loc.start)));
        }
        if op.is_nop() {
            continue;
        }
        p.pkts.push((loc.start, extract(&c, loc.start, op)));
    }
    p
}

#[derive(Clone, Debug)]
pub struct TlCfg {
    pub rev: Rev,
    /// templates the receiver of each stream supports (bit i = template x'0i')
    pub mask: [u16; 2],
    /// control flit rate capability of the receiver of each stream (flit times)
    pub rate: [u8; 2],
}

impl TlCfg {
    pub fn new(rev: Rev) -> TlCfg {
        let all = template_ids(rev).iter().fold(0u16, |m, i| m | 1 << i);
        TlCfg { rev, mask: [all; 2], rate: [0; 2] }
    }
}

/// A credit return in flight: arrival time, VC credits, DCP credits.
type Pending = (Ps, [i64; 4], [i64; 4]);

struct Out {
    tag: u16,
    read: bool,
    parts: u8,
    mask: u8,
    simple: bool,
}

pub struct TlChecker {
    pub cfg: TlCfg,
    pub v: Vec<Violation<TlRule>>,
    avail: [[i64; 4]; 2],
    avail_dcp: [[i64; 4]; 2],
    pend: [Vec<Pending>; 2],
    out: Vec<Out>,
    last_ctl: [Option<Ps>; 2],
    pub frames: [u64; 2],
}

impl TlChecker {
    pub fn new(cfg: TlCfg) -> TlChecker {
        TlChecker { cfg, v: vec![], avail: [[0; 4]; 2], avail_dcp: [[0; 4]; 2], pend: [vec![], vec![]], out: vec![], last_ctl: [None; 2], frames: [0; 2] }
    }

    pub fn violations(&self) -> &[Violation<TlRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<TlRule> {
        let mut r: Vec<TlRule> = self.v.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn rep(&mut self, rule: TlRule, t: Ps, msg: String) {
        if off(rule.id()) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    /// Credits available to stream `s` (VC, DCP) now.
    pub fn available(&self, s: usize) -> ([i64; 4], [i64; 4]) {
        (self.avail[s], self.avail_dcp[s])
    }

    pub fn outstanding(&self) -> usize {
        self.out.len()
    }

    fn apply_returns(&mut self, s: usize, t: Ps) {
        let max = lim("credit_max", MAX_CREDITS as i64);
        let mut i = 0;
        while i < self.pend[s].len() {
            if self.pend[s][i].0 <= t {
                let (at, vc, dcp) = self.pend[s].remove(i);
                for k in 0..4 {
                    self.avail[s][k] += vc[k];
                    self.avail_dcp[s][k] += dcp[k];
                    for (a, name) in [(&mut self.avail[s][k], "VC"), (&mut self.avail_dcp[s][k], "DCP")] {
                        if *a > max {
                            *a = max;
                            if !off(TlRule::CreditMax.id()) {
                                self.v.push(Violation { rule: TlRule::CreditMax, t: at - SLOT_PS, msg: format!("{name} {k} credits of stream {s} exceed {max}") });
                            }
                        }
                    }
                }
            } else {
                i += 1;
            }
        }
    }

    /// Apply the credit returns that have arrived by `t` (the pools are otherwise updated when the consuming stream sends a control flit).
    pub fn finish(&mut self, t: Ps) {
        self.apply_returns(0, t);
        self.apply_returns(1, t);
    }

    pub fn frame(&mut self, s: usize, t: Ps, f: &TlFrame) {
        self.frames[s] += 1;
        let rev = self.cfg.rev;
        self.apply_returns(s, t);
        let p = parse(rev, s, f.tmpl, &f.ctl, self.cfg.mask[s]);
        for (r, m) in &p.issues {
            self.rep(*r, t, m.clone());
        }
        let mut data = 0u32;
        let mut null = true;
        for (_slot, pk) in &p.pkts {
            let op = pk.op;
            if op.is_credit_return() {
                self.credit_return(s, t, pk);
                continue;
            }
            null = false;
            // credits of the sending stream
            if op.vc >= 0 {
                let vc = op.vc as usize;
                if self.avail[s][vc] <= 0 {
                    self.rep(TlRule::VcCredit, t, format!("{} sent without a credit of VC {vc}", op.name));
                } else {
                    self.avail[s][vc] -= 1;
                }
            }
            let n = pk.data_flits(rev) as i64;
            data += n as u32;
            if op.dcp >= 0 && n > 0 {
                let d = op.dcp as usize;
                if self.avail_dcp[s][d] < n {
                    self.rep(TlRule::DcpCredit, t, format!("{} with {n} data flits and {} DCP {d} credits", op.name, self.avail_dcp[s][d]));
                    self.avail_dcp[s][d] = 0;
                } else {
                    self.avail_dcp[s][d] -= n;
                }
            }
            if s == HOST {
                self.host_cmd(t, pk);
            } else {
                self.dev_resp(t, pk);
            }
        }
        if !p.issues.iter().any(|(r, _)| matches!(r, TlRule::Opcode | TlRule::Slots | TlRule::Template)) && data as usize != f.data.len() {
            self.rep(TlRule::DataRun, t, format!("data run length {} but the packets bring {data} data flits", f.data.len()));
        }
        // control flit rate
        let rate = self.cfg.rate[s] as u64;
        if !(null && f.tmpl == 0) {
            if let Some(prev) = self.last_ctl[s] {
                if rate > 0 && t < prev + (1 + limu("rate_gap", rate)) * SLOT_PS {
                    self.rep(TlRule::Rate, t, format!("control flit {} ps after the previous one, rate capability {rate}", t - prev));
                }
            }
            self.last_ctl[s] = Some(t);
        }
    }

    fn credit_return(&mut self, s: usize, t: Ps, pk: &Pkt) {
        let rev = self.cfg.rev;
        let c = Credits::decode(pk.bits, s == HOST);
        let consumer = 1 - s;
        let (vcs, dcps) = (vc_set(rev, consumer), dcp_set(rev, consumer));
        let mut vc = [0i64; 4];
        let mut dcp = [0i64; 4];
        for k in 0..4 {
            if vcs.contains(&(k as u8)) {
                vc[k] = c.vc[k] as i64;
            }
            if dcps.contains(&(k as u8)) {
                dcp[k] = c.dcp[k] as i64;
            }
        }
        let undefined = pk.bits >> 8 & !credit_fields(rev, s == HOST) & ((1u128 << 48) - 1);
        if undefined != 0 {
            self.rep(TlRule::CreditPool, t, format!("{} sets fields that {} reserves (bits {:#x})", pk.op.name, rev.name(), undefined << 8));
        }
        self.pend[consumer].push((t + SLOT_PS, vc, dcp));
    }

    fn host_cmd(&mut self, t: Ps, pk: &Pkt) {
        let rev = self.cfg.rev;
        let (read, parts, simple) = match pk.op.name {
            "rd_mem" | "write_mem" => {
                let dl = pk.decode(rev).dl;
                (pk.op.name == "rd_mem", if (1..=3).contains(&dl) { 1u8 << (dl - 1) } else { 1 }, false)
            }
            "pr_rd_mem" | "config_read" => (true, 1, true),
            "pr_wr_mem" | "config_write" => (false, 1, true),
            _ => return,
        };
        let tag = pk.decode(rev).tag;
        if self.out.iter().any(|o| o.tag == tag) {
            self.rep(TlRule::TagReuse, t, format!("CAPPTag {tag:#06x} reused while outstanding"));
        }
        self.out.push(Out { tag, read, parts, mask: 0, simple });
    }

    fn dev_resp(&mut self, t: Ps, pk: &Pkt) {
        let rev = self.cfg.rev;
        let (read, is_resp) = match pk.op.name {
            "mem_rd_response" | "mem_rd_fail" => (true, true),
            "mem_wr_response" | "mem_wr_fail" => (false, true),
            _ => (false, false),
        };
        if !is_resp {
            return;
        }
        let f = pk.decode(rev);
        let Some(i) = self.out.iter().position(|o| o.tag == f.tag && o.read == read) else {
            let why = if self.out.iter().any(|o| o.tag == f.tag) { "the other kind of command" } else { "no outstanding command" };
            self.rep(TlRule::TagMatch, t, format!("{} with CAPPTag {:#06x}: {why}", pk.op.name, f.tag));
            return;
        };
        let (dl, dp) = (f.dl, f.dp);
        let o = &mut self.out[i];
        let mut bad = None;
        if !(1..=3).contains(&dl) {
            bad = Some("dLength 00 is reserved".to_string());
        } else if o.simple {
            if dl != 1 || dp != 0 {
                bad = Some(format!("a partial / configuration command is answered with dLength 01 and dPart 00, got {dl:02b} / {dp:02b}"));
            } else {
                o.mask = 1;
            }
        } else {
            let rp = 1u8 << (dl - 1);
            if dp % rp != 0 || dp + rp > o.parts {
                bad = Some(format!("dLength {dl:02b} with dPart {dp:02b} does not fit a command of {} parts", o.parts));
            } else {
                let bits = ((1u8 << rp) - 1) << dp;
                if o.mask & bits != 0 {
                    bad = Some(format!("dPart {dp:02b} / dLength {dl:02b} covers data already answered"));
                } else {
                    o.mask |= bits;
                }
            }
        }
        let done = o.mask == ((1u16 << o.parts) - 1) as u8;
        if done {
            self.out.remove(i);
        }
        if let Some(m) = bad {
            self.rep(TlRule::Dlength, t, m);
        }
    }
}
