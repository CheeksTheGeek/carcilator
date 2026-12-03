// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The endpoint's type-0 configuration space, seeded from the IP configuration into the endpoint engine (which services
//! the host's Type-0 configuration requests itself, TL4), and the BAR decode the CQ descriptor needs.
//!
//! Layout (offsets in bytes): header 0x00..0x40; PM capability 0x40; MSI capability 0x48 (64-bit, no per-vector masking);
//! PCI Express capability 0x60..0x9C (endpoint, version 2); MSI-X capability 0xA0..0xAC (when enabled); extended capability
//! space from 0x100: the Device Serial Number capability (when enabled), every other extended word read-only zero. The
//! engine's mask bytes are 1 = read-only.

use crate::cfg::{CapMap, CoreCfg};
use pcievhost::node::Engine;

/// Command register (byte offset 4, low half of the word) and its Interrupt Disable bit.
pub const COMMAND: u32 = 0x04;
pub const CMD_INTX_DISABLE: u32 = 1 << 10;
pub const PM_CAP: u32 = 0x40;
pub const MSI_CAP: u32 = 0x48;
pub const PCIE_CAP: u32 = 0x60;
pub const MSIX_CAP: u32 = 0xA0;
/// Device Serial Number extended capability (header, lower DW, upper DW).
pub const DSN_CAP: u32 = 0x100;
/// Words of the whole 4 KB configuration space.
pub const CFG_WORDS: usize = 1024;
/// Words of configuration space mirrored into the shell each step (0x00..0x100).
pub const SNAPSHOT_WORDS: usize = 64;
/// Words mirrored when the core has several functions: up to the end of the SR-IOV capability of PF0 (0x180).
pub const SNAPSHOT_WORDS_MULTI: usize = 96;

/// Register offsets inside the PCI Express capability.
pub const DEV_CTL: u32 = PCIE_CAP + 0x08;
pub const LINK_CTL: u32 = PCIE_CAP + 0x10;
/// Link Control 2 (Target Link Speed 3:0, Hardware Autonomous Speed Disable bit 5) and, in its upper half, Link Status 2.
pub const LINK_CTL2: u32 = PCIE_CAP + 0x30;
/// Link Control bit 5: Retrain Link (writes 1 to start a retraining; reads 0).
pub const LINKCTL_RETRAIN: u32 = 1 << 5;
/// Link Control bit 9: Hardware Autonomous Width Disable.
pub const LINKCTL_HAWD: u32 = 1 << 9;
/// Link Control 2 bit 5: Hardware Autonomous Speed Disable.
pub const LINKCTL2_HASD: u32 = 1 << 5;
/// Link Status (the upper half of Link Control) bits: Link Training 11, Link Bandwidth Management Status 14 (write 1 to clear), Link
/// Autonomous Bandwidth Status 15 (write 1 to clear).
pub const LNKSTA_TRAINING: u32 = 1 << 11;
pub const LNKSTA_LBMS: u32 = 1 << 14;
pub const LNKSTA_LABS: u32 = 1 << 15;
/// Link Status 2 bits (the upper half of Link Control 2): Equalization 8.0 GT/s Complete and Phases 1..3 Successful (1..4).
pub const LNKSTA2_EQ_DONE: u32 = 0x1e;
/// Link Capabilities bit 22: ASPM Optionality Compliance.
pub const LNKCAP_ASPM_OPT: u32 = 1 << 22;
/// Device Control 2 bits that are RW with Device Capabilities 2 = 0: AtomicOp Requester Enable, IDO Request / Completion Enable.
pub const DEVCTL2_RW: u32 = 1 << 6 | 1 << 8 | 1 << 9;
/// Device Capabilities 2 bit 17 (10-Bit Tag Requester Supported) and the Device Control 2 bit it enables (bit 12, 10-Bit Tag Requester Enable).
pub const DEVCAP2_TAG10_REQ: u32 = 1 << 17;
/// Device Capabilities 2 bits 4:0 (Completion Timeout Ranges Supported, Completion Timeout Disable Supported) and the Device Control 2 bits they make RW
/// (bits 3:0 Completion Timeout Value, bit 4 Completion Timeout Disable).
pub const DEVCAP2_CTO: u32 = 0x1f;
pub const DEVCTL2_CTO_VALUE: u32 = 0xf;
pub const DEVCTL2_CTO_DISABLE: u32 = 1 << 4;
pub const DEVCTL2_TAG10_EN: u32 = 1 << 12;
/// PM Control/Status: PowerState (bits 1:0). Only D0 and D3hot are supported (Power Management Capabilities D1/D2 Support are 0).
pub const PMCSR: u32 = PM_CAP + 4;
/// Status register bit 3, Interrupt Status (bit 19 of the Command/Status word): an INTx interrupt is pending internally.
pub const STATUS_INTX: u32 = 1 << 19;
/// Device Control bit 15: Initiate Function Level Reset (reads 0; the core runs the FLR sequence when it is written 1).
pub const DEVCTL_FLR: u32 = 1 << 15;

