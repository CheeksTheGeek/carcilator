// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules of the checker that follow register state the Connection Manager writes and the Routers answer (the Control Packets at the Connection Manager boundary): USB3 bandwidth
//! negotiation. The functions return the rules found; `chk.rs` records them (so that the mutation hook sees them). Every numeric limit goes through `mutation::limu`.

use crate::cfg::{Kind, adp, dpa, rtr, tmur, usb3};
use crate::chk::SKEW;
use crate::cm::decode_kind;
use crate::ctrl::Cs;
use crate::mutation::limu;
use crate::net::Dir;
use crate::ptm;
use crate::router::{MS, Ps, US};
use crate::tlp::Tlp;
use crate::rules::Rule;
use std::collections::BTreeMap;

pub type Found = Vec<(Rule, String)>;

/// tSetHCA (Table 9-6): the time from the Connection Manager Request bit to the Host Controller Ack bit.
pub const T_SET_HCA: Ps = 100 * MS;
/// The time a Router may take to apply Time Posting after the Host Router Time reached the Post Time: the 2 s of CTS TD 7.030 (Time Posting #3 step 5: timeout after 12 s for a Post Time 10 s ahead).
pub const T_POST_LATE: Ps = 2_000 * MS;
/// How far the LocalTime of a Router may be ahead of Post Local Time + time since the activation: CTS Time Posting #5 ("within 100 msec").
pub const POST_VALUE_SLACK_NS: u64 = 100_000_000;

/// Rules that judge the Connection Manager (not reported when the Connection Manager side is a Router test stimulus).
pub fn is_cm_rule(r: Rule) -> bool {
    matches!(r, Rule::BwCmAccess | Rule::PostNeedsTd | Rule::DpBwAlloc | Rule::DpBwShared)
}

/// How many Router levels a TopologyID has (0: the Host Router).
pub fn depth_of(topo: u64) -> u32 {
    (0..7).filter(|l| (topo >> (8 * l)) & 0xff != 0).count() as u32
}

#[derive(Clone, Debug, Default)]
struct Bw {
    /// The Request bit as the Connection Manager last wrote it, and when it was set / cleared.
    cmr: bool,
    cmr_set: Option<Ps>,
    cmr_clr: Option<Ps>,
    hca: bool,
    /// Allocated Bandwidth (both directions, 24 bits) and Scale as last written / read.
    alloc: Option<u32>,
    scale: u32,
    consumed: Option<u32>,
    max_rate: Option<u8>,
}

/// Time Posting state of one Router (TMU Router Configuration Capability).
#[derive(Clone, Debug, Default)]
struct Post {
    td: bool,
    /// Post Local Time (TMU_RTR_CS_22, 23) and Post Time (24, 25) as the Connection Manager last wrote them.
    local: u64,
    pt_lo: u32,
    pt_hi: u32,
    /// Time Posting was activated at this time (the write of Post Time High) with this Host Router Time (ns, when known) and has not been seen applied.
    armed: Option<(Ps, Option<u64>)>,
    /// The last activation and whether the application was seen (Post Time read as 0): the LocalTime read after it is judged once.
    act_t: Ps,
    applied: bool,
}

/// What a Path of PTM ResponseD messages is, as the harness declares it (the PTM function of the Router that sends on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtmRole {
    /// A Parameter Generator in Router `router` (TopologyID): a Host Router with PTM enabled, or a Device Router with Root Select.
    Generator { router: u64 },
    /// A Parameter Consumer in Router `router`: its ResponseD through this Path echo the Parameters received on `from`.
    Consumer { router: u64, from: (usize, Dir, u8) },
}

/// What the DPTX did (the harness sees the DPCD AUX write the DP IN Adapter intercepts, 10.7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DptxEvent {
    /// DPTX_BW_ALLOCATION_MODE_CONTROL.DP_Display_Driver_BW_Allocation_Mode_Enable was set.
    Enable,
    /// REQUESTED_BW was written (in units of the Granularity).
    Request(u8),
}

