// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma device state: contexts, the CSR file, the indirect context interface, the function map, the direct per-queue
//! registers (PF and VF), MSI-X tables and the mailbox. The engines that act on it are in `engine.rs`.
//! Register behaviour is `docs/ref/qdma-pg302.md`; `[I]` there marks the choices PG302 leaves open.

use crate::ctx::*;
use crate::env::*;
use std::collections::{BTreeSet, HashMap, VecDeque};

pub const MAX_Q: usize = 2048;
/// Function numbers: PF0..PF3 = 0..3, then the VFs of PF0, PF1, ... in order [I].
pub const MAX_FUNC: usize = 256;
pub const PF_MAX: usize = 4;
pub const MSIX_VECS: usize = 64;

/// IP configuration (Vivado properties of `docs/ref/qdma_ports.md`).
#[derive(Clone, Debug)]
pub struct QdmaCfg {
    pub queues: u16,
    pub pfs: u8,
    /// VFs per PF (`PFn_SRIOV_CAP_INITIAL_VF`), all 0 without SR-IOV.
    pub vfs: [u16; PF_MAX],
    pub st: bool,
    pub mm: bool,
    /// Datapath width in bytes (16 / 32 / 64).
    pub width: usize,
    /// (color_loc, err_loc) of the seven `QDMA_C2H_CMPT_FORMAT_n` options; location = bit offset in the entry, 0xffff = absent.
    pub cmpt_fmt: [(u16, u16); 7],
}

impl QdmaCfg {
    /// 512-bit MM + ST, 4 PFs, no SR-IOV; completion format 0 = color at bit 1, error at bit 2 of an 8 B entry: the Vivado defaults
    /// `c2h_stream_cpl_col_bit_pos0 = 1`, `err_bit_pos0 = 2` are bit offsets, and the Linux driver parses exactly these positions
    /// (`F_C2H_CMPT_ENTRY_F_COLOR` = bit 1, `_ERR` = bit 2, desc_used bit 3, length [19:4], bit 0 = format).
    pub fn new(width: usize) -> Self {
        QdmaCfg { queues: 512, pfs: 4, vfs: [0; PF_MAX], st: true, mm: true, width, cmpt_fmt: [(1, 2), (0, 0xffff), (0xffff, 1), (0, 0), (0, 0), (0, 0), (0, 0)] }
    }

    pub fn with_vfs(mut self, per_pf: u16) -> Self {
        self.vfs = [per_pf; PF_MAX];
        self
    }

    pub fn is_vf(func: u16) -> bool {
        func as usize >= PF_MAX
    }

    /// (PF, 0-based VF index within that PF) of a VF function number.
    pub fn vf_parent(&self, func: u16) -> Option<(u16, u16)> {
        let mut n = func.checked_sub(PF_MAX as u16)?;
        for pf in 0..self.pfs as usize {
            if n < self.vfs[pf] {
                return Some((pf as u16, n));
            }
            n -= self.vfs[pf];
        }
        None
    }

    /// The function number of VF `k` (0-based) of PF `pf`.
    pub fn vf_func(&self, pf: u16, k: u16) -> u16 {
        PF_MAX as u16 + self.vfs[..pf as usize].iter().sum::<u16>() + k
    }

    pub fn total_funcs(&self) -> usize {
        PF_MAX + self.vfs.iter().map(|v| *v as usize).sum::<usize>()
    }
}

#[derive(Clone)]
pub struct MsixFn {
    pub tbl: Vec<[u32; 4]>,
    pub pba: u64,
    pub enable: bool,
    pub fmask: bool,
}

impl Default for MsixFn {
    fn default() -> Self {
        MsixFn { tbl: vec![[0, 0, 0, 1]; MSIX_VECS], pba: 0, enable: false, fmask: false }
    }
}

#[derive(Clone, Default)]
pub struct Mbox {
    pub inbox: [u32; 32],
    pub outbox: [u32; 32],
    pub i_msg: bool,
    pub o_msg: bool,
    pub target: u16,
    pub int_vec: u32,
    pub int_en: bool,
    pub ack: [u32; 8],
    /// PF only: source functions of pending incoming messages, oldest first.
    pub events: VecDeque<u16>,
    /// PF only: targets with a message not yet received.
    pub out_to: BTreeSet<u16>,
    pub flr: bool,
}

