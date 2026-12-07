// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Register map and field helpers of RISC-V External Debug Support 0.13.2 ("the spec" below; section numbers are its own).
//! The spec PDF is kept outside git in `/mnt/ssd/carc-models-specs/riscv-debug/`.

/// DMI register addresses (spec Table 3.8).
pub mod addr {
    pub const DATA0: u32 = 0x04;
    pub const DATA11: u32 = 0x0f;
    pub const DMCONTROL: u32 = 0x10;
    pub const DMSTATUS: u32 = 0x11;
    pub const HARTINFO: u32 = 0x12;
    pub const HALTSUM1: u32 = 0x13;
    pub const HAWINDOWSEL: u32 = 0x14;
    pub const HAWINDOW: u32 = 0x15;
    pub const ABSTRACTCS: u32 = 0x16;
    pub const COMMAND: u32 = 0x17;
    pub const ABSTRACTAUTO: u32 = 0x18;
    pub const CONFSTRPTR0: u32 = 0x19;
    pub const CONFSTRPTR3: u32 = 0x1c;
    pub const NEXTDM: u32 = 0x1d;
    pub const PROGBUF0: u32 = 0x20;
    pub const PROGBUF15: u32 = 0x2f;
    pub const AUTHDATA: u32 = 0x30;
    pub const HALTSUM2: u32 = 0x34;
    pub const HALTSUM3: u32 = 0x35;
    pub const SBADDRESS3: u32 = 0x37;
    pub const SBCS: u32 = 0x38;
    pub const SBADDRESS0: u32 = 0x39;
    pub const SBADDRESS1: u32 = 0x3a;
    pub const SBADDRESS2: u32 = 0x3b;
    pub const SBDATA0: u32 = 0x3c;
    pub const SBDATA1: u32 = 0x3d;
    pub const SBDATA2: u32 = 0x3e;
    pub const SBDATA3: u32 = 0x3f;
    pub const HALTSUM0: u32 = 0x40;
}

/// JTAG DTM instruction codes (spec Table 6.1; the IR is 5 bits).
pub mod ir {
    pub const BYPASS0: u32 = 0x00;
    pub const IDCODE: u32 = 0x01;
    pub const DTMCS: u32 = 0x10;
    pub const DMI: u32 = 0x11;
    pub const BYPASS: u32 = 0x1f;
}

/// Core debug CSRs (spec Table 4.1) and a few machine CSRs.
pub mod csr {
    pub const MSTATUS: u16 = 0x300;
    pub const MISA: u16 = 0x301;
    pub const MTVEC: u16 = 0x305;
    pub const MSCRATCH: u16 = 0x340;
    pub const MEPC: u16 = 0x341;
    pub const MCAUSE: u16 = 0x342;
    pub const MHARTID: u16 = 0xf14;
    pub const DCSR: u16 = 0x7b0;
    pub const DPC: u16 = 0x7b1;
    pub const DSCRATCH0: u16 = 0x7b2;
    pub const DSCRATCH1: u16 = 0x7b3;
}

/// Abstract register numbers (spec Table 3.3).
pub const REGNO_GPR0: u32 = 0x1000;
pub const REGNO_FPR0: u32 = 0x1020;

/// Debug Mode entry causes (dcsr.cause, spec 4.8.1).
pub mod cause {
    pub const EBREAK: u32 = 1;
    pub const TRIGGER: u32 = 2;
    pub const HALTREQ: u32 = 3;
    pub const STEP: u32 = 4;
    pub const RESETHALTREQ: u32 = 5;
}

/// cmderr values (spec 3.12.6).
pub mod cmderr {
    pub const NONE: u32 = 0;
    pub const BUSY: u32 = 1;
    pub const NOT_SUPPORTED: u32 = 2;
    pub const EXCEPTION: u32 = 3;
    pub const HALT_RESUME: u32 = 4;
    pub const BUS: u32 = 5;
    pub const OTHER: u32 = 7;
}

/// sberror values (spec 3.12.18).
pub mod sberror {
    pub const NONE: u32 = 0;
    pub const TIMEOUT: u32 = 1;
    pub const BAD_ADDRESS: u32 = 2;
    pub const ALIGNMENT: u32 = 3;
    pub const SIZE: u32 = 4;
    pub const OTHER: u32 = 7;
}

/// `dmcontrol` (spec 3.12.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmControl {
    pub haltreq: bool,
    pub resumereq: bool,
    pub hartreset: bool,
    pub ackhavereset: bool,
    pub hasel: bool,
    pub hartsel: u32,
    pub setresethaltreq: bool,
    pub clrresethaltreq: bool,
    pub ndmreset: bool,
    pub dmactive: bool,
}

impl DmControl {
    pub fn pack(self) -> u32 {
        u32::from(self.haltreq) << 31
            | u32::from(self.resumereq) << 30
            | u32::from(self.hartreset) << 29
            | u32::from(self.ackhavereset) << 28
            | u32::from(self.hasel) << 26
            | ((self.hartsel & 0x3ff) << 16)
            | (((self.hartsel >> 10) & 0x3ff) << 6)
            | u32::from(self.setresethaltreq) << 3
            | u32::from(self.clrresethaltreq) << 2
            | u32::from(self.ndmreset) << 1
            | u32::from(self.dmactive)
    }

