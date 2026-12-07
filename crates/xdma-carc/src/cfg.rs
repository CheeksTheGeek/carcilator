// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xdma IP configuration as the generated shell passes it to the foreign instance: the pcie4 core's parameters
//! (`pcie4_carc::cfg::param`, the BAR sizes among them) plus the DMA subsystem's own (below).

use pcie4_axis::Alignment;
use pcie4_carc::cfg::CoreCfg;

pub mod param {
    /// 1 = AXI4-Stream (H2C/C2H streams), 0 = AXI4 memory mapped.
    pub const ST: &str = "XDMA_ST";
    pub const NUM_H2C: &str = "NUM_H2C";
    pub const NUM_C2H: &str = "NUM_C2H";
    pub const NUM_USR_IRQ: &str = "NUM_USR_IRQ";
    /// BAR index of the PCIe-to-AXI-Lite master BAR, the DMA (register) BAR, the AXI bypass BAR; 255 = absent.
    pub const LITE_BAR: &str = "LITE_BAR";
    pub const DMA_BAR: &str = "DMA_BAR";
    pub const BYP_BAR: &str = "BYP_BAR";
    /// Descriptor bypass: one bit per channel (LSB = channel 0); RD = H2C channels, WR = C2H channels (Vivado dsc_bypass_rd / _wr).
    pub const DSC_BYP_RD: &str = "DSC_BYP_RD";
    pub const DSC_BYP_WR: &str = "DSC_BYP_WR";
    /// 1 = AXI Bridge functional mode (PG194 / Vivado `functional_mode AXI_Bridge`): no DMA channels, no DMA BAR.
    pub const BRIDGE: &str = "BRIDGE";
    /// 1 = the AXI Bridge for PCI Express Gen3 core (`axi_pcie3`, PG194): `s_axi_ctl_*` / `intx_msi_*` ports, a read completion timeout is SLVERR.
    pub const GEN3: &str = "GEN3";
    /// Number of AXI BARs (AXI to PCIe windows) and, per window n: AXIBAR_n / AXIBAR_HIGH_n (AXI aperture), AXIBAR2PCIEBAR_n (the
    /// PCIe address the window starts at); PCIEBAR2AXIBAR_n: the AXI address PCIe BAR n starts at.
    pub const AXIBAR_NUM: &str = "AXIBAR_NUM";
    pub fn axibar(n: usize) -> String {
        format!("AXIBAR_{n}")
    }
    pub fn axibar_high(n: usize) -> String {
        format!("AXIBAR_HIGH_{n}")
    }
    pub fn axibar2pciebar(n: usize) -> String {
        format!("AXIBAR2PCIEBAR_{n}")
    }
    pub fn pciebar2axibar(n: usize) -> String {
        format!("PCIEBAR2AXIBAR_{n}")
    }
}

/// One AXI-to-PCIe window of the bridge (PG194 "AXI BAR n"): AXI addresses `base..=high` become PCIe addresses starting at `to_pcie`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AxiBar {
    pub base: u64,
    pub high: u64,
    pub to_pcie: u64,
}

/// AXI Bridge functional mode (the `xdma` IP with `functional_mode AXI_Bridge`; behaviour from PG194).
#[derive(Clone, Debug, Default)]
pub struct BridgeCfg {
    /// PCIe BAR n -> AXI base address (`C_PCIEBAR2AXIBAR_n`): an access at offset `o` of BAR n becomes AXI address `pcie2axi[n] + o`.
    pub pcie2axi: [u64; 6],
    pub axibars: Vec<AxiBar>,
    /// The AXI Bridge for PCI Express Gen3 core rather than the DMA/Bridge Subsystem in Bridge mode.
    pub gen3: bool,
}

/// Offset of the MSI-X table and PBA inside the DMA BAR (PG195 MSI-X vector table and PBA at 0x8000 / 0x8FE0 of the DMA BAR).
pub const MSIX_TABLE_OFF: u32 = 0x8000;
pub const MSIX_PBA_OFF: u32 = 0x8fe0;
pub const MSIX_VECTORS: u32 = 32;

#[derive(Clone, Debug)]
pub struct XdmaCfg {
    pub core: CoreCfg,
    pub st: bool,
    pub h2c: usize,
    pub c2h: usize,
    pub usr_irq: usize,
    pub lite_bar: Option<usize>,
    pub dma_bar: usize,
    pub byp_bar: Option<usize>,
    /// Channels (bit k = channel k) whose descriptors come from the `h2c_dsc_byp_*` / `c2h_dsc_byp_*` ports instead of host memory.
    pub dsc_byp_h2c: u8,
    pub dsc_byp_c2h: u8,
    pub bridge: Option<BridgeCfg>,
}

