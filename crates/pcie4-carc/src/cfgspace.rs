// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The endpoint's type-0 configuration space, seeded from the IP configuration into the endpoint engine (which services
//! the host's Type-0 configuration requests itself, TL4), and the BAR decode the CQ descriptor needs.
//!
//! Layout (offsets in bytes): header 0x00..0x40; PM capability 0x40; MSI capability 0x48 (64-bit, no per-vector masking);
//! PCI Express capability 0x60..0x9C (endpoint, version 2). The engine's mask bytes are 1 = read-only.

use crate::cfg::CoreCfg;
use pcievhost::node::Engine;

pub const PM_CAP: u32 = 0x40;
pub const MSI_CAP: u32 = 0x48;
pub const PCIE_CAP: u32 = 0x60;
/// Words of configuration space mirrored into the shell each step (0x00..0x100).
pub const SNAPSHOT_WORDS: usize = 64;

/// Register offsets inside the PCI Express capability.
pub const DEV_CTL: u32 = PCIE_CAP + 0x08;
pub const LINK_CTL: u32 = PCIE_CAP + 0x10;

/// (offset, value, read-only mask) of every seeded word.
pub fn image(c: &CoreCfg) -> Vec<(u32, u32, u32)> {
    let mut v = Vec::new();
    let mut w = |o: u32, val: u32, ro: u32| v.push((o, val, ro));
    w(0x00, u32::from(c.device_id) << 16 | u32::from(c.vendor_id), 0xffff_ffff);
    // command: I/O, memory, bus master, parity error response, SERR, INTx disable writable; status: capabilities list
    w(0x04, 0x0010 << 16, !0x0000_0547);
    w(0x08, c.class_code << 8 | u32::from(c.revision_id), 0xffff_ffff);
    w(0x0c, 0, 0xffff_ff00);
    let mut i = 0usize;
    while i < 6 {
        let b = c.bars[i];
        let off = 0x10 + 4 * i as u32;
        if b.size == 0 {
            w(off, 0, 0xffff_ffff);
            i += 1;
            continue;
        }
        if b.io {
            w(off, 0x1, (b.size - 1) as u32);
            i += 1;
        } else if b.is64 {
            let lo_mask = if b.size >= 1 << 32 { 0xffff_ffff } else { (b.size - 1) as u32 };
            let hi_mask = if b.size > 1 << 32 { ((b.size >> 32) - 1) as u32 } else { 0 };
            w(off, 0x4 | u32::from(b.prefetch) << 3, lo_mask);
            w(off + 4, 0, hi_mask);
            i += 2;
        } else {
            w(off, u32::from(b.prefetch) << 3, (b.size - 1) as u32);
            i += 1;
        }
    }
    w(0x28, 0, 0xffff_ffff);
    w(0x2c, u32::from(c.subsys_id) << 16 | u32::from(c.subsys_vendor_id), 0xffff_ffff);
    w(0x30, 0, 0xffff_ffff);
    w(0x34, PM_CAP, 0xffff_ffff);
    w(0x38, 0, 0xffff_ffff);
    w(0x3c, 0, 0xffff_ff00);
    // PM: version 3; PMCSR power state writable
    let after_pm = if c.msi_enabled { MSI_CAP } else { PCIE_CAP };
    w(PM_CAP, 0x0003 << 16 | after_pm << 8 | 0x01, 0xffff_ffff);
    w(PM_CAP + 4, 0x0008, 0xffff_fffc);
    if c.msi_enabled {
        // message control: 64-bit capable, MMC = msi_mmc; enable (bit 0) and MME (6:4) writable
        let ctl = 0x0080 | u32::from(c.msi_mmc) << 1;
        w(MSI_CAP, ctl << 16 | PCIE_CAP << 8 | 0x05, !(0x0071 << 16));
        w(MSI_CAP + 4, 0, 0x0000_0003);
        w(MSI_CAP + 8, 0, 0);
        w(MSI_CAP + 12, 0, 0xffff_0000);
    }
    // PCI Express capability: version 2, endpoint
    w(PCIE_CAP, 0x0002 << 16 | 0x10, 0xffff_ffff);
    // device capabilities: MPS supported, extended tag field supported, role-based error reporting
    w(PCIE_CAP + 4, u32::from(c.max_payload_cap) | u32::from(c.ext_tag) << 5 | 1 << 15, 0xffff_ffff);
    // device control (reset: relaxed ordering, no snoop, MRRS 512 B, MPS 128 B); device status read-only here
    w(DEV_CTL, 0x2810, 0xffff_0000);
    // link capabilities: max speed, max width
    w(PCIE_CAP + 0x0c, c.link_gen | c.link_width << 4, 0xffff_ffff);
    // link control writable; link status: current speed, negotiated width, DL active
    w(LINK_CTL, (c.link_gen | c.link_width << 4 | 1 << 13) << 16, 0xffff_0000);
    for o in [0x14, 0x18, 0x1c, 0x20] {
        w(PCIE_CAP + o, 0, 0xffff_ffff);
    }
    w(PCIE_CAP + 0x24, 0, 0xffff_ffff); // device capabilities 2
    w(PCIE_CAP + 0x28, 0, 0xffff_0000); // device control 2
    w(PCIE_CAP + 0x2c, ((1u32 << c.link_gen) - 1) << 1, 0xffff_ffff); // link capabilities 2: supported speeds
    w(PCIE_CAP + 0x30, c.link_gen, 0xffff_0000); // link control 2: target speed
    w(PCIE_CAP + 0x34, 0, 0xffff_ffff);
    w(PCIE_CAP + 0x38, 0, 0xffff_ffff);
    v
}

/// Write the image (values and masks) into the engine's configuration space.
pub fn seed(e: &mut Engine, c: &CoreCfg) {
    for (o, val, ro) in image(c) {
        e.write_config_space(o, val);
        e.write_config_space_mask(o, ro);
    }
}

/// The BAR decode of a request address against the configuration space as the host programmed it: `(bar id, aperture
/// log2)` when the address hits an enabled BAR whose space (memory or I/O) is enabled in the Command register.
pub fn bar_decode(c: &CoreCfg, cfg: &[u32], addr: u64, io: bool) -> Option<(u8, u8)> {
    let cmd = cfg[1];
    let mut i = 0usize;
    while i < 6 {
        let b = c.bars[i];
        let step = if b.is64 { 2 } else { 1 };
        if b.size != 0 && b.io == io {
            let enabled = if io { cmd & 1 != 0 } else { cmd & 2 != 0 };
            let lo = u64::from(cfg[4 + i]) & !(if io { 0x3 } else { 0xf });
            let base = if b.is64 { lo | u64::from(cfg[5 + i]) << 32 } else { lo } & !(b.size - 1);
            if enabled && base != 0 && addr >= base && addr - base < b.size {
                return Some((i as u8, b.size.trailing_zeros() as u8));
            }
        }
        i += step;
    }
    None
}
