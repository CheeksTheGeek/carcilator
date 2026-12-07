// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub chapter checker (`usb3::hubchk`): scenarios built from link events, one clean form and one defect per rule (`U3-H1` .. `U3-H7`).

use usb3::hdr::{SUB_ACK, SUB_PING, TYPE_DP, TYPE_ITP, TYPE_LMP, TYPE_TP};
use usb3::hubchk::*;
use usb3::Rule;

pub const NS: u64 = 1000;

pub fn cfg() -> HubCfg {
    HubCfg { depth: 0, nports: 2, w_hub_delay_ns: 400, link_delay_units: 0, ldm_flight_ps: 0, port_mbps: vec![], q_probe: 0, warm_ps: 100_000_000 }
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

/// SetPortFeature(`feature`, port 1, timeout `to`) on the control pipe of the hub: the setup packet ends at 1_140_000 ps.
pub fn set_feature(h: &mut HubChecker, feature: u8, to: u8) {
    let ctl = dp(0, 8);
    h.up_event(&hp(0, 1_000_000, ctl));
    h.up_event(&dpp(0, 1_040_000, &[0x23, 3, feature, 0, 1, to, 0, 0], true, false));
}

/// PORT_U1_TIMEOUT `to` set; LGO_U1 on the downstream link `lgo_after` ps after the request (None: never), a PORT_LINK_STATE request before it when `requested`.
pub fn pm_timer(to: u8, lgo_after: Option<u64>, requested: bool, busy_at: Option<u64>) -> Vec<&'static str> {
    let mut h = hub();
    set_feature(&mut h, 23, to);
    if requested {
        let ctl = dp(0, 8);
        h.up_event(&hp(0, 1_200_000, ctl));
        h.up_event(&dpp(0, 1_240_000, &[0x23, 3, 5, 0, 1, 1, 0, 0], true, false));
    }
    if let Some(b) = busy_at {
        // a packet on the downstream link restarts the timer
        h.down_event(0, &dpp(1, 1_140_000 + b, &[0; 8], true, false));
    }
    if let Some(a) = lgo_after {
        h.down_event(0, &HubEv::Lgo { dir: 0, t: 1_140_000 + a, ux: 1 });
        h.down_event(0, &HubEv::Link { t: 1_140_000 + a + 1_000_000, kind: LinkKind::U1 });
    }
    ids(&mut h)
}

/// PORT_U2_TIMEOUT `to` set; the U2 Inactivity Timeout LMP carrying `lmp` on the downstream link (None: none).
#[allow(dead_code)]
pub fn u2_lmp(to: u8, lmp: Option<u8>) -> Vec<&'static str> {
    let mut h = hub();
    set_feature(&mut h, 24, to);
    if let Some(v) = lmp {
        h.down_event(0, &hp(0, 1_500_000, [(2 << 5) | (u32::from(v) << 9), 0, 0]));
    }
    // the entry itself: Y x 256 us after the last packet
    h.down_event(0, &HubEv::Lgo { dir: 0, t: 1_140_000 + u64::from(to) * 256_000_000 + 1_000_000, ux: 2 });
    h.down_event(0, &HubEv::Link { t: 1_140_000 + u64::from(to) * 256_000_000 + 2_000_000, kind: LinkKind::U2 });
    ids(&mut h)
}

/// SetPortFeature(BH_PORT_RESET) on port 1, followed by a GetPortStatus that reports C_BH_PORT_RESET; the link did a Warm Reset (`warm`) or a Hot Reset (`hot`) and came back to U0 (`back`) before the status.
#[allow(dead_code)]
pub fn bh_reset(warm: bool, hot: bool, back: bool) -> Vec<&'static str> {
    let mut h = hub();
    let ctl = dp(0, 8);
    h.up_event(&hp(0, 1_000_000, ctl));
    h.up_event(&dpp(0, 1_040_000, &[0x23, 3, 28, 0, 1, 0, 0, 0], true, false));
    if warm {
        h.down_event(0, &HubEv::Link { t: 5_000_000, kind: LinkKind::WarmReset });
    }
    if hot {
        h.down_event(0, &HubEv::Link { t: 5_000_000, kind: LinkKind::HotReset });
    }
    if back {
        h.down_event(0, &HubEv::Link { t: 120_000_000, kind: LinkKind::U0 });
    }
    h.up_event(&hp(0, 130_000_000, ctl));
    h.up_event(&dpp(0, 130_040_000, &[0xa3, 0, 0, 0, 1, 0, 4, 0], true, false));
    h.up_event(&hp(1, 131_000_000, dp(0, 4)));
    h.up_event(&dpp(1, 131_040_000, &[0x03, 0x02, 0x20, 0x00], true, false));
    ids(&mut h)
}