/// Per queue and direction state that is not part of a context.
#[derive(Default, Clone)]
pub struct QState {
    /// Descriptors completed since the last interval writeback.
    pub since_wb: u32,
    /// Bypass: descriptors returned on the bypass-in interface.
    pub byp_st: VecDeque<BypInSt>,
    pub byp_mm: VecDeque<BypInMm>,
    /// C2H ST bypass descriptors (addresses) the user returned.
    pub byp_c2h: VecDeque<(u64, bool)>,
    /// H2C ST: the packet being assembled from bypass descriptors.
    pub pkt: Vec<u8>,
    pub pkt_err: bool,
    /// H2C ST bypass-in: a packet has seen its SOP descriptor and not yet its EOP one.
    pub pkt_open: bool,
    /// Descriptors fetched and not yet consumed (C2H ST internal mode keeps them for packets): (addr).
    pub c2h_fetched: VecDeque<u64>,
}

pub struct Qdma {
    pub cfg: QdmaCfg,
    pub csr: Vec<u32>,
    pub sw: [Vec<Ctx>; 2],
    pub hw: [Vec<Ctx>; 2],
    pub cr: [Vec<Ctx>; 2],
    pub pfch: Vec<Ctx>,
    pub cmpt: Vec<Ctx>,
    pub intr: Vec<Ctx>,
    pub fmap: Vec<Ctx>,
    pub host_profile: Ctx,
    pub bme: Vec<bool>,
    pub(crate) ind_data: [u32; 8],
    pub(crate) ind_mask: [u32; 8],
    pub(crate) ind_cmd: u32,
    pub msix: Vec<MsixFn>,
    pub mbox: Vec<Mbox>,
    pub(crate) qs: [HashMap<u16, QState>; 2],
    pub(crate) dirty: BTreeSet<(bool, u16)>,
    pub events: VecDeque<Event>,
    pub byp_out: VecDeque<BypOut>,
    /// MSI-X messages (function, vector) waiting for the engines' next run.
    pub(crate) msix_q: VecDeque<(u16, u16)>,
    /// Aggregated-interrupt MSI-X messages must go out after the ring write; they are queued here the same way.
    pub(crate) usr_q: VecDeque<(u16, u16)>,
    pub(crate) cmpt_dirty: BTreeSet<u16>,
    pub(crate) pkt_count: u16,
    /// C2H packets numbered in arrival order: `pkt_seq` = next number, `pkt_turn` = the next one to be reported.
    pub(crate) pkt_seq: u64,
    pub(crate) pkt_turn: u64,
    pub(crate) new_pkts: Vec<crate::sched::NewPacket>,
    pub(crate) sh: std::rc::Rc<crate::sched::Shared>,
    pub(crate) sched: Option<crate::sched::Sched>,
    pub(crate) held_cmpt: Vec<CmptBeat>,
    pub(crate) timers: HashMap<u16, u32>,
    pub(crate) pfch_tags: Vec<u16>,
    /// Log of dropped accesses and errors (for tests and the shell's run log).
    pub log: Vec<String>,
    /// Rules the user logic broke (see `rule`); the shell turns the first into a fatal error.
    pub violations: Vec<String>,
    pub stats: Stats,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub h2c_bytes: u64,
    pub c2h_bytes: u64,
    pub msix_sent: u64,
    pub dropped_pkts: u64,
}

pub const CSR_WORDS: usize = 0x1500 / 4;

fn csr_idx(off: u32) -> usize {
    (off / 4) as usize
}

impl Qdma {
    pub fn new(cfg: QdmaCfg) -> Qdma {
        let nf = cfg.total_funcs().min(MAX_FUNC);
        let q = cfg.queues as usize;
        let mut d = Qdma {
            csr: vec![0; CSR_WORDS],
            sw: [vec![Ctx::default(); q], vec![Ctx::default(); q]],
            hw: [vec![Ctx::default(); q], vec![Ctx::default(); q]],
            cr: [vec![Ctx::default(); q], vec![Ctx::default(); q]],
            pfch: vec![Ctx::default(); q],
            cmpt: vec![Ctx::default(); q],
            intr: vec![Ctx::default(); 256],
            fmap: vec![Ctx::default(); nf],
            host_profile: Ctx::default(),
            bme: vec![true; nf],
            ind_data: [0; 8],
            ind_mask: [0; 8],
            ind_cmd: 0,
            msix: vec![MsixFn::default(); nf],
            mbox: vec![Mbox::default(); nf],
            qs: [HashMap::new(), HashMap::new()],
            dirty: BTreeSet::new(),
            events: VecDeque::new(),
            byp_out: VecDeque::new(),
            msix_q: VecDeque::new(),
            usr_q: VecDeque::new(),
            cmpt_dirty: BTreeSet::new(),
            pkt_count: 0,
            pkt_seq: 0,
            pkt_turn: 0,
            new_pkts: Vec::new(),
            sh: crate::sched::Shared::new(),
            sched: None,
            held_cmpt: Vec::new(),
            timers: HashMap::new(),
            pfch_tags: Vec::new(),
            log: Vec::new(),
            violations: Vec::new(),
            stats: Stats::default(),
            cfg,
        };
        d.reset_csr();
        d
    }