/// DP BW Allocation state of one DP IN Adapter (10.7).
#[derive(Clone, Debug, Default)]
struct DpBw {
    /// Estimated and Allocated BW as the Connection Manager last wrote them (units of the Granularity).
    est: u32,
    alloc: u32,
    /// CM Ack as the Connection Manager wrote it; a request is pending from the DP_BW Notification Packet of a REQUESTED_BW write until CM Ack went 0 again.
    ack: bool,
    pending: bool,
    /// The harness reported a REQUESTED_BW write (not the enabling of the mode): the next DP_BW Notification Packet is a request.
    expect_request: bool,
    /// DPTX Req was read as 0 since CM Ack was set.
    dr_zero: bool,
}

#[derive(Default)]
pub struct Ext {
    dp: BTreeMap<(u64, u8), DpBw>,
    /// The DPTX did this at this time and the DP_BW Notification Packet is still due.
    dp_due: BTreeMap<(u64, u8), Ps>,
    dp_cap: Option<u32>,
    ptm: BTreeMap<(usize, Dir, u8), PtmRole>,
    ptm_last: BTreeMap<(usize, Dir, u8), ptm::Params>,
    /// Consumers that received Parameters since their Time Disruption bit was last set (by Router).
    ptm_got: BTreeMap<u64, bool>,
    kinds: BTreeMap<(u64, u8), Kind>,
    bw: BTreeMap<(u64, u8), Bw>,
    post: BTreeMap<u64, Post>,
    /// The latest read of the Host Router's LocalTime: (time of the Response, Nanoseconds field).
    hr_ref: Option<(Ps, u64)>,
    /// Per Router: Enumerated State PCIe Wake bit (ROUTER_CS_5 bit 4) and Sleep Ready bit (ROUTER_CS_6 bit 0) as last written / read.
    wake_en: BTreeMap<u64, (bool, bool)>,
    /// A PCIe Wake event the harness injected at this time, the Notification is still due.
    wake_due: BTreeMap<u64, Ps>,
    /// PCIE_WAKE Notification Packets seen.
    wakes: u64,
}

impl Ext {
    pub fn wakes(&self) -> u64 {
        self.wakes
    }
}

impl Ext {
    fn gx_adapter(&self, topo: u64, adp_n: u8) -> bool {
        matches!(self.kinds.get(&(topo, adp_n)), Some(Kind::Usb3GxDown | Kind::Usb3GxUp))
    }

    /// The Connection Manager wrote `data` at `addr` of a Configuration Space (Write Request seen at the Connection Manager boundary at time `t`).
    pub fn cfg_write(&mut self, t: Ps, topo: u64, cs: Cs, adp_n: u8, addr: u16, data: &[u32]) -> Found {
        let mut f = vec![];
        if cs == Cs::Router {
            self.router_write(t, topo, addr, data, &mut f);
            return f;
        }
        if cs == Cs::Adapter && matches!(self.kinds.get(&(topo, adp_n)), Some(Kind::DpIn)) {
            self.dp_write(topo, adp_n, addr, data, &mut f);
            return f;
        }
        if cs != Cs::Adapter || !self.gx_adapter(topo, adp_n) {
            return f;
        }
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        let bw = self.bw.entry((topo, adp_n)).or_default();
        let (cs2, cs3) = (adp::CAPS + usb3::CS_2, adp::CAPS + usb3::CS_3);
        if covers(cs3) {
            let sc = at(cs3) & 0x3f;
            if sc != bw.scale && !bw.hca {
                f.push((Rule::BwCmAccess, format!("Router {topo:x} adapter {adp_n}: Scale {} -> {sc} while the Host Controller Ack bit is 0", bw.scale)));
            }
            bw.scale = sc;
        }
        if covers(cs2) {
            let v = at(cs2);
            let a = v & usb3::BW_MASK;
            if bw.alloc.unwrap_or(0) != a && !bw.hca {
                f.push((Rule::BwCmAccess, format!("Router {topo:x} adapter {adp_n}: Allocated Bandwidth changed while the Host Controller Ack bit is 0")));
            }
            bw.alloc = Some(a);
            let cmr = v & usb3::CMR != 0;
            if cmr && !bw.cmr {
                bw.cmr_set = Some(t);
            }
            if !cmr && bw.cmr {
                bw.cmr_clr = Some(t);
            }
            bw.cmr = cmr;
        }
        if covers(cs2) || covers(cs3) {
            let rate = bw.max_rate.unwrap_or(1);
            if rate == 0 && bw.scale != 0 {
                f.push((Rule::BwCmAccess, format!("Router {topo:x} adapter {adp_n}: Scale {} with Maximum Supported Link Rate 0", bw.scale)));
            }
            if let Some(a) = bw.alloc {
                let cap = usb3::rate_bytes_per_ms(rate);
                for (name, units) in [("Upstream", a & 0xfff), ("Downstream", (a >> 12) & 0xfff)] {
                    let b = usb3::bytes_per_ms(units, bw.scale);
                    if b > cap {
                        f.push((Rule::BwCmAccess, format!("Router {topo:x} adapter {adp_n}: Allocated {name} Bandwidth {b} bytes per ms above the Link rate {cap}")));
                    }
                }
            }
        }
        f
    }

