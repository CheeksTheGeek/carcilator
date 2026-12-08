// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The user port of the Agilex 5 (UG-817467, Tables 37-42) and Agilex 7 M-Series (UG-772538, Tables 26-31) EMIF IPs, DDR4 and DDR5: a 256-bit AXI4 slave
//! (`front::Front`) over a 32-byte-beat word backend (`back`): the DDR4 MIG-shaped controller of `ddr4-mig` or the DDR5 controller of `ddr5-mc`.
//! The port monitor (`chk::Monitor`) checks the pins against the rules of `rules` (ids `AGX5-*` and `AGX7M-*`); `fault` holds one knob per rule.
//!
//! Width note ("defined here"): the guides' 256-bit port is an x32 DDR4 channel (BL8 = 32 bytes) or an x16 DDR5 channel (BL16 = 32 bytes). `ddr4-dfi` models
//! 8 or 9 byte lanes only, so the DDR4 channel here is x64 with a 64-byte word, and a 32-byte beat is one half of it (byte mask for the other half).
//! DDR5 is x16: one BL16 burst is exactly one beat; the LPDDR5 backend (`back::Lpddr5Back`, `lpddr5-mc`, BG / 16B architectures) likewise (the LPDDR5 port-exact shells are not generated yet). ECC (the guides' mailbox ECC error buffer, x32+ECC) is not modelled.

pub mod avl_bench;
pub mod avl_chk;
pub mod avl_front;
pub mod avl_rules;
pub mod back;
pub mod bench;
pub mod chk;
pub mod fault;
pub mod front;
pub mod traffic;
pub mod rules;

pub use fault::{Fault, MFault};
pub use rules::Rule;

/// Bytes of one 256-bit beat.
pub const BEAT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Agx5,
    Agx7M,
}

impl Family {
    pub fn prefix(self) -> &'static str {
        match self {
            Family::Agx5 => "AGX5",
            Family::Agx7M => "AGX7M",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub family: Family,
    /// Agilex 5 Table 12: narrow read transfers supported (non-lockstep primary controller of an OPN that is not one of the two listed). Unused on the M-Series.
    pub narrow_read: bool,
    pub fault: Fault,
}

impl Cfg {
    pub fn new(family: Family) -> Cfg {
        Cfg { family, narrow_read: true, fault: Fault::None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AxiIn {
    pub awvalid: bool,
    pub awid: u32,
    pub awaddr: u64,
    pub awlen: u8,
    pub awsize: u8,
    pub awburst: u8,
    pub awlock: u8,
    pub awqos: u8,
    pub awuser: u16,
    pub wvalid: bool,
    pub wdata: [u8; BEAT],
    pub wstrb: u32,
    pub wlast: bool,
    pub bready: bool,
    pub arvalid: bool,
    pub arid: u32,
    pub araddr: u64,
    pub arlen: u8,
    pub arsize: u8,
    pub arburst: u8,
    pub arlock: u8,
    pub arqos: u8,
    pub aruser: u16,
    pub rready: bool,
}

impl Default for AxiIn {
    fn default() -> AxiIn {
        AxiIn {
            awvalid: false,
            awid: 0,
            awaddr: 0,
            awlen: 0,
            awsize: 5,
            awburst: 1,
            awlock: 0,
            awqos: 0,
            awuser: 0,
            wvalid: false,
            wdata: [0; BEAT],
            wstrb: 0,
            wlast: false,
            bready: false,
            arvalid: false,
            arid: 0,
            araddr: 0,
            arlen: 0,
            arsize: 5,
            arburst: 1,
            arlock: 0,
            arqos: 0,
            aruser: 0,
            rready: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AxiOut {
    /// The reset output: calibration complete / controllers ready (`s0_axi4_reset_n`, `usr_rst_n`; high = ready).
    pub cal: bool,
    pub awready: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub bid: u32,
    pub bresp: u8,
    pub arready: bool,
    pub rvalid: bool,
    pub rid: u32,
    pub rdata: [u8; BEAT],
    pub rresp: u8,
    pub rlast: bool,
}

pub const OKAY: u8 = 0;
pub const EXOKAY: u8 = 1;
pub const SLVERR: u8 = 2;
pub const DECERR: u8 = 3;

pub const FIXED: u8 = 0;
pub const INCR: u8 = 1;
pub const WRAP: u8 = 2;

/// Byte addresses of the beats of an AXI4 burst (IHI0022 A3.4.1): FIXED repeats the start address, INCR walks aligned addresses after the first beat, WRAP walks
/// the container of `size * (len + 1)` bytes.
pub fn beat_addrs(addr: u64, len: u8, size: u8, burst: u8) -> Vec<u64> {
    let n = len as u64 + 1;
    let sz = 1u64 << size.min(6);
    let mut v = Vec::with_capacity(n as usize);
    match burst {
        FIXED => v.resize(n as usize, addr),
        WRAP => {
            let total = sz * n;
            let lo = (addr / total) * total;
            let mut a = addr;
            for _ in 0..n {
                v.push(a);
                a += sz;
                if a >= lo + total {
                    a = lo;
                }
            }
        }
        _ => {
            let mut a = addr;
            v.push(a);
            a = (a / sz) * sz;
            for _ in 1..n {
                a += sz;
                v.push(a);
            }
        }
    }
    v
}

/// The byte lanes (low, high exclusive) of a 32-byte beat that a transfer of `size` at beat `k` of `addr` uses.
pub fn lanes(addr: u64, size: u8, k: usize) -> (usize, usize) {
    let sz = 1usize << size.min(5);
    let off = (addr % BEAT as u64) as usize;
    let lo = if k == 0 { off } else { off / sz * sz };
    (lo, (off / sz + 1) * sz)
}
