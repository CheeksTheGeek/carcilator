// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transfer-level port the class drivers are written against, and the events the class checkers consume.
//!
//! A class driver is `async` code over a [`Pipe`]. Backends: the in-memory pipe to a device model ([`crate::dev::LoopPipe`]), the
//! USB 2.0 host model of the `usb` crate ([`crate::h2::H2`], which also runs on the UTMI PHY of the Carcilator foreign module), and
//! the checking wrapper [`crate::mon::Checked`], which records every transfer as an [`Ev`] for the class checkers.

use crate::Ps;
use usb::desc::Setup;
pub use usb::xfer::{PktEnd, PktRec};

/// Bus speed as the class layer sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rate {
    Ls,
    Fs,
    Hs,
    /// SuperSpeed and above.
    Ss,
}

/// Why a transfer failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XErr {
    Stall,
    /// No (valid) response after the retries of the host controller.
    Timeout,
    /// The endpoint kept answering NAK (nothing to transfer yet).
    Nak,
    Proto(String),
}

pub type R<T> = Result<T, XErr>;

/// The host controller as a class driver sees it: whole transfers, not packets.
#[allow(async_fn_in_trait)]
pub trait Pipe {
    /// Time in ps (0 on a pipe without a clock).
    fn now(&self) -> Ps;
    fn rate(&self) -> Rate;
    /// The configuration descriptor set read at enumeration (all of it).
    fn config(&self) -> Vec<u8>;
    /// The device descriptor read at enumeration.
    fn device(&self) -> Vec<u8>;
    /// A control transfer on the default pipe: setup, data stage (`out` for host-to-device), status.
    async fn control(&mut self, s: Setup, out: &[u8]) -> R<Vec<u8>>;
    /// Bulk OUT of `data` on endpoint `ep` (number, direction bit ignored), stream `sid` (0: none); `zlp`: a zero-length packet
    /// ends a transfer that is a multiple of the packet size.
    async fn bulk_out(&mut self, ep: u8, sid: u16, data: &[u8], zlp: bool) -> R<()>;
    /// Bulk IN: packets until a short packet or `max` bytes.
    async fn bulk_in(&mut self, ep: u8, sid: u16, max: usize) -> R<Vec<u8>>;
    /// One interrupt IN poll (`Err(Nak)`: nothing to report).
    async fn int_in(&mut self, ep: u8) -> R<Vec<u8>>;
    /// One isochronous OUT transaction (one service interval).
    async fn iso_out(&mut self, ep: u8, data: &[u8]) -> R<()>;
    /// One isochronous IN transaction: `None` when nothing came back.
    async fn iso_in(&mut self, ep: u8) -> R<Option<Vec<u8>>>;
    /// SET_INTERFACE; the endpoints of the interface get their data toggles reset.
    async fn set_interface(&mut self, iface: u8, alt: u8) -> R<()>;
    /// CLEAR_FEATURE(ENDPOINT_HALT) on endpoint address `ep` (bit 7 = IN).
    async fn clear_halt(&mut self, ep: u8) -> R<()>;
    /// Let `ps` pass (SOFs and idle on a bus; time advances in a device model).
    async fn wait(&mut self, ps: Ps);
    /// The data packets of the transactions since the last call (a pipe on a bus that sees packets; the in-memory pipe has none).
    fn take_pkts(&mut self) -> Vec<PktRec> {
        Vec::new()
    }
}

/// What a checker observes of one transfer: the request and what actually happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// The configuration descriptor set the host read (the checkers derive the interfaces from it).
    Config(Vec<u8>),
    /// The device descriptor the host read.
    Device(Vec<u8>),
    /// The speed the bus runs at.
    Rate(Rate),
    Ctl { s: Setup, out: Vec<u8>, res: R<Vec<u8>> },
    BulkOut { ep: u8, sid: u16, data: Vec<u8>, zlp: bool, res: R<()> },
    BulkIn { ep: u8, sid: u16, max: usize, res: R<Vec<u8>> },
    IntIn { ep: u8, res: R<Vec<u8>> },
    IsoOut { ep: u8, data: Vec<u8> },
    IsoIn { ep: u8, res: Option<Vec<u8>> },
    SetIf { iface: u8, alt: u8, res: R<()> },
    ClearHalt { ep: u8, res: R<()> },
    /// Idle time passed (class timeouts).
    Wait { ps: Ps },
    /// The data packets of the transfer that was just recorded (packet level: short packets, zero-length packets, NAKs, sizes per
    /// (micro)frame).
    Pkts(Vec<PktRec>),
}

/// Setup builders for the class requests (bmRequestType: bit 7 direction, bits 6..5 type = class, bits 4..0 recipient).
pub fn class_if_out(req: u8, value: u16, iface: u16, len: u16) -> Setup {
    Setup::new(0x21, req, value, iface, len)
}
pub fn class_if_in(req: u8, value: u16, iface: u16, len: u16) -> Setup {
    Setup::new(0xA1, req, value, iface, len)
}
pub fn class_ep_out(req: u8, value: u16, ep: u16, len: u16) -> Setup {
    Setup::new(0x22, req, value, ep, len)
}
pub fn class_ep_in(req: u8, value: u16, ep: u16, len: u16) -> Setup {
    Setup::new(0xA2, req, value, ep, len)
}