    /// A Read Response of `data` from `addr` of a Configuration Space of Router `topo` (adapter `adp_n`) at time `t`.
    pub fn cfg_read(&mut self, t: Ps, topo: u64, cs: Cs, adp_n: u8, addr: u16, data: &[u32]) -> Found {
        let mut f = vec![];
        if cs == Cs::Router {
            self.router_read(t, topo, addr, data, &mut f);
            return f;
        }
        if cs != Cs::Adapter {
            return f;
        }
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        if covers(adp::CS_2) {
            self.kinds.insert((topo, adp_n), decode_kind(at(adp::CS_2)));
        }
        if matches!(self.kinds.get(&(topo, adp_n)), Some(Kind::DpIn)) {
            self.dp_read(topo, adp_n, addr, data, &mut f);
            return f;
        }
        if !self.gx_adapter(topo, adp_n) {
            return f;
        }
        let device = depth_of(topo) > 0 || matches!(self.kinds.get(&(topo, adp_n)), Some(Kind::Usb3GxUp));
        let bw = self.bw.entry((topo, adp_n)).or_default();
        let (cs1, cs2, cs3, cs4) = (adp::CAPS + usb3::CS_1, adp::CAPS + usb3::CS_2, adp::CAPS + usb3::CS_3, adp::CAPS + usb3::CS_4);
        if covers(cs4) {
            bw.max_rate = Some(usb3::max_rate(at(cs4)));
        }
        if covers(cs3) {
            let v = at(cs3);
            if device && v & 0x3f != 0 {
                f.push((Rule::BwConsumed, format!("Router {topo:x} adapter {adp_n}: Scale {} in a Device Router", v & 0x3f)));
            }
            bw.scale = v & 0x3f;
        }
        if covers(cs2) {
            let v = at(cs2);
            if device && v & (usb3::BW_MASK | usb3::CMR) != 0 {
                f.push((Rule::BwConsumed, format!("Router {topo:x} adapter {adp_n}: Allocated Bandwidth / Request bit {v:08x} in a Device Router")));
            }
            bw.alloc = Some(v & usb3::BW_MASK);
        }
        if covers(cs1) {
            let v = at(cs1);
            let (hca, cons) = (v & usb3::HCA != 0, v & usb3::BW_MASK);
            if device && v & (usb3::BW_MASK | usb3::HCA) != 0 {
                f.push((Rule::BwConsumed, format!("Router {topo:x} adapter {adp_n}: Consumed Bandwidth / Ack bit {v:08x} in a Device Router")));
            }
            let wait = limu("U_hca", T_SET_HCA) + SKEW;
            if hca {
                let allowed = bw.cmr || bw.cmr_clr.is_some_and(|c| t <= c + wait);
                if !allowed {
                    f.push((Rule::HcaFollows, format!("Router {topo:x} adapter {adp_n}: Host Controller Ack bit set without a Request")));
                }
            } else if bw.cmr && bw.cmr_set.is_some_and(|s| t > s + wait) {
                f.push((Rule::HcaTime, format!("Router {topo:x} adapter {adp_n}: Host Controller Ack bit 0 {} ms after the Request bit was set", (t - bw.cmr_set.unwrap()) / MS)));
            }
            bw.hca = hca;
            bw.consumed = Some(cons);
            if !hca && let Some(a) = bw.alloc {
                for (name, c, al) in [("Upstream", cons & 0xfff, a & 0xfff), ("Downstream", (cons >> 12) & 0xfff, (a >> 12) & 0xfff)] {
                    if c > al {
                        f.push((Rule::BwConsumed, format!("Router {topo:x} adapter {adp_n}: Consumed {name} Bandwidth {c} above Allocated {al} with the Ack bit 0")));
                    }
                }
            }
        }
        f
    }

