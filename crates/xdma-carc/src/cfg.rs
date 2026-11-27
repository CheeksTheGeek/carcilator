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
}

impl XdmaCfg {
    pub fn from_params(p: &dyn Fn(&str) -> Option<i64>) -> Result<XdmaCfg, String> {
        let mut core = CoreCfg::from_params(p).map_err(|e| e.0)?;
        let g = |n: &str, d: i64| p(n).unwrap_or(d);
        let bar = |n: &str| {
            let v = g(n, 255);
            if v == 255 { None } else { Some(v as usize) }
        };
        let dma_bar = bar(param::DMA_BAR).ok_or("DMA_BAR is required")?;
        let c = XdmaCfg {
            core: core.clone(),
            st: g(param::ST, 0) != 0,
            h2c: g(param::NUM_H2C, 1) as usize,
            c2h: g(param::NUM_C2H, 1) as usize,
            usr_irq: g(param::NUM_USR_IRQ, 1) as usize,
            lite_bar: bar(param::LITE_BAR),
            dma_bar,
            byp_bar: bar(param::BYP_BAR),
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
        if core.msix_enabled {
            core.msix_table_size = MSIX_VECTORS;
            core.msix_table_bir = self.dma_bar as u8;
            core.msix_table_off = MSIX_TABLE_OFF;
            core.msix_pba_bir = self.dma_bar as u8;
            core.msix_pba_off = MSIX_PBA_OFF;
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.h2c > 4 || self.c2h > 4 {
            return Err(format!("{} H2C / {} C2H channels: at most 4 each (PG195)", self.h2c, self.c2h));
        }
        if self.h2c + self.c2h == 0 {
            return Err("no DMA channel".into());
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
