// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reference `Device`: a minimal PCI endpoint (vendor 0x1234, device 0x5678) with the register map of
//! `rtl/pcie4_ref_ep`: a 64 KiB BAR0 RAM with a DMA register window at 0xF000, a 256-byte config header with correct
//! BAR sizing, and a 64-bit MSI capability at 0x40. A write of GO to CTRL marks a DMA pending; the owner of the
//! `Server` runs [`RefDevice::service`] after each `poll` to perform it (reads SRC..SRC+LEN from guest memory into BAR0
//! RAM at DST_OFFSET, writes the same bytes to SRC+LEN, sets DONE, raises MSI vector 0 if the guest enabled MSI).
#![allow(dead_code)]

use vfio_user::{Device, IrqType, ReadStatus, Server};

pub const VENDOR: u16 = 0x1234;
pub const DEVICE: u16 = 0x5678;
pub const BAR0_SIZE: usize = 65536;
pub const REG_BASE: usize = 0xF000;
pub const REG_WINDOW: usize = 0x40;
pub const REG_SRC_LO: usize = 0xF000;
pub const REG_SRC_HI: usize = 0xF004;
pub const REG_LEN: usize = 0xF008;
pub const REG_DST: usize = 0xF00C;
pub const REG_CTRL: usize = 0xF010;
pub const REG_STATUS: usize = 0xF014;
pub const ST_DONE: u32 = 1;
pub const ST_ERROR: u32 = 2;
pub const ST_BUSY: u32 = 4;
pub const MSI_CAP: usize = 0x40;

pub struct RefDevice {
    pub cfg: [u8; 256],
    wmask: [u8; 256],
    pub ram: Vec<u8>,
    pub resets: u32,
    /// When set, BAR0 reads at this offset are deferred instead of answered.
    pub defer_offset: Option<u64>,
    pub deferred: Vec<(u16, u64, usize)>,
    /// Register window: SRC_LO, SRC_HI, LEN, DST_OFFSET.
    pub regs: [u32; 4],
    pub status: u32,
    go_pending: bool,
    /// Completed DMA runs (for diagnostics).
    pub dma_runs: u32,
}

impl Default for RefDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl RefDevice {
    pub fn new() -> Self {
        let mut cfg = [0u8; 256];
        let mut wmask = [0u8; 256];
        cfg[0..2].copy_from_slice(&VENDOR.to_le_bytes());
        cfg[2..4].copy_from_slice(&DEVICE.to_le_bytes());
        cfg[6] = 0x10; // status: capabilities list present
        cfg[8] = 1; // revision
        cfg[0x0a] = 0x80; // subclass: other memory controller
        cfg[0x0b] = 0x05; // class: memory controller
        cfg[0x2c..0x2e].copy_from_slice(&VENDOR.to_le_bytes());
        cfg[0x2e..0x30].copy_from_slice(&DEVICE.to_le_bytes());
        cfg[0x34] = MSI_CAP as u8;
        // Writable bits.
        wmask[4] = 0x07; // command: I/O, memory, bus master
        wmask[0x0c] = 0xff;
        wmask[0x0d] = 0xff;
        // BAR0: 32-bit memory, 64 KiB => low 16 bits read-only zero.
        wmask[0x10] = 0x00;
        wmask[0x11] = 0x00;
        wmask[0x12] = 0xff;
        wmask[0x13] = 0xff;
        wmask[0x3c] = 0xff;
        // MSI capability: id 5, 64-bit capable, one vector.
        cfg[MSI_CAP] = 0x05;
        cfg[MSI_CAP + 1] = 0x00;
        cfg[MSI_CAP + 2] = 0x80; // message control: 64-bit address capable
        wmask[MSI_CAP + 2] = 0x01; // MSI enable
        for i in 0..4 {
            wmask[MSI_CAP + 4 + i] = if i == 0 { 0xfc } else { 0xff }; // address low, dword aligned
            wmask[MSI_CAP + 8 + i] = 0xff; // address high
        }
        wmask[MSI_CAP + 12] = 0xff; // data
        wmask[MSI_CAP + 13] = 0xff;
        RefDevice {
            cfg,
            wmask,
            ram: vec![0; BAR0_SIZE],
            resets: 0,
            defer_offset: None,
            deferred: Vec::new(),
            regs: [0; 4],
            status: 0,
            go_pending: false,
            dma_runs: 0,
        }
    }

    /// True if the guest has set MSI enable in the MSI capability.
    pub fn msi_enabled(&self) -> bool {
        self.cfg[MSI_CAP + 2] & 1 != 0
    }