    fn dp_write(&mut self, topo: u64, a: u8, addr: u16, data: &[u32], f: &mut Found) {
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        let (cs2, st) = (adp::CAPS + dpa::CS_2, adp::CAPS + dpa::STATUS);
        let d = self.dp.entry((topo, a)).or_default();
        if covers(cs2) {
            let v = at(cs2);
            d.est = v >> 24;
            let ack = v & dpa::ACK != 0;
            if ack && !d.ack {
                if !d.pending {
                    f.push((Rule::DpBwHandshake, format!("Router {topo:x} adapter {a}: CM Ack set without a pending bandwidth request")));
                }
                d.dr_zero = false;
            }
            if !ack && d.ack {
                if !d.dr_zero {
                    f.push((Rule::DpBwHandshake, format!("Router {topo:x} adapter {a}: CM Ack cleared before DPTX Req was read as 0")));
                }
                d.pending = false;
            }
            d.ack = ack;
        }
        if covers(st) {
            let al = at(st) >> 24;
            if al > d.est {
                f.push((Rule::DpBwAlloc, format!("Router {topo:x} adapter {a}: Allocated BW {al} above the Estimated BW {}", d.est)));
            }
            d.alloc = al;
            if let Some(cap) = self.dp_cap {
                let sum: u32 = self.dp.values().map(|x| x.alloc).sum();
                if sum > cap {
                    f.push((Rule::DpBwShared, format!("Allocated BW of the DP IN Adapters {sum} above the {cap} the DP tunnels may use")));
                }
            }
        }
    }

    fn dp_read(&mut self, topo: u64, a: u8, addr: u16, data: &[u32], f: &mut Found) {
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        let cs8 = adp::CAPS + dpa::CS_8;
        let d = self.dp.entry((topo, a)).or_default();
        if covers(cs8) {
            let dr = at(cs8) & dpa::DR != 0;
            if !dr && d.pending && !d.ack {
                f.push((Rule::DpBwHandshake, format!("Router {topo:x} adapter {a}: DPTX Req cleared before the Connection Manager set CM Ack")));
            }
            if !dr && d.ack {
                d.dr_zero = true;
            }
        }
    }

    /// The Host Router Time (ns) at `t` as the latest read of its LocalTime says.
    fn hr_now(&self, t: Ps) -> Option<u64> {
        self.hr_ref.map(|(tr, ns)| if t >= tr { ns + (t - tr) / 1000 } else { ns.saturating_sub((tr - t) / 1000) })
    }

    /// The harness declares a Path of the PTM ResponseD messages of a Router's PTM function.
    pub fn ptm_declare(&mut self, link: usize, dir: Dir, hop: u8, role: PtmRole) {
        self.ptm.insert((link, dir, hop), role);
    }

    /// A PCIe Tunneled Packet on (link, dir): the PTM rules (11.2.4).
    pub fn ptm_pkt(&mut self, link: usize, dir: Dir, p: &Tlp) -> Found {
        let mut f = vec![];
        if p.pdf != crate::pcie::PDF_TLP_DLLP {
            return f;
        }
        let key = (link, dir, p.hop);
        match ptm::classify(&p.payload) {
            None => {}
            Some(Err(ptm::Bad::ParamA)) => f.push((Rule::PtmParams, format!("link {link} {dir:?} HopID {}: PTM ResponseD with TMU_to_PTM_A = 0", p.hop))),
            Some(Err(e)) => f.push((Rule::PtmFormat, format!("link {link} {dir:?} HopID {}: PTM message: {e:?}", p.hop))),
            Some(Ok(ptm::Msg::Request { .. })) => {}
            Some(Ok(ptm::Msg::ResponseD { params, .. })) => {
                if let Some(role) = self.ptm.get(&key).copied() {
                    let (router, from) = match role {
                        PtmRole::Generator { router } => (router, None),
                        PtmRole::Consumer { router, from } => (router, Some(from)),
                    };
                    let td = self.post.get(&router).is_some_and(|p| p.td);
                    if !ptm::generator_may_answer(td) {
                        f.push((Rule::PtmSilent, format!("Router {router:x}: PTM ResponseD while the Time Disruption bit is 1")));
                    } else if let Some(from) = from {
                        let got = self.ptm_got.get(&router).copied().unwrap_or(false);
                        if !ptm::consumer_may_answer(td, got) {
                            f.push((Rule::PtmSilent, format!("Router {router:x}: PTM ResponseD before TMU_to_PTM Parameters were received")));
                        }
                        if let Some(last) = self.ptm_last.get(&from)
                            && *last != params
                        {
                            f.push((Rule::PtmEcho, format!("Router {router:x}: ResponseD parameters {params:?}, received {last:?}")));
                        }
                    }
                }
                self.ptm_last.insert(key, params);
                // a Consumer whose Upstream PCIe Adapter receives these Parameters has them now
                let consumers: Vec<u64> = self.ptm.values().filter_map(|r| match r {
                    PtmRole::Consumer { router, from } if *from == key => Some(*router),
                    _ => None,
                }).collect();
                for c in consumers {
                    self.ptm_got.insert(c, true);
                }
            }
        }
        f
    }