/// (offset, value, read-only mask) of every seeded word.
fn image_base(c: &CoreCfg) -> Vec<(u32, u32, u32)> {
    let mut v = Vec::new();
    let mut w = |o: u32, val: u32, ro: u32| v.push((o, val, ro));
    w(0x00, u32::from(c.device_id) << 16 | u32::from(c.vendor_id), 0xffff_ffff);
    // command: I/O, memory, bus master, parity error response, SERR, INTx disable writable; status: capabilities list
    w(0x04, 0x0010 << 16, !0x0000_0547);
    w(0x08, c.class_code << 8 | u32::from(c.revision_id), 0xffff_ffff);
    // header type: layout 0 (Type 0); Multi-Function Device (bit 7) is Set when there are several non-VF Functions (PCIe Base 6.0
    // 7.5.1.1.9: "recommended that this bit be Set if there are multiple Functions"; for an SR-IOV device only when several PFs)
    let mfd = u32::from(c.multi.as_ref().is_some_and(|m| m.pfs > 1));
    w(0x0c, mfd << 23, 0xffff_ff00);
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
    w(0x3c, u32::from(c.intx_pin) << 8, 0xffff_ff00);
    // PM: version 3; PMCSR power state writable
    let (pcie, msix) = (c.caps.pcie, c.caps.msix);
    // the list: PM -> (MSI) -> PCI Express -> (MSI-X) in the default layout, PM -> (MSI) -> (MSI-X) -> PCI Express in PG213's
    let after_pm = if c.msi_enabled { MSI_CAP } else if c.caps == CapMap::PG213 && c.msix_enabled { msix } else { pcie };
    w(PM_CAP, 0x0003 << 16 | after_pm << 8 | 0x01, 0xffff_ffff);
    w(PM_CAP + 4, 0x0008, 0xffff_fffc);
    if c.msi_enabled {
        // message control: 64-bit capable, MMC = msi_mmc; enable (bit 0) and MME (6:4) writable
        let ctl = 0x0080 | u32::from(c.msi_mmc) << 1;
        w(MSI_CAP, ctl << 16 | c.caps.msi_next(c.msix_enabled) << 8 | 0x05, !(0x0071 << 16));
        w(MSI_CAP + 4, 0, 0x0000_0003);
        w(MSI_CAP + 8, 0, 0);
        w(MSI_CAP + 12, 0, 0xffff_0000);
    }
    // PCI Express capability: version 2, endpoint
    let after_pcie = c.caps.pcie_next(c.msix_enabled);
    w(pcie, 0x0002 << 16 | after_pcie << 8 | 0x10, 0xffff_ffff);
    // device capabilities: MPS supported, extended tag field supported, role-based error reporting, FLR capable
    w(pcie + 4, u32::from(c.max_payload_cap) | u32::from(c.ext_tag) << 5 | 1 << 15 | 1 << 28, 0xffff_ffff);
    // device control (reset: relaxed ordering, no snoop, MRRS 512 B, MPS 128 B); device status read-only here. Phantom Functions
    // Enable (bit 9, no phantom functions in Device Capabilities) and Aux Power PM Enable (bit 10) are hardwired 0, and Extended
    // Tag Field Enable (bit 8) with the capability bit (7.5.3.4: "Functions that do not implement this capability hardwire this bit
    // to 0b")
    let devctl_ro = 0xffff_0000 | 1 << 9 | 1 << 10 | if c.ext_tag { 0 } else { 1 << 8 };
    w(c.caps.dev_ctl(), 0x2810, devctl_ro);
    // link capabilities: max speed, max width, ASPM Optionality Compliance (bit 22: "must be Set in all Functions", 7.5.3.6)
    w(pcie + 0x0c, c.link_gen | c.link_width << 4 | LNKCAP_ASPM_OPT, 0xffff_ffff);
    // link control writable; link status: current speed, negotiated width, DL active
    // (bits 14 and 15 of the status are write-1-to-clear: writable here, `seed` marks them)
    w(c.caps.link_ctl(), (c.negotiated_gen() | c.negotiated_width() << 4 | 1 << 13) << 16, 0x3fff_0000);
    for o in [0x14, 0x18, 0x1c, 0x20] {
        w(pcie + o, 0, 0xffff_ffff);
    }
    let (mut cap2, mut rw2) = if c.tag10_req { (DEVCAP2_TAG10_REQ, DEVCTL2_RW | DEVCTL2_TAG10_EN) } else { (0, DEVCTL2_RW) };
    // Completion Timeout programming (7.5.3.16): the value is RW when a range is advertised, the Disable bit when Disable Supported is
    cap2 |= u32::from(c.cto_ranges) & DEVCAP2_CTO;
    if c.cto_ranges & 0xf != 0 {
        rw2 |= DEVCTL2_CTO_VALUE;
    }
    if c.cto_ranges & 0x10 != 0 {
        rw2 |= DEVCTL2_CTO_DISABLE;
    }
    w(pcie + 0x24, cap2, 0xffff_ffff); // device capabilities 2
    // device control 2: Device Capabilities 2 is 0 (no completion timeout programming, no LTR, no 10-bit tags, no OBFF, ...), so the
    // bits tied to those capabilities are RsvdP (7.5.3.16); AtomicOp Requester Enable (6) and the IDO enables (8, 9) are RW. A core
    // that advertises 10-Bit Tag Requester Supported (`tag10_req`) also makes bit 12 RW (7.5.3.16)
    w(pcie + 0x28, 0, !rw2);
    // link capabilities 2: supported speeds (bits 7:1; the 256 GT/s of the model saturates there, bit 8 is Crosslink)
    w(pcie + 0x2c, (((1u32 << c.link_gen) - 1) << 1) & 0xfe, 0xffff_ffff);
    w(pcie + 0x30, c.link_gen, 0xffff_0000); // link control 2: target speed
    w(pcie + 0x34, 0, 0xffff_ffff);
    w(pcie + 0x38, 0, 0xffff_ffff);
    if c.msix_enabled {
        // message control: table size - 1 (read-only); function mask (bit 14) and enable (bit 15) writable
        let ctl = (c.msix_table_size - 1) & 0x7ff;
        let msix_next = if c.caps == CapMap::PG213 { pcie } else { 0 };
        w(msix, ctl << 16 | msix_next << 8 | 0x11, !(0xc000 << 16));
        w(msix + 4, c.msix_table_off | u32::from(c.msix_table_bir), 0xffff_ffff);
        w(msix + 8, c.msix_pba_off | u32::from(c.msix_pba_bir), 0xffff_ffff);
    }
    if c.dsn_enabled {
        let next = if c.ptm { ptm_cap(c) } else { 0 };
        w(DSN_CAP, 0x0001_0003 | next << 20, 0xffff_ffff); // capability ID 3, version 1, next = PTM or the end of the extended list
        w(DSN_CAP + 4, 0, 0xffff_ffff);
        w(DSN_CAP + 8, 0, 0xffff_ffff);
    }
    if c.ptm && c.multi.is_none() {
        v.extend(ptm_words(c));
    }
    v
}

