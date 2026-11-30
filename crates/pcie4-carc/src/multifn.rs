// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The functions of a multi-function core other than function 0: PFs 1.. (a configuration space each, seeded like PF0's) and the SR-IOV
//! virtual functions (a space each, present while the PF's `VF Enable` is set and the VF is below `NumVFs`). Function 0 stays in the
//! endpoint engine (`ep.rs`); the core mirrors its SR-IOV words into [`MultiFn::sync_pf0`] so the VF map follows the host's writes.
//!
//! Function numbers are ARI function numbers (`crate::cfg::MultiCfg`). Configuration accesses to functions other than 0 travel as TLPs
//! (`Host::cfg_access`): a Type 0 request whose completer ID carries the function number on the fast path, a Type 1 request on the
//! composed path (the pcievhost endpoint engine answers every Type 0 request from function 0's space and cannot be changed; in
//! pass-through mode it hands a Type 1 request to the core), and the core (`core.rs` `serve_fn_cfg`) calls [`MultiFn::cfg_read`] /
//! [`MultiFn::cfg_write`] and sends the completion. Everything the application sees of a function (command bits, MSI-X enable / mask,
//! FLR) comes out of [`MultiFn::state`] and [`MultiFn::take_flr`].

use crate::cfg::{CoreCfg, MultiCfg};
use crate::cfgspace::{self, bar_decode, image_pf, sriov_cap, DEV_CTL, DEVCTL_FLR, MSIX_CAP, PCIE_CAP};
use std::collections::VecDeque;

/// The command / MSI-X state of one function as the application sees it (`cfg_function_status`, `cfg_interrupt_msix_enable`, ...).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FnState {
    pub io_en: bool,
    pub mem_en: bool,
    pub bme: bool,
    pub intx_dis: bool,
    pub msix_enable: bool,
    pub msix_mask: bool,
}

#[derive(Clone)]
struct Space {
    w: Vec<u32>,
    ro: Vec<u32>,
}

impl Space {
    fn from_image(img: &[(u32, u32, u32)]) -> Space {
        let mut s = Space { w: vec![0; cfgspace::CFG_WORDS], ro: vec![!0; cfgspace::CFG_WORDS] };
        for &(o, v, ro) in img {
            s.w[(o / 4) as usize] = v;
            s.ro[(o / 4) as usize] = ro;
        }
        s
    }

    fn write(&mut self, off: u32, v: u32, be: u8) {
        let i = (off / 4) as usize % cfgspace::CFG_WORDS;
        let m = (0..4).filter(|b| be >> b & 1 != 0).fold(0u32, |a, b| a | 0xff << (8 * b));
        let wr = m & !self.ro[i];
        self.w[i] = self.w[i] & !wr | v & wr;
    }
}

pub struct MultiFn {
    cfg: CoreCfg,
    m: MultiCfg,
    /// Function number -> configuration space (PF0: `None`, served by the engine; a VF: `Some` while enabled).
    spaces: Vec<Option<Space>>,
    pf0: Vec<u32>,
    flr: VecDeque<usize>,
    /// Configuration accesses served here (statistics for the run's end line).
    pub accesses: u64,
}

impl MultiFn {
    pub fn new(cfg: &CoreCfg) -> MultiFn {
        let m = cfg.multi.clone().expect("a multi-function configuration");
        let mut spaces: Vec<Option<Space>> = (0..m.functions()).map(|_| None).collect();
        for (pf, s) in spaces.iter_mut().enumerate().take(m.pfs as usize).skip(1) {
            *s = Some(Space::from_image(&image_pf(cfg, pf)));
        }
        MultiFn { cfg: cfg.clone(), m, spaces, pf0: vec![0; cfgspace::SNAPSHOT_WORDS_MULTI], flr: VecDeque::new(), accesses: 0 }
    }

    pub fn functions(&self) -> usize {
        self.m.functions()
    }

    pub fn multi(&self) -> &MultiCfg {
        &self.m
    }

    /// The words of PF0's configuration space the core mirrored (0x00..0x180).
    pub fn sync_pf0(&mut self, words: &[u32]) {
        let n = words.len().min(self.pf0.len());
        self.pf0[..n].copy_from_slice(&words[..n]);
        self.sync_vfs();
    }

    fn pf_words(&self, pf: usize) -> &[u32] {
        if pf == 0 { &self.pf0 } else { self.spaces[pf].as_ref().map_or(&self.pf0[..0], |s| &s.w[..cfgspace::SNAPSHOT_WORDS_MULTI]) }
    }

