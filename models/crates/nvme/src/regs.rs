// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller properties (NVMe Base 2.1 chapter 3.1.4, Figures 36 - 64, doorbells: NVMe over PCIe Transport 1.3 section 3.1.2),
//! opcodes and status codes.

pub const CAP: u64 = 0x00;
pub const VS: u64 = 0x08;
pub const INTMS: u64 = 0x0c;
pub const INTMC: u64 = 0x10;
pub const CC: u64 = 0x14;
pub const CSTS: u64 = 0x1c;
pub const NSSR: u64 = 0x20;
pub const AQA: u64 = 0x24;
pub const ASQ: u64 = 0x28;
pub const ACQ: u64 = 0x30;
pub const CMBLOC: u64 = 0x38;
pub const CMBSZ: u64 = 0x3c;
pub const CMBMSC: u64 = 0x50;
pub const CMBEBS: u64 = 0x5c;
pub const CMBSWTP: u64 = 0x60;
pub const CMBSTS: u64 = 0x58;
pub const CRTO: u64 = 0x68;
pub const PMRCAP: u64 = 0xe00;
pub const PMRCTL: u64 = 0xe04;
pub const PMRSTS: u64 = 0xe08;
pub const PMREBS: u64 = 0xe0c;
pub const PMRSWTP: u64 = 0xe10;
pub const PMRMSCL: u64 = 0xe14;
pub const PMRMSCU: u64 = 0xe18;
/// BAR 0 offset of the Controller Memory Buffer (CMBLOC.OFST = 0x80 in 4 KiB units) and the flat offset BAR 2 starts at in the
/// register-bus address space the foreign module sees (defined here: the AXI Bridge maps BAR 2 at PCIEBAR2AXIBAR_2 = 0x10_0000).
pub const CMB_OFST: u64 = 0x8_0000;
pub const BAR2_BASE: u64 = 0x10_0000;
/// The offset BAR 2 starts at in the register-bus address space for a PMR of `pmr_bytes`: `BAR2_BASE`, or the size of the PMR when that is
/// larger (defined here: the bridge needs PCIEBAR2AXIBAR_2 aligned to the size of BAR 2, PG194; the register bus is 24 bits wide, so a PMR
/// of at most 8 MiB ends at 0x100_0000 at the latest).
pub fn bar2_base(pmr_bytes: u64) -> u64 {
    BAR2_BASE.max(pmr_bytes)
}
/// The smallest and the largest PMR the model offers (defined here): the smallest is the 4 KiB unit PMRMSC.CBA is in (and the smallest BAR
/// the AXI windows of the bridge allow), the largest keeps BAR 2 inside the 24-bit register bus.
pub const PMR_MIN_BYTES: u64 = 4 * 1024;
pub const PMR_MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Controller Memory Buffer of the model with CMBSZ flags SQS | CQS | LISTS | RDS | WDS.
pub const CMB_ALL: u32 = 0x1f;
/// PRP / SGL Time units: one PMRCAP.PMRTO unit (500 ms in the specification) as clocks (defined here, as CAP.TO).
pub const PMR_TO_UNIT_CLKS: u64 = 2048;
/// PMRCAP.PMRTU = 01b counts minutes; one minute is 120 units of 500 ms (Figure 58: the unit is named, the conversion is arithmetic) and
/// so 120 * 2048 clocks here.
pub const PMR_MINUTE_UNITS: u64 = 120;

/// The window PMRCAP promises for NRDY to change after PMRCTL.EN is modified, in clocks: PMRTO (bits 23:16) times the unit PMRTU (bits 9:8;
/// 00b = 500 ms, 01b = minutes; the reserved values count as 500 ms).
pub fn pmr_window_clks(pmrcap: u32) -> u64 {
    let to = u64::from(pmrcap >> 16 & 0xff);
    let unit = if pmrcap >> 8 & 3 == 1 { crate::checker::lim("pmr_minute_units", PMR_MINUTE_UNITS as i64) as u64 } else { 1 };
    to * unit * PMR_TO_UNIT_CLKS
}
pub const DOORBELLS: u64 = 0x1000;
/// The MSI-X Pending Bit Array and Table inside BAR 0 when the controller keeps them there (defined here; the Transport leaves the
/// BIR and offset to the implementation, Transport 1.4 Figures 45, 46).
pub const MSIX_PBA: u64 = 0x3000;
pub const MSIX_TABLE: u64 = 0x4000;
/// The message every MSI-X vector gets from the driver: address (the host's interrupt window, defined here to match the pcie4 host
/// model) and data `MSIX_DATA + vector`.
pub const MSIX_ADDR: u64 = 0xfee0_0000;
pub const MSIX_DATA: u32 = 0x5000;
/// Clocks the driver waits after unmasking a vector before it looks for the held message (defined here, above the 2048 of NVME-I8).
pub const MSIX_SETTLE_CLKS: u64 = 2560;
/// The first byte of the model's test-hook window (defined here; the specification leaves 0xF00 - 0xFFF command set specific).
pub const HOOK_BASE: u64 = 0xf00;