/// The upstream link does a reset of kind `k`; the downstream ports in `started` start `answer` on their links; the upstream link is back in U0 afterwards.
pub fn up_reset(k: LinkKind, started: &[usize], answer: LinkKind) -> Vec<&'static str> {
    let mut h = hub();
    h.up_event(&HubEv::Link { t: 1_000_000, kind: k });
    for p in started {
        h.down_event(*p, &HubEv::Link { t: 2_000_000, kind: answer });
    }
    h.up_event(&hp(0, 5_000_000, tp(0, SUB_ACK)));
    ids(&mut h)
}

/// GetPortStatus of port 1 reporting the change bits `change`, then the data packet of the Status Change endpoint carrying `map` (None: the hub answers NRDY and `erdy` says whether an ERDY follows a
/// reset that completes).
pub fn status_change(change: u16, map: Option<u8>, erdy: bool) -> Vec<&'static str> {
    let mut h = hub();
    let ctl = dp(0, 8);
    h.up_event(&hp(0, 1_000_000, ctl));
    h.up_event(&dpp(0, 1_040_000, &[0xa3, 0, 0, 0, 1, 0, 4, 0], true, false));
    h.up_event(&hp(1, 2_000_000, dp(0, 4)));
    let c = change.to_le_bytes();
    h.up_event(&dpp(1, 2_040_000, &[0x03, 0x02, c[0], c[1]], true, false));
    let ep1_in = |sub: u8| [TYPE_TP | (5 << 25), u32::from(sub) | (1 << 8) | (1 << 7), 0];
    match map {
        Some(m) => {
            h.up_event(&hp(1, 3_000_000, [TYPE_DP | (5 << 25), (1 << 8) | (1 << 7) | (1 << 16), 0]));
            h.up_event(&dpp(1, 3_040_000, &[m], true, false));
        }
        None => {
            h.up_event(&hp(1, 3_000_000, ep1_in(2)));
            // PORT_RESET on port 1 that completes: a change bit is set after the NRDY
            h.up_event(&hp(0, 4_000_000, ctl));
            h.up_event(&dpp(0, 4_040_000, &[0x23, 3, 4, 0, 1, 0, 0, 0], true, false));
            h.down_event(0, &HubEv::Link { t: 5_000_000, kind: LinkKind::HotReset });
            h.down_event(0, &HubEv::Link { t: 20_000_000, kind: LinkKind::U0 });
            if erdy {
                h.up_event(&hp(1, 21_000_000, ep1_in(3)));
            }
        }
    }
    ids(&mut h)
}

/// Remote wake of the device behind port 1 (link in U3) at 1 ms: the upstream link is in U3 (`up_u3`); the hub answers `resp` ps later on the downstream link (None: never) when the upstream link is awake,
/// else it drives wake-up signaling on the upstream port `up_wake` ps later (None: never), the upstream link is back in U0 at 3 ms and the downstream wake-up completes `resume` ps later (None: never).
pub fn remote_wake(up_u3: bool, resp: Option<u64>, up_wake: Option<u64>, resume: Option<u64>) -> Vec<&'static str> {
    let mut h = hub();
    h.down_event(0, &HubEv::Link { t: 500_000, kind: LinkKind::U3 });
    if up_u3 {
        h.up_event(&HubEv::Link { t: 600_000, kind: LinkKind::U3 });
    }
    let w0 = 1_000_000_000;
    h.down_event(0, &HubEv::Lfps { dir: 1, t0: w0, t1: w0 + 80_000_000 });
    if !up_u3 {
        if let Some(r) = resp {
            h.down_event(0, &HubEv::Lfps { dir: 0, t0: w0 + r, t1: w0 + r + 80_000_000 });
        }
    } else {
        if let Some(u) = up_wake {
            h.up_event(&HubEv::Lfps { dir: 1, t0: w0 + u, t1: w0 + u + 80_000_000 });
        }
        h.up_event(&HubEv::Link { t: 3_000_000_000, kind: LinkKind::U0 });
        if let Some(r) = resume {
            h.down_event(0, &HubEv::Lfps { dir: 0, t0: 3_000_000_000 + r, t1: 3_000_000_000 + r + 80_000_000 });
        }
    }
    h.advance(10_000_000_000);
    ids(&mut h)
}

