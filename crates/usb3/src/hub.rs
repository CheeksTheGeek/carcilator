// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB 3.2 hub (USB 3.2 chapter 10, 8.9): one upstream port (an upstream facing `Mac`), `n` downstream ports (downstream facing `Mac`s), the hub class port state of Tables
//! 10-9, 10-13, 10-14 (PORT_CONNECTION, PORT_ENABLE, PORT_RESET, PORT_LINK_STATE, PORT_POWER, C_PORT_CONNECTION, C_PORT_RESET, C_BH_PORT_RESET, C_PORT_LINK_STATE) and the
//! routing of downstream directed header packets by the route string (10.1.3.1: "The hub's upstream port shall be represented by port number zero while the downstream ports
//! shall begin with port number one"; the nibble of the 20-bit route string at `Hub Depth x 4` names the port; the hub ignores the route string until its depth is set), ITP
//! regeneration with the PTM rules of 8.4.8.7 (`ptm::hub_regenerate`).
//!
//! The hub controller has a default control pipe (endpoint 0, README 7.35): packets for the hub itself (route nibble 0, or any packet until the depth is set) are answered as a device
//! would, the hub class requests SET_HUB_DEPTH, GET_DESCRIPTOR(hub), GET_HUB_STATUS, GET_PORT_STATUS, SET_PORT_FEATURE and CLEAR_PORT_FEATURE (10.16.2) are executed from control
//! transfers; the method calls (`set_port_feature`, ...) remain the same operations without a host. A packet routed to a port whose link is in U1 / U2 wakes the link and is
//! marked deferred, a copy with the hub's depth goes upstream and the deferred packet downstream (10.9.4.4.1, Table 10-3); a packet that has to wait in the port queue is marked delayed;
//! DL and DF of a forwarded packet are never cleared (Table 8-2).
//!
//! **Defined here**: data packets are forwarded with their payload regenerated (a payload error is not propagated); the hub descriptor fields other than the port count are
//! fixed values; SuperSpeedPlus arbitration (10.8.6.4) is not modelled. Link layer and LTSSM of every port are the models of `mac.rs`.

use crate::hdr::*;
use crate::mac::*;
use crate::ptm;
use std::collections::VecDeque;

/// A packet queued for a port: the packet, its payload and the Deferred / Delayed / Hub Depth bits to send it with.
type Out = (Pkt, Option<Vec<u8>>, Mark);

/// Hub class requests (Table 10-7).
pub const REQ_GET_STATUS: u8 = 0;
pub const REQ_CLEAR_FEATURE: u8 = 1;
pub const REQ_SET_FEATURE: u8 = 3;
pub const REQ_GET_DESCRIPTOR: u8 = 6;
pub const REQ_SET_HUB_DEPTH: u8 = 12;
/// The SuperSpeed hub descriptor type (Table 10-3x, 10.15.2.1).
pub const DT_SS_HUB: u8 = 0x2a;

/// The SuperSpeed hub descriptor (10.15.2.1): length 12, type 2Ah, ports, wHubCharacteristics (individual power switching and over-current), bPwrOn2PwrGood, bHubContrCurrent,
/// bHubHdrDecLat, wHubDelay and the DeviceRemovable bitmap (defined here: every port removable).
pub fn hub_descriptor(nports: u8, w_hub_delay: u16) -> Vec<u8> {
    let mut v = vec![12, DT_SS_HUB, nports, 0x09, 0x00, 50, 0, 0];
    v.extend_from_slice(&w_hub_delay.to_le_bytes());
    v.extend_from_slice(&[0, 0]);
    v
}

/// The hub's device descriptor (defined here: 18 bytes, class 9, protocol 3, MaxPacketSize0 2^9).
pub fn hub_device_descriptor() -> Vec<u8> {
    vec![18, 1, 0x00, 0x03, 9, 0, 3, 9, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 0, 0, 0, 1]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CtlStage {
    Idle,
    DataIn,
    DataOut,
    Status,
}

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
    out: VecDeque<Out>,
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
    up_out: VecDeque<Out>,
    up_u0_seen: u32,
    up_cap_due: bool,
    up_peer_cfg: bool,
    pub stats: HubStats,
    /// wHubDelay (units, 8.4.8.7) and the LDM Link Delay of the hub's upstream link (units).
    pub w_hub_delay: i64,
    pub link_delay: i64,
    /// The hub controller's default control pipe: address (SET_ADDRESS takes effect after the status stage), stage, the setup packet, the data of the data stage, the configuration.
    pub addr: u8,
    pending_addr: Option<u8>,
    stage: CtlStage,
    ctl_setup: [u8; 8],
    ctl_data: Vec<u8>,
    pub config: u8,
}

#[derive(Clone, Debug, Default)]
pub struct HubStats {
    pub down_forwarded: u32,
    pub up_forwarded: u32,
    pub dropped_unrouted: u32,
    pub itps: u32,
    /// Deferred packets made (Table 10-3: a packet for a port in U1 / U2), packets marked delayed, class requests executed from control transfers.
    pub deferred: u32,
    pub delayed: u32,
    pub class_requests: u32,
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
            addr: 0,
            pending_addr: None,
            stage: CtlStage::Idle,
            ctl_setup: [0; 8],
            ctl_data: Vec::new(),
            config: 0,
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

