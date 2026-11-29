// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TileLink crossbar (TL 2.1, 4.2.3, 5.4): N master-side ("inner") links, M slave-side ("outer") links, one agent.
//!
//! * Channels A and C are routed to an outer link by address (`map`), channel E by the sink prefix; channels D and B come back to an inner link
//!   by the source prefix.
//! * Source identifiers: the outer source is `(master << w) | source` (`w` the inner source width), so the sources of different masters never
//!   collide on an outer link (TL 5.4). A response (D) and a probe request (B) carry the outer source back; the crossbar strips the prefix and
//!   delivers to the master it names.
//! * Sink identifiers: the inner sink of a Grant is `(slave << b) | sink` (`b` the outer sink width), so a GrantAck (E) finds its slave again.
//! * A request whose address no window covers is not forwarded: the crossbar answers it itself on the inner link it came from, with a denied response
//!   (AccessAck / HintAck denied, AccessAckData denied and corrupt on every beat; TL 4.5, 5.4), rule N-7. A TL-C Acquire to an unmapped address is still
//!   routed to outer link 0 (the Grant / GrantAck exchange needs a sink the crossbar does not own).
//! * Every channel has a FIFO per input port; every output port serves one message at a time (a burst is never interleaved, TL 4.1) and
//!   arbitrates round-robin among the inputs that address it. Beats are held while not accepted. `ready` depends on registered state only.
//!
//! The inner links are of any conformance level: a TL-UL / TL-UH master simply never uses B, C, E.
//!
//! Registered outputs: [`Xbar::ins`] is what the crossbar drives on the inner links (as a slave), [`Xbar::outs`] on the outer links (as a master).

use std::collections::VecDeque;

use amba::types::Rng;

use crate::types::*;

/// An address window of an outer link.
#[derive(Clone, Debug)]
pub struct AddrRange {
    pub lo: u64,
    pub hi: u64,
    pub out: usize,
}

/// A defect the crossbar can be told to have (from the first message after the fault is armed): each one breaks one routing / remapping rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XbarFault {
    /// Requests of every master go to the next slave: rule N-1.
    Misroute,
    /// The master number is not put into the outer source: rule N-2.
    SourceNoPrefix,
    /// A forwarded request has its address changed (within its size alignment): rule N-3.
    AddrAltered,
    /// Responses go to the next master: rule N-4.
    RespWrongMaster,
    /// The slave number is not put into the inner sink of a Grant: rule N-5.
    SinkNoPrefix,
    /// Probes (and forwarded requests) on B go to the next master: rule N-6.
    ProbeWrongMaster,
    /// A request to an unmapped address is forwarded to outer link 0 instead of answered with a denied response: rule N-7.
    DecodeRouted,
    /// The decode-error response is not marked denied: rule N-7.
    DecodeNotDenied,
}

#[derive(Clone, Debug)]
pub struct XbarCfg {
    /// the inner link (source width `w`, sink width of the inner Grant)
    pub inner: TlCfg,
    pub n_in: usize,
    pub n_out: usize,
    pub map: Vec<AddrRange>,
    pub seed: u64,
    pub valid_pct: u32,
    pub ready_pct: u32,
    /// beats a per-input FIFO holds before `ready` drops
    pub depth: usize,
    pub fault: Option<XbarFault>,
    /// answer a request to an unmapped address with a denied response (else it goes to outer link 0, the behaviour of the first versions)
    pub decode_error: bool,
}

fn clog2(n: usize) -> u32 {
    if n <= 1 { 0 } else { usize::BITS - (n - 1).leading_zeros() }
}

