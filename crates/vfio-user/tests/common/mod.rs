// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reference `Device`: a minimal PCI endpoint (vendor 0x1234, device 0x5678) with a 4 KiB BAR0 RAM, a 256-byte config
//! header with correct BAR sizing, and a 64-bit MSI capability at 0x40.
#![allow(dead_code)]

use vfio_user::{Device, ReadStatus};

pub const VENDOR: u16 = 0x1234;
pub const DEVICE: u16 = 0x5678;
pub const BAR0_SIZE: usize = 4096;
pub const MSI_CAP: usize = 0x40;

pub struct RefDevice {
    pub cfg: [u8; 256],
    wmask: [u8; 256],
    pub ram: Vec<u8>,
    pub resets: u32,
    /// When set, BAR0 reads at this offset are deferred instead of answered.
    pub defer_offset: Option<u64>,
    pub deferred: Vec<(u16, u64, usize)>,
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
        // BAR0: 32-bit memory, 4 KiB => low 12 bits read-only zero.
        wmask[0x10] = 0x00;
        wmask[0x11] = 0xf0;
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
        }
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
        data.copy_from_slice(&self.ram[offset as usize..offset as usize + data.len()]);
        ReadStatus::Done
    }

    fn bar_write(&mut self, bar: u32, offset: u64, data: &[u8]) {
        if bar == 0 {
            self.ram[offset as usize..offset as usize + data.len()].copy_from_slice(data);
        }
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.ram.fill(0);
    }
}

/// The server config matching [`RefDevice`]: 4 KiB BAR0, 4 KiB config region, 1 MSI vector.
pub fn ref_config() -> vfio_user::Config {
    vfio_user::Config::default()
        .with_region(0, BAR0_SIZE as u64)
        .with_region(vfio_user::region::CONFIG, 4096)
        .with_irq_count(vfio_user::IrqType::Msi, 1)
}
