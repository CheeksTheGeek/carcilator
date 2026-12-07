// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The interface between the Transport Layer of a USB4 Port and whatever sits below it: the Logical Layer (`usb4-ll`, another crate) or the direct connection of this crate.
//! Documented in `docs/ref/usb4/README.md` section 4. The stream is one Transport Layer Packet at a time as DWs (header first, `Tlp::to_dws`); the transmitter side is
//! PULL (the Logical Layer asks for the next packet and sends Idle when there is none, 5.1.3.3.1), the receiver side is PUSH with the arrival time. Link state goes up, requests
//! go down; time synchronization crosses as Time Sync Notification Ordered Sets with their time stamps (7.2), because the handshakes ride on ordered sets, not on packets.

use crate::router::{Ps, Router};
use crate::tlp::Tlp;

/// CLx Low Power states (4.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clx {
    Cl0s,
    Cl1,
    Cl2,
}

/// Link state as Table 5-11 distinguishes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Transmitter not in CL0 / the Link is training or down: no Transport Layer Packets cross.
    Inactive,
    /// CL0.
    Active,
    LowPower(Clx),
}

/// Link generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen {
    Gen2,
    Gen3,
    Gen4,
}

/// What the Transport Layer needs to know about the Link (Table 5-12 gap rule, Lane Adapter capability fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkInfo {
    pub generation: Gen,
    /// Lanes in use: 1 (single-lane), 2 (symmetric / aggregated) or 3 (asymmetric).
    pub lanes: u8,
    pub rs_fec: bool,
}

/// Events from the Logical Layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// A Router is detected on the Port (Plugged).
    Plug,
    Unplug,
    /// The Link reached CL0 with these parameters (a Lane 0 Adapter then sends the first Credit Grant Record for HopID 0).
    Cl0(LinkInfo),
    State(LinkState),
    /// Gen 4 Link Recovery completed (a LINK_RECOVERY Notification follows, 4.4.7).
    RecoveryDone,
}

/// Requests from the Transport Layer to the Logical Layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowerRequest {
    /// Leave a Low Power state: a packet is waiting (Table 5-11).
    Wake,
    /// Uncorrectable HEC error on a Gen 2 / Gen 3 Link: enter the Training state (5.1.2.1.1).
    Retrain,
    /// Uncorrectable HEC error on a Gen 4 Link: initiate Gen 4 Link Recovery.
    Gen4Recovery,
    /// Downstream Port Reset: drive SBTX low (6.9).
    Disconnect,
    /// Assert (true) or withdraw an objection to CLx entry (TMU handshakes, PM Packets).
    ObjectClx(bool),
}

/// Kind of a Time Sync Notification Ordered Set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tsnos {
    DelayRequest,
    DelayResponse,
}

/// The Transport Layer as the Logical Layer drives it.
pub trait TransportPort {
    /// The next packet to transmit at time `now` as DWs; `None` means the Logical Layer sends an Idle Packet.
    fn tx_pull(&mut self, now: Ps) -> Option<Vec<u32>>;
    /// One packet received from the Logical Layer (the header may be corrupt: the Transport Layer checks the HEC).
    fn rx_push(&mut self, now: Ps, dws: &[u32]);
    fn link_event(&mut self, now: Ps, ev: LinkEvent);
    /// The next request for the Logical Layer, if any.
    fn lower_request(&mut self) -> Option<LowerRequest>;
    /// A Time Sync Notification Ordered Set was received; `stamp` is the Local Time at the Time Stamp Point (7.2) and `symbols_delay` the Gen 4 Symbols Delay (0 for Gen 2 / 3).
    fn tsnos_rx(&mut self, now: Ps, kind: Tsnos, stamp: u128, symbols_delay: u16);
}

/// The Logical Layer as the Transport Layer sees it (implemented by `usb4-ll`, or by `Direct`).
pub trait LogicalPort {
    fn state(&self) -> LinkState;
    fn info(&self) -> LinkInfo;
    /// Send a Time Sync Notification Ordered Set; returns the Local Time stamp point.
    fn tsnos_tx(&mut self, now: Ps, kind: Tsnos) -> u128;
}

/// One Lane 0 Adapter of a `Router` seen as a `TransportPort`.
pub struct RouterPort<'a> {
    pub router: &'a mut Router,
    pub adapter: u8,
    pub requests: Vec<LowerRequest>,
    /// The Router has asked the Logical Layer not to enter CL1 / CL2 (a Transport Layer Packet is queued, 4.2.1.6.3): what was last sent as `ObjectClx`.
    pub objecting: bool,
}

impl TransportPort for RouterPort<'_> {
    fn tx_pull(&mut self, now: Ps) -> Option<Vec<u32>> {
        self.router.tick(now);
        self.router.poll_tx(self.adapter, now).map(|t| t.to_dws())
    }

    fn rx_push(&mut self, now: Ps, dws: &[u32]) {
        let before = self.router.stats.hec_dropped;
        self.router.rx_dws(self.adapter, dws, now);
        if self.router.stats.hec_dropped != before {
            self.requests.push(LowerRequest::Retrain);
        }
    }

    fn link_event(&mut self, now: Ps, ev: LinkEvent) {
        match ev {
            LinkEvent::Cl0(_) => self.router.link_event(self.adapter, true, now),
            LinkEvent::Unplug | LinkEvent::State(LinkState::Inactive) => self.router.link_event(self.adapter, false, now),
            LinkEvent::State(LinkState::LowPower(_)) => self.router.set_low_power(self.adapter, true, now),
            LinkEvent::State(LinkState::Active) => self.router.set_low_power(self.adapter, false, now),
            _ => {}
        }
    }

    fn lower_request(&mut self) -> Option<LowerRequest> {
        // an Adapter that holds a packet objects to a Low Power state until it is sent (4.2.1.6.3, note after the request rules)
        if let Some(i) = self.router.pending_disconnect.iter().position(|&a| a == self.adapter) {
            self.router.pending_disconnect.remove(i);
            self.requests.push(LowerRequest::Disconnect);
        }
        let busy = !self.router.idle();
        if busy != self.objecting {
            self.objecting = busy;
            self.requests.push(LowerRequest::ObjectClx(busy));
        }
        if self.requests.is_empty() { None } else { Some(self.requests.remove(0)) }
    }

    fn tsnos_rx(&mut self, _now: Ps, _kind: Tsnos, _stamp: u128, _symbols_delay: u16) {}
}

/// The direct connection: two ports joined with zero latency. `pump` moves at most one packet in each direction.
pub struct Direct;

impl Direct {
    pub fn pump(a: &mut impl TransportPort, b: &mut impl TransportPort, now: Ps) -> bool {
        let mut moved = false;
        if let Some(d) = a.tx_pull(now) {
            b.rx_push(now, &d);
            moved = true;
        }
        if let Some(d) = b.tx_pull(now) {
            a.rx_push(now, &d);
            moved = true;
        }
        moved
    }
}

/// Convenience for tests: the Idle Packet a Logical Layer sends when `tx_pull` returns `None`.
pub fn idle_dws() -> Vec<u32> {
    Tlp::idle().to_dws()
}