    fn reg_byte(&self, addr: usize) -> u8 {
        let rel = addr - REG_BASE;
        let v = match rel / 4 {
            0..=3 => self.regs[rel / 4],
            5 => self.status,
            _ => 0,
        };
        v.to_le_bytes()[rel % 4]
    }

    fn reg_write_dword(&mut self, idx: usize, v: u32) {
        let busy = self.status & ST_BUSY != 0;
        match idx {
            0..=3 if !busy => self.regs[idx] = v,
            4 if v & 1 != 0 && !busy => {
                self.status = ST_BUSY;
                self.go_pending = true;
            }
            5 => self.status &= !(v & (ST_DONE | ST_ERROR)), // W1C
            _ => {}
        }
    }

    /// Performs a pending DMA (call after every `Server::poll`). Returns true if one ran.
    pub fn service(&mut self, srv: &mut Server) -> bool {
        if !std::mem::take(&mut self.go_pending) {
            return false;
        }
        let src = u64::from(self.regs[0]) | u64::from(self.regs[1]) << 32;
        let (len, dst) = (self.regs[2] as usize, self.regs[3] as usize);
        let ok = len != 0
            && len % 4 == 0
            && dst % 4 == 0
            && dst + len <= BAR0_SIZE
            && src % 4 == 0
            && {
                let mut buf = vec![0u8; len];
                srv.dma_read(src, &mut buf).is_ok() && {
                    self.ram[dst..dst + len].copy_from_slice(&buf);
                    srv.dma_write(src + len as u64, &buf).is_ok()
                }
            };
        self.status = if ok { ST_DONE } else { ST_ERROR };
        self.dma_runs += 1;
        if self.msi_enabled() {
            let _ = srv.trigger(IrqType::Msi, 0);
        }
        true
    }

    pub fn bar0(&self) -> u32 {
        u32::from_le_bytes(self.cfg[0x10..0x14].try_into().unwrap())
    }
}

impl Device for RefDevice {
    fn config_read(&mut self, offset: u64, data: &mut [u8]) {
        for (i, d) in data.iter_mut().enumerate() {
            *d = self.cfg.get(offset as usize + i).copied().unwrap_or(0);
        }
    }

    fn config_write(&mut self, offset: u64, data: &[u8]) {
        for (i, &d) in data.iter().enumerate() {
            let o = offset as usize + i;
            if o < 256 {
                self.cfg[o] = (self.cfg[o] & !self.wmask[o]) | (d & self.wmask[o]);
            }
        }
    }

    fn bar_read(&mut self, bar: u32, offset: u64, data: &mut [u8], msg_id: u16) -> ReadStatus {
        if bar != 0 {
            data.fill(0);
            return ReadStatus::Done;
        }
        if self.defer_offset == Some(offset) {
            self.deferred.push((msg_id, offset, data.len()));
            return ReadStatus::Deferred;
        }
        for (i, d) in data.iter_mut().enumerate() {
            let a = offset as usize + i;
            *d = if (REG_BASE..REG_BASE + REG_WINDOW).contains(&a) {
                self.reg_byte(a)
            } else {
                self.ram[a]
            };
        }
        ReadStatus::Done
    }

    fn bar_write(&mut self, bar: u32, offset: u64, data: &[u8]) {
        if bar != 0 {
            return;
        }
        let o = offset as usize;
        if (REG_BASE..REG_BASE + REG_WINDOW).contains(&o) {
            // Register window: dword writes (the guest uses iowrite32); narrower writes merge into the dword.
            let idx = (o - REG_BASE) / 4;
            let mut cur = [0u8; 4];
            for (i, c) in cur.iter_mut().enumerate() {
                *c = self.reg_byte(REG_BASE + idx * 4 + i);
            }
            let sh = (o - REG_BASE) % 4;
            for (i, &d) in data.iter().enumerate().take(4 - sh) {
                cur[sh + i] = d;
            }
            self.reg_write_dword(idx, u32::from_le_bytes(cur));
        } else {
            for (i, &d) in data.iter().enumerate() {
                let a = o + i;
                if !(REG_BASE..REG_BASE + REG_WINDOW).contains(&a) {
                    self.ram[a] = d;
                }
            }
        }
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.ram.fill(0);
        self.regs = [0; 4];
        self.status = 0;
        self.go_pending = false;
    }
}

/// The server config matching [`RefDevice`]: 64 KiB BAR0, 4 KiB config region, 1 MSI vector.
pub fn ref_config() -> vfio_user::Config {
    vfio_user::Config::default()
        .with_region(0, BAR0_SIZE as u64)
        .with_region(vfio_user::region::CONFIG, 4096)
        .with_irq_count(vfio_user::IrqType::Msi, 1)
}
