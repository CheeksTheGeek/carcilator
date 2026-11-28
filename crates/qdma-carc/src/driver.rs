// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Register sequences the way the Linux driver (`dma_ip_drivers` QDMA) drives the IP: global CSR setup, indirect context
//! programming, queue enable, doorbells. Shared by the unit tests and by the host programs of the shell.

use crate::ctx::*;
use crate::dev::Qdma;

/// A host-side register port: the unit tests call the device directly, the host programs go through PCIe.
pub trait Regs {
    fn rd(&mut self, off: u32) -> u32;
    fn wr(&mut self, off: u32, v: u32);
}

/// Direct access to a function's register space of the model.
pub struct Direct<'a> {
    pub d: &'a mut Qdma,
    pub func: u16,
}

impl Regs for Direct<'_> {
    fn rd(&mut self, off: u32) -> u32 {
        self.d.mmio_read(self.func, off)
    }
    fn wr(&mut self, off: u32, v: u32) {
        self.d.mmio_write(self.func, off, v)
    }
}

pub const IND_DATA: u32 = 0x804;
pub const IND_MASK: u32 = 0x824;
pub const IND_CMD: u32 = 0x844;
pub const RNG_SZ: u32 = 0x204;
pub const C2H_BUF_SZ: u32 = 0xab0;
pub const C2H_TIMER_CNT: u32 = 0xa00;
pub const C2H_CNT_TH: u32 = 0xa40;
pub const C2H_MM_CTRL: u32 = 0x1004;
pub const H2C_MM_CTRL: u32 = 0x1204;
pub const Q_BASE_PF: u32 = 0x18000;
pub const Q_BASE_VF: u32 = 0x3000;
pub const MSIX_PF: u32 = 0x3_0000;
pub const MSIX_VF: u32 = 0x4000;
pub const MBOX_PF: u32 = 0x2_2400;
pub const MBOX_VF: u32 = 0x5000;

/// Program one context through the indirect interface (all mask bits set, as the driver does).
pub fn ctx_write(r: &mut dyn Regs, sel: u32, id: u32, c: &Ctx) {
    for i in 0..8 {
        r.wr(IND_DATA + 4 * i as u32, c.0[i]);
        r.wr(IND_MASK + 4 * i as u32, !0);
    }
    r.wr(IND_CMD, id << 7 | op::WR << 5 | sel << 1);
}

pub fn ctx_op(r: &mut dyn Regs, sel: u32, id: u32, opc: u32) {
    r.wr(IND_CMD, id << 7 | opc << 5 | sel << 1);
}

pub fn ctx_read(r: &mut dyn Regs, sel: u32, id: u32) -> Ctx {
    r.wr(IND_CMD, id << 7 | op::RD << 5 | sel << 1);
    let mut c = Ctx::default();
    for i in 0..8 {
        c.0[i] = r.rd(IND_DATA + 4 * i as u32);
    }
    c
}

/// Global CSRs the driver programs before any queue: ring size table, C2H buffer sizes, timer and count thresholds, both MM engines.
pub fn setup_globals(r: &mut dyn Regs, rings: &[u32], bufs: &[u32]) {
    for (i, v) in rings.iter().enumerate() {
        r.wr(RNG_SZ + 4 * i as u32, *v);
    }
    for (i, v) in bufs.iter().enumerate() {
        r.wr(C2H_BUF_SZ + 4 * i as u32, *v);
    }
    for i in 0..16u32 {
        r.wr(C2H_TIMER_CNT + 4 * i, 5 * (i + 1));
        r.wr(C2H_CNT_TH + 4 * i, 2 * (i + 1));
    }
    r.wr(C2H_MM_CTRL, 1);
    r.wr(H2C_MM_CTRL, 1);
}

pub fn fmap_set(r: &mut dyn Regs, func: u32, base: u32, max: u32) {
    let mut c = Ctx::default();
    c.set(fmap::QID_BASE, u64::from(base));
    c.set(fmap::QID_MAX, u64::from(max));
    ctx_write(r, sel::FMAP, func, &c);
}

/// What `qdma_sw_ctx_conf` / `qdma_pfetch_ctx_conf` / `qdma_cmpt_ctx_conf` of the driver are given for one queue.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub qid: u32,
    pub func: u32,
    pub c2h: bool,
    pub mm: bool,
    pub ring_idx: u64,
    pub ring_base: u64,
    pub dsc_sz: u64,
    pub bypass: bool,
    pub wbk: bool,
    pub wbi_chk: bool,
    pub wbi_intvl: bool,
    pub irq_en: bool,
    pub vec: u64,
    pub aggr: bool,
    pub fcrd: bool,
    pub max_fetch: u64,
}

impl Queue {
    pub fn sw_ctx(&self) -> Ctx {
        let mut c = Ctx::default();
        c.set(sw::QEN, 1);
        c.set(sw::FNC_ID, u64::from(self.func));
        c.set(sw::FCRD_EN, u64::from(self.fcrd));
        c.set(sw::WBI_CHK, u64::from(self.wbi_chk));
        c.set(sw::WBI_INTVL_EN, u64::from(self.wbi_intvl));
        c.set(sw::FETCH_MAX, self.max_fetch);
        c.set(sw::RNG_SZ, self.ring_idx);
        c.set(sw::DSC_SZ, self.dsc_sz);
        c.set(sw::BYPASS, u64::from(self.bypass));
        c.set(sw::WBK_EN, u64::from(self.wbk));
        c.set(sw::IRQ_EN, u64::from(self.irq_en));
        c.set(sw::IS_MM, u64::from(self.mm));
        c.set(sw::DSC_BASE, self.ring_base);
        c.set(sw::VEC, self.vec);
        c.set(sw::INT_AGGR, u64::from(self.aggr));
        c
    }