impl XbarCfg {
    pub fn new(inner: TlCfg, n_in: usize, n_out: usize, map: Vec<AddrRange>) -> Self {
        XbarCfg { inner, n_in, n_out, map, seed: 7, valid_pct: 85, ready_pct: 85, depth: 10, fault: None, decode_error: true }
    }
    pub fn src_prefix_bits(&self) -> u32 {
        clog2(self.n_in)
    }
    pub fn sink_prefix_bits(&self) -> u32 {
        clog2(self.n_out)
    }
    /// The outer link: the sources carry the master number, the sinks lose the slave number.
    pub fn outer(&self) -> TlCfg {
        let mut c = self.inner.clone();
        c.source_bits = self.inner.source_bits + self.src_prefix_bits();
        c.sink_bits = self.inner.sink_bits.saturating_sub(self.sink_prefix_bits());
        c.agent_shift = if self.inner.agent_shift >= 32 { self.inner.source_bits } else { self.inner.agent_shift };
        c
    }
    pub fn remap_source(&self, master: usize, source: u32) -> u32 {
        ((master as u32) << self.inner.source_bits) | source
    }
    /// (master, source) of an outer source.
    pub fn unmap_source(&self, outer: u32) -> (usize, u32) {
        ((outer >> self.inner.source_bits) as usize, outer & ((1u32 << self.inner.source_bits) - 1))
    }
    pub fn remap_sink(&self, slave: usize, sink: u32) -> u32 {
        ((slave as u32) << self.outer().sink_bits) | sink
    }
    /// (slave, outer sink) of an inner sink.
    pub fn unmap_sink(&self, inner: u32) -> (usize, u32) {
        let b = self.outer().sink_bits;
        ((inner >> b) as usize, inner & ((1u32 << b) - 1))
    }
    pub fn route(&self, addr: u64) -> Option<usize> {
        self.map.iter().find(|r| addr >= r.lo && addr < r.hi).map(|r| r.out)
    }
}

#[derive(Clone, Debug)]
struct Qe {
    beat: Beat,
    dest: usize,
    first: bool,
    last: bool,
}

/// One output channel of one port: the registered beat, and the message in progress.
#[derive(Default)]
struct OutCh {
    reg: Out,
    /// queue the registered beat came from, and whether it is the last of its message
    cur: Option<(usize, bool)>,
    lock: Option<usize>,
    rr: usize,
}

#[derive(Clone, Debug, Default)]
pub struct XbarStats {
    pub routed: [u64; 5],
    /// requests whose address no window covers and that were sent to outer link 0 (a TL-C Acquire, or every request without `decode_error`)
    pub unmapped: u64,
    /// requests answered by the crossbar with a decode-error response
    pub decode_errors: u64,
}

pub struct Xbar {
    pub ins: Vec<SOut>,
    pub outs: Vec<MOut>,
    pub cfg: XbarCfg,
    pub stats: XbarStats,
    rng: Rng,
    // per inner port
    qa: Vec<VecDeque<Qe>>,
    qc: Vec<VecDeque<Qe>>,
    qe: Vec<VecDeque<Qe>>,
    rx_a: Vec<Option<(usize, u32)>>,
    rx_c: Vec<Option<(usize, u32)>>,
    /// beats left of the unmapped request being accepted on each inner link
    rx_dec: Vec<Option<u32>>,
    // per outer port
    qd: Vec<VecDeque<Qe>>,
    qb: Vec<VecDeque<Qe>>,
    rx_d: Vec<Option<(usize, u32)>>,
    rx_b: Vec<Option<(usize, u32)>>,
    o_a: Vec<OutCh>,
    o_c: Vec<OutCh>,
    o_e: Vec<OutCh>,
    o_d: Vec<OutCh>,
    o_b: Vec<OutCh>,
    armed: bool,
    pub fault_done: bool,
}

