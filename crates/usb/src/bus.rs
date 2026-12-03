// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host controller's view of the bus: an async port. The host model is straight-line `async` code (PLAN.md D6); a bus
//! implementation either completes every call at once (the model-to-model [`crate::link::LineBus`]) or returns `Pending` until
//! the simulator has advanced far enough (the UTMI PHY of `crate::utmi`, polled once per clock).

use crate::Ps;
use crate::line::{Line, Speed, TxOpts};
use crate::pkt::Parsed;

/// A packet (or defect) the host wants on the wire.
#[derive(Clone, Debug)]
pub struct TxReq {
    /// PID first (`Packet::to_bytes`), or arbitrary bytes for defects.
    pub bytes: Vec<u8>,
    /// Bit times to leave after the end of the previous packet on the bus.
    pub gap_bits: f64,
    pub opts: TxOpts,
    pub note: String,
}

/// A packet the host received.
#[derive(Clone, Debug)]
pub struct RxMsg {
    pub parsed: Parsed,
    pub bytes: Vec<u8>,
    pub sop: Ps,
    pub end: Ps,
    /// Line coding defects (stuff error, bad SYNC, partial byte): the packet is ignored.
    pub line_error: bool,
}

/// The bus as the host sees it.
#[allow(async_fn_in_trait)]
pub trait Bus {
    /// Current time in ps.
    fn now(&self) -> Ps;
    fn speed(&self) -> Speed;
    /// Send a packet; returns the time its EOP ended.
    async fn send(&mut self, req: TxReq) -> Ps;
    /// Wait for a packet that starts before `timeout_bits` bit times after the end of the host's last packet.
    async fn recv(&mut self, timeout_bits: f64) -> Option<RxMsg>;
    /// Wait for the line to be idle for `bits` bit times after the last activity (the false-EOP wait of 8.7.3).
    async fn idle_bits(&mut self, bits: f64);
    async fn sleep_until(&mut self, t: Ps);
    /// Drive the line (reset, chirp, resume): `Idle` releases it.
    async fn drive(&mut self, st: Line);
    /// Drive SE0 as the end of resume signalling (a low-speed EOP): unlike `drive(Se0)` this is not a bus reset.
    async fn drive_resume_eop(&mut self);
    /// The line state the host sees now.
    fn line(&self) -> Line;
    /// Wait for the next change of the resolved line state, at most until `t`.
    async fn line_change(&mut self, t: Ps) -> Option<Line>;
    /// The speed after reset negotiation.
    async fn set_speed(&mut self, s: Speed);
    /// Hand violations found outside the bus (the host's transfer log, [`crate::xfer::check`]) to the bus's checker.
    fn report(&mut self, _v: Vec<periph::Violation<crate::Rule>>) {}
}