/// One CAP.TO unit (500 ms in the specification, Figure 36) as simulator clocks (defined here: a run cannot spend 500 ms of clocks).
pub const TO_UNIT_CLKS: u64 = 2048;
/// One Interrupt Coalescing Aggregation Time unit (100 microseconds, Base 2.1 5.1.25.2.2) as simulator clocks (defined here).
pub const AGG_UNIT_CLKS: u64 = 16;

pub const SQES_LOG2: u8 = 6;
pub const CQES_LOG2: u8 = 4;
pub const SQE_BYTES: usize = 64;
pub const CQE_BYTES: usize = 16;

/// Offset of the tail doorbell of submission queue `y` / head doorbell of completion queue `y` (Transport 1.3 Figures 5, 6).
pub fn sq_tail_db(y: u16, dstrd: u8) -> u64 {
    DOORBELLS + (2 * y as u64) * (4u64 << dstrd)
}
pub fn cq_head_db(y: u16, dstrd: u8) -> u64 {
    DOORBELLS + (2 * y as u64 + 1) * (4u64 << dstrd)
}

/// Fields of CC (Figure 41).
pub mod cc {
    pub const EN: u32 = 1;
    pub fn css(v: u32) -> u32 {
        v >> 4 & 7
    }
    pub fn mps(v: u32) -> u32 {
        v >> 7 & 15
    }
    pub fn ams(v: u32) -> u32 {
        v >> 11 & 7
    }
    pub fn shn(v: u32) -> u32 {
        v >> 14 & 3
    }
    pub fn iosqes(v: u32) -> u32 {
        v >> 16 & 15
    }
    pub fn iocqes(v: u32) -> u32 {
        v >> 20 & 15
    }
    pub fn build(en: bool, css: u32, mps: u32, ams: u32, shn: u32, iosqes: u32, iocqes: u32) -> u32 {
        en as u32 | css << 4 | mps << 7 | ams << 11 | shn << 14 | iosqes << 16 | iocqes << 20
    }
}

/// Fields of CSTS (Figure 42).
pub mod csts {
    pub const RDY: u32 = 1;
    pub const CFS: u32 = 2;
    pub fn shst(v: u32) -> u32 {
        v >> 2 & 3
    }
}

/// Fields of CAP (Figure 36), decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cap {
    pub mqes: u16,
    pub cqr: bool,
    pub ams: u8,
    pub to: u8,
    pub dstrd: u8,
    pub nssrs: bool,
    pub css: u8,
    pub mpsmin: u8,
    pub mpsmax: u8,
    pub cmbs: bool,
    pub pmrs: bool,
    pub crms: u8,
}

impl Cap {
    pub fn decode(v: u64) -> Cap {
        Cap {
            mqes: v as u16,
            cqr: v >> 16 & 1 != 0,
            ams: (v >> 17 & 3) as u8,
            to: (v >> 24) as u8,
            dstrd: (v >> 32 & 15) as u8,
            nssrs: v >> 36 & 1 != 0,
            css: (v >> 37) as u8,
            mpsmin: (v >> 48 & 15) as u8,
            mpsmax: (v >> 52 & 15) as u8,
            cmbs: v >> 57 & 1 != 0,
            pmrs: v >> 56 & 1 != 0,
            crms: (v >> 59 & 3) as u8,
        }
    }
    pub fn encode(&self) -> u64 {
        self.mqes as u64
            | (self.cqr as u64) << 16
            | (self.ams as u64) << 17
            | (self.to as u64) << 24
            | (self.dstrd as u64) << 32
            | (self.nssrs as u64) << 36
            | (self.css as u64) << 37
            | (self.mpsmin as u64) << 48
            | (self.mpsmax as u64) << 52
            | (self.pmrs as u64) << 56
            | (self.cmbs as u64) << 57
            | (self.crms as u64) << 59
    }
}

/// Admin command opcodes (Base 2.1 Figure 141).
pub mod aop {
    pub const DELETE_IOSQ: u8 = 0x00;
    pub const CREATE_IOSQ: u8 = 0x01;
    pub const GET_LOG_PAGE: u8 = 0x02;
    pub const DELETE_IOCQ: u8 = 0x04;
    pub const CREATE_IOCQ: u8 = 0x05;
    pub const IDENTIFY: u8 = 0x06;
    pub const ABORT: u8 = 0x08;
    pub const SET_FEATURES: u8 = 0x09;
    pub const GET_FEATURES: u8 = 0x0a;
    pub const ASYNC_EVENT: u8 = 0x0c;
    pub const FORMAT_NVM: u8 = 0x80;
}

/// NVM command set opcodes (NVM Command Set 1.1 Figure 21; Flush is a Base command).
pub mod nop {
    pub const FLUSH: u8 = 0x00;
    pub const WRITE: u8 = 0x01;
    pub const READ: u8 = 0x02;
    pub const COMPARE: u8 = 0x05;
    pub const WRITE_ZEROES: u8 = 0x08;
    pub const DATASET_MGMT: u8 = 0x09;
}

