// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB 3.2 hub (USB 3.2 chapter 10, 8.9): one upstream port (an upstream facing `Mac`), `n` downstream ports (downstream facing `Mac`s), the hub class port state of Tables
//! 10-9, 10-13, 10-14 (PORT_CONNECTION, PORT_ENABLE, PORT_RESET, PORT_LINK_STATE, PORT_POWER, C_PORT_CONNECTION, C_PORT_RESET, C_BH_PORT_RESET, C_PORT_LINK_STATE) and the
//! routing of downstream directed header packets by the route string (10.1.3.1: "The hub's upstream port shall be represented by port number zero while the downstream ports
//! shall begin with port number one"; the nibble of the 20-bit route string at `Hub Depth x 4` names the port; the hub ignores the route string until its depth is set), ITP
//! regeneration with the PTM rules of 8.4.8.7 (`ptm::hub_regenerate`).
//!
//! **Defined here**: the hub class requests are method calls (`set_port_feature`, `clear_port_feature`, `get_port_status`, `set_hub_depth`) with the semantics of the requests
//! of 10.16.2, not control transfers on the wire (the hub controller has no endpoint 0); packets for the hub itself (route nibble 0) are dropped; data packets are forwarded
//! with their payload regenerated (a payload error is not propagated); the Deferred bit and Delayed bit propagation of 10.1.3 are not modelled. Link layer and LTSSM of every port
//! are the models of `mac.rs`.

use crate::hdr::*;
use crate::mac::*;
use crate::ptm;
use std::collections::VecDeque;

/// Hub class feature selectors (Table 10-9).
pub const PORT_RESET: u8 = 4;
pub const PORT_LINK_STATE: u8 = 5;
pub const PORT_POWER: u8 = 8;
pub const C_PORT_CONNECTION: u8 = 16;
pub const C_PORT_RESET: u8 = 20;
pub const C_PORT_LINK_STATE: u8 = 25;
pub const BH_PORT_RESET: u8 = 28;
pub const C_BH_PORT_RESET: u8 = 29;

/// wPortStatus bits (Table 10-13).
pub const PS_CONNECTION: u16 = 1 << 0;
pub const PS_ENABLE: u16 = 1 << 1;
pub const PS_RESET: u16 = 1 << 4;
pub const PS_POWER: u16 = 1 << 9;
/// wPortChange bits (Table 10-14).
pub const PC_CONNECTION: u16 = 1 << 0;
pub const PC_RESET: u16 = 1 << 4;
pub const PC_BH_RESET: u16 = 1 << 5;
pub const PC_LINK_STATE: u16 = 1 << 6;

