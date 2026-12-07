// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The crossbar monitor: the rules a forwarding agent (a crossbar) must obey between its links, observed on every link of one crossbar.
//! It is independent of [`crate::xbar::Xbar`]: it shares only the configuration (address map and the identifier layout of
//! [`crate::xbar::XbarCfg`]) and judges what is accepted on the inner links against what is accepted on the outer links.
//!
//! The per-link rules are the link checker's ([`crate::check`]); these N rules are about the pairing of two links (`docs/ref/tilelink/net-rules.md`):
//! a request accepted on inner link `i` with source `s` must appear on the outer link the address map names, unchanged, with the source
//! `(i << w) | s`; a response or probe appearing on an inner link must be one that an outer link delivered with the matching outer source; a
//! Grant's sink and the GrantAck's sink follow the slave prefix.

use std::fmt;

use crate::types::*;
use crate::xbar::XbarCfg;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetRule {
    AddressRoute,
    SourceRemap,
    ForwardAltered,
    ResponseRoute,
    SinkRemap,
    ProbeRoute,
    DecodeError,
}

const TABLE: &[(NetRule, &str, &str)] = &[
    (NetRule::AddressRoute, "N-1", "TL 2.3, 5.4 Table 5.4 (A and C are routed by address)"),
    (NetRule::SourceRemap, "N-2", "TL 5.4 (a crossbar combines the source identifiers of its masters into one namespace)"),
    (NetRule::ForwardAltered, "N-3", "TL 4.2.1 (forwarded message), 5.4 (the signals that identify an operation are carried across)"),
    (NetRule::ResponseRoute, "N-4", "TL 5.4 Table 5.4 (D is routed by d source)"),
    (NetRule::SinkRemap, "N-5", "TL 5.4 Table 5.4 (d sink is provided for use as e sink), 5.4 (sink identifiers)"),
    (NetRule::ProbeRoute, "N-6", "TL 5.4 Table 5.4 (B is routed by b source), 8.3.3"),
    (NetRule::DecodeError, "N-7", "TL 4.5, 6.2.5 (a request nobody serves is answered denied), 5.4"),
];

impl NetRule {
    pub fn all() -> impl Iterator<Item = NetRule> {
        TABLE.iter().map(|t| t.0)
    }
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

#[derive(Clone, Debug)]
pub struct NetViolation {
    pub cycle: u64,
    pub rule: NetRule,
    pub msg: String,
}

impl fmt::Display for NetViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TL {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    opcode: u8,
    param: u8,
    size: u8,
    address: u64,
}

impl Key {
    fn of(b: &Beat) -> Key {
        Key { opcode: b.opcode, param: b.param, size: b.size, address: b.address }
    }
}

#[derive(Clone, Debug)]
struct Req {
    master: usize,
    source: u32,
    key: Key,
}

#[derive(Clone, Debug)]
struct Resp {
    slave: usize,
    source: u32,
    sink: u32,
    opcode: u8,
    param: u8,
    size: u8,
    denied: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NetStats {
    /// first beats matched: forwarded A, C, E; returned D, B
    pub matched: [u64; 5],
    /// decode-error responses matched to an unmapped request
    pub decode: u64,
}

pub struct NetMon {
    cfg: XbarCfg,
    pub violations: Vec<NetViolation>,
    pub stats: NetStats,
    cycle: u64,
    in_a: Vec<Option<u32>>,
    in_c: Vec<Option<u32>>,
    out_d: Vec<Option<u32>>,
    out_b: Vec<Option<u32>>,
    in_d: Vec<Option<u32>>,
    in_b: Vec<Option<u32>>,
    out_a: Vec<Option<u32>>,
    out_c: Vec<Option<u32>>,
    pend_a: Vec<Req>,
    pend_c: Vec<Req>,
    /// requests accepted on an inner link whose address no window covers: (master, source, opcode, size)
    pend_dec: Vec<(usize, u32, u8, u8)>,
    /// GrantAcks accepted on an inner link: (master, inner sink)
    pend_e: Vec<(usize, u32)>,
    resp: Vec<Resp>,
    probes: Vec<(usize, u32, Key)>,
}

/// Is this the first beat of a message? Tracks the beats left of the message in progress.
fn first_beat(cfg: &TlCfg, st: &mut Option<u32>, ch: &Ch, chan: Chan) -> Option<Beat> {
    if !ch.fire() {
        return None;
    }
    match st {
        None => {
            let n = cfg.beats(ch.beat.size, has_data(chan, ch.beat.opcode));
            if n > 1 {
                *st = Some(n - 1);
            }
            Some(ch.beat.clone())
        }
        Some(l) => {
            *st = if *l <= 1 { None } else { Some(*l - 1) };
            None
        }
    }
}

impl NetMon {
    pub fn new(cfg: XbarCfg) -> Self {
        let (ni, no) = (cfg.n_in, cfg.n_out);
        NetMon {
            violations: Vec::new(),
            stats: NetStats::default(),
            cycle: 0,
            in_a: vec![None; ni],
            in_c: vec![None; ni],
            out_d: vec![None; no],
            out_b: vec![None; no],
            in_d: vec![None; ni],
            in_b: vec![None; ni],
            out_a: vec![None; no],
            out_c: vec![None; no],
            pend_a: Vec::new(),
            pend_c: Vec::new(),
            pend_dec: Vec::new(),
            pend_e: Vec::new(),
            resp: Vec::new(),
            probes: Vec::new(),
            cfg,
        }
    }