    /// (VF Enable, VF MSE, NumVFs) of PF `pf`.
    fn sriov(&self, pf: usize) -> (bool, bool, usize) {
        let w = self.pf_words(pf);
        let sr = (sriov_cap(&self.cfg) / 4) as usize;
        if w.len() <= sr + 4 || self.m.vfs[pf] == 0 {
            return (false, false, 0);
        }
        let c = w[sr + 2];
        (c & cfgspace::SRIOV_VF_ENABLE != 0, c & cfgspace::SRIOV_VF_MSE != 0, ((w[sr + 4] & 0xffff) as usize).min(self.m.vfs[pf] as usize))
    }

    /// Create the spaces of the VFs that are enabled and drop those that no longer are.
    fn sync_vfs(&mut self) {
        for pf in 0..self.m.pfs as usize {
            let (en, _, n) = self.sriov(pf);
            for k in 0..self.m.vfs[pf] as usize {
                let f = self.m.vf_func(pf, k);
                let want = en && k < n;
                if want && self.spaces[f].is_none() {
                    self.spaces[f] = Some(self.vf_space(pf));
                } else if !want && self.spaces[f].is_some() {
                    self.spaces[f] = None;
                }
            }
        }
    }

    /// The configuration space of a VF of PF `pf`: Vendor ID reads 0xFFFF (SR-IOV 3.4.1.1), the Device ID is the PF's VF Device ID, the
    /// BARs read 0 (the PF's VF BAR registers place them), a PCI Express capability with FLR and an MSI-X capability.
    fn vf_space(&self, pf: usize) -> Space {
        let c = &self.cfg;
        let all = 0xffff_ffff;
        let mut img: Vec<(u32, u32, u32)> = vec![(0x00, u32::from(self.m.vf_device_id.wrapping_add(0x100 * pf as u16)) << 16 | 0xffff, all)];
        img.push((0x04, 0x0010 << 16, !0x0404)); // bus master and INTx disable writable (memory space follows the PF's VF MSE)
        img.push((0x08, c.class_code << 8 | u32::from(c.revision_id), all));
        img.push((0x2c, u32::from(c.subsys_id) << 16 | u32::from(c.subsys_vendor_id), all));
        img.push((0x34, PCIE_CAP, all));
        img.push((PCIE_CAP, 0x0002 << 16 | MSIX_CAP << 8 | 0x10, all));
        img.push((PCIE_CAP + 4, u32::from(c.max_payload_cap) | u32::from(c.ext_tag) << 5 | 1 << 15 | 1 << 28, all));
        img.push((DEV_CTL, 0x2810, 0xffff_0000));
        img.push((MSIX_CAP, ((self.m.vf_msix_table_size - 1) & 0x7ff) << 16 | 0x11, !(0xc000 << 16)));
        img.push((MSIX_CAP + 4, self.m.vf_msix_table_off, all));
        img.push((MSIX_CAP + 8, self.m.vf_msix_pba_off, all));
        Space::from_image(&img)
    }

    fn present(&self, f: usize) -> bool {
        f != 0 && self.spaces.get(f).is_some_and(|s| s.is_some())
    }

    /// Type-0 configuration read; `None` = no such function (Unsupported Request).
    pub fn cfg_read(&mut self, f: usize, off: u32) -> Option<u32> {
        if !self.present(f) {
            return None;
        }
        self.accesses += 1;
        let s = self.spaces[f].as_ref()?;
        Some(s.w[(off / 4) as usize % cfgspace::CFG_WORDS])
    }

    /// Type-0 configuration write; `false` = no such function.
    pub fn cfg_write(&mut self, f: usize, off: u32, v: u32, be: u8) -> bool {
        if !self.present(f) {
            return false;
        }
        self.accesses += 1;
        let s = self.spaces[f].as_mut().expect("present");
        s.write(off, v, be);
        // Initiate FLR reads 0 and starts the function's reset
        let dc = (DEV_CTL / 4) as usize;
        if s.w[dc] & DEVCTL_FLR != 0 {
            s.w[dc] &= !DEVCTL_FLR;
            self.flr.push_back(f);
        }
        self.sync_vfs();
        true
    }

    pub fn state(&self, f: usize) -> FnState {
        if f == 0 {
            let w = &self.pf0;
            let cmd = w[1];
            let mc = w[(MSIX_CAP / 4) as usize] >> 16;
            return FnState { io_en: cmd & 1 != 0, mem_en: cmd & 2 != 0, bme: cmd & 4 != 0, intx_dis: cmd >> 10 & 1 != 0, msix_enable: mc >> 15 & 1 != 0, msix_mask: mc >> 14 & 1 != 0 };
        }
        let Some(Some(s)) = self.spaces.get(f) else { return FnState::default() };
        let (cmd, mc) = (s.w[1], s.w[(MSIX_CAP / 4) as usize] >> 16);
        let mem_en = match self.m.vf_of(f) {
            Some((pf, _)) => self.sriov(pf).1,
            None => cmd & 2 != 0,
        };
        FnState { io_en: cmd & 1 != 0, mem_en, bme: cmd & 4 != 0, intx_dis: cmd >> 10 & 1 != 0, msix_enable: mc >> 15 & 1 != 0, msix_mask: mc >> 14 & 1 != 0 }
    }

