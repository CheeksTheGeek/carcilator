// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! BAR and address translation (PG194 v3.0 Chapter 4, "BAR and Address Translation"): the aperture checks of the configuration and the
//! two translation directions. Pure functions.

use crate::fault::{self, Fault};
use crate::rules::Rule;

/// One AXI BAR (AXI to PCIe window): AXI addresses `base..=high` leave on PCIe at `to_pcie | offset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AxiBar {
    pub base: u64,
    pub high: u64,
    pub to_pcie: u64,
}

impl AxiBar {
    pub fn size(&self) -> u64 {
        self.high.wrapping_sub(self.base).wrapping_add(1)
    }
}

/// Static checks of a window: the rules a configuration breaks ([`Rule::TrnAperture`], [`Rule::TrnAlign`], [`Rule::TrnWidth`]).
pub fn check_window(b: &AxiBar, axi_addr_bits: u32) -> Vec<Rule> {
    let f = fault::current();
    let mut v = Vec::new();
    let size = b.size();
    let pow2 = size.is_power_of_two() || f == Fault::ApertureNotPow2 && size != 0 && b.high >= b.base;
    if b.high < b.base || !pow2 || size < 4096 {
        v.push(Rule::TrnAperture);
    }
    let low = if size.is_power_of_two() { size - 1 } else { 0 };
    let mask = if f == Fault::XlatLowBits { low >> 1 } else { low };
    if b.to_pcie & mask != 0 {
        v.push(Rule::TrnAlign);
    }
    let lim = if f == Fault::AxiWidth64 { 64 } else { 48 };
    if axi_addr_bits > lim || (lim < 64 && b.high >> lim != 0) {
        v.push(Rule::TrnWidth);
    }
    v
}

/// AXI address -> PCIe address through the windows with the registers' translation values (`trans[n]` = AXIBAR2PCIEBAR_n).
pub fn axi_to_pcie(bars: &[AxiBar], trans: &[u64], addr: u64) -> Option<u64> {
    let f = fault::current();
    for (n, a) in bars.iter().enumerate() {
        if addr >= a.base && addr <= a.high {
            let mask = a.high - a.base;
            let t = trans.get(n).copied().unwrap_or(a.to_pcie);
            if f == Fault::AxiPcieNoOffset {
                return Some(t & !mask);
            }
            return Some((t & !mask) | (addr & mask));
        }
    }
    if f == Fault::MissOkay {
        return Some(addr);
    }
    None
}

/// PCIe BAR n offset -> AXI address (`C_PCIEBAR2AXIBAR_n` plus the offset in the BAR).
pub fn pcie_to_axi(pcie2axi: &[u64; 6], bar: usize, off: u64) -> u64 {
    let base = pcie2axi.get(bar).copied().unwrap_or(0);
    if fault::current() == Fault::PcieAxiWrongBase { base.wrapping_add(off).wrapping_add(4096) } else { base.wrapping_add(off) }
}