/// Feature identifiers (Base 2.1 Figure 194).
pub mod fid {
    pub const ARBITRATION: u8 = 0x01;
    pub const POWER_MGMT: u8 = 0x02;
    pub const TEMP_THRESHOLD: u8 = 0x04;
    pub const ERROR_RECOVERY: u8 = 0x05;
    pub const VOLATILE_WC: u8 = 0x06;
    pub const NUM_QUEUES: u8 = 0x07;
    pub const IRQ_COALESCING: u8 = 0x08;
    pub const IRQ_VECTOR_CONFIG: u8 = 0x09;
    pub const WRITE_ATOMICITY: u8 = 0x0a;
    pub const ASYNC_EVENT_CFG: u8 = 0x0b;
}

/// Log page identifiers (Base 2.1 Figure 202).
pub mod lid {
    pub const ERROR: u8 = 0x01;
    pub const SMART: u8 = 0x02;
    pub const FW_SLOT: u8 = 0x03;
    pub const SUPPORTED: u8 = 0x00;
    pub const CHANGED_NS: u8 = 0x04;
    pub const CMD_EFFECTS: u8 = 0x05;
    pub const FEAT_EFFECTS: u8 = 0x12;
}

/// Status code type (CQE DW3 bits 27:25, Base 2.1 4.2.3).
pub mod sct {
    pub const GENERIC: u8 = 0;
    pub const COMMAND_SPECIFIC: u8 = 1;
    pub const MEDIA: u8 = 2;
}

/// A completion status: type and code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Status {
    pub sct: u8,
    pub sc: u8,
    pub dnr: bool,
}

impl Status {
    pub const fn new(sct: u8, sc: u8) -> Status {
        Status { sct, sc, dnr: false }
    }
    pub const SUCCESS: Status = Status::new(0, 0x00);
    pub const INVALID_OPCODE: Status = Status::new(0, 0x01);
    pub const INVALID_FIELD: Status = Status::new(0, 0x02);
    pub const CMD_ID_CONFLICT: Status = Status::new(0, 0x03);
    pub const DATA_XFER_ERROR: Status = Status::new(0, 0x04);
    pub const ABORT_BY_REQUEST: Status = Status::new(0, 0x07);
    pub const ABORT_SQ_DELETION: Status = Status::new(0, 0x08);
    pub const INVALID_NS_OR_FORMAT: Status = Status::new(0, 0x0b);
    pub const INVALID_SGL_SEG: Status = Status::new(0, 0x0d);
    pub const INVALID_SGL_COUNT: Status = Status::new(0, 0x0e);
    pub const DATA_SGL_LEN: Status = Status::new(0, 0x0f);
    pub const SGL_TYPE_INVALID: Status = Status::new(0, 0x11);
    pub const INVALID_CMB_USE: Status = Status::new(0, 0x12);
    pub const PRP_OFFSET_INVALID: Status = Status::new(0, 0x13);
    pub const SGL_OFFSET_INVALID: Status = Status::new(0, 0x16);
    pub const LBA_RANGE: Status = Status::new(0, 0x80);
    pub const CAPACITY_EXCEEDED: Status = Status::new(0, 0x81);
    pub const CQ_INVALID: Status = Status::new(1, 0x00);
    pub const INVALID_QID: Status = Status::new(1, 0x01);
    pub const INVALID_QSIZE: Status = Status::new(1, 0x02);
    pub const ABORT_LIMIT: Status = Status::new(1, 0x03);
    pub const AER_LIMIT: Status = Status::new(1, 0x05);
    pub const INVALID_IV: Status = Status::new(1, 0x08);
    pub const INVALID_LOG_PAGE: Status = Status::new(1, 0x09);
    pub const INVALID_FORMAT: Status = Status::new(1, 0x0a);
    pub const FEATURE_NOT_SAVEABLE: Status = Status::new(1, 0x0d);
    pub const FEATURE_NOT_CHANGEABLE: Status = Status::new(1, 0x0e);
    pub const INVALID_QDELETION: Status = Status::new(1, 0x0c);
    pub const COMPARE_FAILURE: Status = Status::new(2, 0x85);
    pub fn dnr(mut self) -> Status {
        self.dnr = true;
        self
    }
    /// The 15-bit status field of CQE DW3 bits 31:17 (SC 24:17, SCT 27:25, CRD 29:28, M 30, DNR 31), shifted down by 17.
    pub fn field(self) -> u32 {
        self.sc as u32 | (self.sct as u32) << 8 | (self.dnr as u32) << 14
    }
    pub fn from_field(f: u32) -> Status {
        Status { sc: f as u8, sct: (f >> 8 & 7) as u8, dnr: f >> 14 & 1 != 0 }
    }
    /// Is this one of the status values the specification defines for SCT 0 / 1 / 2 as this model knows them?
    pub fn is_defined(self) -> bool {
        match self.sct {
            0 => matches!(self.sc, 0x00..=0x16 | 0x18..=0x1f | 0x80..=0x84),
            1 => matches!(self.sc, 0x00..=0x0f | 0x80..=0x82),
            2 => matches!(self.sc, 0x80..=0x88),
            _ => false,
        }
    }
}
