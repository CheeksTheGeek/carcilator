// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tunneled traffic of the E2E runs: generators that put protocol packets (PCIe TLP / DLLP, USB3 transaction / link command / data packets, DP AUX / main link / clock sync
//! packets) into the Protocol Adapter streams of the Routers, and checkers that compare what comes out at the far end with what was sent, bit for bit and in order. A DP OUT AUX
//! stream is answered by the DisplayPort sink model (`dp::sink`), so the AUX tunnel carries a real DPCD conversation.

use crate::Topo;
use periph::Rng;
use std::collections::VecDeque;
use usb3::hdr::{Dph, Lc, Lcw, Pkt, Tp};
use usb4::chk::Proto;
use usb4::cm::{PathHop, Tunnel};
use usb4::net::Dir;
use usb4::router::{Ps, US};
use usb4::tlp::Tlp;
use usb4::{dp, pcie, ptm, usb3 as u3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pcie,
    Usb3,
    Dp,
}

/// One direction of a tunnel as the environment drives it.
#[derive(Clone, Debug)]
pub struct PathEnds {
    pub src: usize,
    pub src_hop: u8,
    pub dst: usize,
    pub dst_hop: u8,
    /// (link, direction, HopID on that link) for every Link the Path crosses.
    pub links: Vec<(usize, Dir, u8)>,
    pub proto: Proto,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub id: u32,
    pub kind: Kind,
    pub dirs: Vec<PathEnds>,
    pub count: u32,
    pub seed: u64,
    /// A defect of the traffic source (`+USB4_TFAULT`), 0: none.
    pub fault: u32,
}

impl Plan {
    pub fn declares(&self) -> Vec<(usize, Dir, u8, Proto)> {
        self.dirs.iter().flat_map(|d| d.links.iter().map(|(l, dir, h)| (*l, *dir, *h, d.proto))).collect()
    }
}

fn stream_of(topo: &Topo, router: usize, adp: u8) -> usize {
    topo.locals.iter().position(|(_, r, a)| *r == router && *a == adp).unwrap_or_else(|| panic!("no local stream for router {router} adapter {adp}"))
}

fn ends_of(path: &[PathHop], proto: Proto, topo: &Topo) -> PathEnds {
    let (f, l) = (path[0], path[path.len() - 1]);
    let mut links = vec![];
    for w in path.windows(2) {
        let (r, n) = (w[0].router, w[1].router);
        if n == r + 1 {
            links.push((r, Dir::Down, w[0].out_hop));
        } else {
            links.push((n, Dir::Up, w[0].out_hop));
        }
    }
    PathEnds { src: stream_of(topo, f.router, f.in_adp), src_hop: f.in_hop, dst: stream_of(topo, l.router, l.out_adp), dst_hop: l.out_hop, links, proto }
}

/// The plan of a tunnel: every Path of it is one direction; the first Path of a PCIe / USB3 tunnel is host to device, the second device to host; a DP tunnel is main link, AUX
/// forward, AUX reverse.
pub fn plan_of(t: &Tunnel, id: u32, kind: Kind, count: u32, seed: u64, fault: u32, topo: &Topo) -> Plan {
    let protos: Vec<Proto> = match kind {
        Kind::Pcie => vec![Proto::Pcie; t.paths.len()],
        Kind::Usb3 => vec![Proto::Usb3; t.paths.len()],
        Kind::Dp => vec![Proto::DpMain, Proto::DpAux, Proto::DpAux],
    };
    Plan { id, kind, dirs: t.paths.iter().zip(protos).map(|(p, pr)| ends_of(p, pr, topo)).collect(), count, seed, fault }
}

/// ITPs a USB3 tunnel carries in a run.
const ITP_N: u32 = 8;

struct Active {
    plan: Plan,
    sent: Vec<u32>,
    got: Vec<u32>,
    next_t: Vec<Ps>,
    expect: Vec<VecDeque<Tlp>>,
    rng: Rng,
    signalled: bool,
    seq: Vec<u16>,
    sink: ::dp::sink::Sink,
    fault_done: bool,
    window: u32,
    /// ITPs of a USB3 tunnel: how many were sent and when the next one is due.
    itp_sent: u32,
    itp_next: Ps,
}

