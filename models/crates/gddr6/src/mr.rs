// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0-MR15 of one channel (JESD250D §6) and the decode of the multi-register latency fields.

/// The mode registers of a channel: 12 opcode bits each.
#[derive(Clone, Debug)]
pub struct ModeRegisters {
    pub op: [u16; 16],
    pub written: [bool; 16],
}

impl Default for ModeRegisters {
    fn default() -> Self {
        let mut m = ModeRegisters { op: [0; 16], written: [false; 16] };
        // JESD250D §6.5: the EDC hold pattern (MR4 OP[3:0]) is initialised with 1111; MR1 OP10 = 0 (CABI on, §6.2).
        m.op[4] = 0xF;
        m
    }
}

fn b(v: u16, n: u32) -> bool {
    (v >> n) & 1 == 1
}

impl ModeRegisters {
    pub fn bit(&self, mr: usize, n: u32) -> bool {
        b(self.op[mr], n)
    }
    pub fn field(&self, mr: usize, hi: u32, lo: u32) -> u32 {
        ((self.op[mr] as u32) >> lo) & ((1 << (hi - lo + 1)) - 1)
    }

    /// WLmrs: MR0 OP[2:0] (Figure 30 p.45): 000..100 -> 8..12, 101..111 -> 5..7.
    pub fn wl(&self) -> u32 {
        let c = self.field(0, 2, 0);
        if c <= 4 { 8 + c } else { c }
    }
    /// RLmrs raw code: {MR12 OP3, MR8 OP8, MR0 OP[6:3]}.
    pub fn rl_code(&self) -> u32 {
        ((self.bit(12, 3) as u32) << 5) | ((self.bit(8, 8) as u32) << 4) | self.field(0, 6, 3)
    }
    /// RLmrs in tCK (9..54) or None for the RFU codes (Figure 30: codes 4..49).
    pub fn rl(&self) -> Option<u32> {
        let c = self.rl_code();
        if (4..=49).contains(&c) { Some(c + 5) } else { None }
    }
    pub fn wr_code(&self) -> u32 {
        ((self.bit(12, 5) as u32) << 5) | ((self.bit(8, 9) as u32) << 4) | self.field(0, 11, 8)
    }
    /// WR (tCK) as programmed, before MR3 scaling (4..51) or None for RFU.
    pub fn wr_base(&self) -> Option<u32> {
        let c = self.wr_code();
        if c <= 47 { Some(c + 4) } else { None }
    }
    /// WR scaling factor (MR3 OP[9:8]: 1x, 2x, 3x).
    pub fn wr_scale(&self) -> Option<u32> {
        match self.field(3, 9, 8) {
            0 => Some(1),
            1 => Some(2),
            2 => Some(3),
            _ => None,
        }
    }
    pub fn wr(&self) -> Option<u32> {
        Some(self.wr_base()? * self.wr_scale()?)
    }
    /// CRCRL (MR4 OP[8:7]): 00 -> 4, 01 -> 1, 10 -> 2, 11 -> 3.
    pub fn crcrl(&self) -> u32 {
        match self.field(4, 8, 7) {
            0 => 4,
            c => c,
        }
    }
    /// CRCWL from {MR12 OP4, MR4 OP[6:4]} (Figure 35 p.54): None for RFU.
    pub fn crcwl(&self) -> Option<u32> {
        let c = ((self.bit(12, 4) as u32) << 3) | self.field(4, 6, 4);
        match c {
            0x0 | 0x8 => Some(15),
            0x1 | 0x9 => Some(16),
            0x3 => Some(10),
            0x4 => Some(11),
            0x5 => Some(12),
            0x6 => Some(13),
            0x7 => Some(14),
            0xA => Some(17),
            0xB => Some(18),
            0xC => Some(19),
            0xD => Some(20),
            0xE => Some(21),
            _ => None,
        }
    }
    /// MR3 OP[11:10]: bank groups. Returns (enabled, tCCDL in tCK).
    pub fn bank_groups(&self) -> (bool, u32) {
        match self.field(3, 11, 10) {
            0b10 => (true, 4),
            0b11 => (true, 3),
            _ => (false, 2),
        }
    }
    pub fn pll_on(&self) -> bool {
        self.bit(1, 7)
    }
    /// MR1 OP8: read DBI (0 = on).
    pub fn rdbi(&self) -> bool {
        !self.bit(1, 8)
    }
    pub fn wdbi(&self) -> bool {
        !self.bit(1, 9)
    }
    pub fn cabi(&self) -> bool {
        !self.bit(1, 10)
    }
    pub fn edc_half(&self) -> bool {
        self.bit(2, 8)
    }
    pub fn rdqs(&self) -> bool {
        self.bit(2, 9)
    }
    pub fn cadt_sr(&self) -> bool {
        self.bit(2, 10)
    }
    pub fn edc_hold(&self) -> u8 {
        (self.op[4] & 0xF) as u8
    }
    pub fn edc_inv(&self) -> bool {
        self.bit(4, 11)
    }
    pub fn rdcrc(&self) -> bool {
        !self.bit(4, 9)
    }
    pub fn wrcrc(&self) -> bool {
        !self.bit(4, 10)
    }
    pub fn lp1(&self) -> bool {
        self.bit(5, 0)
    }
    pub fn lp2(&self) -> bool {
        self.bit(5, 1)
    }
    pub fn lp3(&self) -> bool {
        self.bit(5, 2)
    }
    pub fn wck_ap_balls(&self) -> bool {
        self.bit(7, 0)
    }
    pub fn hibernate(&self) -> bool {
        self.bit(7, 1)
    }
    pub fn lf_mode(&self) -> bool {
        self.bit(7, 3)
    }
    pub fn autosync(&self) -> bool {
        self.bit(7, 4)
    }
    pub fn half_vrefc(&self) -> bool {
        self.bit(7, 6)
    }
    pub fn half_vrefd(&self) -> bool {
        self.bit(7, 7)
    }
    pub fn edc_hiz(&self) -> bool {
        self.bit(8, 5)
    }
    /// MR8 OP7: REFp2b (true) or REFpb (false).
    pub fn refp2b(&self) -> bool {
        self.bit(8, 7)
    }
    /// MR12 OP1: P2BR address: false = BA0 don't care (pairs 2k, 2k+1), true = BA3 don't care (pairs b, b+8).
    pub fn p2br_msb(&self) -> bool {
        self.bit(12, 1)
    }
    pub fn wck2ck_train(&self) -> bool {
        self.bit(10, 8)
    }
    /// MR10 OP9: WCK ratio (false: half data rate = WCK DDR, 4 x CK; true: quarter data rate = WCK QDR, 2 x CK).
    pub fn wck_qdr(&self) -> bool {
        self.bit(10, 9)
    }
    /// MR10 OP[5:4] / OP[7:6]: WCK inversion / quad shift of byte 0 / 1 (0..3).
    pub fn wck_shift(&self, byte: usize) -> u32 {
        if byte == 0 { self.field(10, 5, 4) } else { self.field(10, 7, 6) }
    }
    /// WCK / CK frequency ratio: 4 (WCK DDR) or 2 (WCK QDR).
    pub fn wck_ratio(&self) -> u32 {
        if self.wck_qdr() { 2 } else { 4 }
    }
    pub fn info(&self) -> u32 {
        self.field(3, 7, 6)
    }
    pub fn cadt(&self) -> u32 {
        self.field(15, 3, 2)
    }
    /// MR5 OP[11:6]: tRAS in clocks (0 = not used).
    pub fn ras(&self) -> u32 {
        self.field(5, 11, 6)
    }
    pub fn pasr_bank_mask(&self) -> u32 {
        self.field(11, 7, 0)
    }
    pub fn pasr_seg_mask(&self) -> u32 {
        self.field(11, 11, 8)
    }
    /// Is the MR13/MR14 vendor register space (reserved)?
    pub fn vref_level(&self, _pin: u32) -> u32 {
        self.field(6, 6, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mr0(code_rl: u32, wl: u32, wr: u32) -> ModeRegisters {
        let mut m = ModeRegisters::default();
        m.op[0] = (wl as u16) | (((code_rl & 0xF) as u16) << 3) | (((wr & 0xF) as u16) << 8);
        m.op[8] = (((code_rl >> 4) & 1) as u16) << 8 | (((wr >> 4) & 1) as u16) << 9;
        m.op[12] = (((code_rl >> 5) & 1) as u16) << 3 | (((wr >> 5) & 1) as u16) << 5;
        m
    }

    #[test]
    fn wl_decode_matches_figure_30() {
        for (code, wl) in [(0, 8), (1, 9), (2, 10), (3, 11), (4, 12), (5, 5), (6, 6), (7, 7)] {
            let m = mr0(4, code, 0);
            assert_eq!(m.wl(), wl);
        }
    }

    #[test]
    fn rl_decode_matches_figure_30() {
        assert_eq!(mr0(3, 0, 0).rl(), None);
        assert_eq!(mr0(4, 0, 0).rl(), Some(9));
        assert_eq!(mr0(5, 0, 0).rl(), Some(10));
        assert_eq!(mr0(0b011110, 0, 0).rl(), Some(35));
        assert_eq!(mr0(0b011111, 0, 0).rl(), Some(36));
        assert_eq!(mr0(0b100000, 0, 0).rl(), Some(37));
        assert_eq!(mr0(0b110001, 0, 0).rl(), Some(54));
        assert_eq!(mr0(0b110010, 0, 0).rl(), None);
        assert_eq!(mr0(0b111111, 0, 0).rl(), None);
    }

    #[test]
    fn wr_decode_matches_figure_30() {
        assert_eq!(mr0(4, 0, 0).wr_base(), Some(4));
        assert_eq!(mr0(4, 0, 1).wr_base(), Some(5));
        assert_eq!(mr0(4, 0, 0b001111).wr_base(), Some(19));
        assert_eq!(mr0(4, 0, 0b010000).wr_base(), Some(20));
        assert_eq!(mr0(4, 0, 0b101111).wr_base(), Some(51));
        assert_eq!(mr0(4, 0, 0b110000).wr_base(), None);
    }

    #[test]
    fn crc_latency_decode_matches_figure_35() {
        let mut m = ModeRegisters::default();
        for (c4, c12, want) in [
            (0b000u16, 0u16, Some(15)), (0b001, 0, Some(16)), (0b010, 0, None), (0b011, 0, Some(10)), (0b100, 0, Some(11)),
            (0b101, 0, Some(12)), (0b110, 0, Some(13)), (0b111, 0, Some(14)), (0b000, 1, Some(15)), (0b001, 1, Some(16)),
            (0b010, 1, Some(17)), (0b011, 1, Some(18)), (0b100, 1, Some(19)), (0b101, 1, Some(20)), (0b110, 1, Some(21)), (0b111, 1, None),
        ] {
            m.op[4] = 0xF | (c4 << 4);
            m.op[12] = c12 << 4;
            assert_eq!(m.crcwl(), want, "{c12}{c4:03b}");
        }
        for (c, want) in [(0, 4), (1, 1), (2, 2), (3, 3)] {
            m.op[4] = c << 7;
            assert_eq!(m.crcrl(), want);
        }
    }

    #[test]
    fn defaults_and_bank_groups() {
        let m = ModeRegisters::default();
        assert_eq!(m.edc_hold(), 0xF);
        assert!(m.cabi());
        assert_eq!(m.bank_groups(), (false, 2));
        let mut m = m;
        m.op[3] = 0b10 << 10;
        assert_eq!(m.bank_groups(), (true, 4));
        m.op[3] = 0b11 << 10;
        assert_eq!(m.bank_groups(), (true, 3));
    }
}