    pub fn unpack(v: u32) -> DmControl {
        DmControl {
            haltreq: v >> 31 & 1 != 0,
            resumereq: v >> 30 & 1 != 0,
            hartreset: v >> 29 & 1 != 0,
            ackhavereset: v >> 28 & 1 != 0,
            hasel: v >> 26 & 1 != 0,
            hartsel: (v >> 16 & 0x3ff) | ((v >> 6 & 0x3ff) << 10),
            setresethaltreq: v >> 3 & 1 != 0,
            clrresethaltreq: v >> 2 & 1 != 0,
            ndmreset: v >> 1 & 1 != 0,
            dmactive: v & 1 != 0,
        }
    }
}

/// `dmstatus` (spec 3.12.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmStatus(pub u32);

macro_rules! bits {
    ($($n:ident: $b:expr),* $(,)?) => { $(pub fn $n(self) -> bool { self.0 >> $b & 1 != 0 })* };
}

impl DmStatus {
    bits! {
        impebreak: 22, allhavereset: 19, anyhavereset: 18, allresumeack: 17, anyresumeack: 16, allnonexistent: 15,
        anynonexistent: 14, allunavail: 13, anyunavail: 12, allrunning: 11, anyrunning: 10, allhalted: 9, anyhalted: 8,
        authenticated: 7, authbusy: 6, hasresethaltreq: 5, confstrptrvalid: 4,
    }
    pub fn version(self) -> u32 {
        self.0 & 0xf
    }
}

/// `abstractcs` (spec 3.12.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbstractCs(pub u32);

impl AbstractCs {
    pub fn progbufsize(self) -> u32 {
        self.0 >> 24 & 0x1f
    }
    pub fn busy(self) -> bool {
        self.0 >> 12 & 1 != 0
    }
    pub fn cmderr(self) -> u32 {
        self.0 >> 8 & 7
    }
    pub fn datacount(self) -> u32 {
        self.0 & 0xf
    }
}

/// The `command` encodings (spec 3.6.1).
pub mod cmd {
    /// Access Register (3.6.1.1).
    pub fn access_register(size: u32, postincrement: bool, postexec: bool, transfer: bool, write: bool, regno: u32) -> u32 {
        size << 20 | u32::from(postincrement) << 19 | u32::from(postexec) << 18 | u32::from(transfer) << 17 | u32::from(write) << 16 | (regno & 0xffff)
    }
    /// Quick Access (3.6.1.2).
    pub fn quick_access() -> u32 {
        1 << 24
    }
    /// Access Memory (3.6.1.3).
    pub fn access_memory(virt: bool, size: u32, postincrement: bool, write: bool) -> u32 {
        2 << 24 | u32::from(virt) << 23 | size << 20 | u32::from(postincrement) << 19 | u32::from(write) << 16
    }
}

/// `sbcs` (spec 3.12.18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sbcs(pub u32);

impl Sbcs {
    pub fn sbversion(self) -> u32 {
        self.0 >> 29
    }
    pub fn sbbusyerror(self) -> bool {
        self.0 >> 22 & 1 != 0
    }
    pub fn sbbusy(self) -> bool {
        self.0 >> 21 & 1 != 0
    }
    pub fn sbreadonaddr(self) -> bool {
        self.0 >> 20 & 1 != 0
    }
    pub fn sbaccess(self) -> u32 {
        self.0 >> 17 & 7
    }
    pub fn sbautoincrement(self) -> bool {
        self.0 >> 16 & 1 != 0
    }
    pub fn sbreadondata(self) -> bool {
        self.0 >> 15 & 1 != 0
    }
    pub fn sberror(self) -> u32 {
        self.0 >> 12 & 7
    }
    pub fn sbasize(self) -> u32 {
        self.0 >> 5 & 0x7f
    }
    /// Does the DM support accesses of `1 << size` bytes (sbaccess8 .. sbaccess128)?
    pub fn supports(self, size: u32) -> bool {
        size < 5 && self.0 >> size & 1 != 0
    }
    /// A value to write: access size, flags, optionally clearing both error fields.
    pub fn write_value(readonaddr: bool, access: u32, autoincrement: bool, readondata: bool, clear_errors: bool) -> u32 {
        u32::from(readonaddr) << 20 | access << 17 | u32::from(autoincrement) << 16 | u32::from(readondata) << 15 | if clear_errors { 7 << 12 | 1 << 22 } else { 0 }
    }
}

/// `dcsr` (spec 4.8.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dcsr(pub u32);

impl Dcsr {
    pub const EBREAKM: u32 = 1 << 15;
    pub const STEP: u32 = 1 << 2;
    pub fn xdebugver(self) -> u32 {
        self.0 >> 28
    }
    pub fn cause(self) -> u32 {
        self.0 >> 6 & 7
    }
    pub fn step(self) -> bool {
        self.0 & Dcsr::STEP != 0
    }
    pub fn prv(self) -> u32 {
        self.0 & 3
    }
    pub fn ebreakm(self) -> bool {
        self.0 & Dcsr::EBREAKM != 0
    }
}

/// `dtmcs` (spec 6.1.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dtmcs(pub u32);

impl Dtmcs {
    pub const DMIHARDRESET: u32 = 1 << 17;
    pub const DMIRESET: u32 = 1 << 16;
    pub fn idle(self) -> u32 {
        self.0 >> 12 & 7
    }
    pub fn dmistat(self) -> u32 {
        self.0 >> 10 & 3
    }
    pub fn abits(self) -> u32 {
        self.0 >> 4 & 0x3f
    }
    pub fn version(self) -> u32 {
        self.0 & 0xf
    }
}