    /// SetPortFeature(PORT_LINK_STATE) (10.16.2.10): a downstream port is directed to U1, U2 or U3 (`state` 1..3).
    pub fn set_port_link_state(&mut self, port: usize, state: u8) -> Result<(), ()> {
        let p = self.ports.get_mut(port.wrapping_sub(1)).ok_or(())?;
        match state {
            1..=3 if p.powered => {
                p.mac.request_ux([Ux::U1, Ux::U2, Ux::U3][usize::from(state) - 1]);
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// The hub class and standard requests the hub controller executes (10.16.2); `Some(data)` is the data stage of an IN request, `Err` a request error (STALL).
    fn class_request(&mut self, s: [u8; 8], out: &[u8]) -> Result<Vec<u8>, ()> {
        let (rt, req, wval, widx, wlen) = (s[0], s[1], u16::from_le_bytes([s[2], s[3]]), u16::from_le_bytes([s[4], s[5]]), usize::from(u16::from_le_bytes([s[6], s[7]])));
        let port = usize::from(widx & 0xff);
        let mut v = match (rt, req) {
            (0x00, 5) => {
                self.pending_addr = Some((wval & 0x7f) as u8);
                Vec::new()
            }
            (0x00, 9) => {
                self.config = wval as u8;
                Vec::new()
            }
            (0x80, REQ_GET_DESCRIPTOR) if wval >> 8 == 1 => hub_device_descriptor(),
            (0xa0, REQ_GET_DESCRIPTOR) if wval >> 8 == u16::from(DT_SS_HUB) => hub_descriptor(self.ports.len() as u8, self.w_hub_delay as u16),
            (0x20, REQ_SET_HUB_DEPTH) => {
                self.stats.class_requests += 1;
                self.set_hub_depth(wval as u8)?;
                Vec::new()
            }
            (0xa0, REQ_GET_STATUS) => vec![0; 4],
            (0xa3, REQ_GET_STATUS) => {
                self.stats.class_requests += 1;
                let (st, ch) = self.get_port_status(port).ok_or(())?;
                let mut v = st.to_le_bytes().to_vec();
                v.extend_from_slice(&ch.to_le_bytes());
                v
            }
            (0x23, REQ_SET_FEATURE) => {
                self.stats.class_requests += 1;
                if wval == u16::from(PORT_LINK_STATE) {
                    self.set_port_link_state(port, (widx >> 8) as u8)?;
                } else {
                    self.set_port_feature(port, wval as u8)?;
                }
                Vec::new()
            }
            (0x23, REQ_CLEAR_FEATURE) => {
                self.stats.class_requests += 1;
                self.clear_port_feature(port, wval as u8)?;
                Vec::new()
            }
            _ => return Err(()),
        };
        let _ = out;
        v.truncate(wlen);
        Ok(v)
    }

    /// A packet for the hub controller: the default control pipe (setup, data, status), answered as a device does (`proto::Device`).
    fn ctl_rx(&mut self, p: RxPkt) {
        let ack = |addr: u8, seq: u8, nump: u8, rty: bool| Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: 0, dir_in: false, seq, nump, rty, ..Default::default() });
        match p.pkt {
            Pkt::Tp(t) if t.addr == self.addr && t.ep == 0 => match t.sub {
                SUB_ACK if t.nump > 0 => {
                    if self.stage != CtlStage::DataIn {
                        if self.stage == CtlStage::Idle {
                            self.up.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }), None);
                        }
                        return;
                    }
                    let off = (usize::from(t.seq) * 512).min(self.ctl_data.len());
                    let end = (off + 512).min(self.ctl_data.len());
                    let chunk = self.ctl_data[off..end].to_vec();
                    let d = Dph { addr: self.addr, seq: t.seq, ep: 0, dir_in: false, len: chunk.len() as u16, ..Default::default() };
                    self.up.send(Pkt::Dp(d), Some(chunk));
                }
                SUB_STATUS => {
                    if self.stage == CtlStage::Idle {
                        self.up.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }), None);
                        return;
                    }
                    self.stage = CtlStage::Idle;
                    self.up.send(ack(self.addr, 1, 0, false), None);
                    if let Some(n) = self.pending_addr.take() {
                        self.addr = n;
                    }
                }
                _ => {}
            },
            Pkt::Dp(d) if d.addr == self.addr && d.ep == 0 => {
                let (data, bad) = p.dpp.unwrap_or((Vec::new(), true));
                if d.setup {
                    if bad || d.seq != 0 || data.len() != 8 {
                        self.up.send(ack(self.addr, 0, 1, true), None);
                        return;
                    }
                    self.ctl_setup.copy_from_slice(&data);
                    let (rt, wlen) = (data[0], u16::from_le_bytes([data[6], data[7]]));
                    self.ctl_data.clear();
                    let s = self.ctl_setup;
                    // an OUT data stage is executed when it is complete; a request without a data stage and an IN request at once
                    if wlen == 0 || rt & 0x80 != 0 {
                        match self.class_request(s, &[]) {
                            Ok(v) => self.ctl_data = v,
                            Err(()) => {
                                self.stage = CtlStage::Idle;
                                self.up.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }), None);
                                return;
                            }
                        }
                    }
                    self.stage = if wlen == 0 {
                        CtlStage::Status
                    } else if rt & 0x80 != 0 {
                        CtlStage::DataIn
                    } else {
                        CtlStage::DataOut
                    };
                    self.up.send(ack(self.addr, 1, 1, false), None);
                } else if self.stage == CtlStage::DataOut {
                    if bad {
                        self.up.send(ack(self.addr, d.seq, 1, true), None);
                    } else {
                        self.up.send(ack(self.addr, d.seq.wrapping_add(1) & 31, 1, false), None);
                    }
                }
            }
            _ => {}
        }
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
                            port.out.push_front((Pkt::Itp { ts: bic | ((dt as u32 & 0x1fff) << 14), corr: ct as u16 }, None, Mark::default()));
                        }
                        self.stats.itps += 1;
                    }
                    let _ = now_ps;
                }
                Pkt::Tp(t) => {
                    let (route, dl, df) = (t.route, p.dl, p.df);
                    self.route_down(p, Pkt::Tp(t), route, dl, df)
                }
                Pkt::Dp(d) => {
                    let (route, dl, df) = (d.route, p.dl, p.df);
                    self.route_down(p, Pkt::Dp(d), route, dl, df)
                }
            }
        }
        while self.up.tx_backlog() < 3 {
            match self.up_out.pop_front() {
                Some((p, d, m)) => {
                    self.up.send_marked(p, d, m);
                }
                None => break,
            }
        }
        out
    }

    /// A downstream directed packet (10.9.4.4.1, Table 10-3): to the hub controller when the route string names port 0 (or the depth is not set yet: "the hub shall ignore the route
    /// string"), to a downstream port otherwise. A port in U0 or Recovery queues it (marked delayed when the port's queue is not empty); a port in U1 / U2 is woken (the port's own
    /// link layer exits Ux for the queued packet), the packet is marked deferred and a copy with the hub's depth goes upstream; other states discard it.
    fn route_down(&mut self, rx: RxPkt, pkt: Pkt, route: u32, dl: bool, df: bool) {
        let to_hub = match self.route_port(route) {
            None | Some(0) => true,
            Some(_) => false,
        };
        if to_hub {
            self.ctl_rx(rx);
            return;
        }
        let n = self.route_port(route).unwrap_or(0);
        if n < 1 || n > self.ports.len() {
            self.stats.dropped_unrouted += 1;
            return;
        }
        let depth = self.depth.unwrap_or(0);
        let payload = rx.dpp.map(|(b, _)| b);
        let p = &mut self.ports[n - 1];
        match p.mac.st {
            L::U0 | L::RecActive | L::RecConfig | L::RecIdle => {
                let busy = p.mac.tx_backlog() > 0 || !p.out.is_empty();
                let mark = Mark { df, dl: dl || busy, depth: None };
                if busy && !dl {
                    self.stats.delayed += 1;
                }
                p.out.push_back((pkt, payload, mark));
                self.stats.down_forwarded += 1;
            }
            L::U1 | L::U2 => {
                // the deferred header packet is queued on the downstream port (its DPP is discarded) and a copy with the hub depth goes to the host, route string kept
                let was_deferred = df;
                let mark = Mark { df: true, dl, depth: Some(depth) };
                p.out.push_back((pkt, None, mark));
                self.stats.down_forwarded += 1;
                if !was_deferred {
                    self.stats.deferred += 1;
                    self.up_out.push_back((pkt, None, mark));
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
                p.out.push_back((Pkt::Lmp(Lmp::port_cap_gen(1, 0, p.mac.splus())), None, Mark::default()));
            }
        }
        if p.mac.stats.warm_resets != p.warm_seen {
            p.warm_seen = p.mac.stats.warm_resets;
            p.peer_cap = false;
            p.cap_due = true;
        }
        let mut up_fwd: Vec<Out> = Vec::new();
        while let Some(r) = p.mac.poll_rx() {
            match r.pkt {
                Pkt::Lmp(l) => {
                    if l.sub == LMP_PORT_CAP && !p.peer_cap {
                        p.peer_cap = true;
                        p.out.push_back((Pkt::Lmp(Lmp::port_cfg_gen(p.mac.splus())), None, Mark::default()));
                    }
                }
                Pkt::Itp { .. } => {}
                Pkt::Tp(t) => up_fwd.push((Pkt::Tp(t), None, Mark { df: r.df, dl: r.dl, depth: r.df.then_some(r.depth) })),
                Pkt::Dp(d) => up_fwd.push((Pkt::Dp(d), r.dpp.map(|(b, _)| b), Mark { df: r.df, dl: r.dl, depth: r.df.then_some(r.depth) })),
            }
        }
        while p.mac.tx_backlog() < 3 {
            match p.out.pop_front() {
                Some((pk, d, m)) => {
                    p.mac.send_marked(pk, d, m);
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