/// The response of a crossbar to a request nobody serves: AccessAckData (every beat corrupt) for Get and the atomics, HintAck for Intent, AccessAck for
/// Put, all denied (TL 4.5, 6.2.5).
fn decode_response(c: &TlCfg, a: &Beat, denied: bool) -> Vec<Beat> {
    let (opcode, n) = match a.opcode {
        A_GET | A_ARITH | A_LOGIC => (D_ACCESS_ACK_DATA, c.beats(a.size, true)),
        A_INTENT => (D_HINT_ACK, 1),
        _ => (D_ACCESS_ACK, 1),
    };
    (0..n).map(|_| Beat { opcode, size: a.size, source: a.source, denied, corrupt: denied && opcode == D_ACCESS_ACK_DATA, data: vec![0; c.data_bytes], ..Default::default() }).collect()
}

fn dq(n: usize) -> Vec<VecDeque<Qe>> {
    (0..n).map(|_| VecDeque::new()).collect()
}

fn och(n: usize) -> Vec<OutCh> {
    (0..n).map(|_| OutCh::default()).collect()
}

impl Xbar {
    pub fn new(cfg: XbarCfg) -> Self {
        let (ni, no) = (cfg.n_in, cfg.n_out);
        Xbar {
            ins: vec![SOut::default(); ni],
            outs: vec![MOut::default(); no],
            stats: XbarStats::default(),
            rng: Rng::new(cfg.seed),
            qa: dq(ni),
            qc: dq(ni),
            qe: dq(ni),
            rx_a: vec![None; ni],
            rx_c: vec![None; ni],
            rx_dec: vec![None; ni],
            // the extra queue (index `no`) holds the decode-error responses of the crossbar itself
            qd: dq(no + 1),
            qb: dq(no),
            rx_d: vec![None; no],
            rx_b: vec![None; no],
            o_a: och(no),
            o_c: och(no),
            o_e: och(no),
            o_d: och(ni),
            o_b: och(ni),
            armed: false,
            fault_done: false,
            cfg,
        }
    }

    pub fn arm_fault(&mut self) {
        self.armed = true;
    }

    pub fn idle(&self) -> bool {
        let e = |q: &[VecDeque<Qe>]| q.iter().all(VecDeque::is_empty);
        e(&self.qa) && e(&self.qc) && e(&self.qe) && e(&self.qd) && e(&self.qb) && self.o_a.iter().chain(&self.o_c).chain(&self.o_e).chain(&self.o_d).chain(&self.o_b).all(|o| !o.reg.valid)
    }

    /// Store an accepted beat; `route` computes the destination of a first beat.
    fn accept(q: &mut VecDeque<Qe>, rx: &mut Option<(usize, u32)>, c: &TlCfg, b: &Beat, chan: Chan, route: impl FnOnce(&Beat) -> usize) {
        let (dest, left) = match *rx {
            Some((d, l)) => (d, l),
            None => (route(b), c.beats(b.size, has_data(chan, b.opcode))),
        };
        let first = rx.is_none();
        let left = left - 1;
        q.push_back(Qe { beat: b.clone(), dest, first, last: left == 0 });
        *rx = if left == 0 { None } else { Some((dest, left)) };
    }

    /// One output channel: consume the beat accepted at this edge, then pick the next registered beat among the queues that address `port`.
    fn drive(o: &mut OutCh, accepted: bool, queues: &mut [VecDeque<Qe>], port: usize, rng: &mut Rng, valid_pct: u32, map: &mut dyn FnMut(usize, &Beat) -> Beat) {
        if accepted {
            let (qi, last) = o.cur.take().expect("accepted beat");
            queues[qi].pop_front();
            if last {
                o.lock = None;
            }
            o.reg = Out::default();
        } else if o.reg.valid {
            return;
        }
        let n = queues.len();
        let pick = match o.lock {
            Some(i) => queues[i].front().map(|_| i),
            None => (0..n).map(|k| (o.rr + k) % n).find(|&i| queues[i].front().is_some_and(|e| e.first && e.dest == port)),
        };
        let Some(i) = pick else { return };
        let e = queues[i].front().expect("head").clone();
        if e.first && !rng.pct(valid_pct) {
            return;
        }
        o.reg = Out { valid: true, beat: map(i, &e.beat) };
        o.cur = Some((i, e.last));
        if e.first {
            o.rr = (i + 1) % n;
            if !e.last {
                o.lock = Some(i);
            }
        }
    }

