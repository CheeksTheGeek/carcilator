// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io configuration space of a CXL device function (CXL 4.0 chapter 8.1): the PCIe header, the PCIe DVSEC for CXL Devices, the DVSEC for Flex Bus Port and the Register
//! Locator DVSEC, with the register attributes of the specification (RO, RWL, RW1CS, RWO, strobes) implemented in `CxlCfg::write` / `CxlCfg::read`.

pub const CXL_VENDOR_ID: u16 = 0x1E98;
pub const DVSEC_CAP_ID: u16 = 0x0023;

/// DVSEC IDs (Table 8-2).
pub const DVSEC_ID_DEVICE: u16 = 0;
pub const DVSEC_ID_FLEXBUS: u16 = 7;
pub const DVSEC_ID_LOCATOR: u16 = 8;

/// Where the structures sit in the extended configuration space of the model.
pub const OFF_DEV_DVSEC: u16 = 0x100;
pub const OFF_FLEX_DVSEC: u16 = 0x140;
pub const OFF_LOCATOR: u16 = 0x160;

/// Register offsets inside the PCIe DVSEC for CXL Devices (Tables 8-4 to 8-13).
pub mod dev {
    pub const CAP: u16 = 0x0A;
    pub const CTRL: u16 = 0x0C;
    pub const STATUS: u16 = 0x0E;
    pub const CTRL2: u16 = 0x10;
    pub const STATUS2: u16 = 0x12;
    pub const LOCK: u16 = 0x14;
    pub const CAP2: u16 = 0x16;
    pub const R1_SIZE_HI: u16 = 0x18;
    pub const R1_SIZE_LO: u16 = 0x1C;
    pub const R1_BASE_HI: u16 = 0x20;
    pub const R1_BASE_LO: u16 = 0x24;
    pub const R2_SIZE_HI: u16 = 0x28;
    pub const R2_SIZE_LO: u16 = 0x2C;
    pub const R2_BASE_HI: u16 = 0x30;
    pub const R2_BASE_LO: u16 = 0x34;
    pub const LENGTH: u16 = 0x3C;
    // Capability bits
    pub const CAP_CACHE: u16 = 1 << 0;
    pub const CAP_IO: u16 = 1 << 1;
    pub const CAP_MEM: u16 = 1 << 2;
    pub const CAP_HWINIT: u16 = 1 << 3;
    pub const CAP_HDM_SHIFT: u16 = 4;
    pub const CAP_WB_INV: u16 = 1 << 6;
    pub const CAP_RESET: u16 = 1 << 7;
    pub const CAP_VIRAL: u16 = 1 << 14;
    pub const CAP_PM_INIT: u16 = 1 << 15;
    // Control bits
    pub const CTL_CACHE_EN: u16 = 1 << 0;
    pub const CTL_IO_EN: u16 = 1 << 1;
    pub const CTL_MEM_EN: u16 = 1 << 2;
    pub const CTL_SF_COV: u16 = 0x1F << 3;
    pub const CTL_SF_GRAN: u16 = 7 << 8;
    pub const CTL_CLEAN_EVICT: u16 = 1 << 11;
    pub const CTL_P2P: u16 = 1 << 12;
    pub const CTL_VIRAL_EN: u16 = 1 << 14;
    /// Control bits with the RWL attribute (locked by CONFIG_LOCK).
    pub const CTL_RWL: u16 = CTL_CACHE_EN | CTL_MEM_EN | CTL_SF_COV | CTL_SF_GRAN | CTL_CLEAN_EVICT | CTL_VIRAL_EN;
    // Control2 bits
    pub const C2_DISABLE_CACHING: u16 = 1 << 0;
    pub const C2_WB_INV: u16 = 1 << 1;
    pub const C2_RESET: u16 = 1 << 2;
    pub const C2_MEM_CLR: u16 = 1 << 3;
    // Status2 bits
    pub const S2_CACHE_INVALID: u16 = 1 << 0;
    pub const S2_RESET_COMPLETE: u16 = 1 << 1;
    pub const S2_RESET_ERROR: u16 = 1 << 2;
    pub const S2_PM_INIT: u16 = 1 << 15;
    // Range size low bits
    pub const R_INFO_VALID: u32 = 1 << 0;
    pub const R_ACTIVE: u32 = 1 << 1;
}

