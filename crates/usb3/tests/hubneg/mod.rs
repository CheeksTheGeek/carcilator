// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub chapter checker (`usb3::hubchk`): scenarios built from link events, one clean form and one defect per rule (`U3-H1` .. `U3-H7`).

use usb3::hdr::{SUB_ACK, SUB_PING, TYPE_DP, TYPE_ITP, TYPE_TP};
use usb3::hubchk::*;
use usb3::Rule;

pub const NS: u64 = 1000;

pub fn cfg() -> HubCfg {
    HubCfg { depth: 0, nports: 2, w_hub_delay_ns: 400, link_delay_units: 0 }
}

pub fn tp(nib: u32, sub: u8) -> [u32; 3] {
    [TYPE_TP | (nib << 5) | (5 << 25), u32::from(sub), 0]
}

pub fn dp(nib: u32, len: u32) -> [u32; 3] {
    [TYPE_DP | (nib << 5) | (5 << 25), len << 16, 0]
}

pub fn itp(delta: u32, corr: u32) -> [u32; 3] {
    [TYPE_ITP | (((delta << 14) | 5) << 5), corr << 7, 0]
}

pub fn hp(dir: usize, t0: u64, dw: [u32; 3]) -> HubEv {
    HubEv::Hp { dir, t0, t1: t0 + 40 * NS, dw, df: false, dl: false, depth: 0 }
}

pub fn hp_m(dir: usize, t0: u64, dw: [u32; 3], df: bool, dl: bool, depth: u8) -> HubEv {
    HubEv::Hp { dir, t0, t1: t0 + 40 * NS, dw, df, dl, depth }
}

pub fn dpp(dir: usize, t0: u64, data: &[u8], good: bool, edb: bool) -> HubEv {
    HubEv::Dpp { dir, t0, t1: t0 + 100 * NS, len: data.len(), good, edb, data: data.to_vec() }
}

pub fn hub() -> HubChecker {
    let mut h = HubChecker::new(cfg());
    for p in 0..2 {
        h.down_event(p, &HubEv::Link { t: 0, kind: LinkKind::U0 });
    }
    h
}

pub fn ids(h: &mut HubChecker) -> Vec<&'static str> {
    h.advance(1_000_000_000_000);
    let mut v: Vec<&'static str> = h.v.iter().map(|x| x.rule.id()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// A header packet for port 1 (index 0), forwarded `delay` ps after its last symbol; `dl` marks it delayed.
pub fn forward(delay: u64, dl: bool) -> Vec<&'static str> {
    let mut h = hub();
    let dw = tp(1, SUB_ACK);
    h.up_event(&hp(0, 1_000_000, dw));
    h.down_event(0, &hp_m(0, 1_000_000 + 40 * NS + delay, dw, false, dl, 0));
    ids(&mut h)
}

/// A header packet for port 1 whose link is in U1: the wake-up LFPS burst `wake_at` ps after the first symbol (None: never), the deferred copy upstream (`copy`), the deferred packet downstream.
pub fn sleeping(wake_at: Option<u64>, copy: bool, depth: u8) -> Vec<&'static str> {
    let mut h = hub();
    h.down_event(0, &HubEv::Link { t: 500_000, kind: LinkKind::U1 });
    let dw = dp(1, 0);
    h.up_event(&hp(0, 1_000_000, dw));
    if let Some(w) = wake_at {
        h.down_event(0, &HubEv::Lfps { dir: 0, t0: 1_000_000 + w, t1: 1_000_000 + w + 1000 * NS });
    }
    if copy {
        h.up_event(&hp_m(1, 1_200_000, dw, true, false, depth));
    }
    h.down_event(0, &hp_m(0, 1_600_000, dw, true, false, 0));
    ids(&mut h)
}

/// An ITP of Delta 1000 received for both ports, regenerated `delay` ps later with `delta0` (port 1) / 962 (port 2) as Delta.
pub fn itp_regen(delay: u64, delta0: u32, dl: bool) -> Vec<&'static str> {
    let mut h = hub();
    let rx = itp(1000, 0);
    h.up_event(&hp(0, 1_000_000, rx));
    let t = 1_000_000 + 40 * NS + delay;
    h.down_event(0, &hp_m(0, t, itp(delta0, 0), false, dl, 0));
    h.down_event(1, &hp_m(0, t, itp(1000 + (delay / 8000) as u32 - 50, 0), false, false, 0));
    ids(&mut h)
}

/// A payload received for port 1 in error (`src_good` false) or good and forwarded aborted (`fwd_edb`) or not.
pub fn payload(src_good: bool, fwd_edb: bool) -> Vec<&'static str> {
    let mut h = hub();
    let dw = dp(1, 8);
    h.up_event(&hp(0, 1_000_000, dw));
    h.up_event(&dpp(0, 1_040_000, &[0; 8], src_good, false));
    h.down_event(0, &hp(0, 1_200_000, dw));
    h.down_event(0, &dpp(0, 1_240_000, &[0; 8], !fwd_edb, fwd_edb));
    ids(&mut h)
}

/// SetPortFeature(PORT_RESET) on port 1 followed by a GetPortStatus that reports C_PORT_RESET; the link did a Hot Reset (`hot`) and came back to U0 (`back`) before the status.
pub fn port_reset(hot: bool, back: bool) -> Vec<&'static str> {
    let mut h = hub();
    let ctl = dp(0, 8);
    h.up_event(&hp(0, 1_000_000, ctl));
    h.up_event(&dpp(0, 1_040_000, &[0x23, 3, 4, 0, 1, 0, 0, 0], true, false));
    if hot {
        h.down_event(0, &HubEv::Link { t: 5_000_000, kind: LinkKind::HotReset });
    }
    if back {
        h.down_event(0, &HubEv::Link { t: 20_000_000, kind: LinkKind::U0 });
    }
    h.up_event(&hp(0, 30_000_000, ctl));
    h.up_event(&dpp(0, 30_040_000, &[0xa3, 0, 0, 0, 1, 0, 4, 0], true, false));
    h.up_event(&hp(1, 31_000_000, dp(0, 4)));
    h.up_event(&dpp(1, 31_040_000, &[0x03, 0x02, 0x10, 0x00], true, false));
    let _ = SUB_PING;
    ids(&mut h)
}

/// The negative of `rule`: the rule IDs the hub checker reports for a hub that breaks it.
#[allow(dead_code)]
pub fn run(rule: Rule) -> Vec<&'static str> {
    match rule {
        Rule::HubDelay => forward(600 * NS, false),
        Rule::HubRoute => {
            let mut h = hub();
            let dw = tp(1, SUB_ACK);
            h.up_event(&hp(0, 1_000_000, dw));
            h.down_event(1, &hp(0, 1_100_000, dw));
            ids(&mut h)
        }
        Rule::DownLinkStateChange => sleeping(None, true, 0),
        Rule::DeferredHeader => sleeping(Some(300 * NS), false, 0),
        Rule::ItpRegen => itp_regen(100 * NS, 1000, false),
        Rule::PayloadAbort => payload(false, false),
        Rule::PortReset => port_reset(false, false),
        _ => unreachable!("not a hub rule"),
    }
}