/// An ITP of Delta 1000 regenerated 100 ns later for a hub whose upstream link took `rtt_ns` for each of `exchanges` LDM exchanges (Response Delay 0): the regenerated Delta is `tx`.
#[allow(dead_code)]
pub fn itp_ldm(rtt_ns: u64, exchanges: u32, tx: u32) -> Vec<&'static str> {
    let mut h = hub();
    let lmp = |kind: u32| [TYPE_LMP | (u32::from(usb3::hdr::LMP_PTM) << 5) | (kind << 9), 0, 0];
    for i in 0..exchanges {
        let t = 100_000 + u64::from(i) * 10_000_000;
        h.up_event(&hp(1, t, lmp(0)));
        // the response ends `rtt` after the request ended
        h.up_event(&HubEv::Hp { dir: 0, t0: t + 40 * NS + rtt_ns * NS - 40 * NS, t1: t + 40 * NS + rtt_ns * NS, dw: lmp(1), df: false, dl: false, depth: 0 });
    }
    let rx = itp(1000, 0);
    h.up_event(&hp(0, 100_000_000, rx));
    let t = 100_000_000 + 40 * NS + 100 * NS;
    h.down_event(0, &hp_m(0, t, itp(tx, 0), false, false, 0));
    h.down_event(1, &hp_m(0, t, itp(tx, 0), false, false, 0));
    ids(&mut h)
}

/// Header packets for port 1 (link in U1: they wait for the wake-up) and one for port 2 (link in U0) behind them: `burst` PINGs for port 1 are received (`probe` of them have to be held), the port 2 packet
/// is routed `route_after` ps after its last symbol (None: not before the end of the run); port 1 starts forwarding at 5 ms.
pub fn header_buffer(burst: usize, probe: usize, route_after: Option<u64>) -> Vec<&'static str> {
    let mut h = HubChecker::new(HubCfg { q_probe: probe, ..cfg() });
    for p in 0..2 {
        h.down_event(p, &HubEv::Link { t: 0, kind: LinkKind::U0 });
    }
    h.down_event(0, &HubEv::Link { t: 500_000, kind: LinkKind::U1 });
    let ping = |nib: u32| tp(nib, SUB_PING);
    for i in 0..burst {
        h.up_event(&hp(0, 1_000_000 + 100_000 * i as u64, ping(1)));
    }
    // the hub initiates U0 entry on the sleeping link for each (tDownLinkStateChange)
    for l in [1_300_000u64, 1_700_000] {
        h.down_event(0, &HubEv::Lfps { dir: 0, t0: l, t1: l + 1_000_000 });
    }
    let t2 = 3_000_000 + 100_000 * burst as u64;
    h.up_event(&hp(0, t2, tp(2, SUB_ACK)));
    if let Some(r) = route_after {
        h.down_event(1, &hp(0, t2 + 40 * NS + r, tp(2, SUB_ACK)));
    }
    // the link wakes: the PINGs go out
    h.down_event(0, &HubEv::Link { t: 4_000_000_000, kind: LinkKind::U0 });
    for i in 0..burst {
        h.down_event(0, &hp(0, 5_000_000_000 + 100_000 * i as u64, ping(1)));
    }
    ids(&mut h)
}

/// Three ports (5, 10 and 5 Gb/s: weights 4, 8, 4) each with `per_port` asynchronous DPs buffered upstream; the hub sends them in the order `order` (the ports' indexes); with `tp_first` false a TP
/// of port 3 waits and is sent last.
pub fn ssp_arbitration(order: &[usize], tp_late: bool) -> Vec<&'static str> {
    let mut h = HubChecker::new(HubCfg { nports: 3, port_mbps: vec![5000, 10_000, 5000], ..cfg() });
    for p in 0..3 {
        h.down_event(p, &HubEv::Link { t: 0, kind: LinkKind::U0 });
    }
    let mut seqs = [0u32; 3];
    for p in 0..3 {
        for k in 0..4u32 {
            let dw = [TYPE_DP | (5 << 25) | ((p as u32 + 1) << 5), (k) | (1 << 7) | (1 << 8), 0];
            h.down_event(p, &hp_m(1, 1_000_000 + 10_000 * (4 * p as u64 + u64::from(k)), dw, false, false, 0));
        }
    }
    if tp_late {
        h.down_event(2, &hp_m(1, 1_200_000, [TYPE_TP | (5 << 25), 1 | (1 << 7) | (1 << 8), 0], false, false, 0));
    }
    let mut t = 5_000_000u64;
    for &p in order {
        let k = seqs[p];
        seqs[p] += 1;
        let dw = [TYPE_DP | (5 << 25) | ((p as u32 + 1) << 5), k | (1 << 7) | (1 << 8), 0];
        h.up_event(&hp_m(1, t, dw, false, true, 0));
        t += 200_000;
    }
    for v in &h.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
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
        Rule::PmTimer => pm_timer(4, Some(2_000_000), false, None),
        Rule::StatusChange => status_change(0x10, Some(0x01), false),
        Rule::HeaderBuffer => header_buffer(5, 8, Some(100 * NS)),
        Rule::SspArbitration => ssp_arbitration(&[0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2], false),
        Rule::RemoteWake => remote_wake(false, Some(5_000_000), None, None),
        Rule::ResetProp => up_reset(LinkKind::HotReset, &[0], LinkKind::HotReset),
        _ => unreachable!("not a hub rule"),
    }
}