/// The PTM extended capability (ID 001Fh, version 1; 7.9.15): PTM Requester Capable, Local Clock Granularity 4 ns; PTM Control: PTM Enable and Effective Granularity writable.
fn ptm_words(c: &CoreCfg) -> [(u32, u32, u32); 3] {
    let o = ptm_cap(c);
    [(o, 0x0001_001f, 0xffff_ffff), (o + 4, PTM_CAPABILITY, 0xffff_ffff), (o + 8, 0, !(PTM_CTL_ENABLE | 0xff00))]
}

/// The PTM extended capability: its offset; PTM Capability register (Requester Capable, granularity 4 ns), PTM Enable. A single-function core has it after the DSN (if there is one);
/// with several functions it is in PF0 only, the last capability of its list: after ARI and, when PF0 has VFs, after the 0x40 bytes of SR-IOV. PCIe Base 6.0 7.9.15: "For
/// Endpoints and Switch Upstream Ports that support PTM, this Capability is required in exactly one Function of the Upstream Port and that Capability controls the PTM behavior
/// of all PTM capable Functions associated with that Upstream Port"; the function is PF0 (the function the core's PTM requester sends as).
pub fn ptm_cap(c: &CoreCfg) -> u32 {
    match &c.multi {
        None => {
            if c.dsn_enabled { DSN_CAP + 12 } else { DSN_CAP }
        }
        Some(m) => {
            if m.vf_count(0) != 0 { sriov_cap(c) + SRIOV_SIZE } else { ari_cap(c) + 8 }
        }
    }
}

/// Size of the SR-IOV extended capability (PCIe Base 6.0 9.3.3): 0x40 bytes.
pub const SRIOV_SIZE: u32 = 0x40;

pub const PTM_CAPABILITY: u32 = 1 | 4 << 8;
pub const PTM_CTL_ENABLE: u32 = 1;

/// Extended capabilities of a multi-function core after the optional DSN: ARI (8 bytes) then SR-IOV (0x40 bytes).
pub fn ari_cap(c: &CoreCfg) -> u32 {
    if c.dsn_enabled { DSN_CAP + 12 } else { DSN_CAP }
}

pub fn sriov_cap(c: &CoreCfg) -> u32 {
    ari_cap(c) + 8
}

/// SR-IOV capability registers (offsets from [`sriov_cap`]).
pub const SRIOV_CONTROL: u32 = 0x08;
pub const SRIOV_NUMVFS: u32 = 0x10;
pub const SRIOV_VF_BAR: u32 = 0x24;
/// Control bits: VF Enable, VF Memory Space Enable.
pub const SRIOV_VF_ENABLE: u32 = 1;
pub const SRIOV_VF_MSE: u32 = 1 << 3;
/// Control bit 4: ARI Capable Hierarchy.
pub const SRIOV_ARI_HIER: u32 = 1 << 4;