pub struct Traffic {
    active: Vec<Active>,
    seed: u64,
    pub ok: [u32; 3],
    pub bad: u32,
    pub pkts: u32,
    pub burst: bool,
    pub aux_replies: u32,
    /// PTM ResponseD messages sent (11.2.4).
    pub ptm: u32,
    /// Packets in flight per direction at most (sent, not yet received at the far end); `+USB4_INFLIGHT`.
    pub inflight: usize,
    /// The largest number of packets in flight in one direction seen.
    pub max_inflight: usize,
    /// Extra idle time added to the gap between two packets of a direction (0 in the E2E runs; `usb4-int` makes the Link idle long enough for CLx).
    pub extra_gap: Ps,
}

fn new_sink() -> ::dp::sink::Sink {
    let mut s = ::dp::sink::Sink::new(::dp::sink::SinkCfg::default());
    s.init_caps();
    s
}

impl Traffic {
    pub fn new(seed: u64, burst: bool, inflight: usize) -> Traffic {
        Traffic { active: vec![], seed, ok: [0; 3], bad: 0, pkts: 0, burst, aux_replies: 0, ptm: 0, inflight, max_inflight: 0, extra_gap: 0 }
    }

    pub fn start(&mut self, t: Ps, plan: Plan) {
        let n = plan.dirs.len();
        let rng = Rng::new(plan.seed ^ self.seed);
        self.active.push(Active {
            sent: vec![0; n],
            got: vec![0; n],
            next_t: vec![t + 50 * US; n],
            expect: (0..n).map(|_| VecDeque::new()).collect(),
            rng,
            plan,
            signalled: false,
            seq: vec![1; n],
            sink: new_sink(),
            fault_done: false,
            window: 145_000_000,
            itp_sent: 0,
            itp_next: t + 30 * US,
        });
    }

    pub fn bad(&self) -> u32 {
        self.bad
    }

    pub fn counters(&self) -> String {
        format!("pcie_ok={} usb3_ok={} dp_ok={} bad={} tun_pkts={} aux_replies={} ptm={}", self.ok[0], self.ok[1], self.ok[2], self.bad, self.pkts, self.aux_replies, self.ptm)
    }

    /// A packet arrived at stream `stream`; returns packets to send in reply (the DP sink's AUX replies).
    pub fn on_packet(&mut self, _t: Ps, stream: usize, dws: &[u32]) -> Vec<(usize, Vec<u32>)> {
        let mut replies = vec![];
        let Ok((p, _)) = Tlp::from_dws(dws) else {
            self.bad += 1;
            return replies;
        };
        for a in self.active.iter_mut().filter(|a| !a.signalled) {
            for d in 0..a.plan.dirs.len() {
                if a.plan.dirs[d].dst == stream {
                    match a.expect[d].pop_front() {
                        Some(want) if want == p => {
                            a.got[d] += 1;
                            self.ok[a.plan.kind as usize] += 1;
                            if a.plan.kind == Kind::Dp && d == 1 {
                                // the DP OUT AUX Adapter's DPRX answers the AUX request
                                if let Some(aux) = dp::aux_payload(&p)
                                    && let Some(req) = dp::aux_req(&aux)
                                {
                                    let rep = a.sink.aux(&req, false).unwrap_or_else(dp::aux_defer);
                                    let r = a.plan.dirs[2].clone();
                                    let pk = dp::aux_packet(r.src_hop, &rep.to_bytes());
                                    let mut w = pk.clone();
                                    w.hop = r.dst_hop;
                                    a.expect[2].push_back(w);
                                    replies.push((r.src, pk.to_dws()));
                                    self.aux_replies += 1;
                                    self.pkts += 1;
                                }
                            }
                        }
                        _ => self.bad += 1,
                    }
                    return replies;
                }
            }
        }
        self.bad += 1;
        replies
    }