/// Register offsets inside the DVSEC for Flex Bus Port (Tables 8-65 to 8-68).
pub mod flex {
    pub const CAP: u16 = 0x0A;
    pub const CTRL: u16 = 0x0C;
    pub const STATUS: u16 = 0x0E;
    pub const LENGTH: u16 = 0x20;
    pub const CAP_CACHE: u16 = 1 << 0;
    pub const CAP_IO: u16 = 1 << 1;
    pub const CAP_MEM: u16 = 1 << 2;
    pub const CAP_68B_VH: u16 = 1 << 5;
    pub const CAP_MLD: u16 = 1 << 6;
    pub const CAP_LOPT: u16 = 1 << 13;
    pub const CAP_PBR: u16 = 1 << 14;
    pub const CTL_CACHE: u16 = 1 << 0;
    pub const CTL_IO: u16 = 1 << 1;
    pub const CTL_MEM: u16 = 1 << 2;
    pub const CTL_SHB: u16 = 1 << 3;
    pub const CTL_68B_VH: u16 = 1 << 5;
    pub const CTL_MLD: u16 = 1 << 6;
    pub const CTL_DIS_RCD: u16 = 1 << 7;
    pub const CTL_LOPT: u16 = 1 << 13;
    pub const CTL_PBR: u16 = 1 << 14;
    pub const ST_CACHE: u16 = 1 << 0;
    pub const ST_IO: u16 = 1 << 1;
    pub const ST_MEM: u16 = 1 << 2;
    pub const ST_SHB: u16 = 1 << 3;
    pub const ST_68B_VH: u16 = 1 << 5;
    pub const ST_MLD: u16 = 1 << 6;
}

/// Register block identifiers of the Register Locator DVSEC (Table 8-50).
pub const RB_EMPTY: u8 = 0;
pub const RB_COMPONENT: u8 = 1;
pub const RB_DEVICE: u8 = 3;

/// A device flavour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevType {
    Type1,
    Type2,
    Type3,
}

/// What the model's DVSEC advertises.
#[derive(Clone, Debug)]
pub struct CxlCfgParams {
    pub ty: DevType,
    pub vendor: u16,
    pub device: u16,
    /// DVSEC for CXL Devices revision (1..=3 for a non-RCD).
    pub rev: u8,
    /// HDM range 1 size in bytes (Type 2 / 3).
    pub hdm_size: u64,
    /// Memory_Info_Valid appears this long after reset deassertion (ps); the limit is 1 s.
    pub info_valid_after: u64,
    /// PM Initialization Complete appears this long after link-up (ps); the limit is 100 ms.
    pub pm_init_after: u64,
    pub bar0_size: u64,
    pub caps_flex: u16,
}

impl CxlCfgParams {
    pub fn new(ty: DevType) -> Self {
        CxlCfgParams { ty, vendor: 0x1D0F, device: 0x0CC1, rev: 3, hdm_size: 0x10_0000, info_valid_after: 500_000_000, pm_init_after: 200_000_000, bar0_size: 0x2_0000, caps_flex: flex::CAP_IO | flex::CAP_MEM | flex::CAP_68B_VH | flex::CAP_LOPT }
    }
}

/// Fault knobs of the configuration model (each breaks one rule of `iochk`).
#[derive(Clone, Copy, Debug, Default)]
pub struct CfgFaults {
    pub wrong_dvsec_vendor: bool,
    pub wrong_dvsec_length: bool,
    pub io_capable_zero: bool,
    pub hdm_count_zero: bool,
    pub viral_capable_zero: bool,
    pub io_enable_writable: bool,
    pub lock_ignored: bool,
    pub lock_survives_reset: bool,
    pub strobe_reads_one: bool,
    pub cache_invalid_stuck: bool,
    pub reset_status_not_cleared: bool,
    pub info_valid_late: bool,
    pub pm_init_late: bool,
    pub flex_rev_zero: bool,
    pub flex_ctrl_live: bool,
    pub flex_status_wrong: bool,
    pub locator_wrong_id: bool,
    pub locator_duplicate: bool,
    pub locator_reserved_bits: bool,
    pub locator_empty_nonzero: bool,
    pub no_func0_locator: bool,
    pub block_outside_bar: bool,
    pub bad_class_hwinit: bool,
    pub wb_inv_missing: bool,
}