/// The image of the configuration space of PF `pf` of a core with several functions (a plain `image` for a single function): the same
/// header and capabilities with the device ID of that PF, the Device Serial Number capability linked to an ARI capability (next function
/// number = the next PF) linked to an SR-IOV capability when the PF has VFs.
pub fn image_pf(c: &CoreCfg, pf: usize) -> Vec<(u32, u32, u32)> {
    let Some(m) = &c.multi else { return image_base(c) };
    let mut cc = c.clone();
    cc.device_id = c.device_id.wrapping_add(0x100 * pf as u16);
    let mut v = image_base(&cc);
    let (ari, sr) = (ari_cap(c), sriov_cap(c));
    let has_sr = m.vf_count(pf) != 0;
    // PF0 carries the PTM capability (when the core has one) at the end of its list
    let ptm0 = c.ptm && pf == 0;
    if let Some(d) = v.iter_mut().find(|w| w.0 == DSN_CAP) {
        d.1 = 0x0001_0003 | ari << 20;
    }
    let all = 0xffff_ffff;
    let tail = if ptm0 { ptm_cap(c) } else { 0 };
    let next = if has_sr { sr } else { tail };
    v.push((ari, 0x0001_000e | next << 20, all));
    let nf = if pf + 1 < m.pfs as usize { pf as u32 + 1 } else { 0 };
    v.push((ari + 4, nf << 8, all)); // ARI capability: next function number [15:8]; control read-only 0
    if has_sr {
        let n = u32::from(m.vf_count(pf));
        v.push((sr, 0x0001_0010 | tail << 20, all));
        v.push((sr + 4, 0, all)); // SR-IOV capabilities
        // control writable, status read-only; ARI Capable Hierarchy (bit 4) is RW in the lowest-numbered PF and hardwired 0 in the
        // others (PCIe Base 6.0 9.3.3.3.5)
        let ari_hier = if pf == 0 { SRIOV_ARI_HIER } else { 0 };
        v.push((sr + SRIOV_CONTROL, 0, !(SRIOV_VF_ENABLE | SRIOV_VF_MSE | ari_hier)));
        v.push((sr + 0x0c, n | n << 16, all)); // InitialVFs, TotalVFs
        v.push((sr + SRIOV_NUMVFS, (pf as u32) << 16, !0xffff)); // NumVFs writable; function dependency link = the PF
        v.push((sr + 0x14, m.first_vf_offset(pf) as u32 | 1 << 16, all)); // First VF Offset, VF Stride 1
        v.push((sr + 0x18, u32::from(m.vf_device_id.wrapping_add(0x100 * pf as u16)) << 16, all));
        v.push((sr + 0x1c, 0x553, all)); // supported page sizes
        v.push((sr + 0x20, 1, !0xffff_ffff)); // system page size
        let mut i = 0usize;
        while i < 6 {
            let b = m.vf_bars[i];
            let off = sr + SRIOV_VF_BAR + 4 * i as u32;
            if b.size == 0 {
                v.push((off, 0, all));
                i += 1;
            } else if b.is64 {
                let lo = if b.size >= 1 << 32 { all } else { (b.size - 1) as u32 };
                let hi = if b.size > 1 << 32 { ((b.size >> 32) - 1) as u32 } else { 0 };
                v.push((off, 0x4 | u32::from(b.prefetch) << 3, lo));
                v.push((off + 4, 0, hi));
                i += 2;
            } else {
                v.push((off, u32::from(b.prefetch) << 3, (b.size - 1) as u32));
                i += 1;
            }
        }
        v.push((sr + 0x3c, 0, all));
    }
    if ptm0 {
        v.extend(ptm_words(c));
    }
    v
}

/// The image of function 0 (and of every single-function core).
pub fn image(c: &CoreCfg) -> Vec<(u32, u32, u32)> {
    image_pf(c, 0)
}

/// The DSN capability's two data words for `dsn` (`cfg_dsn`: [31:0] at offset 4, [63:32] at offset 8).
pub fn dsn_words(dsn: u64) -> [(u32, u32); 2] {
    [(DSN_CAP + 4, dsn as u32), (DSN_CAP + 8, (dsn >> 32) as u32)]
}

/// Write the image (values and masks) into the engine's configuration space.
pub fn seed(e: &mut Engine, c: &CoreCfg, dsn: u64) {
    let img = image(c);
    // the extended space (0x100..0xFFF) is read-only everywhere the image does not define a register (the engine's mask
    // default is writable)
    for o in (0x100..4 * CFG_WORDS as u32).step_by(4) {
        e.write_config_space(o, 0);
        e.write_config_space_mask(o, 0xffff_ffff);
    }
    for (o, val, ro) in img {
        e.write_config_space(o, val);
        e.write_config_space_mask(o, ro);
    }
    e.write_config_space_w1c(c.caps.link_ctl(), (LNKSTA_LBMS | LNKSTA_LABS) << 16);
    if c.dsn_enabled {
        for (o, v) in dsn_words(dsn) {
            e.write_config_space(o, v);
        }
    }
}