    pub fn cfg(&self) -> &XbarCfg {
        &self.cfg
    }

    pub fn fired(&self, r: NetRule) -> bool {
        self.violations.iter().any(|v| v.rule == r)
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    fn v(&mut self, rule: NetRule, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(NetViolation { cycle: self.cycle, rule, msg });
    }

    /// One clock edge: `ins[i]` is inner link `i`, `outs[j]` outer link `j`.
    pub fn sample(&mut self, rst: bool, ins: &[Link], outs: &[Link]) {
        if amba::trace::on() {
            amba::trace::note(&(rst, ins.iter().map(Link::digest).collect::<Vec<_>>(), outs.iter().map(Link::digest).collect::<Vec<_>>()));
        }
        self.cycle += 1;
        let c = self.cfg.inner.clone();
        if rst {
            let cfg = self.cfg.clone();
            let (cyc, v) = (self.cycle, std::mem::take(&mut self.violations));
            *self = NetMon::new(cfg);
            self.cycle = cyc;
            self.violations = v;
            return;
        }
        // what was accepted on the inner links (requests) and outer links (responses) at this edge is recorded first, so that the opposite side
        // may match it at the same edge
        for (i, l) in ins.iter().enumerate() {
            if let Some(b) = first_beat(&c, &mut self.in_a[i], &l.a, Chan::A) {
                if self.cfg.route(b.address).is_none() && !matches!(b.opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM) {
                    self.pend_dec.push((i, b.source, b.opcode, b.size));
                } else {
                    self.pend_a.push(Req { master: i, source: b.source, key: Key::of(&b) });
                }
            }
            if let Some(b) = first_beat(&c, &mut self.in_c[i], &l.c, Chan::C) {
                self.pend_c.push(Req { master: i, source: b.source, key: Key::of(&b) });
            }
            if l.e.fire() {
                self.pend_e.push((i, l.e.beat.sink));
            }
        }
        for (j, l) in outs.iter().enumerate() {
            if let Some(b) = first_beat(&c, &mut self.out_d[j], &l.d, Chan::D) {
                self.resp.push(Resp { slave: j, source: b.source, sink: b.sink, opcode: b.opcode, param: b.param, size: b.size, denied: b.denied });
            }
            if let Some(b) = first_beat(&c, &mut self.out_b[j], &l.b, Chan::B) {
                self.probes.push((j, b.source, Key::of(&b)));
            }
        }
        for (j, l) in outs.iter().enumerate() {
            if let Some(b) = first_beat(&c, &mut self.out_a[j], &l.a, Chan::A) {
                self.forward(Chan::A, j, &b);
            }
            if let Some(b) = first_beat(&c, &mut self.out_c[j], &l.c, Chan::C) {
                self.forward(Chan::C, j, &b);
            }
            if l.e.fire() {
                self.grant_ack(j, l.e.beat.sink);
            }
        }
        for (i, l) in ins.iter().enumerate() {
            if let Some(b) = first_beat(&c, &mut self.in_d[i], &l.d, Chan::D) {
                self.response(i, &b);
            }
            if let Some(b) = first_beat(&c, &mut self.in_b[i], &l.b, Chan::B) {
                self.probe(i, &b);
            }
        }
    }

    /// A request first beat accepted on outer link `j`.
    fn forward(&mut self, chan: Chan, j: usize, b: &Beat) {
        if self.cfg.route(b.address).is_none() && !matches!(b.opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM) {
            self.v(NetRule::DecodeError, format!("{chan:?} request opcode {} at the unmapped address {:#x} was forwarded to outer link {j} instead of answered denied", b.opcode, b.address));
            return;
        }
        let key = Key::of(b);
        let list = if chan == Chan::A { &self.pend_a } else { &self.pend_c };
        let cands: Vec<usize> = (0..list.len()).filter(|&p| list[p].key == key).collect();
        let exact = cands.iter().copied().find(|&p| self.cfg.remap_source(list[p].master, list[p].source) == b.source);
        let (pos, ok) = match (exact, cands.first()) {
            (Some(p), _) => (Some(p), true),
            (None, Some(&p)) => (Some(p), false),
            (None, None) => (None, false),
        };
        match pos {
            None => self.v(NetRule::ForwardAltered, format!("{chan:?} request opcode {} param {} size {} address {:#x} source {} on outer link {j} matches no request accepted on an inner link", b.opcode, b.param, b.size, b.address, b.source)),
            Some(p) => {
                let r = if chan == Chan::A { self.pend_a.remove(p) } else { self.pend_c.remove(p) };
                if !ok {
                    let want = self.cfg.remap_source(r.master, r.source);
                    self.v(NetRule::SourceRemap, format!("{chan:?} request of master {} source {} left on outer link {j} with source {}, expected {want} ({} << {} | {})", r.master, r.source, b.source, r.master, self.cfg.inner.source_bits, r.source));
                } else {
                    self.stats.matched[chan.idx()] += 1;
                    if let Some(want) = self.cfg.route(b.address)
                        && want != j
                    {
                        self.v(NetRule::AddressRoute, format!("{chan:?} request at {:#x} went to outer link {j}, the address map says {want}", b.address));
                    }
                }
            }
        }
    }

    /// A GrantAck accepted on outer link `j` with the outer sink `sink`.
    fn grant_ack(&mut self, j: usize, sink: u32) {
        let pos = self.pend_e.iter().position(|&(_, s)| self.cfg.unmap_sink(s) == (j, sink));
        match pos {
            Some(p) => {
                self.pend_e.remove(p);
                self.stats.matched[4] += 1;
            }
            None => self.v(NetRule::SinkRemap, format!("GrantAck with sink {sink} on outer link {j}: no GrantAck with an inner sink that maps to it was accepted on an inner link")),
        }
    }

    /// A response first beat accepted on inner link `i`.
    fn response(&mut self, i: usize, b: &Beat) {
        if let Some(p) = self.pend_dec.iter().position(|d| d.0 == i && d.1 == b.source) {
            let (_, _, op, size) = self.pend_dec.remove(p);
            let want = match op {
                A_GET | A_ARITH | A_LOGIC => D_ACCESS_ACK_DATA,
                A_INTENT => D_HINT_ACK,
                _ => D_ACCESS_ACK,
            };
            if b.opcode != want || b.size != size || !b.denied {
                self.v(NetRule::DecodeError, format!("response to the unmapped request (opcode {op}, size {size}, source {}) of master {i}: opcode {} size {} denied {}, expected opcode {want} denied", b.source, b.opcode, b.size, b.denied));
            } else {
                self.stats.decode += 1;
            }
            return;
        }
        let want_src = self.cfg.remap_source(i, b.source);
        let pos = self.resp.iter().position(|r| r.source == want_src && r.opcode == b.opcode && r.size == b.size && r.param == b.param && r.denied == b.denied);
        match pos {
            None => self.v(NetRule::ResponseRoute, format!("response opcode {} size {} source {} delivered to master {i}: no response with outer source {want_src} came from an outer link", b.opcode, b.size, b.source)),
            Some(p) => {
                let r = self.resp.remove(p);
                self.stats.matched[3] += 1;
                if matches!(b.opcode, D_GRANT | D_GRANT_DATA) {
                    let want = self.cfg.remap_sink(r.slave, r.sink);
                    if b.sink != want {
                        self.v(NetRule::SinkRemap, format!("Grant of slave {} with sink {} delivered with sink {}, expected {want}", r.slave, r.sink, b.sink));
                    }
                }
            }
        }
    }

    /// A B request first beat accepted on inner link `i`.
    fn probe(&mut self, i: usize, b: &Beat) {
        let want_src = self.cfg.remap_source(i, b.source);
        let key = Key::of(b);
        let pos = self.probes.iter().position(|(_, s, k)| *s == want_src && *k == key);
        match pos {
            None => self.v(NetRule::ProbeRoute, format!("B request opcode {} address {:#x} source {} delivered to master {i}: no B request with outer source {want_src} came from an outer link", b.opcode, b.address, b.source)),
            Some(p) => {
                self.probes.remove(p);
                self.stats.matched[1] += 1;
            }
        }
    }
}
