// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tunneled traffic of the E2E runs: generators that put protocol packets (PCIe TLP / DLLP, USB3 transaction and data packets, DP AUX / main link packets, host interface
//! frames) into the Protocol Adapter streams of the Routers, and checkers that compare what comes out at the far end with what was sent, bit for bit and in order.

use crate::LOCALS;
use periph::Rng;
use std::collections::VecDeque;
use usb4::chk::Proto;
use usb4::cm::{PathHop, Tunnel};
use usb4::net::Dir;
use usb4::pcie;
use usb4::router::{Ps, US};
use usb4::tlp::Tlp;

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
}

impl Plan {
    pub fn declares(&self) -> Vec<(usize, Dir, u8, Proto)> {
        self.dirs.iter().flat_map(|d| d.links.iter().map(|(l, dir, h)| (*l, *dir, *h, d.proto))).collect()
    }
}

fn stream_of(router: usize, adp: u8) -> usize {
    LOCALS.iter().position(|(_, r, a)| *r == router && *a == adp).unwrap_or_else(|| panic!("no local stream for router {router} adapter {adp}"))
}

fn ends_of(path: &[PathHop], proto: Proto) -> PathEnds {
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
    PathEnds { src: stream_of(f.router, f.in_adp), src_hop: f.in_hop, dst: stream_of(l.router, l.out_adp), dst_hop: l.out_hop, links, proto }
}

/// The plan of a tunnel: every Path of it is one direction; the first Path of a PCIe / USB3 tunnel is host to device, the second device to host.
pub fn plan_of(t: &Tunnel, id: u32, kind: Kind, count: u32, seed: u64) -> Plan {
    let protos: Vec<Proto> = match kind {
        Kind::Pcie => vec![Proto::Pcie; t.paths.len()],
        Kind::Usb3 => vec![Proto::Usb3; t.paths.len()],
        Kind::Dp => vec![Proto::DpMain, Proto::DpAux, Proto::DpAux],
    };
    Plan { id, kind, dirs: t.paths.iter().zip(protos).map(|(p, pr)| ends_of(p, pr)).collect(), count, seed }
}

struct Active {
    plan: Plan,
    sent: Vec<u32>,
    got: Vec<u32>,
    next_t: Vec<Ps>,
    expect: Vec<VecDeque<Tlp>>,
    rng: Rng,
    signalled: bool,
    seq: Vec<u16>,
}

pub struct Traffic {
    active: Vec<Active>,
    seed: u64,
    pub ok: [u32; 3],
    pub bad: u32,
    pub pkts: u32,
    pub burst: bool,
}

impl Traffic {
    pub fn new(seed: u64, burst: bool) -> Traffic {
        Traffic { active: vec![], seed, ok: [0; 3], bad: 0, pkts: 0, burst }
    }

    pub fn start(&mut self, t: Ps, plan: Plan) {
        let n = plan.dirs.len();
        let rng = Rng::new(plan.seed ^ self.seed);
        self.active.push(Active { sent: vec![0; n], got: vec![0; n], next_t: vec![t + 50 * US; n], expect: (0..n).map(|_| VecDeque::new()).collect(), rng, plan, signalled: false, seq: vec![1; n] });
    }

    pub fn bad(&self) -> u32 {
        self.bad
    }

    pub fn counters(&self) -> String {
        format!("pcie_ok={} usb3_ok={} dp_ok={} bad={} tun_pkts={}", self.ok[0], self.ok[1], self.ok[2], self.bad, self.pkts)
    }

    pub fn on_packet(&mut self, _t: Ps, stream: usize, dws: &[u32]) {
        let Ok((p, _)) = Tlp::from_dws(dws) else {
            self.bad += 1;
            return;
        };
        for a in self.active.iter_mut() {
            for d in 0..a.plan.dirs.len() {
                if a.plan.dirs[d].dst == stream {
                    match a.expect[d].pop_front() {
                        Some(want) if want == p => {
                            a.got[d] += 1;
                            self.ok[a.plan.kind as usize] += 1;
                        }
                        _ => self.bad += 1,
                    }
                    return;
                }
            }
        }
        self.bad += 1;
    }

    pub fn tick(&mut self, t: Ps, sends: &mut Vec<(usize, Vec<u32>)>) {
        for a in self.active.iter_mut() {
            for d in 0..a.plan.dirs.len() {
                if a.plan.kind == Kind::Dp && d != 0 && d != 1 {
                    continue;
                }
                if a.sent[d] >= a.plan.count || t < a.next_t[d] {
                    continue;
                }
                let e = &a.plan.dirs[d];
                let pkts = gen_packets(a.plan.kind, e, &mut a.rng, &mut a.seq[d]);
                for (p, want) in pkts {
                    sends.push((e.src, p.to_dws()));
                    a.expect[d].push_back(want);
                    self.pkts += 1;
                }
                a.sent[d] += 1;
                a.next_t[d] = if self.burst { t } else { t + (2 + a.rng.below(6)) * US };
            }
        }
    }

    pub fn take_done(&mut self) -> Vec<u32> {
        let mut v = vec![];
        for a in self.active.iter_mut() {
            let all = (0..a.plan.dirs.len()).all(|d| (a.plan.kind == Kind::Dp && d > 1) || (a.sent[d] >= a.plan.count && a.expect[d].is_empty()));
            if all && !a.signalled {
                a.signalled = true;
                v.push(a.plan.id);
            }
        }
        v
    }
}

/// The packets to send for one unit of traffic and what the far end must receive for each.
fn gen_packets(kind: Kind, e: &PathEnds, rng: &mut Rng, seq: &mut u16) -> Vec<(Tlp, Tlp)> {
    let mut out = vec![];
    match kind {
        Kind::Pcie => {
            let pick = rng.below(4);
            let dllps: Vec<[u8; 4]> = (0..(rng.below(2)) as usize + usize::from(pick == 1)).map(|i| [0x00, 0, 0, (*seq as u8).wrapping_add(i as u8)]).collect();
            let ndw = [1usize, 8, 32, 70][(rng.below(4)) as usize];
            let mut dws = vec![pcie4_axis::tlp::make_dw0(2, 0, 0, 0, 0, false, false, ndw as u32 & 0x3ff), 0x0000_00ff | ((*seq as u32) << 16), 0x1000_0000 + (*seq as u32) * 4];
            for i in 0..ndw {
                dws.push(rng.next_u64() as u32 ^ (i as u32).wrapping_mul(0x9e37_79b9));
            }
            let tlp = if pick == 1 { None } else { Some((&dws[..], *seq & 0xfff)) };
            let pk = pcie::encapsulate(e.src_hop, &dllps, tlp);
            for p in pk {
                let mut w = p.clone();
                w.hop = e.dst_hop;
                out.push((p, w));
            }
            *seq = seq.wrapping_add(1);
        }
        _ => {
            let n = 4 + (rng.below(60)) as usize;
            let payload: Vec<u8> = (0..n).map(|i| (rng.next_u64() as u8) ^ i as u8).collect();
            let p = Tlp::tunneled(3, e.src_hop, &payload);
            let mut w = p.clone();
            w.hop = e.dst_hop;
            out.push((p, w));
        }
    }
    out
}