/// Refresh the PCI Express capability's Link Status and Link Status 2 from the LTSSM window of the engine, after any training or
/// retraining: Link Training (bit 11) while the LTSSM is out of L0; at L0 the current link speed (generation number, bits 3:0) and
/// the negotiated width (lanes, bits 9:4), the Link Bandwidth Management / Autonomous Bandwidth Status bits the LTSSM raised
/// (`LtssmObs::bw_events`), and in Link Status 2 the Equalization Complete / Phase bits once Recovery.Equalization ran and the
/// Retimer Presence bits the engine tracks. `seen` is the `(l0_entries, training)` the registers reflect; nothing is written
/// when it and the events are unchanged. Returns whether a register was written.
pub fn sync_link_status(e: &mut Engine, caps: CapMap, seen: &mut (u32, bool)) -> bool {
    let o = e.ltssm_x.obs.clone();
    let training = o.state.get() != 0x10;
    let bw = o.bw_events.get();
    if (o.l0_entries.get(), training) == *seen && (bw == 0 || training) {
        return false;
    }
    *seen = (o.l0_entries.get(), training);
    let lc = e.read_config_space(caps.link_ctl());
    let mut ls = lc >> 16;
    ls = (ls & !LNKSTA_TRAINING) | if training { LNKSTA_TRAINING } else { 0 };
    if !training {
        let lanes = u32::from(o.width.get());
        if lanes != 0 {
            ls = (ls & !0x3ff) | pcievhost::ltssm_rate::ts_rate_to_gen(o.rate.get()) as u32 | lanes << 4;
        }
        if bw & pcievhost::ltssm::BW_MGMT != 0 {
            ls |= LNKSTA_LBMS;
        }
        if bw & pcievhost::ltssm::BW_AUTONOMOUS != 0 {
            ls |= LNKSTA_LABS;
        }
        o.bw_events.set(0);
        write_link_status2(e, caps, o.eq_complete.get());
    }
    e.write_config_space(caps.link_ctl(), lc & 0xffff | ls << 16);
    true
}

/// Link Status 2 (the upper half of Link Control 2) at link-up: the Equalization bits when a Gen3+ rate was equalized (`eq_done`),
/// and the Retimer bits the engine derives (`Engine::get_link_status2`). The composed path writes it from the LTSSM's
/// `eq_complete`; the fast path, which has no LTSSM, passes `eq_done` from the settled rate.
pub fn write_link_status2(e: &mut Engine, caps: CapMap, eq_done: bool) {
    let lc2 = e.read_config_space(caps.link_ctl2());
    let ls2 = u32::from(e.get_link_status2()) | if eq_done { LNKSTA2_EQ_DONE } else { 0 };
    e.write_config_space(caps.link_ctl2(), lc2 & 0xffff | ls2 << 16);
}

/// A write of 1 to Link Control's Retrain Link bit: clear it (it reads 0) and return the Target Link Speed of Link Control 2 (0 =
/// none written / the reset value of a lower-than-capable link is the capability, so 0 only means "keep the speed").
pub fn take_retrain(e: &mut Engine, caps: CapMap) -> Option<u32> {
    let lc = e.read_config_space(caps.link_ctl());
    if lc & LINKCTL_RETRAIN == 0 {
        return None;
    }
    e.write_config_space(caps.link_ctl(), lc & !LINKCTL_RETRAIN);
    Some(e.read_config_space(caps.link_ctl2()) & 0xf)
}

/// The value a write to PM Control/Status leaves in the register: a PowerState the Function does not support (D1 and D2: Power
/// Management Capabilities D1 Support / D2 Support are 0) is discarded, "the write operation must complete normally; however, the
/// data is discarded and no state change occurs" (PCIe Base 6.0 7.5.2.2); the other bits take the written value. `old` is the
/// register before the write, `new` what the mask let through.
pub fn pmcsr_after_write(old: u32, new: u32) -> u32 {
    match new & 3 {
        1 | 2 => new & !3 | old & 3,
        _ => new,
    }
}

/// Apply [`pmcsr_after_write`] to the engine's PM Control/Status after the host's write; `last` is the PowerState seen the last time.
/// Returns whether it changed the register.
pub fn filter_power_state(e: &mut Engine, last: &mut u32) -> bool {
    let cur = e.read_config_space(PMCSR);
    let fixed = pmcsr_after_write(*last, cur);
    if fixed != cur {
        e.write_config_space(PMCSR, fixed);
    }
    *last = fixed & 3;
    fixed != cur
}

/// Interrupt Status (Status bit 3) follows the INTx line the application asserts, whatever the Interrupt Disable bit says ("Setting
/// the Interrupt Disable bit has no effect on the state of this bit", PCIe Base 6.0 7.5.1.1.4).
/// Returns whether it changed the register.
pub fn set_intx_status(e: &mut Engine, pending: bool) -> bool {
    let w = e.read_config_space(COMMAND);
    let n = if pending { w | STATUS_INTX } else { w & !STATUS_INTX };
    if n != w {
        e.write_config_space(COMMAND, n);
    }
    n != w
}

/// What a Function Level Reset leaves alone (PCIe Base 6.0 6.6.2): in Device Control Max_Payload_Size (7:5); in Link Control ASPM
/// Control (1:0), RCB (3), Common Clock Configuration (6), Extended Synch (7), Enable Clock Power Management (8) and Hardware
/// Autonomous Width Disable (9); in Link Control 2 Hardware Autonomous Speed Disable (5). Link Status and Link Status 2 describe the
/// Link, which an FLR must not affect ("The Link state must not be affected by an FLR").
pub const FLR_KEEP_DEVCTL: u32 = 0x00e0;
pub const FLR_KEEP_LINKCTL: u32 = 0x03cb;
pub const FLR_KEEP_LINKCTL2: u32 = LINKCTL2_HASD;