/// The configuration space of function 0 of a CXL device.
#[derive(Clone, Debug)]
pub struct CxlCfg {
    pub p: CxlCfgParams,
    pub f: CfgFaults,
    /// 4 KB of extended configuration space.
    raw: Vec<u8>,
    /// Registers with behaviour.
    ctrl: u16,
    status: u16,
    ctrl2: u16,
    status2: u16,
    lock: u16,
    pub flex_ctrl: u16,
    flex_ctrl_at_detect: u16,
    pub flex_status: u16,
    bar0: u64,
    bar0_probe: bool,
    command: u16,
    pub reset_time: u64,
    pub link_up_time: Option<u64>,
    pub now: u64,
    pub cxl_reset_pending: bool,
    pub cache_flush_pending: bool,
}

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

impl CxlCfg {
    pub fn new(p: CxlCfgParams, f: CfgFaults) -> CxlCfg {
        let mut c = CxlCfg {
            p,
            f,
            raw: vec![0; 4096],
            ctrl: dev::CTL_IO_EN,
            status: 0,
            ctrl2: 0,
            status2: 0,
            lock: 0,
            flex_ctrl: 0,
            flex_ctrl_at_detect: 0,
            flex_status: 0,
            bar0: 0,
            bar0_probe: false,
            command: 0,
            reset_time: 0,
            link_up_time: None,
            now: 0,
            cxl_reset_pending: false,
            cache_flush_pending: false,
        };
        c.build();
        c
    }

    fn mem_capable(&self) -> bool {
        self.p.ty != DevType::Type1
    }

    fn cache_capable(&self) -> bool {
        self.p.ty != DevType::Type3
    }

    fn dev_cap(&self) -> u16 {
        let mut v = if self.f.io_capable_zero { 0 } else { dev::CAP_IO };
        if self.cache_capable() {
            v |= dev::CAP_CACHE;
            if !self.f.wb_inv_missing {
                v |= dev::CAP_WB_INV;
            }
        }
        if self.mem_capable() {
            v |= dev::CAP_MEM;
            if !self.f.bad_class_hwinit {
                v |= dev::CAP_HWINIT;
            }
            if !self.f.hdm_count_zero {
                v |= 1 << dev::CAP_HDM_SHIFT;
            }
        }
        v |= dev::CAP_RESET | dev::CAP_PM_INIT;
        if !self.f.viral_capable_zero {
            v |= dev::CAP_VIRAL;
        }
        v
    }

