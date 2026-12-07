// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (JESD79-5 2020 Jul 3.5): storage, defaults (Table 9) and field decode used by the device.

#[derive(Clone, Debug)]
pub struct ModeRegisters {
    pub r: [u8; 256],
}

/// MR13 Table 53: (tCCD_L, tCCD_L_WR, tDLLK) nCK per code.
pub const MR13_TABLE: [(i64, i64, i64); 9] = [
    (8, 32, 1024),
    (9, 36, 1024),
    (10, 40, 1280),
    (11, 44, 1280),
    (12, 48, 1536),
    (13, 52, 1536),
    (14, 56, 1792),
    (15, 60, 1792),
    (16, 64, 2048),
];

/// MR6 Table 38 WR codes (nCK).
pub const WR_CODES: [i64; 9] = [48, 54, 60, 66, 72, 78, 84, 90, 96];
/// MR6 Table 38 tRTP codes (nCK).
pub const RTP_CODES: [i64; 9] = [12, 14, 15, 17, 18, 20, 21, 23, 24];

impl Default for ModeRegisters {
    fn default() -> Self {
        let mut r = [0u8; 256];
        r[0] = 0b0000_1000; // CL code 00010 (RL 26), BL16
        r[1] = 0xff; // PDA select/enumerate ID 1111 / 1111
        r[4] = 0x01; // refresh rate 001 (1x, <80C)
        r[8] = 0b0000_1000; // write preamble 01 (2 tCK), read preamble 000 (1 tCK)
        r[10] = 0x2d;
        r[11] = 0x2d;
        r[12] = 0x2d;
        r[15] = 0x03;
        r[34] = 0x08; // RTT_PARK off (000), RTT_WR 240 ohm (001) (Table 9)
        r[35] = 0x1b; // RTT_NOM_WR 80 ohm (011), RTT_NOM_RD 80 ohm (011)
        r[37] = 0x2c; // ODTLon_WR_Offset -1 (100), ODTLoff_WR_Offset 0 (101)
        r[38] = 0x2c;
        r[39] = 0x2c;
        r[26] = 0x5a;
        r[27] = 0x3c;
        MR13_DEFAULT(&mut r);
        ModeRegisters { r }
    }
}

#[allow(non_snake_case)]
fn MR13_DEFAULT(_r: &mut [u8; 256]) {}

impl ModeRegisters {
    pub fn bl_code(&self) -> u8 {
        self.r[0] & 3
    }
    /// CL (RL) in nCK from MR0 OP[6:2]: 22 + 2 x code; `None` for a reserved code.
    pub fn cl(&self) -> Option<i64> {
        let c = ((self.r[0] >> 2) & 0x1f) as i64;
        if c <= 22 { Some(22 + 2 * c) } else { None }
    }
    pub fn wr_nck(&self) -> Option<i64> {
        WR_CODES.get((self.r[6] & 0xf) as usize).copied()
    }
    pub fn rtp_nck(&self) -> Option<i64> {
        RTP_CODES.get((self.r[6] >> 4) as usize).copied()
    }
    pub fn rd_pre_code(&self) -> u8 {
        self.r[8] & 7
    }
    pub fn wr_pre_code(&self) -> u8 {
        (self.r[8] >> 3) & 3
    }
    pub fn rd_post_15(&self) -> bool {
        self.r[8] & 0x40 != 0
    }
    pub fn wr_post_15(&self) -> bool {
        self.r[8] & 0x80 != 0
    }
    /// Write preamble in tCK (2, 3 or 4); `None` for the reserved code 00.
    pub fn wpre_tck(&self) -> Option<i64> {
        match self.wr_pre_code() {
            1 => Some(2),
            2 => Some(3),
            3 => Some(4),
            _ => None,
        }
    }
    /// Read preamble pattern bits (earliest first) of MR8 OP[2:0]; `None` for reserved codes.
    pub fn rd_pre_bits(&self) -> Option<&'static [bool]> {
        const P: [&[bool]; 5] = [
            &[true, false],
            &[false, false, true, false],
            &[true, true, true, false],
            &[false, false, false, false, true, false],
            &[false, false, false, false, true, false, true, false],
        ];
        P.get(self.rd_pre_code() as usize).copied()
    }
    pub fn read_preamble_training(&self) -> bool {
        self.r[2] & 1 != 0
    }
    pub fn write_leveling(&self) -> bool {
        self.r[2] & 2 != 0
    }
    pub fn mode_1n(&self) -> bool {
        self.r[2] & 4 != 0
    }
    pub fn cs_single(&self) -> bool {
        self.r[2] & 0x10 != 0
    }
    pub fn fgr(&self) -> bool {
        self.r[4] & 0x10 != 0
    }
    pub fn dm_enable(&self) -> bool {
        self.r[5] & 0x20 != 0
    }
    pub fn tdqs_enable(&self) -> bool {
        self.r[5] & 0x10 != 0
    }
    pub fn read_crc(&self) -> bool {
        self.r[50] & 1 != 0
    }
    /// Write CRC enable per nibble group (lower, upper).
    pub fn write_crc(&self) -> (bool, bool) {
        (self.r[50] & 2 != 0, self.r[50] & 4 != 0)
    }
    pub fn tccd_code(&self) -> usize {
        (self.r[13] & 0xf) as usize
    }
}
