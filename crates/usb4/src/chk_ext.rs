// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules of the checker that follow register state the Connection Manager writes and the Routers answer (the Control Packets at the Connection Manager boundary): USB3 bandwidth
//! negotiation. The functions return the rules found; `chk.rs` records them (so that the mutation hook sees them). Every numeric limit goes through `mutation::limu`.

use crate::cfg::{Kind, adp, usb3};
use crate::chk::SKEW;
use crate::cm::decode_kind;
use crate::ctrl::Cs;
use crate::mutation::limu;
use crate::router::{MS, Ps};
use crate::rules::Rule;
use std::collections::BTreeMap;

pub type Found = Vec<(Rule, String)>;

/// tSetHCA (Table 9-6): the time from the Connection Manager Request bit to the Host Controller Ack bit.
pub const T_SET_HCA: Ps = 100 * MS;

/// Rules that judge the Connection Manager (not reported when the Connection Manager side is a Router test stimulus).
pub fn is_cm_rule(r: Rule) -> bool {
    matches!(r, Rule::BwCmAccess)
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

#[derive(Default)]
pub struct Ext {
    kinds: BTreeMap<(u64, u8), Kind>,
    bw: BTreeMap<(u64, u8), Bw>,
}

impl Ext {
    fn gx_adapter(&self, topo: u64, adp_n: u8) -> bool {
        matches!(self.kinds.get(&(topo, adp_n)), Some(Kind::Usb3GxDown | Kind::Usb3GxUp))
    }

    /// The Connection Manager wrote `data` at `addr` of a Configuration Space (Write Request seen at the Connection Manager boundary at time `t`).
    pub fn cfg_write(&mut self, t: Ps, topo: u64, cs: Cs, adp_n: u8, addr: u16, data: &[u32]) -> Found {
        let mut f = vec![];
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
        if cs != Cs::Adapter {
            return f;
        }
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        if covers(adp::CS_2) {
            self.kinds.insert((topo, adp_n), decode_kind(at(adp::CS_2)));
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

    /// Time passes (nothing waits on a timer yet).
    pub fn advance(&mut self, _t: Ps) -> Found {
        vec![]
    }
}
