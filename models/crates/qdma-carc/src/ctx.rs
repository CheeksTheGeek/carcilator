// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The QDMA context structures (`docs/ref/qdma-pg302.md` section 3) as bit vectors with the field positions of PG302.

/// Up to 512 context bits, little endian words (the indirect data registers 0x804.. carry words 0..7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ctx(pub [u32; 16]);

/// A field: (lowest bit, width <= 64).
pub type F = (u32, u32);

impl Ctx {
    pub fn get(&self, (lo, w): F) -> u64 {
        let mut v = 0u64;
        for k in 0..w {
            let b = lo + k;
            v |= u64::from(self.0[(b / 32) as usize] >> (b % 32) & 1) << k;
        }
        v
    }

    pub fn set(&mut self, (lo, w): F, v: u64) {
        for k in 0..w {
            let b = lo + k;
            let m = 1u32 << (b % 32);
            if v >> k & 1 != 0 {
                self.0[(b / 32) as usize] |= m;
            } else {
                self.0[(b / 32) as usize] &= !m;
            }
        }
    }

    pub fn flag(&self, f: F) -> bool {
        self.get(f) != 0
    }

    pub fn words(&self, n: usize) -> &[u32] {
        &self.0[..n]
    }

    /// Masked write of the indirect data registers (mask bit set = take the new bit).
    pub fn write_masked(&mut self, data: &[u32; 8], mask: &[u32; 8]) {
        for i in 0..8 {
            self.0[i] = self.0[i] & !mask[i] | data[i] & mask[i];
        }
    }
}

/// Software descriptor context (indirect sel 0 = C2H, 1 = H2C), PG302 Table 6.
pub mod sw {
    use super::F;
    pub const PIDX: F = (0, 16);
    pub const IRQ_ARM: F = (16, 1);
    pub const FNC_ID: F = (17, 12);
    pub const QEN: F = (32, 1);
    pub const FCRD_EN: F = (33, 1);
    pub const WBI_CHK: F = (34, 1);
    pub const WBI_INTVL_EN: F = (35, 1);
    pub const AT: F = (36, 1);
    pub const FETCH_MAX: F = (37, 4);
    pub const RNG_SZ: F = (44, 4);
    pub const DSC_SZ: F = (48, 2);
    pub const BYPASS: F = (50, 1);
    pub const MM_CHN: F = (51, 1);
    pub const WBK_EN: F = (52, 1);
    pub const IRQ_EN: F = (53, 1);
    pub const PORT_ID: F = (54, 3);
    pub const IRQ_NO_LAST: F = (57, 1);
    pub const ERR: F = (58, 2);
    pub const ERR_WB_SENT: F = (60, 1);
    pub const IRQ_REQ: F = (61, 1);
    pub const MRKR_DIS: F = (62, 1);
    pub const IS_MM: F = (63, 1);
    pub const DSC_BASE: F = (64, 64);
    pub const VEC: F = (128, 11);
    pub const INT_AGGR: F = (139, 1);
}

/// Hardware descriptor context (sel 2 = C2H, 3 = H2C), Table 7.
pub mod hw {
    use super::F;
    pub const CIDX: F = (0, 16);
    pub const CRD_USE: F = (16, 16);
    pub const DSC_PND: F = (40, 1);
    pub const IDL_STP_B: F = (41, 1);
    pub const EVT_PND: F = (42, 1);
    pub const FETCH_PND: F = (43, 4);
}

/// Credit context (sel 4 = C2H, 5 = H2C), Table 8.
pub mod cr {
    use super::F;
    pub const CREDT: F = (0, 16);
}

/// C2H prefetch context (sel 7), Table 14.
pub mod pfch {
    use super::F;
    pub const BYPASS: F = (0, 1);
    pub const BUF_SIZE_IDX: F = (1, 4);
    pub const PORT_ID: F = (5, 3);
    pub const ERR: F = (26, 1);
    pub const PFCH_EN: F = (27, 1);
    pub const PFCH: F = (28, 1);
    pub const SW_CRDT: F = (29, 16);
    pub const VALID: F = (45, 1);
}

/// Completion (CMPT / WRB) context (sel 6), Table 16.
pub mod cmpt {
    use super::F;
    pub const EN_STAT_DESC: F = (0, 1);
    pub const EN_INT: F = (1, 1);
    pub const TRIG_MODE: F = (2, 3);
    pub const FNC_ID: F = (5, 12);
    pub const COUNTER_IDX: F = (17, 4);
    pub const TIMER_IDX: F = (21, 4);
    pub const INT_ST: F = (25, 2);
    pub const COLOR: F = (27, 1);
    pub const QSIZE_IDX: F = (28, 4);
    /// Base address bits 63:6.
    pub const BADDR: F = (32, 58);
    pub const DESC_SIZE: F = (90, 2);
    pub const PIDX: F = (92, 16);
    pub const CIDX: F = (108, 16);
    pub const VALID: F = (124, 1);
    pub const ERR: F = (125, 2);
    pub const USER_TRIG_PEND: F = (127, 1);
    pub const TIMER_RUNNING: F = (128, 1);
    pub const FULL_UPD: F = (129, 1);
    pub const OVF_CHK_DIS: F = (130, 1);
    pub const AT: F = (131, 1);
    pub const VEC: F = (132, 11);
    pub const INT_AGGR: F = (143, 1);
    pub const DIS_INT_ON_VF: F = (144, 1);
    pub const DIR_C2H: F = (146, 1);
    pub const PORT_ID: F = (180, 3);
}