    fn build(&mut self) {
        let p = self.p.clone();
        let raw = &mut self.raw;
        put16(raw, 0, p.vendor);
        put16(raw, 2, p.device);
        // class code: memory controller / CXL memory device (Type 3), else a generic device
        let class: u32 = if p.ty == DevType::Type3 { 0x05_02_10 } else { 0x12_00_00 };
        put32(raw, 8, class << 8 | 0x01);
        put32(raw, 0x2C, (p.device as u32) << 16 | p.vendor as u32);
        put16(raw, 0x34, 0);
        // extended capabilities: DVSEC CXL device -> Flex Bus Port -> Register Locator
        let dvsec_hdr = |raw: &mut Vec<u8>, off: u16, next: u16, vendor: u16, rev: u8, len: u16, id: u16| {
            put32(raw, off as usize, DVSEC_CAP_ID as u32 | 1 << 16 | (next as u32) << 20);
            put32(raw, off as usize + 4, vendor as u32 | (rev as u32) << 16 | (len as u32) << 20);
            put32(raw, off as usize + 8, id as u32);
        };
        let vendor = if self.f.wrong_dvsec_vendor { 0x1E99 } else { CXL_VENDOR_ID };
        let len = if self.f.wrong_dvsec_length { 0x38 } else { dev::LENGTH };
        dvsec_hdr(raw, OFF_DEV_DVSEC, OFF_FLEX_DVSEC, vendor, p.rev, len, DVSEC_ID_DEVICE);
        let base = OFF_DEV_DVSEC as usize;
        // capability2: cache size unit
        let cap2: u16 = if p.ty != DevType::Type3 { 1 | 4 << 8 } else { 0 };
        put16(raw, base + dev::CAP2 as usize, cap2);
        if p.ty != DevType::Type1 {
            put32(raw, base + dev::R1_SIZE_HI as usize, (p.hdm_size >> 32) as u32);
        }
        dvsec_hdr(raw, OFF_FLEX_DVSEC, if self.f.no_func0_locator { 0 } else { OFF_LOCATOR }, CXL_VENDOR_ID, if self.f.flex_rev_zero { 0 } else { 3 }, flex::LENGTH, DVSEC_ID_FLEXBUS);
        put16(raw, OFF_FLEX_DVSEC as usize + flex::CAP as usize, p.caps_flex);
        if !self.f.no_func0_locator {
            let id = DVSEC_ID_LOCATOR;
            let n = 3u16;
            dvsec_hdr(raw, OFF_LOCATOR, 0, CXL_VENDOR_ID, if self.f.locator_wrong_id { 1 } else { 0 }, 0x0C + 8 * n, id);
            let l = OFF_LOCATOR as usize + 0x0C;
            // block 1: component registers, BIR 0, offset 0
            put32(raw, l, (RB_COMPONENT as u32) << 8);
            put32(raw, l + 4, 0);
            // block 2: device registers (id 3) at 64 KB, or a duplicate component block, or outside the BAR; the entry may carry a reserved bit
            let (id2, off2): (u8, u32) = if self.f.locator_duplicate {
                (RB_COMPONENT, 0x1_0000)
            } else {
                (RB_DEVICE, if self.f.block_outside_bar { 0x10_0000 } else { 0x1_0000 })
            };
            let rsvd = if self.f.locator_reserved_bits { 0x38 } else { 0 };
            put32(raw, l + 8, (id2 as u32) << 8 | (off2 & 0xFFFF_0000) | rsvd);
            put32(raw, l + 12, 0);
            // a third, empty entry (identifier 0): its Offset High register is cleared unless the fault says otherwise
            if self.f.locator_empty_nonzero {
                // the empty entry shares the model's two entries: mark block 1's high register instead (entry 1 is not empty; use entry 3 appended)
                put32(raw, l + 20, 0xDEAD_BEEF);
            }
        }
    }

    /// A conventional reset (also clears CONFIG_LOCK) at time `now` (ps).
    pub fn conventional_reset(&mut self, now: u64) {
        self.reset_time = now;
        self.now = now;
        self.link_up_time = None;
        if !self.f.lock_survives_reset {
            self.lock = 0;
        }
        self.ctrl = dev::CTL_IO_EN;
        self.ctrl2 = 0;
        self.status2 = 0;
        self.flex_ctrl = 0;
        self.bar0 = 0;
    }

    /// The link came up (PM initialisation follows).
    pub fn link_up(&mut self, now: u64) {
        self.link_up_time = Some(now);
    }

    /// The physical layer leaves Detect: the Flex Bus Port Control register is sampled.
    pub fn leave_detect(&mut self) {
        self.flex_ctrl_at_detect = self.flex_ctrl;
    }

    /// The Control register value the physical layer uses (sampled at the exit from Detect).
    pub fn flex_ctrl_effective(&self) -> u16 {
        if self.f.flex_ctrl_live { self.flex_ctrl } else { self.flex_ctrl_at_detect }
    }