    fn reset_csr(&mut self) {
        // global ring sizes: reset 511 (CSV QDMA_GLBL_RNG_SZ_n; the driver programs its own table)
        for i in 0..16 {
            self.csr[csr_idx(0x204) + i] = 511;
        }
        self.csr[csr_idx(0x250)] = 6 << 3; // Max_dsc_fetch reset 6
    }

    pub fn func_count(&self) -> usize {
        self.fmap.len()
    }

    // ------------------------------------------------------------------ global tables

    /// Ring entries (including the status entry) selected by a context's `rng_sz`.
    pub fn ring_entries(&self, idx: u64) -> u32 {
        self.csr[csr_idx(0x204) + (idx as usize & 15)] & 0xffff
    }

    /// Descriptors usable in a ring: the index space pidx / cidx wrap in (the last entry is the status).
    pub fn wrap_of(&self, idx: u64) -> u32 {
        self.ring_entries(idx).saturating_sub(1).max(1)
    }

    pub fn buf_size(&self, idx: u64) -> u32 {
        self.csr[csr_idx(0xab0) + (idx as usize & 15)]
    }

    pub fn timer_cnt(&self, idx: u64) -> u32 {
        self.csr[csr_idx(0xa00) + (idx as usize & 15)] & 0xffff
    }

    pub fn cnt_th(&self, idx: u64) -> u32 {
        self.csr[csr_idx(0xa40) + (idx as usize & 15)] & 0xffff
    }

    pub fn mm_run(&self, c2h: bool) -> bool {
        self.csr[csr_idx(if c2h { 0x1004 } else { 0x1204 })] & 1 != 0
    }

    // ------------------------------------------------------------------ function map

    /// Physical queue of function `func`'s queue `q` (`rel` = VF direct space, function-relative; PF space is absolute and only checked).
    pub(crate) fn map_queue(&mut self, func: u16, q: u32, rel: bool) -> Option<u16> {
        let f = self.fmap.get(func as usize)?;
        let base = f.get(fmap::QID_BASE) as u32;
        let max = f.get(fmap::QID_MAX) as u32;
        let phys = if rel { if q < max { base + q } else { u32::MAX } } else if q >= base && q < base + max { q } else { u32::MAX };
        if phys >= u32::from(self.cfg.queues) {
            self.csr[csr_idx(0x264)] |= 1 << 5; // GLBL_TRQ_ERR_STS bit 5 qid_range (CSV)
            self.log.push(format!("qdma: function {func}: queue {q} outside its FMAP range (base {base}, max {max}): access dropped"));
            return None;
        }
        Some(phys as u16)
    }

    // ------------------------------------------------------------------ MMIO

    pub fn mmio_read(&mut self, func: u16, off: u32) -> u32 {
        let off = off & !3;
        if func as usize >= self.fmap.len() {
            return 0;
        }
        if QdmaCfg::is_vf(func) {
            return self.vf_read(func, off);
        }
        match off {
            0x18000..=0x1cfff | 0x2_2400..=0x2_3fff | 0x3_0000..=0x3_4fff => self.pf_hi_read(func, off),
            _ => self.csr_read(func, off),
        }
    }

    pub fn mmio_write(&mut self, func: u16, off: u32, v: u32) {
        let off = off & !3;
        if func as usize >= self.fmap.len() {
            return;
        }
        if QdmaCfg::is_vf(func) {
            return self.vf_write(func, off, v);
        }
        match off {
            0x18000..=0x1cfff => self.queue_write(func, off - 0x18000, v, false),
            0x2_2400..=0x2_3fff => self.mbox_write(func, off - 0x2_0000, v),
            0x3_0000..=0x3_4fff => self.msix_write(func, off - 0x3_0000, v),
            _ => self.csr_write(func, off, v),
        }
    }

    fn pf_hi_read(&mut self, func: u16, off: u32) -> u32 {
        match off {
            0x18000..=0x1cfff => 0,
            0x2_2400..=0x2_3fff => self.mbox_read(func, off - 0x2_0000),
            _ => self.msix_read(func, off - 0x3_0000),
        }
    }