/// [`seed`] at the end of a Function Level Reset: the registers return to their initial values except those [`FLR_KEEP_DEVCTL`] and
/// the like name, and the Link Status registers.
pub fn seed_flr(e: &mut Engine, c: &CoreCfg, dsn: u64) {
    let (dc, lc, lc2) = (e.read_config_space(c.caps.dev_ctl()), e.read_config_space(c.caps.link_ctl()), e.read_config_space(c.caps.link_ctl2()));
    seed(e, c, dsn);
    let keep = |o: u32, old: u32, m: u32, e: &mut Engine| {
        let n = e.read_config_space(o);
        e.write_config_space(o, n & !m | old & m);
    };
    keep(c.caps.dev_ctl(), dc, FLR_KEEP_DEVCTL, e);
    keep(c.caps.link_ctl(), lc, FLR_KEEP_LINKCTL | 0xffff_0000, e);
    keep(c.caps.link_ctl2(), lc2, FLR_KEEP_LINKCTL2 | 0xffff_0000, e);
}

/// The configuration space of a VF (PCIe Base 6.0 7.5 "VF" attribute columns and 9.3.4): Vendor ID and Device ID read FFFFh (7.5.1.1.1,
/// 7.5.1.1.2; the PF's VF Device ID register carries the real one), Command has only Bus Master Enable (I/O and Memory Space Enable
/// and Interrupt Disable are VF ROZ, Parity Error Response and SERR# Enable VF RsvdP; Memory Space follows the PF's VF MSE), Header
/// Type, BIST, Cache Line Size, Latency Timer and Interrupt Line/Pin read 0, a PCI Express capability whose Device Control is RsvdP
/// except Initiate FLR (the PF's settings apply), and an MSI-X capability.
pub fn image_vf(c: &CoreCfg, msix_table_size: u32, msix_table_off: u32, msix_pba_off: u32) -> Vec<(u32, u32, u32)> {
    let all = 0xffff_ffff;
    vec![
        (0x00, all, all),
        (0x04, 0x0010 << 16, !0x0004),
        (0x08, c.class_code << 8 | u32::from(c.revision_id), all),
        (0x2c, u32::from(c.subsys_id) << 16 | u32::from(c.subsys_vendor_id), all),
        (0x34, PCIE_CAP, all),
        (PCIE_CAP, 0x0002 << 16 | MSIX_CAP << 8 | 0x10, all),
        (PCIE_CAP + 4, u32::from(c.max_payload_cap) | u32::from(c.ext_tag) << 5 | 1 << 15 | 1 << 28, all),
        (DEV_CTL, 0, !(DEVCTL_FLR)),
        (MSIX_CAP, ((msix_table_size - 1) & 0x7ff) << 16 | 0x11, !(0xc000 << 16)),
        (MSIX_CAP + 4, msix_table_off, all),
        (MSIX_CAP + 8, msix_pba_off, all),
    ]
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

#[cfg(test)]
mod tests {
    use super::*;

    fn word(img: &[(u32, u32, u32)], o: u32) -> (u32, u32) {
        let (_, v, m) = *img.iter().find(|w| w.0 == o).unwrap_or_else(|| panic!("no word at {o:#x}"));
        (v, m)
    }

    fn cfg() -> CoreCfg {
        let mut c = CoreCfg { msix_enabled: true, msix_table_size: 16, msix_table_off: 0xe000, msix_pba_off: 0xf800, ..Default::default() };
        c.bars[0].size = 0x10000;
        c.intx_pin = 1;
        c.dsn_enabled = true;
        c
    }

    #[test]
    fn capability_chain_msix_dsn_intx_flr() {
        let img = image(&cfg());
        // PM -> MSI -> PCI Express -> MSI-X -> end
        assert_eq!(word(&img, PM_CAP).0 >> 8 & 0xff, MSI_CAP);
        assert_eq!(word(&img, MSI_CAP).0 >> 8 & 0xff, PCIE_CAP);
        assert_eq!(word(&img, PCIE_CAP).0 >> 8 & 0xff, MSIX_CAP);
        let (m0, m0_ro) = word(&img, MSIX_CAP);
        assert_eq!(m0 & 0xffff, 0x0011, "capability ID 0x11, next 0");
        assert_eq!(m0 >> 16, 15, "table size field is vectors - 1");
        assert_eq!(m0_ro >> 16, 0x3fff, "enable (bit 15) and function mask (bit 14) are the only writable bits");
        assert_eq!(word(&img, MSIX_CAP + 4).0, 0xe000);
        assert_eq!(word(&img, MSIX_CAP + 8).0, 0xf800);
        assert_eq!(word(&img, DSN_CAP).0, 0x0001_0003);
        assert_eq!(word(&img, 0x3c).0 >> 8 & 0xff, 1, "interrupt pin INTA");
        assert_ne!(word(&img, PCIE_CAP + 4).0 & (1 << 28), 0, "device capabilities: FLR capable");
        assert_eq!(word(&img, DEV_CTL).1 & DEVCTL_FLR, 0, "Initiate FLR is writable");
        // without MSI-X the PCI Express capability ends the list and no MSI-X words exist
        let plain = image(&CoreCfg { msix_enabled: false, ..cfg() });
        assert_eq!(word(&plain, PCIE_CAP).0 >> 8 & 0xff, 0);
        assert!(plain.iter().all(|w| w.0 != MSIX_CAP));
    }

    /// PG213 v1.3 "Configuration Space" Table 2: PM 0x40, MSI 0x48, MSI-X 0x60, PCI Express 0x70 (Device Control at 0x78, Link
    /// Control 0x80, Link Control 2 0xA0); the list runs PM -> MSI -> MSI-X -> PCI Express. The default layout is untouched.
    #[test]
    fn the_pg213_layout_puts_the_pcie_capability_at_0x70() {
        let c = CoreCfg { caps: CapMap::PG213, ..cfg() };
        let img = image(&c);
        assert_eq!(word(&img, PM_CAP).0 >> 8 & 0xff, MSI_CAP);
        assert_eq!(word(&img, MSI_CAP).0 >> 8 & 0xff, 0x60, "MSI -> MSI-X");
        let (m0, m0_ro) = word(&img, 0x60);
        assert_eq!((m0 & 0xff, m0 >> 8 & 0xff, m0 >> 16), (0x11, 0x70, 15), "MSI-X at 0x60, next the PCI Express capability, table size - 1");
        assert_eq!(m0_ro >> 16, 0x3fff);
        assert_eq!(word(&img, 0x64).0, 0xe000);
        assert_eq!(word(&img, 0x68).0, 0xf800);
        assert_eq!(word(&img, 0x70).0 & 0xffff_00ff, 0x0002_0010, "PCI Express capability 0x10, version 2, endpoint");
        assert_eq!(word(&img, 0x70).0 >> 8 & 0xff, 0, "the PCI Express capability ends the list");
        assert_ne!(word(&img, 0x74).0 & (1 << 28), 0, "device capabilities: FLR capable");
        assert_eq!(word(&img, 0x78).0 & 0xffff, 0x2810, "Device Control at 0x78");
        assert_eq!(word(&img, 0x7c).0 & 0xf, 3, "Link Capabilities at 0x7C: Gen3");
        assert_eq!(word(&img, 0xa0).0 & 0xf, 3, "Link Control 2 at 0xA0: target speed");
        assert!(img.iter().all(|w| w.0 != 0xa4 || w.1 == 0), "nothing past 0xA0 but zeros");
        assert_eq!(c.caps.dev_ctl(), 0x78);
        // the default layout is what it always was (every recorded trace depends on it)
        let d = image(&cfg());
        assert_eq!((word(&d, DEV_CTL).0 & 0xffff, DEV_CTL), (0x2810, 0x68));
        // without MSI the list goes PM -> MSI-X -> PCI Express
        let nomsi = image(&CoreCfg { msi_enabled: false, ..c.clone() });
        assert_eq!(word(&nomsi, PM_CAP).0 >> 8 & 0xff, 0x60);
        // without MSI-X: PM -> MSI -> PCI Express
        let nomsix = image(&CoreCfg { msix_enabled: false, ..c.clone() });
        assert_eq!(word(&nomsix, MSI_CAP).0 >> 8 & 0xff, 0x70);
        assert!(nomsix.iter().all(|w| w.0 != 0x60));
    }

    #[test]
    fn pcie_cap_offset_is_a_parameter() {
        let p = |v: i64| move |n: &str| (n == "PCIE_CAP_OFFSET").then_some(v);
        assert_eq!(CoreCfg::from_params(&p(0x70)).unwrap().caps, CapMap::PG213);
        assert_eq!(CoreCfg::from_params(&p(0x60)).unwrap().caps, CapMap::LEGACY);
        assert_eq!(CoreCfg::from_params(&|_: &str| None).unwrap().caps, CapMap::LEGACY, "0x60 by default");
        assert!(CoreCfg::from_params(&p(0x68)).is_err());
    }

    #[test]
    fn an_unsupported_power_state_write_is_discarded() {
        // PCIe Base 6.0 7.5.2.2: D1 and D2 are not supported (PMC bits 9 and 10 read 0): the write completes, nothing changes
        assert_eq!(pmcsr_after_write(0, 1), 0);
        assert_eq!(pmcsr_after_write(0, 2 | 1 << 8), 1 << 8, "the other bits take the written value");
        assert_eq!(pmcsr_after_write(3, 1), 3, "D3hot stays");
        assert_eq!(pmcsr_after_write(0, 3), 3);
        assert_eq!(pmcsr_after_write(3, 0), 0);
    }

    #[test]
    fn a_vf_has_only_bus_master_and_flr_writable() {
        let c = CoreCfg { multi: Some(crate::cfg::MultiCfg { pfs: 1, vfs: [2, 0, 0, 0], vfs_hi: [0; 4], vf_device_id: 0xa03f, vf_bars: Default::default(), vf_msix_table_size: 2, vf_msix_table_off: 0, vf_msix_pba_off: 0x100 }), ..cfg() };
        let img = image_vf(&c, 2, 0, 0x100);
        assert_eq!(word(&img, 0).0, 0xffff_ffff, "Vendor ID and Device ID of a VF read FFFFh");
        assert_eq!(!word(&img, 4).1 & 0xffff, 4);
        assert_eq!(!word(&img, DEV_CTL).1 & 0xffff, DEVCTL_FLR);
    }

    #[test]
    fn the_10_bit_tag_enable_is_rw_only_with_the_requester_capability() {
        // PCIe Base 6.0 7.5.3.15 / 7.5.3.16: Device Control 2 bit 12 is RW when Device Capabilities 2 bit 17 is set, else RsvdP
        let plain = image(&cfg());
        assert_eq!(word(&plain, PCIE_CAP + 0x24).0 & DEVCAP2_TAG10_REQ, 0);
        assert_eq!(!word(&plain, PCIE_CAP + 0x28).1 & 0xffff, DEVCTL2_RW);
        // Completion Timeout programming (7.5.3.15 / 7.5.3.16): with Range A advertised the Completion Timeout Value is RW, the Disable bit stays RsvdP
        // until Disable Supported is advertised too
        let range_a = image(&CoreCfg { cto_ranges: 0b0001, ..cfg() });
        assert_eq!(word(&range_a, PCIE_CAP + 0x24).0 & DEVCAP2_CTO, 0b0001);
        assert_eq!(!word(&range_a, PCIE_CAP + 0x28).1 & 0xffff, DEVCTL2_RW | DEVCTL2_CTO_VALUE);
        let with_disable = image(&CoreCfg { cto_ranges: 0b1_0011, ..cfg() });
        assert_eq!(!word(&with_disable, PCIE_CAP + 0x28).1 & 0xffff, DEVCTL2_RW | DEVCTL2_CTO_VALUE | DEVCTL2_CTO_DISABLE);
        assert_eq!(word(&plain, PCIE_CAP + 0x24).0 & DEVCAP2_CTO, 0);
        let tag10 = image(&CoreCfg { tag10_req: true, ..cfg() });
        assert_eq!(word(&tag10, PCIE_CAP + 0x24).0 & DEVCAP2_TAG10_REQ, DEVCAP2_TAG10_REQ);
        assert_eq!(!word(&tag10, PCIE_CAP + 0x28).1 & 0xffff, DEVCTL2_RW | DEVCTL2_TAG10_EN);
    }

    /// The extended capability IDs of a configuration space image, in list order (the chain walked from 0x100 as software does).
    fn ext_chain(img: &[(u32, u32, u32)]) -> Vec<(u32, u32)> {
        let (mut off, mut out) = (0x100u32, Vec::new());
        while off != 0 && out.len() < 16 {
            let h = word(img, off).0;
            if h == 0 {
                break;
            }
            out.push((off, h & 0xffff));
            off = (h >> 20) & 0xffc;
        }
        out
    }

    #[test]
    fn the_ptm_capability_is_in_pf0_only_at_the_end_of_its_list() {
        // PCIe Base 6.0 7.9.15: "this Capability is required in exactly one Function of the Upstream Port and that Capability controls the PTM behavior of all PTM capable Functions"
        for (vfs, dsn) in [([2u16, 1, 0, 0], true), ([2, 1, 0, 0], false), ([0, 0, 0, 0], true), ([0, 0, 0, 0], false)] {
            let c = CoreCfg { ptm: true, dsn_enabled: dsn, multi: Some(crate::cfg::MultiCfg { pfs: 3, vfs, vfs_hi: [0; 4], vf_device_id: 0xa03f, vf_bars: Default::default(), vf_msix_table_size: 2, vf_msix_table_off: 0, vf_msix_pba_off: 0x100 }), ..cfg() };
            let ids = |pf| ext_chain(&image_pf(&c, pf)).into_iter().map(|x| x.1).collect::<Vec<_>>();
            let base = if dsn { vec![0x03, 0x0e] } else { vec![0x0e] };
            let with = |extra: &[u32]| base.iter().chain(extra).copied().collect::<Vec<_>>();
            if vfs[0] != 0 {
                assert_eq!(ids(0), with(&[0x10, 0x1f]), "PF0: [DSN] ARI SR-IOV PTM");
                assert_eq!(ext_chain(&image_pf(&c, 0)).last().map(|x| x.0), Some(ptm_cap(&c)), "the PTM capability is at ptm_cap()");
                assert_eq!(ptm_cap(&c), sriov_cap(&c) + SRIOV_SIZE);
            } else {
                assert_eq!(ids(0), with(&[0x1f]), "PF0: [DSN] ARI PTM");
                assert_eq!(ptm_cap(&c), ari_cap(&c) + 8);
            }
            let pf0 = image_pf(&c, 0);
            assert_eq!(word(&pf0, ptm_cap(&c) + 4).0, PTM_CAPABILITY, "Requester Capable, 4 ns");
            assert_eq!(!word(&pf0, ptm_cap(&c) + 8).1 & 0xffff, PTM_CTL_ENABLE | 0xff00, "PTM Enable and Effective Granularity writable");
            for pf in 1..3 {
                assert!(!ids(pf).contains(&0x1f), "PF{pf} has no PTM capability");
            }
        }
    }

    #[test]
    fn dsn_words_are_lower_then_upper() {
        assert_eq!(dsn_words(0x0123_4567_89ab_cdef), [(DSN_CAP + 4, 0x89ab_cdef), (DSN_CAP + 8, 0x0123_4567)]);
    }
}