    /// The negotiation result is reported in the Flex Bus Port Status register.
    pub fn set_negotiated(&mut self, cache: bool, io: bool, mem: bool, vh68: bool) {
        let mut s = 0u16;
        if cache {
            s |= flex::ST_CACHE;
        }
        if io {
            s |= flex::ST_IO;
        }
        if mem {
            s |= flex::ST_MEM;
        }
        if vh68 {
            s |= flex::ST_68B_VH;
        }
        if self.f.flex_status_wrong {
            s ^= flex::ST_MEM;
        }
        self.flex_status = s;
    }

    fn info_valid(&self) -> bool {
        let after = if self.f.info_valid_late { 2_000_000_000_000 } else { self.p.info_valid_after };
        self.now >= self.reset_time + after
    }

    fn pm_init_done(&self) -> bool {
        let after = if self.f.pm_init_late { 300_000_000_000 } else { self.p.pm_init_after };
        self.link_up_time.is_some_and(|t| self.now >= t + after)
    }

    fn bar_size(&self) -> u64 {
        self.p.bar0_size
    }

    /// Read a 32-bit configuration register (dword aligned offset): the 16-bit registers of the DVSECs sit in pairs.
    pub fn read32(&self, off: u16) -> u32 {
        let o = off & !3;
        let d = OFF_DEV_DVSEC;
        let fl = OFF_FLEX_DVSEC;
        match o {
            0x04 => return self.command as u32,
            0x10 => {
                // BAR0: 64-bit memory BAR, size probing
                let mask = !(self.bar_size() - 1) as u32;
                return (if self.bar0_probe { mask } else { self.bar0 as u32 & mask }) | 0x4;
            }
            0x14 => {
                let mask = (!(self.bar_size() - 1) >> 32) as u32;
                return if self.bar0_probe { mask } else { (self.bar0 >> 32) as u32 & mask };
            }
            _ => {}
        }
        let id = |o: u16| self.raw32_at(o) & 0xFFFF;
        if o >= d && o < d + dev::LENGTH {
            return match o - d {
                0x08 => id(o) | (self.dev_cap() as u32) << 16,
                0x0C => (self.ctrl_view() as u32) | (self.status as u32) << 16,
                0x10 => (self.ctrl2_view() as u32) | (self.status2_view() as u32) << 16,
                0x14 => (self.lock as u32) | (self.cap2() as u32) << 16,
                0x1C => self.range_size_lo(),
                _ => self.raw32_at(o),
            };
        }
        if o >= fl && o < fl + flex::LENGTH {
            return match o - fl {
                0x08 => id(o) | (self.p.caps_flex as u32) << 16,
                0x0C => (self.flex_ctrl as u32) | (self.flex_status as u32) << 16,
                _ => self.raw32_at(o),
            };
        }
        self.raw32_at(o)
    }

    fn status2_view(&self) -> u16 {
        let mut s = self.status2;
        if self.ctrl2 & dev::C2_DISABLE_CACHING == 0 {
            s &= !dev::S2_CACHE_INVALID;
            if self.f.cache_invalid_stuck {
                s |= dev::S2_CACHE_INVALID;
            }
        }
        if self.pm_init_done() {
            s |= dev::S2_PM_INIT;
        }
        s
    }

    /// A 16-bit register at a 2-aligned byte offset.
    pub fn read16(&self, off: u16) -> u16 {
        (self.read32(off & !3) >> (8 * (off & 2))) as u16
    }

    fn raw32_at(&self, o: u16) -> u32 {
        u32::from_le_bytes([self.raw[o as usize], self.raw[o as usize + 1], self.raw[o as usize + 2], self.raw[o as usize + 3]])
    }

    fn cap2(&self) -> u16 {
        u16::from_le_bytes([self.raw[(OFF_DEV_DVSEC + dev::CAP2) as usize], self.raw[(OFF_DEV_DVSEC + dev::CAP2) as usize + 1]])
    }

    fn ctrl_view(&self) -> u16 {
        self.ctrl | if self.f.io_enable_writable { 0 } else { dev::CTL_IO_EN }
    }

    fn ctrl2_view(&self) -> u16 {
        // Initiate Cache Write Back and Invalidation / Initiate CXL Reset always read 0
        (self.ctrl2 & !(dev::C2_WB_INV | dev::C2_RESET)) | if self.f.strobe_reads_one { dev::C2_WB_INV } else { 0 }
    }