    pub fn tick(&mut self, t: Ps, sends: &mut Vec<(usize, Vec<u32>)>) {
        for a in self.active.iter_mut() {
            for d in 0..a.plan.dirs.len() {
                if a.plan.kind == Kind::Dp && d == 2 {
                    // the reverse AUX direction carries the replies (and one HPD Packet at the start)
                    if a.sent[2] == 0 && t >= a.next_t[2] {
                        let e = a.plan.dirs[2].clone();
                        let p = dp::hpd_packet(e.src_hop, true);
                        let mut w = p.clone();
                        w.hop = e.dst_hop;
                        a.expect[2].push_back(w);
                        sends.push((e.src, p.to_dws()));
                        a.sent[2] = 1;
                        self.pkts += 1;
                    }
                    continue;
                }
                if a.plan.kind == Kind::Usb3 && d == 0 && a.itp_sent < ITP_N && t >= a.itp_next && a.expect[0].len() < self.inflight {
                    // the Downstream USB3 Adapter Layer sends an ITP every 125 us with the Host Router Time as TMU Time Capture (9.1.1.7); faults 14 / 15 spoil the fourth one
                    let e = a.plan.dirs[0].clone();
                    let ns = t / 1000;
                    let cap = match (a.plan.fault, a.itp_sent) {
                        (14, 3) => ns + 5000,
                        (15, 3) => 0,
                        _ => ns,
                    };
                    let p = u3::itp_packet(e.src_hop, false, a.itp_sent & 0x7ff_ffff, 0, Lcw::default(), cap);
                    let (p, w) = remap(p, e.dst_hop);
                    sends.push((e.src, p.to_dws()));
                    a.expect[0].push_back(w);
                    self.pkts += 1;
                    a.itp_sent += 1;
                    a.itp_next = t.max(a.itp_next) + 125 * US;
                }
                // the Protocol Adapter's stream port has back pressure (`rx_rdy`, the OutQ holds a packet until the Router is ready): the packets in flight are bounded by the plusarg
                // and, on a flow controlled Path, by the credits
                if a.sent[d] >= a.plan.count || t < a.next_t[d] || a.expect[d].len() >= self.inflight {
                    continue;
                }
                let e = a.plan.dirs[d].clone();
                let n = a.sent[d];
                let at = match a.plan.fault {
                    12 => 6,
                    13 => 1,
                    16 | 17 => 4,
                    _ => 2,
                };
                let want_dir = match a.plan.fault {
                    9 | 10 => 1,
                    11..=13 | 16 | 17 => 0,
                    _ => d,
                };
                let fault = if a.plan.fault != 0 && !a.fault_done && n == at && d == want_dir { a.plan.fault } else { 0 };
                if fault != 0 {
                    a.fault_done = true;
                }
                let pkts = gen_packets(a.plan.kind, d, &e, &mut a.rng, &mut a.seq[d], &mut a.window, fault);
                for (p, want) in pkts {
                    if a.plan.kind == Kind::Pcie && matches!(ptm::classify(&p.payload), Some(Ok(ptm::Msg::ResponseD { .. }))) {
                        self.ptm += 1;
                    }
                    sends.push((e.src, p.to_dws()));
                    a.expect[d].push_back(want);
                    self.max_inflight = self.max_inflight.max(a.expect[d].len());
                    self.pkts += 1;
                }
                a.sent[d] += 1;
                a.next_t[d] = if self.burst { t } else { t + (2 + a.rng.below(6)) * US + self.extra_gap };
            }
        }
    }

    /// Per plan: id, packets sent / received per direction and packets still expected (a diagnostic of a run that does not finish).
    pub fn status(&self) -> String {
        self.active.iter().map(|a| format!("plan{}[sent={:?} got={:?} expect={:?} done={}]", a.plan.id, a.sent, a.got, a.expect.iter().map(|q| q.len()).collect::<Vec<_>>(), a.signalled)).collect::<Vec<_>>().join(" ")
    }