    /// The BAR a memory / I/O request address hits among PFs 1.. and the enabled VFs: `(function, BAR id, aperture log2)`.
    pub fn decode(&self, addr: u64, io: bool) -> Option<(u8, u8, u8)> {
        for pf in 1..self.m.pfs as usize {
            let Some(s) = &self.spaces[pf] else { continue };
            if let Some((bar, ap)) = bar_decode(&self.cfg, &s.w[..cfgspace::SNAPSHOT_WORDS], addr, io) {
                return Some((pf as u8, bar, ap));
            }
        }
        if io {
            return None;
        }
        let sr = (sriov_cap(&self.cfg) / 4) as usize + (cfgspace::SRIOV_VF_BAR / 4) as usize;
        for pf in 0..self.m.pfs as usize {
            let (en, mse, n) = self.sriov(pf);
            if !(en && mse) {
                continue;
            }
            let w = self.pf_words(pf);
            let mut i = 0usize;
            while i < 6 {
                let b = self.m.vf_bars[i];
                let step = if b.is64 { 2 } else { 1 };
                if b.size != 0 {
                    let lo = u64::from(w[sr + i]) & !0xf;
                    let base = if b.is64 { lo | u64::from(w[sr + i + 1]) << 32 } else { lo } & !(b.size - 1);
                    if base != 0 && addr >= base && addr < base + b.size * n as u64 {
                        let k = ((addr - base) / b.size) as usize;
                        return Some((self.m.vf_func(pf, k) as u8, i as u8, b.size.trailing_zeros() as u8));
                    }
                }
                i += step;
            }
        }
        None
    }

    /// A function whose Device Control FLR bit was written (functions 1.. only; function 0's FLR is the engine's).
    pub fn take_flr(&mut self) -> Option<usize> {
        self.flr.pop_front()
    }

    /// The function's reset has finished: its registers return to their reset values (a PF's VFs go away with it; PF0's are dropped by
    /// [`Self::reset_vfs`] when its own FLR ends).
    pub fn reset_function(&mut self, f: usize) {
        if f == 0 || f >= self.spaces.len() {
            return;
        }
        match self.m.vf_of(f) {
            Some((pf, _)) => self.spaces[f] = Some(self.vf_space(pf)),
            None => {
                self.spaces[f] = Some(Space::from_image(&image_pf(&self.cfg, f)));
                self.reset_vfs(f);
            }
        }
    }

    /// Drop the VFs of PF `pf` (they are re-created from the PF's SR-IOV registers, which a PF FLR clears).
    pub fn reset_vfs(&mut self, pf: usize) {
        for k in 0..self.m.vfs[pf] as usize {
            let f = self.m.vf_func(pf, k);
            self.spaces[f] = None;
        }
    }

    /// The DW at byte offset `byte` of the configuration space of PF `f` (function 0: the mirror of the engine's words, 0x00..0x180;
    /// a PF 1..: its own space); 0 for a function that does not exist or an offset beyond what is mirrored.
    pub fn pf_word(&self, f: usize, byte: u32) -> u32 {
        let i = (byte / 4) as usize;
        if f >= self.m.pfs as usize {
            return 0;
        }
        match self.spaces.get(f).and_then(|s| s.as_ref()) {
            Some(s) => s.w.get(i).copied().unwrap_or(0),
            None => self.pf0.get(i).copied().unwrap_or(0),
        }
    }

    /// The DW at byte offset `byte` of the configuration space of function `f` (a PF or an enabled VF; function 0 is the mirror of the engine's
    /// words); 0 for a function that does not exist now or an offset beyond the space.
    pub fn fn_word(&self, f: usize, byte: u32) -> u32 {
        let i = (byte / 4) as usize;
        match self.spaces.get(f).and_then(|s| s.as_ref()) {
            Some(s) => s.w.get(i).copied().unwrap_or(0),
            None if f == 0 => self.pf0.get(i).copied().unwrap_or(0),
            None => 0,
        }
    }

    /// VFs of PF `pf` that are enabled now (VF Enable set, below NumVFs).
    pub fn vfs_enabled(&self, pf: usize) -> usize {
        let (en, _, n) = self.sriov(pf);
        if en { n } else { 0 }
    }

    pub fn exists(&self, f: usize) -> bool {
        f == 0 || self.present(f)
    }

    /// Function numbers that exist now (PFs and enabled VFs).
    pub fn existing(&self) -> Vec<usize> {
        (0..self.spaces.len()).filter(|f| *f == 0 || self.spaces[*f].is_some()).collect()
    }
}