    fn range_size_lo(&self) -> u32 {
        let mut v = (self.p.hdm_size as u32) & 0xF000_0000;
        if self.mem_capable() && self.info_valid() {
            v |= dev::R_INFO_VALID | dev::R_ACTIVE;
        }
        v
    }

    /// Capability register of the DVSEC for CXL Devices as the host reads it.
    pub fn dev_capability(&self) -> u16 {
        self.dev_cap()
    }

    /// Write `val` (a 32-bit register, dword aligned) with byte enables.
    pub fn write32(&mut self, off: u16, val: u32, be: u8) {
        let o = off & !3;
        let d = OFF_DEV_DVSEC;
        let fl = OFF_FLEX_DVSEC;
        let b16 = |be: u8, half: u8| (be >> (2 * half)) & 3 == 3;
        match o {
            0x04 => {
                if be & 3 != 0 {
                    self.command = val as u16;
                }
            }
            0x10 => {
                self.bar0_probe = val == 0xFFFF_FFFF;
                if !self.bar0_probe {
                    self.bar0 = (self.bar0 & !0xFFFF_FFFF) | val as u64;
                }
            }
            0x14 => {
                if val != 0xFFFF_FFFF {
                    self.bar0 = (self.bar0 & 0xFFFF_FFFF) | (val as u64) << 32;
                }
            }
            _ => {}
        }
        if o == d + 0x0C {
            if b16(be, 0) {
                // Control: RWL bits locked by CONFIG_LOCK; IO_Enable is RO
                let locked = self.lock & 1 != 0 && !self.f.lock_ignored;
                let w = val as u16;
                if !locked {
                    self.ctrl = (self.ctrl & !dev::CTL_RWL) | (w & dev::CTL_RWL);
                }
                if self.f.io_enable_writable {
                    self.ctrl = (self.ctrl & !dev::CTL_IO_EN) | (w & dev::CTL_IO_EN);
                }
            }
            if b16(be, 1) {
                // Status: Viral_Status RW1CS
                self.status &= !((val >> 16) as u16 & (1 << 14));
            }
        } else if o == d + 0x10 {
            if b16(be, 0) {
                let w = val as u16;
                let was_reset = self.ctrl2 & dev::C2_RESET != 0;
                self.ctrl2 = w & (dev::C2_DISABLE_CACHING | dev::C2_MEM_CLR);
                if w & dev::C2_WB_INV != 0 {
                    self.cache_flush_pending = true;
                }
                if w & dev::C2_RESET != 0 && !was_reset {
                    self.cxl_reset_pending = true;
                    if !self.f.reset_status_not_cleared {
                        self.status2 &= !(dev::S2_RESET_COMPLETE | dev::S2_RESET_ERROR);
                    }
                }
            }
        } else if o == d + 0x14 && b16(be, 0) {
            // Lock: CONFIG_LOCK is RWO
            if val as u16 & 1 != 0 {
                self.lock |= 1;
            }
        } else if o == fl + 0x0C && b16(be, 0) {
            let capm = self.p.caps_flex;
            let w = val as u16;
            let mut mask = flex::CTL_CACHE | flex::CTL_MEM | flex::CTL_68B_VH | flex::CTL_DIS_RCD | flex::CTL_LOPT | flex::CTL_PBR | flex::CTL_SHB;
            mask &= capm | flex::CTL_DIS_RCD | flex::CTL_SHB;
            self.flex_ctrl = (self.flex_ctrl & !mask) | (w & mask) | flex::CTL_IO;
        }
    }

    /// CXL Reset completes (the device model's reset flow calls this).
    pub fn cxl_reset_done(&mut self) {
        self.status2 |= dev::S2_RESET_COMPLETE;
        self.cxl_reset_pending = false;
    }

    /// The BAR0 base the host programmed.
    pub fn bar0_base(&self) -> u64 {
        self.bar0 & !(self.bar_size() - 1)
    }

    pub fn mem_space_enabled(&self) -> bool {
        self.command & 2 != 0
    }
}