impl XdmaCfg {
    pub fn from_params(p: &dyn Fn(&str) -> Option<i64>) -> Result<XdmaCfg, String> {
        let mut core = CoreCfg::from_params(p).map_err(|e| e.0)?;
        let g = |n: &str, d: i64| p(n).unwrap_or(d);
        let bar = |n: &str| {
            let v = g(n, 255);
            if v == 255 { None } else { Some(v as usize) }
        };
        let bridge = (g(param::BRIDGE, 0) != 0).then(|| {
            let mut b = BridgeCfg { gen3: g(param::GEN3, 0) != 0, ..Default::default() };
            for n in 0..6 {
                b.pcie2axi[n] = g(&param::pciebar2axibar(n), 0) as u64;
            }
            for n in 0..(g(param::AXIBAR_NUM, 1) as usize).min(6) {
                b.axibars.push(AxiBar { base: g(&param::axibar(n), 0) as u64, high: g(&param::axibar_high(n), 0) as u64, to_pcie: g(&param::axibar2pciebar(n), 0) as u64 });
            }
            b
        });
        let dma_bar = if bridge.is_some() { 255 } else { bar(param::DMA_BAR).ok_or("DMA_BAR is required")? };
        let c = XdmaCfg {
            core: core.clone(),
            st: g(param::ST, 0) != 0,
            h2c: g(param::NUM_H2C, 1) as usize,
            c2h: g(param::NUM_C2H, 1) as usize,
            usr_irq: g(param::NUM_USR_IRQ, 1) as usize,
            lite_bar: bar(param::LITE_BAR),
            dma_bar,
            byp_bar: bar(param::BYP_BAR),
            dsc_byp_h2c: g(param::DSC_BYP_RD, 0) as u8,
            dsc_byp_c2h: g(param::DSC_BYP_WR, 0) as u8,
            bridge,
        };
        core = c.core;
        let mut c = XdmaCfg { core, ..c };
        c.normalise();
        c.validate()?;
        Ok(c)
    }

    /// The DMA engine's own requester speaks client tags, DWORD-aligned, no straddle; MSI-X (when on) lives in the DMA BAR.
    pub fn normalise(&mut self) {
        let core = &mut self.core;
        core.client_tag = true;
        core.cq_align = Alignment::DwordAligned;
        core.rq_align = Alignment::DwordAligned;
        core.straddle = 0;
        if core.msix_enabled && self.bridge.is_none() {
            core.msix_table_size = MSIX_VECTORS;
            core.msix_table_bir = self.dma_bar as u8;
            core.msix_table_off = MSIX_TABLE_OFF;
            core.msix_pba_bir = self.dma_bar as u8;
            core.msix_pba_off = MSIX_PBA_OFF;
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(b) = &self.bridge {
            if self.h2c + self.c2h != 0 {
                return Err("AXI Bridge mode has no DMA channels".into());
            }
            for (n, a) in b.axibars.iter().enumerate() {
                let size = a.high.wrapping_sub(a.base).wrapping_add(1);
                if a.high < a.base || !size.is_power_of_two() || size < 4096 {
                    return Err(format!("AXI BAR {n}: {:#x}..={:#x} is not a power-of-two window of at least 4 KB (PG194)", a.base, a.high));
                }
                if a.to_pcie & (size - 1) != 0 {
                    return Err(format!("AXIBAR2PCIEBAR_{n} {:#x} has bits set below the {size:#x}-byte window (PG194: invalid translation value)", a.to_pcie));
                }
            }
            for n in 0..6 {
                let sz = self.core.bars[n].size;
                if sz != 0 && b.pcie2axi[n] & (sz - 1) != 0 {
                    return Err(format!("PCIEBAR2AXIBAR_{n} {:#x} has bits set below the {sz:#x}-byte BAR (PG194: invalid translation value)", b.pcie2axi[n]));
                }
            }
            return Ok(());
        }
        if self.h2c > 4 || self.c2h > 4 {
            return Err(format!("{} H2C / {} C2H channels: at most 4 each (PG195)", self.h2c, self.c2h));
        }
        if self.h2c + self.c2h == 0 {
            return Err("no DMA channel".into());
        }
        if self.dsc_byp_h2c >> self.h2c != 0 || self.dsc_byp_c2h >> self.c2h != 0 {
            return Err(format!("descriptor bypass mask {:#x}/{:#x} names a channel that is not there", self.dsc_byp_h2c, self.dsc_byp_c2h));
        }
        if self.usr_irq > 16 {
            return Err(format!("{} user interrupts: at most 16 (PG195)", self.usr_irq));
        }
        let size = self.core.bars[self.dma_bar].size;
        if (size < 0x10000 && self.core.msix_enabled) || size < 0x8000 {
            return Err(format!("DMA BAR {} is {size:#x} bytes: need >= 32 KB (64 KB with MSI-X)", self.dma_bar));
        }
        Ok(())
    }

    /// Bytes per AXI beat of the user-side interfaces.
    pub fn beat_bytes(&self) -> usize {
        self.core.width.bits() / 8
    }

    pub fn engines(&self) -> usize {
        self.h2c + self.c2h
    }
}
