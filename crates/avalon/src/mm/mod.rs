// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon-MM: interface configuration (the interface properties of Avalon spec 3.3), the per-cycle signal bundles, the checker, the Host and the Agent.

pub mod agent;
pub mod check;
pub mod harness;
pub mod host;

pub use agent::*;
pub use check::*;
pub use host::*;

/// `response` encodings (Avalon 3.2).
pub const RESP_OKAY: u8 = 0;
pub const RESP_RESERVED: u8 = 1;
pub const RESP_SLVERR: u8 = 2;
pub const RESP_DECODEERROR: u8 = 3;

/// Interface configuration: the signal roles present and the interface properties (Avalon 3.2, 3.3).
#[derive(Clone, Debug)]
pub struct AvmCfg {
    /// Data width in bytes (1, 2, 4, .. 128).
    pub data_bytes: usize,
    /// Width of `address` (word addresses).
    pub addr_bits: u32,
    /// Width of `burstcount` (0 = no bursts); the longest burst is `2^(burst_bits - 1)`.
    pub burst_bits: u32,
    /// `waitrequest` present.
    pub waitrequest: bool,
    /// `waitrequestAllowance`.
    pub allowance: u32,
    /// `readdatavalid` present (variable latency); otherwise reads are fixed latency `read_latency`.
    pub rdv: bool,
    /// Fixed read latency in cycles (>= 1; used when `rdv` is false).
    pub read_latency: u32,
    /// `writeresponsevalid` present.
    pub wrv: bool,
    /// `response` present.
    pub response: bool,
    pub byteenable: bool,
    pub lock: bool,
    pub beginburst: bool,
    /// `constantBurstBehavior`.
    pub constant_burst: bool,
    /// `burstOnBurstBoundariesOnly`.
    pub burst_boundary: bool,
    /// `minimumResponseLatency` (>= 1).
    pub min_resp_latency: u32,
    /// `maximumPendingReadTransactions`.
    pub max_pending_reads: u32,
    /// `maximumPendingWriteTransactions` (0 = unlimited when no write responses).
    pub max_pending_writes: u32,
    /// `linewrapBursts` (AV 3.5.5.3): a burst that reaches its burst boundary wraps back to the previous boundary, so a burst of `n` words (a power
    /// of two) starting at word `a` visits `a, a + 1, ..` inside the `n`-word aligned line of `a` and the requested word comes first.
    pub linewrap: bool,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl AvmCfg {
    pub fn new(data_bytes: usize) -> Self {
        AvmCfg {
            data_bytes,
            addr_bits: 16,
            burst_bits: 0,
            waitrequest: true,
            allowance: 0,
            rdv: true,
            read_latency: 1,
            wrv: false,
            response: false,
            byteenable: true,
            lock: false,
            beginburst: false,
            constant_burst: false,
            burst_boundary: false,
            min_resp_latency: 1,
            max_pending_reads: 4,
            max_pending_writes: 0,
            linewrap: false,
            timeout: 0,
        }
    }
    /// Word address of beat `i` of a burst of `n` words that starts at word `start`.
    pub fn beat_addr(&self, start: u64, n: u32, i: u64) -> u64 {
        if self.linewrap && n > 1 && n.is_power_of_two() {
            let m = u64::from(n) - 1;
            (start & !m) | ((start + i) & m)
        } else {
            start + i
        }
    }
    /// The longest legal burst in words.
    pub fn max_burst(&self) -> u32 {
        if self.burst_bits == 0 { 1 } else { 1 << (self.burst_bits - 1) }
    }
    pub fn be_mask(&self) -> u128 {
        if self.data_bytes >= 128 { u128::MAX } else { (1u128 << self.data_bytes) - 1 }
    }
}

/// The signals the Host drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvM {
    pub read: bool,
    pub write: bool,
    pub address: u64,
    pub byteenable: u128,
    pub writedata: Vec<u8>,
    pub burstcount: u32,
    pub beginbursttransfer: bool,
    pub lock: bool,
}

/// The signals the Agent drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvS {
    pub waitrequest: bool,
    pub readdata: Vec<u8>,
    pub readdatavalid: bool,
    pub writeresponsevalid: bool,
    pub response: u8,
}

/// X/Z flags (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AvXf {
    pub read: bool,
    pub write: bool,
    /// address, byteenable, burstcount, lock, beginbursttransfer
    pub ctl: bool,
    pub writedata: bool,
    pub waitrequest: bool,
    pub rdv: bool,
    pub wrv: bool,
    pub readdata: bool,
    pub response: bool,
}