/// The Port Link State field (Table 10-13 bits 8:5) of a link state.
pub fn pls(st: L) -> u8 {
    match st {
        L::U0 => 0,
        L::U1 => 1,
        L::U2 => 2,
        L::U3 => 3,
        L::Disabled => 4,
        L::RxDetectQuiet | L::RxDetectActive | L::WarmReset => 5,
        L::Inactive => 6,
        L::PollLfps | L::PollLfpsPlus | L::PollPortMatch | L::PollPortConfig | L::PollRxEq | L::PollActive | L::PollConfig | L::PollIdle => 7,
        L::RecActive | L::RecConfig | L::RecIdle => 8,
        L::HotActive | L::HotExit => 9,
        L::LoopActive | L::LoopExit => 0xb,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reset {
    None,
    Hot,
    Warm,
}

/// One downstream port.
pub struct Port {
    pub mac: Mac,
    pub powered: bool,
    /// wPortChange.
    pub change: u16,
    connected: bool,
    reset: Reset,
    reset_seen_off_u0: bool,
    last_pls: u8,
    u0_seen: u32,
    cap_due: bool,
    peer_cap: bool,
    warm_seen: u32,
    out: VecDeque<(Pkt, Option<Vec<u8>>)>,
    timing: Timing,
}

impl Port {
    fn new(t: Timing) -> Port {
        Port { mac: Mac::new(Role::Down, t.clone()), powered: false, change: 0, connected: false, reset: Reset::None, reset_seen_off_u0: false, last_pls: 5, u0_seen: 0, cap_due: false, peer_cap: false, warm_seen: 0, out: VecDeque::new(), timing: t }
    }
    /// wPortStatus (Table 10-13): connection and enable while the link is in U0..U3, reset while a reset is in progress, link state, power.
    pub fn status(&self) -> u16 {
        let st = self.mac.st;
        let enabled = matches!(st, L::U0 | L::U1 | L::U2 | L::U3);
        let mut s = u16::from(pls(st)) << 5;
        if self.connected {
            s |= PS_CONNECTION;
        }
        if enabled {
            s |= PS_ENABLE;
        }
        if self.reset != Reset::None {
            s |= PS_RESET;
        }
        if self.powered {
            s |= PS_POWER;
        }
        s
    }
}

/// The hub.
pub struct Hub {
    pub up: Mac,
    pub ports: Vec<Port>,
    /// Hub Depth (SET_HUB_DEPTH); the route string is ignored until it is set.
    pub depth: Option<u8>,
    up_out: VecDeque<(Pkt, Option<Vec<u8>>)>,
    up_u0_seen: u32,
    up_cap_due: bool,
    up_peer_cfg: bool,
    pub stats: HubStats,
    /// wHubDelay (units, 8.4.8.7) and the LDM Link Delay of the hub's upstream link (units).
    pub w_hub_delay: i64,
    pub link_delay: i64,
}

#[derive(Clone, Debug, Default)]
pub struct HubStats {
    pub down_forwarded: u32,
    pub up_forwarded: u32,
    pub dropped_unrouted: u32,
    pub itps: u32,
}

impl Hub {
    pub fn new(nports: usize, up_t: Timing, down_t: Timing) -> Hub {
        Hub {
            up: Mac::new(Role::Up, up_t),
            ports: (0..nports).map(|_| Port::new(down_t.clone())).collect(),
            depth: None,
            up_out: VecDeque::new(),
            up_u0_seen: 0,
            up_cap_due: false,
            up_peer_cfg: false,
            stats: HubStats::default(),
            w_hub_delay: 0,
            link_delay: 0,
        }
    }

    /// SET_HUB_DEPTH (10.16.2.9): "a Request Error if wValue is greater than 4".
    pub fn set_hub_depth(&mut self, depth: u8) -> Result<(), ()> {
        if depth > 4 {
            return Err(());
        }
        self.depth = Some(depth);
        Ok(())
    }

    /// The port a downstream directed packet with `route` is for: `Some(0)` = the hub itself, `Some(n)` = downstream port n, `None` = the route string is ignored (depth not set).
    pub fn route_port(&self, route: u32) -> Option<usize> {
        let d = self.depth?;
        Some(((route >> (4 * u32::from(d))) & 0xf) as usize)
    }

    /// SetPortFeature (10.16.2.10) for `port` (1-based): PORT_POWER, PORT_RESET (Hot Reset of an enabled link), BH_PORT_RESET (Warm Reset). Other selectors are a request error.
    pub fn set_port_feature(&mut self, port: usize, feature: u8) -> Result<(), ()> {
        let p = self.ports.get_mut(port.wrapping_sub(1)).ok_or(())?;
        match feature {
            PORT_POWER => {
                p.powered = true;
                Ok(())
            }
            PORT_RESET if p.powered && matches!(p.mac.st, L::U0 | L::U1 | L::U2 | L::U3) => {
                p.reset = Reset::Hot;
                p.reset_seen_off_u0 = false;
                p.mac.request_recovery(true);
                Ok(())
            }
            BH_PORT_RESET if p.powered => {
                p.reset = Reset::Warm;
                p.reset_seen_off_u0 = false;
                p.mac.warm_reset();
                Ok(())
            }
            PORT_RESET | BH_PORT_RESET => Ok(()),
            _ => Err(()),
        }
    }

    /// ClearPortFeature (10.16.2.2): PORT_POWER and the change bits.
    pub fn clear_port_feature(&mut self, port: usize, feature: u8) -> Result<(), ()> {
        let p = self.ports.get_mut(port.wrapping_sub(1)).ok_or(())?;
        match feature {
            PORT_POWER => {
                p.powered = false;
                p.mac = Mac::new(Role::Down, p.timing.clone());
                p.connected = false;
                p.change = 0;
                p.reset = Reset::None;
                p.out.clear();
                Ok(())
            }
            C_PORT_CONNECTION => {
                p.change &= !PC_CONNECTION;
                Ok(())
            }
            C_PORT_RESET => {
                p.change &= !PC_RESET;
                Ok(())
            }
            C_BH_PORT_RESET => {
                p.change &= !PC_BH_RESET;
                Ok(())
            }
            C_PORT_LINK_STATE => {
                p.change &= !PC_LINK_STATE;
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// GetPortStatus (10.16.2.6): `(wPortStatus, wPortChange)`.
    pub fn get_port_status(&self, port: usize) -> Option<(u16, u16)> {
        let p = self.ports.get(port.checked_sub(1)?)?;
        Some((p.status(), p.change))
    }

    /// One tick of the upstream port (`rx` from the wire, `far_term` the host's receiver termination).
    pub fn tick_up(&mut self, rx: Item, far_term: bool, now_ps: u64) -> Item {
        let out = self.up.tick(rx, far_term);
        if self.up.stats.u0_entries != self.up_u0_seen {
            self.up_u0_seen = self.up.stats.u0_entries;
            self.up_cap_due = true;
        }
        if self.up_cap_due && self.up.in_u0() && self.up.tx_backlog() == 0 {
            self.up_cap_due = false;
            self.up_peer_cfg = false;
            self.up.send(Pkt::Lmp(Lmp::port_cap_gen(2, 0, self.up.splus())), None);
        }
        while let Some(p) = self.up.poll_rx() {
            match p.pkt {
                Pkt::Lmp(l) => {
                    if l.sub == LMP_PORT_CFG {
                        self.up.send(Pkt::Lmp(Lmp::port_cfg_resp(true)), None);
                    }
                }
                Pkt::Itp { ts, corr } => {
                    if !p.dl {
                        // regenerated for every downstream port in U0 (8.4.8.7): Delta (TxITP) from the link delay, Delta (RxITP), the time the ITP waited here and wHubDelay
                        let (bic, delta, corr) = (ts & 0x3fff, i64::from((ts >> 14) & 0x1fff), i64::from(corr));
                        let (wd, ld) = (self.w_hub_delay, self.link_delay);
                        for port in self.ports.iter_mut().filter(|p| p.mac.in_u0()) {
                            let (dt, ct) = ptm::hub_regenerate(ld, delta, 0, wd, corr);
                            port.out.push_front((Pkt::Itp { ts: bic | ((dt as u32 & 0x1fff) << 14), corr: ct as u16 }, None));
                        }
                        self.stats.itps += 1;
                    }
                    let _ = now_ps;
                }
                Pkt::Tp(t) => self.route_down(Pkt::Tp(t), t.route, None),
                Pkt::Dp(d) => {
                    let payload = p.dpp.map(|(b, _)| b);
                    self.route_down(Pkt::Dp(d), d.route, payload)
                }
            }
        }
        while self.up.tx_backlog() < 3 {
            match self.up_out.pop_front() {
                Some((p, d)) => {
                    self.up.send(p, d);
                }
                None => break,
            }
        }
        out
    }

    fn route_down(&mut self, pkt: Pkt, route: u32, payload: Option<Vec<u8>>) {
        match self.route_port(route) {
            Some(n) if n >= 1 && n <= self.ports.len() => {
                let p = &mut self.ports[n - 1];
                if p.mac.in_u0() {
                    p.out.push_back((pkt, payload));
                    self.stats.down_forwarded += 1;
                } else {
                    self.stats.dropped_unrouted += 1;
                }
            }
            _ => self.stats.dropped_unrouted += 1,
        }
    }

    /// One tick of downstream port `i` (0-based).
    pub fn tick_down(&mut self, i: usize, rx: Item, far_term: bool, _now_ps: u64) -> Item {
        if !self.ports[i].powered {
            return Item::Idle;
        }
        let p = &mut self.ports[i];
        let out = p.mac.tick(rx, far_term);
        // port status bookkeeping
        let st = p.mac.st;
        let pl = pls(st);
        let enabled = matches!(st, L::U0 | L::U1 | L::U2 | L::U3);
        if enabled && !p.connected {
            p.connected = true;
            p.change |= PC_CONNECTION;
        }
        if !enabled && p.connected && matches!(st, L::RxDetectQuiet | L::RxDetectActive | L::Inactive | L::Disabled) && p.reset == Reset::None {
            p.connected = false;
            p.change |= PC_CONNECTION;
        }
        if pl != p.last_pls {
            // a link state change the host did not ask for (Ux exit by the device, Recovery) is C_PORT_LINK_STATE (10.16.2.6.2 bit 6)
            if p.connected && p.reset == Reset::None && (pl == 0 && p.last_pls != 0 || pl == 8) {
                p.change |= PC_LINK_STATE;
            }
            p.last_pls = pl;
        }
        if p.reset != Reset::None {
            if !matches!(st, L::U0) {
                p.reset_seen_off_u0 = true;
            } else if p.reset_seen_off_u0 {
                p.change |= if p.reset == Reset::Hot { PC_RESET } else { PC_BH_RESET };
                p.reset = Reset::None;
            }
        }
        // the Port Capability exchange of a downstream facing port (7.5.4, 8.4.5): like the host
        if p.mac.stats.u0_entries != p.u0_seen {
            p.u0_seen = p.mac.stats.u0_entries;
            if p.u0_seen == 1 || p.cap_due {
                p.cap_due = false;
                p.out.push_back((Pkt::Lmp(Lmp::port_cap_gen(1, 0, p.mac.splus())), None));
            }
        }
        if p.mac.stats.warm_resets != p.warm_seen {
            p.warm_seen = p.mac.stats.warm_resets;
            p.peer_cap = false;
            p.cap_due = true;
        }
        let mut up_fwd: Vec<(Pkt, Option<Vec<u8>>)> = Vec::new();
        while let Some(r) = p.mac.poll_rx() {
            match r.pkt {
                Pkt::Lmp(l) => {
                    if l.sub == LMP_PORT_CAP && !p.peer_cap {
                        p.peer_cap = true;
                        p.out.push_back((Pkt::Lmp(Lmp::port_cfg_gen(p.mac.splus())), None));
                    }
                }
                Pkt::Itp { .. } => {}
                Pkt::Tp(t) => up_fwd.push((Pkt::Tp(t), None)),
                Pkt::Dp(d) => up_fwd.push((Pkt::Dp(d), r.dpp.map(|(b, _)| b))),
            }
        }
        while p.mac.tx_backlog() < 3 {
            match p.out.pop_front() {
                Some((pk, d)) => {
                    p.mac.send(pk, d);
                }
                None => break,
            }
        }
        for u in up_fwd {
            self.stats.up_forwarded += 1;
            self.up_out.push_back(u);
        }
        out
    }
}

/// Host, hub and one device behind it on one clock (every port at the Gen 1 tick): `host` -- `hub.up`, `hub.ports[0]` -- `dev`. Both links are recorded for the checker.
pub struct HubBench {
    pub host: crate::proto::Host,
    pub hub: Hub,
    pub dev: crate::proto::Device,
    pub down1: crate::sim::Tap,
    pub up1: crate::sim::Tap,
    pub down2: crate::sim::Tap,
    pub up2: crate::sim::Tap,
    w_h2u: crate::sim::Wire,
    w_u2h: crate::sim::Wire,
    w_d2v: crate::sim::Wire,
    w_v2d: crate::sim::Wire,
    pub t: u64,
    tick_ps: u64,
}

impl HubBench {
    /// `nports` downstream ports, the device on port `dev_port` (1-based).
    pub fn new(t: Timing, nports: usize) -> HubBench {
        let tick_ps = t.tick_ps;
        HubBench {
            host: crate::proto::Host::new(t.clone()),
            hub: Hub::new(nports, t.clone(), t.clone()),
            dev: crate::proto::Device::new(t),
            down1: Default::default(),
            up1: Default::default(),
            down2: Default::default(),
            up2: Default::default(),
            w_h2u: Default::default(),
            w_u2h: Default::default(),
            w_d2v: Default::default(),
            w_v2d: Default::default(),
            t: 0,
            tick_ps,
        }
    }

    /// One tick of every port (port 1 of the hub carries the device).
    pub fn tick(&mut self) {
        self.t += self.tick_ps;
        let t = self.t;
        let (hterm, uterm, pterm, dterm) = (self.host.mac.term_on, self.hub.up.term_on, self.hub.ports[0].mac.term_on, self.dev.mac.term_on);
        let h_in = self.w_u2h.sample(t);
        let u_in = self.w_h2u.sample(t);
        let p_in = self.w_v2d.sample(t);
        let d_in = self.w_d2v.sample(t);
        let to_hub = self.host.tick(h_in, uterm);
        self.w_h2u.put(to_hub, t, self.tick_ps);
        if to_hub != Item::Idle {
            self.down1.push(t, to_hub, self.tick_ps);
        }
        let to_host = self.hub.tick_up(u_in, hterm, t);
        self.w_u2h.put(to_host, t, self.tick_ps);
        if to_host != Item::Idle {
            self.up1.push(t, to_host, self.tick_ps);
        }
        for i in 1..self.hub.ports.len() {
            let _ = self.hub.tick_down(i, Item::Idle, false, t);
        }
        let to_dev = self.hub.tick_down(0, p_in, dterm, t);
        self.w_d2v.put(to_dev, t, self.tick_ps);
        if to_dev != Item::Idle {
            self.down2.push(t, to_dev, self.tick_ps);
        }
        let to_hub2 = self.dev.tick(d_in, pterm);
        self.w_v2d.put(to_hub2, t, self.tick_ps);
        if to_hub2 != Item::Idle {
            self.up2.push(t, to_hub2, self.tick_ps);
        }
    }

    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    pub fn run_until(&mut self, max: u64, mut f: impl FnMut(&HubBench) -> bool) -> bool {
        for _ in 0..max {
            if f(self) {
                return true;
            }
            self.tick();
        }
        f(self)
    }
}