    fn vf_read(&mut self, func: u16, off: u32) -> u32 {
        match off {
            0x1014 => 0x1fd3_0000 | 0x20 | 2 << 4, // [I] the driver's VF version word: [31:16] unique id, [15:12] device, [11:8] release, [7:4] ip type, [3:0] rtl
            0x3000..=0x3fff => 0,
            0x4000..=0x4fff => self.msix_read(func, off - 0x4000),
            0x5000..=0x5fff => self.mbox_read(func, off),
            _ => 0,
        }
    }

    fn vf_write(&mut self, func: u16, off: u32, v: u32) {
        match off {
            0x3000..=0x3fff => self.queue_write(func, off - 0x3000, v, true),
            0x4000..=0x4fff => self.msix_write(func, off - 0x4000, v),
            0x5000..=0x5fff => self.mbox_write(func, off, v),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ CSR (PF)

    fn csr_read(&mut self, func: u16, off: u32) -> u32 {
        if off as usize >= CSR_WORDS * 4 {
            return 0;
        }
        let c = &self.cfg;
        match off {
            0x00 => 0x1fd3_0001,
            0x10 => 1 << 16 | 0xff01,
            0x14 => (0..c.pfs as usize).map(|p| u32::from(self.msix[p].enable) << p).sum(),
            0x18 => match c.width {
                8 => 0,
                16 => 1,
                32 => 2,
                _ => 3,
            },
            0x20 => 0,
            0x100 => 0x1fd7_0001,
            // [I] not in the PG302 register map; the Linux driver reads them (eqdma_get_device_attributes counts the PFs from the
            // non-zero 6-bit fields of 0x104; eqdma_get_user_bar takes the AXI4-Lite master BAR of its PF from 0x10C): BAR0 holds the
            // DMA registers and BAR2 is the AXI4-Lite master BAR of every PF (PG302 BAR layout)
            0x104 => (0..c.pfs as u32).map(|p| 1 << (6 * p)).sum(),
            0x10c => (0..c.pfs as u32).map(|p| 4 << (6 * p)).sum(),
            0x114 | 0x118 => u32::from(c.st) << 17 | u32::from(c.st) << 16 | u32::from(c.mm) << 8 | u32::from(c.mm),
            0x11c => u32::from(c.st) << 17 | u32::from(c.st) << 16,
            0x120 => u32::from(c.queues) - 1,
            // QDMA_GLBL2_CHANNEL_FUNC_RET: the function number of the accessing function (qdma_get_function_number)
            0x12c => u32::from(func),
            // [I] the version word the driver decodes (qdma_fetch_version_details): device 0 soft, release 0x0, ip type 2 (QDMA 5.x), rtl 0
            0x134 => 2 << 20 | 3, // device 0 (soft), ip type 2; misc_cap: [0] mailbox_en, [1] flr_present (eqdma_get_device_attributes)
            0x804..=0x820 => self.ind_data[((off - 0x804) / 4) as usize],
            0x824..=0x840 => self.ind_mask[((off - 0x824) / 4) as usize],
            0x844 => self.ind_cmd & !1, // never busy: contexts are accessed in zero time
            0x140c => {
                let qid = self.csr[csr_idx(0x1408)] & 0xfff;
                let tag = self.pfch_tags.iter().position(|q| u32::from(*q) == qid).unwrap_or(0) as u32;
                qid << 8 | tag
            }
            0x1040 | 0x1240 => 0, // MM engine status: never busy at register granularity
            0x2400..=0x24ff => 0,
            _ => {
                let _ = func;
                self.csr[csr_idx(off)]
            }
        }
    }

    fn csr_write(&mut self, func: u16, off: u32, v: u32) {
        let _ = func;
        if off as usize >= CSR_WORDS * 4 {
            return;
        }
        match off {
            0x00 | 0x100 | 0x104 | 0x10c | 0x114 | 0x118 | 0x11c | 0x120 | 0x12c | 0x134 => {}
            0x804..=0x820 => self.ind_data[((off - 0x804) / 4) as usize] = v,
            0x824..=0x840 => self.ind_mask[((off - 0x824) / 4) as usize] = v,
            0x844 => {
                self.ind_cmd = v;
                self.ctx_cmd(v);
            }
            0x2c4 => {
                // bit 0 en_lgcy_intr (RW), bit 1 lgcy_intr_pending (write 1 to clear)
                let cur = self.csr[csr_idx(off)];
                self.csr[csr_idx(off)] = (cur & !1 & !(v & 2)) | (v & 1);
            }
            0x1408 => {
                let qid = (v & 0xfff) as u16;
                self.csr[csr_idx(off)] = v;
                if !self.pfch_tags.contains(&qid) {
                    self.pfch_tags.push(qid);
                }
            }
            0x248 | 0x254 | 0x264 | 0x318 | 0xaf0 | 0xe00 => self.csr[csr_idx(off)] &= !v, // error status registers: write 1 to clear
            _ => self.csr[csr_idx(off)] = v,
        }
    }

    // ------------------------------------------------------------------ indirect contexts

    fn ctx_mut(&mut self, sel: u32, qid: u32) -> Option<&mut Ctx> {
        let q = qid as usize;
        let nq = self.cfg.queues as usize;
        match sel {
            sel::SW_C2H if q < nq => Some(&mut self.sw[1][q]),
            sel::SW_H2C if q < nq => Some(&mut self.sw[0][q]),
            sel::HW_C2H if q < nq => Some(&mut self.hw[1][q]),
            sel::HW_H2C if q < nq => Some(&mut self.hw[0][q]),
            sel::CR_C2H if q < nq => Some(&mut self.cr[1][q]),
            sel::CR_H2C if q < nq => Some(&mut self.cr[0][q]),
            sel::CMPT if q < nq => Some(&mut self.cmpt[q]),
            sel::PFCH if q < nq => Some(&mut self.pfch[q]),
            sel::INT_COAL if q < 256 => Some(&mut self.intr[q]),
            sel::FMAP if q < self.fmap.len() => Some(&mut self.fmap[q]),
            sel::HOST_PROFILE => Some(&mut self.host_profile),
            _ => None,
        }
    }

    fn ctx_cmd(&mut self, v: u32) {
        let qid = v >> 7 & 0x1fff;
        let opc = v >> 5 & 3;
        let s = v >> 1 & 0xf;
        if v & 1 != 0 {
            return; // a command written with busy set is dropped (CSV `busy`)
        }
        if s == sel::FNC_STS {
            // per-function bus master enable: [I] data bit 0
            if let Some(b) = self.bme.get_mut(qid as usize) {
                match opc {
                    op::WR => *b = self.ind_data[0] & 1 != 0,
                    op::CLR => *b = false,
                    _ => {}
                }
            }
            if opc == op::RD {
                self.ind_data = [0; 8];
                self.ind_data[0] = u32::from(self.bme.get(qid as usize).copied().unwrap_or(false));
            }
            return;
        }
        if s == sel::TIMER {
            if opc == op::INV {
                self.timers.remove(&(qid as u16));
            }
            return;
        }
        let (data, mask) = (self.ind_data, self.ind_mask);
        let is_desc_sw = s == sel::SW_C2H || s == sel::SW_H2C;
        let Some(c) = self.ctx_mut(s, qid) else {
            self.log.push(format!("qdma: context command sel {s} index {qid} out of range"));
            return;
        };
        let mut rd = None;
        match opc {
            op::CLR => *c = Ctx::default(),
            op::WR => c.write_masked(&data, &mask),
            op::RD => rd = Some(c.0),
            _ => match s {
                sel::SW_C2H | sel::SW_H2C => c.set(sw::QEN, 0),
                sel::CMPT => c.set(cmpt::VALID, 0),
                sel::INT_COAL => c.set(intr::VALID, 0),
                sel::PFCH => c.set(pfch::VALID, 0),
                _ => {}
            },
        }
        if let Some(w) = rd {
            self.ind_data.copy_from_slice(&w[..8]);
        }
        if is_desc_sw {
            let dir_c2h = s == sel::SW_C2H;
            let q = qid as u16;
            match opc {
                op::CLR | op::INV => {
                    self.qs[usize::from(dir_c2h)].remove(&q);
                    self.tm_event(dir_c2h, q, true, 0);
                }
                op::WR => {
                    let c = self.sw[usize::from(dir_c2h)][q as usize];
                    if c.flag(sw::QEN) {
                        let h = &mut self.hw[usize::from(dir_c2h)][q as usize];
                        h.set(hw::IDL_STP_B, 1);
                        self.dirty.insert((dir_c2h, q));
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------ traffic manager

    pub(crate) fn tm_event(&mut self, c2h: bool, q: u16, qinv: bool, avl: u16) {
        let s = self.sw[usize::from(c2h)][q as usize];
        let ev = TmDscSts {
            qid: q,
            c2h,
            mm: s.flag(sw::IS_MM),
            byp: s.flag(sw::BYPASS),
            avl,
            qinv,
            qen: s.flag(sw::QEN),
            irq_arm: s.flag(sw::IRQ_ARM),
            error: s.get(sw::ERR) != 0,
            pidx: s.get(sw::PIDX) as u16,
            port_id: s.get(sw::PORT_ID) as u8,
        };
        self.events.push_back(Event::Tm(ev));
    }

    // ------------------------------------------------------------------ direct queue registers

    fn queue_write(&mut self, func: u16, off: u32, v: u32, rel: bool) {
        let (q, reg) = (off / 16, (off % 16) / 4);
        if reg == 0 {
            // INT_CIDX is per interrupt ring: the ring index is in the data. Rule INTR-OWN [I] (PG302 is silent): the ring's context `func`
            // must be the writer, or the writer's parent PF; otherwise the write is dropped and logged as qid_range in TRQ_ERR_STS.
            let _ = q;
            let ring = (v >> 16 & 0xff) as usize;
            let owner = self.intr.get(ring).map_or(0, |c| c.get(intr::FUNC) as u16);
            let ok = owner == func || self.cfg.vf_parent(owner).is_some_and(|(pf, _)| pf == func);
            if !ok {
                self.csr[csr_idx(0x264)] |= 1 << 5;
                self.log.push(format!("qdma: INTR-OWN: function {func} wrote INT_CIDX of ring {ring} owned by function {owner}: dropped"));
                return;
            }
            self.int_cidx_update(ring, (v & 0xffff) as u16);
            return;
        }
        let Some(phys) = self.map_queue(func, q, rel) else { return };
        match reg {
            1 => self.pidx_update(false, phys, v),
            2 => self.pidx_update(true, phys, v),
            _ => self.cmpt_cidx_update(phys, v),
        }
    }

    pub(crate) fn pidx_update(&mut self, c2h: bool, q: u16, v: u32) {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        if !s.flag(sw::QEN) {
            self.log.push(format!("qdma: PIDX update for disabled {} queue {q} dropped", if c2h { "C2H" } else { "H2C" }));
            return;
        }
        let wrap = self.wrap_of(s.get(sw::RNG_SZ));
        let old = s.get(sw::PIDX) as u32;
        let newp = v & 0xffff;
        let rolled = newp >= wrap;
        let s = &mut self.sw[d][q as usize];
        if rolled {
            // tm_dsc_sts_error: the update is beyond the ring [I]
            s.set(sw::ERR, s.get(sw::ERR) | 1);
        } else {
            s.set(sw::PIDX, u64::from(newp));
        }
        if v >> 16 & 1 != 0 {
            s.set(sw::IRQ_ARM, 1);
        }
        let avl = if rolled { 0 } else { ((newp + wrap - old) % wrap) as u16 };
        self.tm_event(c2h, q, false, avl);
        self.pending_irq_on_arm(c2h, q);
        self.dirty.insert((c2h, q));
    }

    // ------------------------------------------------------------------ MSI-X

    fn msix_read(&mut self, func: u16, off: u32) -> u32 {
        let m = &self.msix[func as usize];
        let (is_vf, pba_off) = (QdmaCfg::is_vf(func), if QdmaCfg::is_vf(func) { 0x800 } else { 0x4000 });
        let _ = is_vf;
        if off >= pba_off {
            let w = (off - pba_off) / 4;
            return if w < 2 { (m.pba >> (32 * w)) as u32 } else { 0 };
        }
        let (v, k) = ((off / 16) as usize, (off / 4 % 4) as usize);
        if v < MSIX_VECS { m.tbl[v][k] } else { 0 }
    }

    fn msix_write(&mut self, func: u16, off: u32, v: u32) {
        let m = &mut self.msix[func as usize];
        let pba_off = if QdmaCfg::is_vf(func) { 0x800 } else { 0x4000 };
        if off >= pba_off {
            return;
        }
        let (e, k) = ((off / 16) as usize, (off / 4 % 4) as usize);
        if e < MSIX_VECS {
            m.tbl[e][k] = v;
            if k == 3 && v & 1 == 0 && m.pba >> e & 1 != 0 && m.enable && !m.fmask {
                // unmasking a vector with a pending bit sends the message (PCIe MSI-X)
                m.pba &= !(1 << e);
                self.msix_q.push_back((func, e as u16));
            }
        }
    }

    /// The PCIe core's MSI-X capability state of a function (`msix_enable`, `function mask`).
    pub fn set_msix_state(&mut self, func: u16, enable: bool, fmask: bool) {
        if let Some(m) = self.msix.get_mut(func as usize) {
            m.enable = enable;
            m.fmask = fmask;
        }
    }

    /// Bus Master Enable of a function (Command register bit 2).
    pub fn set_bme(&mut self, func: u16, on: bool) {
        if let Some(b) = self.bme.get_mut(func as usize) {
            *b = on;
        }
    }

    // ------------------------------------------------------------------ mailbox (Tables 90-111)

    fn mbox_status(&self, func: u16) -> u32 {
        let m = &self.mbox[func as usize];
        if QdmaCfg::is_vf(func) {
            return u32::from(m.i_msg) | u32::from(m.o_msg) << 1;
        }
        let src = m.events.front().copied().unwrap_or(0);
        u32::from(!m.events.is_empty()) | u32::from(m.out_to.contains(&m.target)) << 1 | u32::from(m.ack.iter().any(|a| *a != 0)) << 2 | u32::from(src) << 4
    }

    fn mbox_read(&mut self, func: u16, off: u32) -> u32 {
        let is_vf = QdmaCfg::is_vf(func);
        // map both the PF (0x2400..) and VF (0x5000..) layouts to one: reg = offset in the mailbox block
        let rel = if is_vf { off - 0x5000 } else { off - 0x2400 };
        let m = &self.mbox[func as usize];
        match rel {
            0x00 => self.mbox_status(func),
            0x04 => 0,
            0x08 => m.int_vec,
            0x0c => u32::from(m.target),
            0x10 => u32::from(m.int_en),
            0x14 => 0x1fd3_0000 | 0x20,
            // EQDMA_OFFSET_VF_USER_BAR (0x5018): the driver shifts it by 6 x its parent PF like the PF register 0x10C
            0x18 if is_vf => 4 << (6 * self.cfg.vf_parent(func).map_or(0, |(pf, _)| u32::from(pf))),
            0x20..=0x3c if !is_vf => m.ack[((rel - 0x20) / 4) as usize],
            0x100 => u32::from(m.flr),
            0x800..=0x87f => {
                let i = ((rel - 0x800) / 4) as usize;
                // a PF reads the message of the source on the top of its event queue [I]
                if let (false, Some(src)) = (is_vf, m.events.front()) {
                    return self.mbox[*src as usize].outbox[i];
                }
                m.inbox[i]
            }
            0xc00..=0xc7f => m.outbox[((rel - 0xc00) / 4) as usize],
            _ => 0,
        }
    }

    fn mbox_write(&mut self, func: u16, off: u32, v: u32) {
        let is_vf = QdmaCfg::is_vf(func);
        let rel = if is_vf { off - 0x5000 } else { off - 0x2400 };
        match rel {
            0x04 => {
                if v & 1 != 0 {
                    self.mbox_send(func);
                }
                if v & 2 != 0 {
                    self.mbox_rcv(func);
                }
            }
            0x08 => self.mbox[func as usize].int_vec = v & 0x1f,
            0x0c => self.mbox[func as usize].target = (v & 0xff) as u16,
            0x10 => self.mbox[func as usize].int_en = v & 1 != 0,
            0x20..=0x3c if !is_vf => {
                // acknowledgement bits: write 1 to clear [I]
                let i = ((rel - 0x20) / 4) as usize;
                self.mbox[func as usize].ack[i] &= !v;
            }
            0x100 => {
                // PG302 Table 36 / 98: writing 1 starts pre-FLR; the bit stays set until the hardware (and the user logic,
                // `usr_flr_done_*`) finished; software cannot clear it
                if v & 1 != 0 && !self.mbox[func as usize].flr {
                    self.pre_flr(func);
                }
            }
            0x800..=0x87f => self.mbox[func as usize].inbox[((rel - 0x800) / 4) as usize] = v,
            0xc00..=0xc7f => {
                let m = &mut self.mbox[func as usize];
                if is_vf && m.o_msg {
                    return; // the outbox is locked while a message is pending
                }
                m.outbox[((rel - 0xc00) / 4) as usize] = v;
            }
            _ => {}
        }
    }

    fn mbox_irq(&mut self, func: u16) {
        let m = &self.mbox[func as usize];
        if m.int_en {
            let vec = m.int_vec as u16;
            self.msix_q.push_back((func, vec));
        }
    }

    fn mbox_send(&mut self, func: u16) {
        if QdmaCfg::is_vf(func) {
            let Some((pf, _)) = self.cfg.vf_parent(func) else { return };
            self.mbox[func as usize].o_msg = true;
            self.mbox[pf as usize].events.push_back(func);
            self.mbox_irq(pf);
            return;
        }
        let t = self.mbox[func as usize].target;
        if t as usize >= self.mbox.len() {
            return;
        }
        let msg = self.mbox[func as usize].outbox;
        self.mbox[func as usize].out_to.insert(t);
        if QdmaCfg::is_vf(t) {
            self.mbox[t as usize].inbox = msg;
            self.mbox[t as usize].i_msg = true;
        } else {
            self.mbox[t as usize].events.push_back(func);
        }
        self.mbox_irq(t);
    }

    fn mbox_rcv(&mut self, func: u16) {
        if QdmaCfg::is_vf(func) {
            let Some((pf, _)) = self.cfg.vf_parent(func) else { return };
            self.mbox[func as usize].i_msg = false;
            let pm = &mut self.mbox[pf as usize];
            pm.out_to.remove(&func);
            pm.ack[(func / 32) as usize % 8] |= 1 << (func % 32);
            return;
        }
        let src = self.mbox[func as usize].target;
        let pm = &mut self.mbox[func as usize];
        if let Some(i) = pm.events.iter().position(|s| *s == src) {
            pm.events.remove(i);
            if QdmaCfg::is_vf(src) {
                self.mbox[src as usize].o_msg = false;
            } else {
                self.mbox[src as usize].out_to.remove(&func);
            }
        }
    }

    /// Pre-FLR (PG302 p. 103): resets every QDMA context structure, the mailbox and the MSI-X state of the function and tells the user
    /// logic (`usr_flr_set`: one `Event::FlrSet` per function); the FLR control/status bit stays 1 until [`Self::usr_flr_done`] for the
    /// function. A PF's FLR resets its VFs too ("all resources of the PF, including that of its associated VFs").
    pub fn pre_flr(&mut self, func: u16) {
        for f in self.function_family(func) {
            self.flr(f);
            if let Some(m) = self.mbox.get_mut(f as usize) {
                m.flr = true;
            }
            self.events.push_back(Event::FlrSet { func: f });
        }
    }

    /// A function and, for a PF, its VFs (what an FLR of the PF resets).
    pub fn function_family(&self, func: u16) -> Vec<u16> {
        let mut funcs = vec![func];
        if !QdmaCfg::is_vf(func) {
            funcs.extend((0..self.cfg.vfs.get(func as usize).copied().unwrap_or(0)).map(|k| self.cfg.vf_func(func, k)));
        }
        funcs
    }

    /// The PCIe-FLR of a function (PG302 step 3): the function and, for a PF, its VFs are reset.
    pub fn flr_family(&mut self, func: u16) {
        for f in self.function_family(func) {
            self.flr(f);
        }
    }

    /// `usr_flr_done_vld` / `usr_flr_done_fnc`: the user logic finished the function's FLR; the control bit clears.
    pub fn usr_flr_done(&mut self, func: u16) {
        if let Some(m) = self.mbox.get_mut(func as usize) {
            m.flr = false;
        }
    }

    /// Function-level reset of one function: its queue contexts (enabled or not), interrupt rings, mailbox and MSI-X state are
    /// cleared. The FMAP entry stays [I]: PG302 only says it must also be programmed in the mailbox "for the FLR procedure", i.e. the
    /// hardware walks the function's queue range, so the PF driver does not have to re-map the function.
    pub fn flr(&mut self, func: u16) {
        let f = func;
        for c in self.intr.iter_mut() {
            if c.get(intr::FUNC) == u64::from(f) {
                *c = Ctx::default();
            }
        }
        for q in 0..self.cfg.queues as usize {
            for d in 0..2 {
                if self.sw[d][q].get(sw::FNC_ID) == u64::from(f) {
                    self.sw[d][q] = Ctx::default();
                    self.hw[d][q] = Ctx::default();
                    self.cr[d][q] = Ctx::default();
                    self.qs[d].remove(&(q as u16));
                }
            }
            if self.cmpt[q].get(cmpt::FNC_ID) == u64::from(f) {
                self.cmpt[q] = Ctx::default();
            }
        }
        if let Some(m) = self.mbox.get_mut(func as usize) {
            *m = Mbox::default();
        }
        if let Some(m) = self.msix.get_mut(func as usize) {
            *m = MsixFn::default();
        }
    }

    pub fn qstate(&mut self, c2h: bool, q: u16) -> &mut QState {
        self.qs[usize::from(c2h)].entry(q).or_default()
    }
}

impl Qdma {
    /// Completion timers are running (the shell keeps sending ticks while this holds).
    pub fn timers_active(&self) -> bool {
        !self.timers.is_empty()
    }
}
