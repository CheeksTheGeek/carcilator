// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0..MR15 (JESD238B.01 §5 Tables 10-27, docs/ref/hbm3/mode_registers.toml). Common to both pseudo channels.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeRegisters {
    pub r: [u8; 16],
    /// Bit i set once MR i has been written since reset.
    pub written: u16,
}

impl Default for ModeRegisters {
    fn default() -> Self {
        ModeRegisters::reset()
    }
}

impl ModeRegisters {
    /// Reset state. The standard defines no defaults except the ones marked "(Default)" in the tables: TCSR enabled (MR0 OP2), driver
    /// strengths 12 mA (MR6), VREFCA/VREFD 0.50 x VDDQL (MR14/MR15); all other registers must be written (§5).
    pub fn reset() -> ModeRegisters {
        let mut r = [0u8; 16];
        r[0] = 1 << 2;
        r[6] = 0b010_010;
        r[14] = 0b100000 << 1;
        r[15] = 0b100000 << 1;
        ModeRegisters { r, written: 0 }
    }
    pub(crate) fn f(&self, mr: usize, lo: u32, n: u32) -> u32 {
        ((self.r[mr] as u32) >> lo) & ((1 << n) - 1)
    }
    pub fn tm(&self) -> bool {
        self.f(0, 7, 1) == 1
    }
    pub fn capar(&self) -> bool {
        self.f(0, 6, 1) == 1
    }
    pub fn wpar(&self) -> bool {
        self.f(0, 5, 1) == 1
    }
    pub fn rpar(&self) -> bool {
        self.f(0, 4, 1) == 1
    }
    pub fn tcsr(&self) -> bool {
        self.f(0, 2, 1) == 1
    }
    pub fn wdbi(&self) -> bool {
        self.f(0, 1, 1) == 1
    }
    pub fn rdbi(&self) -> bool {
        self.f(0, 0, 1) == 1
    }
    /// Parity latency PL in nCK (MR1 OP[7:5]).
    pub fn pl(&self) -> u32 {
        self.f(1, 5, 3)
    }
    /// Write latency WL in nCK (MR1 OP[4:0]).
    pub fn wl(&self) -> u32 {
        self.f(1, 0, 5)
    }
    pub fn rl(&self) -> u32 {
        self.r[2] as u32
    }
    pub fn wr(&self) -> u32 {
        self.r[3] as u32
    }
    pub fn ras(&self) -> u32 {
        self.r[4] as u32
    }
    pub fn rtp(&self) -> u32 {
        self.f(5, 0, 4)
    }
    pub fn cattrip_force(&self) -> bool {
        self.f(7, 7, 1) == 1
    }
    pub fn dword_loopback(&self) -> bool {
        self.f(7, 0, 1) == 1
    }
    pub fn rfml(&self) -> usize {
        self.f(8, 4, 2) as usize
    }
    pub fn wdqs2ck(&self) -> bool {
        self.f(8, 3, 1) == 1
    }
    pub fn ecslog_auto_reset(&self) -> bool {
        self.f(8, 2, 1) == 1
    }
    pub fn dcm(&self) -> bool {
        self.f(8, 1, 1) == 1
    }
    pub fn da_lockout(&self) -> bool {
        self.f(8, 0, 1) == 1
    }
    pub fn ecsres(&self) -> bool {
        self.f(9, 7, 1) == 1
    }
    pub fn ecscem(&self) -> bool {
        self.f(9, 6, 1) == 1
    }
    pub fn ecssrf(&self) -> bool {
        self.f(9, 5, 1) == 1
    }
    pub fn ecsref(&self) -> bool {
        self.f(9, 4, 1) == 1
    }
    /// ECC vector pattern: false = CW0 (1 = error bit), true = CW1 (0 = error bit).
    pub fn eccvec(&self) -> bool {
        self.f(9, 3, 1) == 1
    }
    pub fn ecctm(&self) -> bool {
        self.f(9, 2, 1) == 1
    }
    pub fn sevr(&self) -> bool {
        self.f(9, 1, 1) == 1
    }
    pub fn md(&self) -> bool {
        self.f(9, 0, 1) == 1
    }
    pub fn dca(&self, pc: usize) -> u32 {
        self.f(11, 4 * pc as u32, 4)
    }
}

/// Check an MRS (MA, OP) against the reserved codes and RFU bits of Tables 10-27. Returns a description per problem.
pub fn reserved_problems(ma: u8, op: u8, channel: u8) -> Vec<String> {
    let mut p = Vec::new();
    if ma > 15 {
        p.push(format!("MA4 = 1 (MA = {ma}): MA4 must be 0 (Table 10 note 1)"));
        return p;
    }
    let f = |lo: u32, n: u32| ((op as u32) >> lo) & ((1 << n) - 1);
    match ma {
        0 => {
            if f(7, 1) == 1 {
                p.push("MR0 OP7 TM = 1: vendor test mode (Table 11)".into());
            }
            if f(3, 1) == 1 {
                p.push("MR0 OP3 is RFU (Table 11)".into());
            }
        }
        1 => {
            if f(5, 3) > 4 {
                p.push(format!("MR1 PL code {} reserved (Table 12)", f(5, 3)));
            }
            if !(4..=19).contains(&f(0, 5)) {
                p.push(format!("MR1 WL code {} reserved (Table 12)", f(0, 5)));
            }
        }
        2 => {
            if !(4..=90).contains(&f(0, 8)) {
                p.push(format!("MR2 RL code {} reserved (Table 13)", f(0, 8)));
            }
        }
        3 | 4 => {
            if !(4..=63).contains(&f(0, 8)) {
                p.push(format!("MR{ma} code {} reserved (Tables 14/15)", f(0, 8)));
            }
        }
        5 => {
            if f(4, 4) != 0 {
                p.push("MR5 OP[7:4] RFU (Table 16)".into());
            }
            if f(0, 4) < 2 {
                p.push(format!("MR5 RTP code {} reserved (Table 16)", f(0, 4)));
            }
        }
        6 => {
            if f(6, 2) != 0 {
                p.push("MR6 OP[7:6] RFU (Table 17)".into());
            }
            if f(3, 3) > 3 || f(0, 3) > 3 {
                p.push("MR6 driver strength code reserved (Table 17)".into());
            }
        }
        7 => {
            if f(6, 1) == 1 || f(2, 1) == 1 {
                p.push("MR7 OP6/OP2 RFU (Table 18)".into());
            }
            if f(3, 3) > 4 {
                p.push("MR7 DWORD MISR control code reserved (Table 18)".into());
            }
        }
        8 => {
            if f(6, 2) != 0 {
                p.push("MR8 OP[7:6] RFU (Table 20)".into());
            }
            if f(0, 1) == 1 && channel != 0 && channel != 4 {
                p.push("MR8 OP0 DA lockout exists on channels a and e only (Table 20 note 3)".into());
            }
        }
        11 => {
            if f(0, 4) == 8 || f(4, 4) == 8 {
                p.push("MR11 DCA code 1000 reserved (Table 23)".into());
            }
        }
        13 => {
            if op != 0 {
                p.push("MR13 is RFU (Table 25)".into());
            }
        }
        14 | 15
            if (f(7, 1) == 1 || f(0, 1) == 1) => {
                p.push(format!("MR{ma} OP7/OP0 RFU (Tables 26/27)"));
            }
        _ => {}
    }
    p
}
