// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interface configuration and the per-cycle signal bundles shared by the checker and the models.
//!
//! One cycle contract: a model's registered drive for the coming cycle is a [`MgrSig`] / [`SubSig`] value; the checker is
//! shown both ([`crate::check::Checker::sample`]) at the edge that ends that cycle, and each model's `clock` consumes the
//! other side's value at the same edge and computes its next drive.

/// Interface class (`docs/ref/axi/signals.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Axi3,
    Axi4,
    Axi5,
    Axi4Lite,
    Axi5Lite,
}

impl Proto {
    /// AXI4-Lite or AXI5-Lite.
    pub fn lite(self) -> bool {
        matches!(self, Proto::Axi4Lite | Proto::Axi5Lite)
    }
    /// AXI4 or later full interface, or any Lite (the write-response dependency of AXI4).
    pub fn axi4plus(self) -> bool {
        !matches!(self, Proto::Axi3)
    }
}

/// `AxBURST` encodings (H Table A3-3).
pub const FIXED: u8 = 0;
pub const INCR: u8 = 1;
pub const WRAP: u8 = 2;

/// `AxRESP` encodings (H Table A3-5).
pub const OKAY: u8 = 0;
pub const EXOKAY: u8 = 1;
pub const SLVERR: u8 = 2;
pub const DECERR: u8 = 3;

/// Interface configuration (the properties of `docs/ref/axi/signals.md`).
#[derive(Clone, Debug)]
pub struct Cfg {
    pub proto: Proto,
    /// Data bus width in bytes (1..=128; AXI4-Lite 4 or 8).
    pub data_bytes: usize,
    pub id_bits: u32,
    pub addr_bits: u32,
    /// Read data from different IDs may interleave (false = `Read_Interleaving_Disabled`, AXI5, rule R-4).
    pub read_interleave: bool,
    /// AXI3: number of write transactions whose data may be interleaved (1 = none).
    pub write_interleave_depth: u32,
    /// AXI5 unique-ID indicator signals present.
    pub unique_id: bool,
    /// AXI5 atomics (`AWATOP`) present.
    pub atomics: bool,
    /// `Max_Transaction_Bytes` (AXI5): 64..=4096.
    pub max_txn_bytes: u32,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl Cfg {
    pub fn new(proto: Proto, data_bytes: usize) -> Self {
        Cfg {
            proto,
            data_bytes,
            id_bits: if matches!(proto, Proto::Axi4Lite) { 0 } else { 4 },
            addr_bits: 32,
            read_interleave: true,
            write_interleave_depth: 1,
            unique_id: false,
            atomics: matches!(proto, Proto::Axi5),
            max_txn_bytes: 4096,
            timeout: 0,
        }
    }
    pub fn axi3(data_bytes: usize) -> Self {
        Self::new(Proto::Axi3, data_bytes)
    }
    pub fn axi4(data_bytes: usize) -> Self {
        Self::new(Proto::Axi4, data_bytes)
    }
    pub fn axi5(data_bytes: usize) -> Self {
        Self::new(Proto::Axi5, data_bytes)
    }
    pub fn lite(data_bytes: usize) -> Self {
        Self::new(Proto::Axi4Lite, data_bytes)
    }
    pub fn id_mask(&self) -> u32 {
        if self.id_bits >= 32 { u32::MAX } else { (1u32 << self.id_bits) - 1 }
    }
    /// Bit mask of one write strobe per data byte.
    pub fn strb_mask(&self) -> u128 {
        if self.data_bytes >= 128 { u128::MAX } else { (1u128 << self.data_bytes) - 1 }
    }
    /// log2(data_bytes).
    pub fn full_size(&self) -> u8 {
        self.data_bytes.trailing_zeros() as u8
    }
    /// The maximum legal `AxLEN` field value for an INCR burst.
    pub fn max_incr_len(&self) -> u32 {
        if self.proto == Proto::Axi3 { 16 } else { 256 }
    }
}

/// A request on AW or AR.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Req {
    pub id: u32,
    pub addr: u64,
    /// `AxLEN` (beats - 1).
    pub len: u8,
    /// `AxSIZE`.
    pub size: u8,
    pub burst: u8,
    /// `AxLOCK` (AXI3 2 bits; AXI4+ bit 0).
    pub lock: u8,
    pub cache: u8,
    pub prot: u8,
    pub qos: u8,
    pub region: u8,
    pub user: u64,
    /// `AWATOP` (AW only).
    pub atop: u8,
    /// `AxIDUNQ`.
    pub idunq: bool,
}

impl Req {
    pub fn beats(&self) -> u32 {
        u32::from(self.len) + 1
    }
    pub fn bytes_per_beat(&self) -> u64 {
        1u64 << self.size.min(7)
    }
}

/// A write data beat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WBeat {
    /// `WID` (AXI3 only).
    pub id: u32,
    pub data: Vec<u8>,
    pub strb: u128,
    pub last: bool,
    pub user: u64,
}

/// A write response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BResp {
    pub id: u32,
    pub resp: u8,
    pub user: u64,
    pub idunq: bool,
}

/// A read data beat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RBeat {
    pub id: u32,
    pub data: Vec<u8>,
    pub resp: u8,
    pub last: bool,
    pub user: u64,
    pub idunq: bool,
}

/// The signals the Manager drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MgrSig {
    pub awvalid: bool,
    pub aw: Req,
    pub wvalid: bool,
    pub w: WBeat,
    pub bready: bool,
    pub arvalid: bool,
    pub ar: Req,
    pub rready: bool,
}

/// The signals the Subordinate drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubSig {
    pub awready: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub b: BResp,
    pub arready: bool,
    pub rvalid: bool,
    pub r: RBeat,
}

/// Which signals of one channel carry X/Z this cycle (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XChan {
    pub valid: bool,
    pub ready: bool,
    /// control payload (ID, ADDR, LEN, ..., RESP, LAST, STRB).
    pub ctl: bool,
    /// data bytes of active lanes.
    pub data: bool,
}

/// X/Z flags of the five channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Xf {
    pub aw: XChan,
    pub w: XChan,
    pub b: XChan,
    pub ar: XChan,
    pub r: XChan,
}

/// The five channels (for violation reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Chan {
    Aw,
    W,
    B,
    Ar,
    R,
}

impl Chan {
    pub const ALL: [Chan; 5] = [Chan::Aw, Chan::W, Chan::B, Chan::Ar, Chan::R];
}

/// Tiny deterministic generator (xorshift64*), the source of every random choice in the models.
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        (self.next_u64() >> 11) % n.max(1)
    }
    /// True with probability `pct`/100.
    pub fn pct(&mut self, pct: u32) -> bool {
        self.below(100) < u64::from(pct)
    }
    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
}