    pub fn take_done(&mut self) -> Vec<u32> {
        let mut v = vec![];
        for a in self.active.iter_mut() {
            let all = (0..a.plan.dirs.len()).all(|d| a.sent[d] >= (if d == 2 && a.plan.kind == Kind::Dp { 1 } else { a.plan.count }) && a.expect[d].is_empty()) && (a.plan.kind != Kind::Usb3 || a.itp_sent >= ITP_N);
            if all && !a.signalled {
                a.signalled = true;
                v.push(a.plan.id);
            }
        }
        v
    }
}

fn remap(p: Tlp, dst_hop: u8) -> (Tlp, Tlp) {
    let mut w = p.clone();
    w.hop = dst_hop;
    (p, w)
}

/// The packets to send for one unit of traffic (direction `d`) and what the far end must receive for each. `fault` selects a defect of the source (README section 9).
fn gen_packets(kind: Kind, d: usize, e: &PathEnds, rng: &mut Rng, seq: &mut u16, window: &mut u32, fault: u32) -> Vec<(Tlp, Tlp)> {
    let mut out: Vec<(Tlp, Tlp)> = vec![];
    match kind {
        Kind::Pcie if *seq % 8 == 5 => {
            // a PTM exchange (11.2.4): the device asks (PTM Request), the Parameter Generator answers (PTM ResponseD with the TMU_to_PTM Parameters)
            if d == 0 {
                let tmu0 = 5_000_000 + *seq as u64 * 1_000;
                let tmu1 = tmu0 + 8_000_000;
                let f = |t: u64| t + 777 + t / 40_000;
                let mut params = ptm::params(tmu0, f(tmu0), tmu1, f(tmu1)).expect("PTM samples");
                if fault == 16 {
                    params.a = 0;
                }
                let mut p = ptm::response_d(e.src_hop, *seq & 0xfff, 0x5620, 0, &params);
                if fault == 17 {
                    p.payload[25] ^= 1;
                }
                out.push(remap(p, e.dst_hop));
            } else {
                out.push(remap(ptm::request(e.src_hop, *seq & 0xfff, 0x5620, 0), e.dst_hop));
            }
            *seq = seq.wrapping_add(1);
        }
        Kind::Pcie => {
            let pick = rng.below(4);
            let dllps: Vec<[u8; 4]> = (0..(rng.below(2)) as usize + usize::from(pick == 1)).map(|i| [0x00, 0, 0, (*seq as u8).wrapping_add(i as u8)]).collect();
            let ndw = [1usize, 8, 32, 70][(rng.below(4)) as usize];
            let mut dws = vec![pcie4_axis::tlp::make_dw0(2, 0, 0, 0, 0, false, false, ndw as u32 & 0x3ff), 0x0000_00ff | ((*seq as u32) << 16), 0x1000_0000 + (*seq as u32) * 4];
            for i in 0..ndw {
                dws.push(rng.next_u64() as u32 ^ (i as u32).wrapping_mul(0x9e37_79b9));
            }
            let tlp = if pick == 1 { None } else { Some((&dws[..], *seq & 0xfff)) };
            let mut pk = pcie::encapsulate(e.src_hop, &dllps, tlp);
            match fault {
                1 => {
                    // CHK[4] (bit 0 of B1) of the first TLP Pre-Header; a DLLP-only packet gets a DLLP CRC error instead (the generator then takes the TLP path)
                    let at = dllps.len() * 8 + 1;
                    if pick == 1 || at + 1 >= pk[0].payload.len() {
                        pk[0].payload[3] ^= 0x80;
                    } else {
                        pk[0].payload[at] ^= 0x01;
                    }
                }
                2 => {
                    let mut b = vec![];
                    for i in 0..4 {
                        b.extend(pcie::dllp_bytes([0, 0, 0, i]));
                    }
                    pk = vec![Tlp::tunneled(pcie::PDF_TLP_DLLP, e.src_hop, &b)];
                }
                3 => pk = vec![Tlp::tunneled(pcie::PDF_TLP_NEXT, e.src_hop, &[0u8; 16])],
                4 => pk = vec![Tlp::tunneled(pcie::PDF_EDB, e.src_hop, &[0u8; 4])],
                _ => {}
            }
            for p in pk {
                out.push(remap(p, e.dst_hop));
            }
            *seq = seq.wrapping_add(1);
        }
        Kind::Usb3 => {
            let lcw = Lcw { seq: (*seq & 7) as u8, hub: 0, dl: false, df: false };
            let pick = match fault {
                5 => 0,
                6 | 7 => 2,
                _ => rng.below(4),
            };
            let hop = e.src_hop;
            match pick {
                0 => {
                    let mut p = u3::lc_genx(hop, Lc::Lcrd((*seq & 3) as u8).word());
                    if fault == 5 {
                        p.payload[6] ^= 1;
                    }
                    out.push(remap(p, e.dst_hop));
                }
                1 => {
                    let tp = Tp { sub: usb3::hdr::SUB_ACK, addr: 3, ep: 1, nump: 2, seq: (*seq & 31) as u8, ..Default::default() };
                    out.push(remap(u3::tp_packet(hop, &u3::framed_hp_genx(&Pkt::Tp(tp), lcw)), e.dst_hop));
                }
                _ => {
                    let n = [40usize, 300, 700][(rng.below(3)) as usize];
                    let dph = Dph { addr: 3, ep: 1, len: n as u16, seq: (*seq & 31) as u8, ..Default::default() };
                    let mut dp_bytes = u3::framed_hp_genx(&Pkt::Dp(dph), lcw);
                    dp_bytes.extend((0..n).map(|i| (rng.next_u64() as u8) ^ i as u8));
                    let mut segs = u3::segment_dp(hop, &dp_bytes);
                    if fault == 6 {
                        segs.insert(0, Tlp::tunneled(u3::PDF_DP_MIDDLE, hop, &[0u8; 252]));
                    }
                    if fault == 7 {
                        segs.insert(0, Tlp::tunneled(8, hop, &[0u8; 8]));
                    }
                    for s in segs {
                        out.push(remap(s, e.dst_hop));
                    }
                }
            }
            *seq = seq.wrapping_add(1);
        }
        Kind::Dp => {
            if d == 0 {
                // main link: video data packets and DP Clock Sync Packets
                if *seq % 4 == 3 {
                    *window = 145_000_000 + rng.below(200) as u32;
                    let mut wc = *window;
                    if fault == 12 {
                        wc += 4000;
                    }
                    let mut p = dp::clock_sync(e.src_hop, wc, (*seq as u128) << 8);
                    if fault == 11 {
                        p.payload[28] ^= 1;
                    }
                    out.push(remap(p, e.dst_hop));
                } else {
                    let n = 8 + 4 * rng.below(40) as usize;
                    let pdf = if fault == 13 { 0xc } else { dp::ML_PDF_SST_VIDEO };
                    let payload: Vec<u8> = (0..n).map(|i| (rng.next_u64() as u8) ^ i as u8).collect();
                    out.push(remap(Tlp::tunneled(pdf, e.src_hop, &payload), e.dst_hop));
                }
            } else {
                // AUX requests to the DPRX: native reads of the receiver capability field, the sink count, link status
                let addr = [0x0000u32, 0x0200, 0x0100, 0x0002][(rng.below(4)) as usize];
                let req = dp::aux_native_read(addr, 1 + rng.below(16) as usize);
                let mut p = dp::aux_packet(e.src_hop, &req);
                if fault == 9 {
                    p.payload[1] ^= 0x20;
                }
                out.push(remap(p, e.dst_hop));
                if fault == 10 {
                    let mut h = dp::hpd_packet(e.src_hop, true);
                    h.payload[1] ^= 0x03;
                    out.push(remap(h, e.dst_hop));
                }
            }
            *seq = seq.wrapping_add(1);
        }
    }
    out
}