    pub fn clock(&mut self, rst: bool, ms: &[MOut], ss: &[SOut]) {
        let (ni, no) = (self.cfg.n_in, self.cfg.n_out);
        if rst {
            let armed = self.armed;
            *self = Xbar::new(self.cfg.clone());
            self.armed = armed;
            return;
        }
        let c = self.cfg.inner.clone();
        let outer = self.cfg.outer();
        let (w, sink_b) = (c.source_bits, outer.sink_bits);
        let fault = if self.armed { self.cfg.fault } else { None };
        let mut hit = false;
        // beats accepted at this edge
        for i in 0..ni {
            let (m, o) = (&ms[i], &self.ins[i]);
            if m.a.valid && o.a_ready {
                let cfg = self.cfg.clone();
                let b = &m.a.beat;
                let acquire = matches!(b.opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM);
                let dec_on = cfg.decode_error && fault != Some(XbarFault::DecodeRouted);
                if self.rx_dec[i].is_some() || (dec_on && !acquire && cfg.route(b.address).is_none()) {
                    // an unmapped request: consumed here, answered by the crossbar itself once its last beat is in
                    let first = self.rx_dec[i].is_none();
                    let left = self.rx_dec[i].unwrap_or_else(|| c.beats(b.size, has_data(Chan::A, b.opcode))) - 1;
                    self.rx_dec[i] = if left == 0 { None } else { Some(left) };
                    if first {
                        self.stats.decode_errors += 1;
                    }
                    if left == 0 {
                        let denied = fault != Some(XbarFault::DecodeNotDenied);
                        hit |= !denied;
                        let resp = decode_response(&c, b, denied);
                        let n = resp.len();
                        for (k, r) in resp.into_iter().enumerate() {
                            self.qd[no].push_back(Qe { beat: r, dest: i, first: k == 0, last: k + 1 == n });
                        }
                    }
                } else {
                    let mut unm = 0;
                    Self::accept(&mut self.qa[i], &mut self.rx_a[i], &c, b, Chan::A, |b| {
                        let d = cfg.route(b.address).unwrap_or_else(|| {
                            unm += 1;
                            if fault == Some(XbarFault::DecodeRouted) {
                                hit = true;
                            }
                            0
                        });
                        if fault == Some(XbarFault::Misroute) {
                            hit = true;
                            (d + 1) % cfg.n_out
                        } else {
                            d
                        }
                    });
                    self.stats.unmapped += unm;
                }
                self.stats.routed[0] += 1;
            }
            if m.c.valid && o.c_ready {
                let cfg = &self.cfg;
                Self::accept(&mut self.qc[i], &mut self.rx_c[i], &c, &m.c.beat, Chan::C, |b| cfg.route(b.address).unwrap_or(0));
                self.stats.routed[2] += 1;
            }
            if m.e.valid && o.e_ready {
                let n_out = self.cfg.n_out;
                let mut none = None;
                Self::accept(&mut self.qe[i], &mut none, &c, &m.e.beat, Chan::E, |b| (b.sink >> sink_b) as usize % n_out);
                self.stats.routed[4] += 1;
            }
        }
        let n_in = self.cfg.n_in;
        for j in 0..no {
            let (s, o) = (&ss[j], &self.outs[j]);
            if s.d.valid && o.d_ready {
                Self::accept(&mut self.qd[j], &mut self.rx_d[j], &c, &s.d.beat, Chan::D, |b| {
                    let d = ((b.source >> w) as usize) % n_in;
                    if fault == Some(XbarFault::RespWrongMaster) {
                        hit = true;
                        (d + 1) % n_in
                    } else {
                        d
                    }
                });
                self.stats.routed[3] += 1;
            }
            if s.b.valid && o.b_ready {
                Self::accept(&mut self.qb[j], &mut self.rx_b[j], &c, &s.b.beat, Chan::B, |b| {
                    let d = ((b.source >> w) as usize) % n_in;
                    if fault == Some(XbarFault::ProbeWrongMaster) {
                        hit = true;
                        (d + 1) % n_in
                    } else {
                        d
                    }
                });
                self.stats.routed[1] += 1;
            }
        }
        // outputs
        let vp = self.cfg.valid_pct;
        let cfg = self.cfg.clone();
        for j in 0..no {
            let acc_a = self.outs[j].a.valid && ss[j].a_ready;
            let mut mapa = |i: usize, b: &Beat| -> Beat {
                let mut b = b.clone();
                if fault != Some(XbarFault::SourceNoPrefix) {
                    b.source = cfg.remap_source(i, b.source);
                } else {
                    hit = true;
                }
                if fault == Some(XbarFault::AddrAltered) && !matches!(b.opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM) {
                    b.address ^= 1 << b.size;
                    hit = true;
                }
                b
            };
            Self::drive(&mut self.o_a[j], acc_a, &mut self.qa, j, &mut self.rng, vp, &mut mapa);
            self.outs[j].a = self.o_a[j].reg.clone();
            let acc_c = self.outs[j].c.valid && ss[j].c_ready;
            let mut mapc = |i: usize, b: &Beat| -> Beat { Beat { source: cfg.remap_source(i, b.source), ..b.clone() } };
            Self::drive(&mut self.o_c[j], acc_c, &mut self.qc, j, &mut self.rng, vp, &mut mapc);
            self.outs[j].c = self.o_c[j].reg.clone();
            let acc_e = self.outs[j].e.valid && ss[j].e_ready;
            let mut mape = |_i: usize, b: &Beat| -> Beat { Beat { sink: b.sink & ((1u32 << sink_b) - 1), ..b.clone() } };
            Self::drive(&mut self.o_e[j], acc_e, &mut self.qe, j, &mut self.rng, vp, &mut mape);
            self.outs[j].e = self.o_e[j].reg.clone();
        }
        for i in 0..ni {
            let acc_d = self.ins[i].d.valid && ms[i].d_ready;
            let mut mapd = |j: usize, b: &Beat| -> Beat {
                let mut b = b.clone();
                b.source &= (1u32 << w) - 1;
                if fault != Some(XbarFault::SinkNoPrefix) {
                    b.sink = cfg.remap_sink(j, b.sink);
                } else {
                    hit = true;
                }
                b
            };
            Self::drive(&mut self.o_d[i], acc_d, &mut self.qd, i, &mut self.rng, vp, &mut mapd);
            self.ins[i].d = self.o_d[i].reg.clone();
            let acc_b = self.ins[i].b.valid && ms[i].b_ready;
            let mut mapb = |_j: usize, b: &Beat| -> Beat { Beat { source: b.source & ((1u32 << w) - 1), ..b.clone() } };
            Self::drive(&mut self.o_b[i], acc_b, &mut self.qb, i, &mut self.rng, vp, &mut mapb);
            self.ins[i].b = self.o_b[i].reg.clone();
        }
        if hit {
            self.fault_done = true;
        }
        // readies (registered): room in the FIFO
        let (d, rp) = (self.cfg.depth, self.cfg.ready_pct);
        for i in 0..ni {
            self.ins[i].a_ready = self.qa[i].len() < d && self.rng.pct(rp);
            self.ins[i].c_ready = self.qc[i].len() < d && self.rng.pct(rp);
            self.ins[i].e_ready = self.qe[i].len() < d && self.rng.pct(rp);
        }
        for j in 0..no {
            self.outs[j].d_ready = self.qd[j].len() < d && self.rng.pct(rp);
            self.outs[j].b_ready = self.qb[j].len() < d && self.rng.pct(rp);
        }
    }
}