    /// The harness declares the bandwidth (in units of the Granularity) the DP tunnels of the Domain may use together.
    pub fn dp_capacity(&mut self, units: u32) {
        self.dp_cap = Some(units);
    }

    /// The DPTX of the DP IN Adapter `adp` of Router `topo` enabled the mode / wrote REQUESTED_BW at time `t`.
    pub fn dptx_event(&mut self, t: Ps, topo: u64, adp: u8, ev: DptxEvent) {
        self.dp_due.insert((topo, adp), t);
        self.dp.entry((topo, adp)).or_default().expect_request = matches!(ev, DptxEvent::Request(_));
    }

    /// The harness injected a PCIe Wake event at the Upstream PCIe Adapter of Router `topo` at time `t`.
    pub fn wake_event(&mut self, t: Ps, topo: u64) {
        let (en, ready) = self.wake_en.get(&topo).copied().unwrap_or((false, false));
        if en && !ready {
            self.wake_due.entry(topo).or_insert(t);
        }
    }

    /// A Notification Packet from Router `topo`.
    pub fn notif(&mut self, topo: u64, code: u8, info: u8) -> Found {
        let mut f = vec![];
        if code == crate::ctrl::ev::DP_BW {
            self.dp_due.remove(&(topo, info));
            let d = self.dp.entry((topo, info)).or_default();
            d.pending = d.expect_request;
            d.expect_request = false;
        }
        if code == crate::ctrl::ev::PCIE_WAKE {
            self.wakes += 1;
            let (en, ready) = self.wake_en.get(&topo).copied().unwrap_or((false, false));
            if !en || ready {
                f.push((Rule::WakeAllowed, format!("Router {topo:x}: PCIE_WAKE with Enumerated State PCIe Wake {en} and Sleep Ready {ready}")));
            }
            self.wake_due.remove(&topo);
        }
        f
    }

    fn router_write(&mut self, t: Ps, topo: u64, addr: u16, data: &[u32], f: &mut Found) {
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        let base = rtr::TMU_CAP;
        if covers(rtr::CS_5) {
            self.wake_en.entry(topo).or_default().0 = at(rtr::CS_5) & 0x10 != 0;
        }
        let hr_at = self.hr_now(t);
        let p = self.post.entry(topo).or_default();
        if covers(base + tmur::CS_0) {
            p.td = at(base + tmur::CS_0) & tmur::TD != 0;
            if p.td {
                self.ptm_got.insert(topo, false);
            }
        }
        if covers(base + tmur::POST_LOCAL_LOW) {
            p.local = (p.local & !0xffff_ffff) | at(base + tmur::POST_LOCAL_LOW) as u64;
        }
        if covers(base + tmur::POST_LOCAL_LOW + 1) {
            p.local = (p.local & 0xffff_ffff) | ((at(base + tmur::POST_LOCAL_LOW + 1) as u64) << 32);
        }
        if covers(base + tmur::POST_TIME_LOW) {
            p.pt_lo = at(base + tmur::POST_TIME_LOW);
        }
        if covers(base + tmur::POST_TIME_LOW + 1) {
            p.pt_hi = at(base + tmur::POST_TIME_LOW + 1);
            // Time Posting is activated by the write of Post Time High (7.6.3)
            if !p.td {
                f.push((Rule::PostNeedsTd, format!("Router {topo:x}: Time Posting activated while the Time Disruption bit is 0")));
            }
            p.armed = Some((t, hr_at));
            p.act_t = t;
            p.applied = false;
            if topo == 0 {
                self.hr_ref = None;
            }
        }
    }