/// Interrupt aggregation context (sel 8), Table 31.
pub mod intr {
    use super::F;
    pub const VALID: F = (0, 1);
    pub const VEC: F = (1, 11);
    pub const INT_ST: F = (13, 1);
    pub const COLOR: F = (14, 1);
    /// Base address bits 63:12.
    pub const BADDR_4K: F = (15, 52);
    pub const PAGE_SIZE: F = (67, 3);
    pub const PIDX: F = (70, 12);
    pub const AT: F = (82, 1);
    pub const FUNC: F = (114, 12);
}

/// Function map context (sel 0xC), Table 34.
pub mod fmap {
    use super::F;
    pub const QID_BASE: F = (0, 11);
    pub const QID_MAX: F = (32, 12);
}

/// Indirect context selectors (QDMA_IND_CTXT_CMD `[4:1]`).
pub mod sel {
    pub const SW_C2H: u32 = 0;
    pub const SW_H2C: u32 = 1;
    pub const HW_C2H: u32 = 2;
    pub const HW_H2C: u32 = 3;
    pub const CR_C2H: u32 = 4;
    pub const CR_H2C: u32 = 5;
    pub const CMPT: u32 = 6;
    pub const PFCH: u32 = 7;
    pub const INT_COAL: u32 = 8;
    pub const HOST_PROFILE: u32 = 0xA;
    pub const TIMER: u32 = 0xB;
    pub const FMAP: u32 = 0xC;
    pub const FNC_STS: u32 = 0xD;
}

/// Indirect context opcodes (`[6:5]`).
pub mod op {
    pub const CLR: u32 = 0;
    pub const WR: u32 = 1;
    pub const RD: u32 = 2;
    pub const INV: u32 = 3;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_cross_words() {
        let mut c = Ctx::default();
        c.set(sw::DSC_BASE, 0x1234_5678_9abc_d000);
        assert_eq!(c.0[2], 0x9abc_d000);
        assert_eq!(c.0[3], 0x1234_5678);
        let mut c = Ctx::default();
        c.set(cmpt::BADDR, 0x03ff_ffff_ffff_ffff);
        assert_eq!(c.get(cmpt::BADDR), 0x3ff_ffff_ffff_ffff);
        c.set(cmpt::PIDX, 0xbeef);
        assert_eq!(c.get(cmpt::PIDX), 0xbeef);
        assert_eq!(c.get(cmpt::CIDX), 0, "neighbouring field untouched");
    }

    /// The driver's word masks (libqdma/qdma_access/qdma_soft_access/qdma_soft_reg.h) agree with the PG302 positions used here.
    #[test]
    fn matches_the_driver_word_layout() {
        let mut c = Ctx::default();
        c.set(sw::QEN, 1);
        c.set(sw::IS_MM, 1);
        c.set(sw::FNC_ID, 0x15);
        c.set(sw::VEC, 0x7ff);
        c.set(sw::INT_AGGR, 1);
        assert_eq!(c.0[1], 1 | 1 << 31, "W1 QEN bit 0, IS_MM bit 31");
        assert_eq!(c.0[0], 0x15 << 17, "W0 FUNC_ID [24:17]");
        assert_eq!(c.0[4], 0x7ff | 1 << 11, "W4 VEC [10:0], INTR_AGGR bit 11");
        let mut m = Ctx::default();
        m.set(cmpt::TRIG_MODE, 5);
        m.set(cmpt::COLOR, 1);
        m.set(cmpt::VALID, 1);
        m.set(cmpt::CIDX, 0xffff);
        assert_eq!(m.0[0], 5 << 2 | 1 << 27, "W0 TRIG_MODE [4:2], COLOR bit 27");
        assert_eq!(m.0[3], 1 << 28 | 0xffff << 12, "W3 VALID bit 28, CIDX [27:12]");
        let mut i = Ctx::default();
        i.set(intr::BADDR_4K, 0xf_ffff_ffff_ffff);
        i.set(intr::PIDX, 0xfff);
        i.set(intr::PAGE_SIZE, 7);
        assert_eq!(i.0[0] >> 15, 0x1_ffff, "W0 BADDR [31:15]");
        assert_eq!(i.0[2] & 0x7, 7, "W2 BADDR top bits");
        assert_eq!(i.0[2] >> 3 & 7, 7, "W2 PAGE_SIZE [5:3]");
        assert_eq!(i.0[2] >> 6 & 0xfff, 0xfff, "W2 PIDX [17:6]");
    }
}
