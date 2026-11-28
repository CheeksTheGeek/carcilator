// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma IP configuration as the generated shell passes it to the foreign instance: the pcie4 core's parameters
//! (`pcie4_carc::cfg::param`, the BAR sizes among them) plus the QDMA's own (below).

use crate::dev::QdmaCfg;
use pcie4_axis::Alignment;
use pcie4_carc::cfg::CoreCfg;

pub mod param {
    /// `num_queues` (Vivado), 1..=2048.
    pub const QUEUES: &str = "NUM_QUEUES";
    /// 1 = the AXI-Stream (+ completion) interface is present, 1 = the AXI-MM interface is present.
    pub const ST: &str = "QDMA_ST";
    pub const MM: &str = "QDMA_MM";
    /// 1 = descriptor bypass interface (`dsc_byp_mode`).
    pub const DSC_BYP: &str = "DSC_BYP";
    /// SR-IOV (adds the `usr_flr_*` ports). The PFs and VFs are the core's `FUNCS` and `VF_COUNT_<p>`.
    pub const SRIOV: &str = "SRIOV";
    /// BAR index of the DMA register BAR and the AXI4-Lite master BAR (PG302: BAR0 64-bit 256 KB, BAR2 4 KB), 255 = absent.
    pub const DMA_BAR: &str = "DMA_BAR";
    pub const LITE_BAR: &str = "LITE_BAR";
}

/// The MSI-X table and PBA inside the PF DMA BAR (PG302 Table 84: 0x30000 / 0x34000).
pub const MSIX_TABLE_OFF: u32 = 0x3_0000;
pub const MSIX_PBA_OFF: u32 = 0x3_4000;

#[derive(Clone, Debug)]
pub struct ShellCfg {
    pub core: CoreCfg,
    pub q: QdmaCfg,
    pub dsc_byp: bool,
    pub sriov: bool,
    pub dma_bar: usize,
    pub lite_bar: Option<usize>,
}

impl ShellCfg {
    pub fn from_params(p: &dyn Fn(&str) -> Option<i64>) -> Result<ShellCfg, String> {
        let core = CoreCfg::from_params(p).map_err(|e| e.0)?;
        let g = |n: &str, d: i64| p(n).unwrap_or(d);
        let width = core.width.bits() / 8;
        let mut q = QdmaCfg::new(width);
        q.queues = g(param::QUEUES, 512) as u16;
        q.st = g(param::ST, 1) != 0;
        q.mm = g(param::MM, 1) != 0;
        // the function layout is the core's (FUNCS physical functions, VF_COUNT_<p> VFs each): the engines follow it
        let mut sriov = g(param::SRIOV, 0) != 0;
        match &core.multi {
            Some(m) => {
                q.pfs = m.pfs;
                q.vfs = m.vfs;
                sriov |= m.total_vfs() != 0;
            }
            None => q.pfs = 1,
        }
        let bar = |n: &str, d: i64| {
            let v = g(n, d);
            if v == 255 { None } else { Some(v as usize) }
        };
        let mut c = ShellCfg {
            core,
            q,
            dsc_byp: g(param::DSC_BYP, 0) != 0,
            sriov,
            dma_bar: bar(param::DMA_BAR, 0).ok_or("DMA_BAR is required")?,
            lite_bar: bar(param::LITE_BAR, 2),
        };
        c.normalise();
        c.validate()?;
        Ok(c)
    }

    /// The engines' requester speaks client tags, DWORD-aligned, no straddle; the MSI-X table lives in the DMA BAR.
    pub fn normalise(&mut self) {
        let core = &mut self.core;
        core.client_tag = true;
        core.cq_align = Alignment::DwordAligned;
        core.rq_align = Alignment::DwordAligned;
        core.straddle = 0;
        if core.msix_enabled {
            core.msix_table_size = crate::dev::MSIX_VECS as u32;
            core.msix_table_bir = self.dma_bar as u8;
            core.msix_table_off = MSIX_TABLE_OFF;
            core.msix_pba_bir = self.dma_bar as u8;
            core.msix_pba_off = MSIX_PBA_OFF;
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.q.pfs == 0 || self.q.pfs as usize > crate::dev::PF_MAX {
            return Err(format!("{} PFs: 1..=4 (PG302)", self.q.pfs));
        }
        if self.q.queues == 0 || self.q.queues > 2048 {
            return Err(format!("{} queues: 1..=2048", self.q.queues));
        }
        if !self.q.st && !self.q.mm {
            return Err("neither the AXI-MM nor the AXI-Stream interface".into());
        }
        let size = self.core.bars.get(self.dma_bar).map_or(0, |b| b.size);
        if size < 0x4_0000 && self.core.msix_enabled {
            return Err(format!("DMA BAR {} is {size:#x} bytes: the MSI-X table at {MSIX_TABLE_OFF:#x} needs >= 256 KB", self.dma_bar));
        }
        Ok(())
    }

    pub fn beat_bytes(&self) -> usize {
        self.core.width.bits() / 8
    }
}