    fn router_read(&mut self, t: Ps, topo: u64, addr: u16, data: &[u32], f: &mut Found) {
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        let base = rtr::TMU_CAP;
        if covers(rtr::CS_6) {
            self.wake_en.entry(topo).or_default().1 = at(rtr::CS_6) & rtr::SLPR != 0;
        }
        let hr_at = self.hr_now(t);
        let (l, m, h) = (base + tmur::LOCAL_LOW, base + tmur::LOCAL_MID, base + tmur::LOCAL_HIGH_TSPI);
        if covers(l) && covers(m) && covers(h) {
            // LocalTime: 80 bits, nanoseconds in bits 79:16 (Figure 7-2)
            let ns = (((at(h) & 0xffff) as u64) << 48) | ((at(m) as u64) << 16) | (at(l) >> 16) as u64;
            if topo == 0 {
                self.hr_ref = Some((t, ns));
            }
            let p = self.post.entry(topo).or_default();
            if p.applied {
                p.applied = false;
                let hi = p.local.saturating_add((t.saturating_sub(p.act_t)) / 1000).saturating_add(limu("T_postv", POST_VALUE_SLACK_NS));
                if ns < p.local || ns > hi {
                    f.push((Rule::PostValue, format!("Router {topo:x}: LocalTime {ns} ns after Time Posting of {} ns (activated {} us ago)", p.local, (t - p.act_t) / US)));
                }
            }
        }
        let (pl, ph) = (base + tmur::POST_TIME_LOW, base + tmur::POST_TIME_LOW + 1);
        if covers(pl) && covers(ph) {
            let (lo, hi) = (at(pl), at(ph));
            let p = self.post.entry(topo).or_default();
            let pt = ((p.pt_hi as u64) << 32) | p.pt_lo as u64;
            if lo == 0 && hi == 0 {
                match p.armed.take() {
                    Some((ta, hr_arm)) => {
                        // the Router applied Time Posting: not before the Host Router Time reached the Post Time
                        if let Some(hr) = hr_at
                            && pt > 0
                            && hr + SKEW / 1000 < pt
                        {
                            f.push((Rule::PostArm, format!("Router {topo:x}: Time Posting applied with the Host Router Time {hr} ns below the Post Time {pt} ns")));
                        }
                        let _ = (ta, hr_arm);
                        p.applied = true;
                    }
                    None => {
                        if pt != 0 {
                            f.push((Rule::PostArm, format!("Router {topo:x}: Post Time cleared without Time Posting being activated (Post Time {pt})")));
                        }
                    }
                }
            } else if let Some((ta, hr_arm)) = p.armed
                && let Some(hr0) = hr_arm
            {
                // still pending: due when the Host Router Time reaches the Post Time (at once when it already had), plus the time the Router may take
                let due = ta + pt.saturating_sub(hr0) * 1000 + limu("T_post_late", T_POST_LATE);
                if t > due + SKEW {
                    f.push((Rule::PostLate, format!("Router {topo:x}: Post Time {pt} still set {} ms after the activation", (t - ta) / MS)));
                    p.armed = None;
                }
            }
        }
    }

    /// Time passes: a PCIe Wake event whose Notification did not come.
    pub fn advance(&mut self, t: Ps) -> Found {
        let mut f = vec![];
        let bound = limu("N_wake", crate::router::T_CP_RESPONSE) + SKEW;
        let dp_bound = limu("G_notify", crate::router::T_CP_RESPONSE) + SKEW;
        let dp_late: Vec<(u64, u8)> = self.dp_due.iter().filter(|(_, t0)| t > **t0 + dp_bound).map(|(k, _)| *k).collect();
        for k in dp_late {
            f.push((Rule::DpBwNotify, format!("Router {:x} adapter {}: no DP_BW Notification after the DPTX acted", k.0, k.1)));
            self.dp_due.remove(&k);
        }
        let late: Vec<u64> = self.wake_due.iter().filter(|(_, t0)| t > **t0 + bound).map(|(k, _)| *k).collect();
        for k in late {
            f.push((Rule::WakeSent, format!("Router {k:x}: no PCIE_WAKE Notification after the PCIe Wake event")));
            self.wake_due.remove(&k);
        }
        f
    }
}