    /// Clear hardware, credit and software contexts, then write the software context (queue enable; PG302 "Queue Setup").
    pub fn enable(&self, r: &mut dyn Regs) {
        let (swsel, hwsel, crsel) = if self.c2h { (sel::SW_C2H, sel::HW_C2H, sel::CR_C2H) } else { (sel::SW_H2C, sel::HW_H2C, sel::CR_H2C) };
        ctx_op(r, hwsel, self.qid, op::CLR);
        ctx_op(r, crsel, self.qid, op::CLR);
        ctx_op(r, swsel, self.qid, op::CLR);
        ctx_write(r, swsel, self.qid, &self.sw_ctx());
    }

    pub fn disable(&self, r: &mut dyn Regs) {
        ctx_op(r, if self.c2h { sel::SW_C2H } else { sel::SW_H2C }, self.qid, op::INV);
    }
}

/// C2H stream queue: prefetch context (buffer size index) and completion context.
pub fn c2h_st_extras(r: &mut dyn Regs, qid: u32, buf_idx: u64, cmpt: &CmptCfg) {
    ctx_op(r, sel::PFCH, qid, op::CLR);
    let mut p = Ctx::default();
    p.set(pfch::BUF_SIZE_IDX, buf_idx);
    p.set(pfch::VALID, 1);
    ctx_write(r, sel::PFCH, qid, &p);
    ctx_op(r, sel::CMPT, qid, op::CLR);
    ctx_write(r, sel::CMPT, qid, &cmpt.ctx());
}

#[derive(Clone, Debug, Default)]
pub struct CmptCfg {
    pub qid: u32,
    pub func: u32,
    pub ring_idx: u64,
    pub base: u64,
    pub desc_size: u64,
    pub trig: u64,
    pub en_int: bool,
    pub en_stat: bool,
    pub vec: u64,
    pub aggr: bool,
    pub counter_idx: u64,
    pub timer_idx: u64,
    pub ovf_chk_dis: bool,
}

impl CmptCfg {
    pub fn ctx(&self) -> Ctx {
        let mut c = Ctx::default();
        c.set(cmpt::EN_STAT_DESC, u64::from(self.en_stat));
        c.set(cmpt::EN_INT, u64::from(self.en_int));
        c.set(cmpt::TRIG_MODE, self.trig);
        c.set(cmpt::FNC_ID, u64::from(self.func));
        c.set(cmpt::COUNTER_IDX, self.counter_idx);
        c.set(cmpt::TIMER_IDX, self.timer_idx);
        c.set(cmpt::COLOR, 1);
        c.set(cmpt::QSIZE_IDX, self.ring_idx);
        c.set(cmpt::BADDR, self.base >> 6);
        c.set(cmpt::DESC_SIZE, self.desc_size);
        c.set(cmpt::VALID, 1);
        c.set(cmpt::FULL_UPD, 1);
        c.set(cmpt::OVF_CHK_DIS, u64::from(self.ovf_chk_dis));
        c.set(cmpt::VEC, self.vec);
        c.set(cmpt::INT_AGGR, u64::from(self.aggr));
        c.set(cmpt::DIR_C2H, 1);
        c
    }
}

pub fn intr_ring(r: &mut dyn Regs, ring: u32, func: u32, base: u64, vec: u64, page_size: u64) {
    let mut c = Ctx::default();
    c.set(intr::VALID, 1);
    c.set(intr::VEC, vec);
    c.set(intr::COLOR, 1);
    c.set(intr::BADDR_4K, base >> 12);
    c.set(intr::PAGE_SIZE, page_size);
    c.set(intr::FUNC, u64::from(func));
    ctx_op(r, sel::INT_COAL, ring, op::CLR);
    ctx_write(r, sel::INT_COAL, ring, &c);
}

/// Doorbells (`qbase` = the register space base of the function, `idx` = the queue number in that space).
pub fn h2c_pidx(r: &mut dyn Regs, base: u32, idx: u32, pidx: u32, arm: bool) {
    r.wr(base + 16 * idx + 4, pidx | u32::from(arm) << 16);
}

pub fn c2h_pidx(r: &mut dyn Regs, base: u32, idx: u32, pidx: u32, arm: bool) {
    r.wr(base + 16 * idx + 8, pidx | u32::from(arm) << 16);
}

/// CMPT CIDX update: `{irq_en, sts_desc_en, trigger mode, timer idx, counter idx, cidx}`.
#[allow(clippy::too_many_arguments)]
pub fn cmpt_cidx(r: &mut dyn Regs, base: u32, idx: u32, cidx: u32, irq: bool, sts: bool, trig: u32, timer: u32, counter: u32) {
    r.wr(base + 16 * idx + 12, cidx | counter << 16 | timer << 20 | trig << 24 | u32::from(sts) << 27 | u32::from(irq) << 28);
}

pub fn int_cidx(r: &mut dyn Regs, base: u32, idx: u32, ring: u32, cidx: u32) {
    r.wr(base + 16 * idx, cidx | ring << 16);
}

/// Write an MSI-X table entry of a function.
pub fn msix_entry(r: &mut dyn Regs, tbl: u32, vec: u32, addr: u64, data: u32) {
    r.wr(tbl + 16 * vec, addr as u32);
    r.wr(tbl + 16 * vec + 4, (addr >> 32) as u32);
    r.wr(tbl + 16 * vec + 8, data);
    r.wr(tbl + 16 * vec + 12, 0);
}
