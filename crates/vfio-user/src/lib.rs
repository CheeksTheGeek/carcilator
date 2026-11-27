// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pure-Rust vfio-user **server** library (QEMU `docs/interop/vfio-user.rst`, "vfio-user Protocol Specification").
//!
//! A simulator implements [`Device`] and owns a [`Server`]; the QEMU `vfio-user-pci` device (the client) then sees the
//! simulated RTL endpoint as a real PCI device. The server is single-threaded and polled: call [`Server::poll`] between
//! simulation steps. No external crates; the few libc calls needed live in [`sys`].

pub mod msg;
mod server;
pub mod sys;

pub use server::{Config, DmaRegionInfo, IrqType, LogRecord, Server};

/// VFIO PCI region indices as used by `DEVICE_GET_REGION_INFO` (section "VFIO_USER_DEVICE_GET_REGION_INFO"; the
/// numbering follows `VFIO_PCI_*_REGION_INDEX`).
pub mod region {
    /// BAR0..BAR5 are indices 0..=5.
    pub const BAR0: u32 = 0;
    pub const ROM: u32 = 6;
    pub const CONFIG: u32 = 7;
    pub const VGA: u32 = 8;
    /// Number of PCI regions reported by `DEVICE_GET_INFO`.
    pub const COUNT: u32 = 9;
}

/// Outcome of a device region read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStatus {
    /// `data` has been filled in; the server replies now.
    Done,
    /// The device does not have the data yet; the server withholds the reply until
    /// [`Server::complete_read`] is called with the same message id.
    Deferred,
}

/// The simulated PCI endpoint. All offsets are relative to the start of the region.
pub trait Device {
    /// Config-space read (region 7).
    fn config_read(&mut self, offset: u64, data: &mut [u8]);
    /// Config-space write (region 7).
    fn config_write(&mut self, offset: u64, data: &[u8]);
    /// Config-space read that may be answered later (the server calls this one, not [`Device::config_read`]). The default
    /// answers immediately through `config_read`; a device that must consult hardware overrides it and returns
    /// [`ReadStatus::Deferred`], completing with [`Server::complete_read`] using the same `msg_id`.
    fn config_read_deferrable(&mut self, offset: u64, data: &mut [u8], msg_id: u16) -> ReadStatus {
        let _ = msg_id;
        self.config_read(offset, data);
        ReadStatus::Done
    }
    /// Read of a BAR/ROM/VGA region (`bar` is the vfio region index: 0-5 BARs, 6 ROM, 8 VGA). `msg_id` identifies the
    /// request for deferral; return [`ReadStatus::Deferred`] to answer later via [`Server::complete_read`].
    fn bar_read(&mut self, bar: u32, offset: u64, data: &mut [u8], msg_id: u16) -> ReadStatus;
    /// Write of a BAR/ROM/VGA region.
    fn bar_write(&mut self, bar: u32, offset: u64, data: &[u8]);
    /// `VFIO_USER_DEVICE_RESET`.
    fn reset(&mut self);
}
