// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0-MR3 (JESD79-3F §3.4 Figures 9-12 pp.24-32). `op[n]` bit k = address bit Ak of the last MRS to MRn.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstMode {
    /// MR0 A1:A0 = 00.
    Fixed8,
    /// 01: BC4 or BL8 on the fly (A12 of each RD/WR).
    Otf,
    /// 10.
    Fixed4,
    /// 11.
    Reserved,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeRegisters {
    pub op: [u32; 4],
    /// Each register has been written since reset (§3.4.1: no defined power-up value).
    pub written: [bool; 4],
}

fn bits(op: u32, list: &[u32]) -> u32 {
    list.iter().fold(0, |a, &b| (a << 1) | ((op >> b) & 1))
}

impl ModeRegisters {
    fn bit(&self, mr: usize, b: u32) -> bool {
        (self.op[mr] >> b) & 1 == 1
    }
    pub fn set(&mut self, mr: usize, op: u32) {
        self.op[mr] = op & 0xffff;
        self.written[mr] = true;
    }
    pub fn all_written(&self) -> bool {
        self.written.iter().all(|&w| w)
    }
    // ---- MR0
    pub fn burst_mode(&self) -> BurstMode {
        match self.op[0] & 3 {
            0 => BurstMode::Fixed8,
            1 => BurstMode::Otf,
            2 => BurstMode::Fixed4,
            _ => BurstMode::Reserved,
        }
    }
    pub fn interleave(&self) -> bool {
        self.bit(0, 3)
    }
    /// CL code A6 A5 A4 A2 (Figure 9). None = reserved code.
    pub fn cl(&self) -> Option<u32> {
        cl_decode(bits(self.op[0], &[6, 5, 4, 2]))
    }
    pub fn test_mode(&self) -> bool {
        self.bit(0, 7)
    }
    pub fn dll_reset(&self) -> bool {
        self.bit(0, 8)
    }
    /// WR in cycles from A11 A10 A9; always defined.
    pub fn wr(&self) -> u32 {
        [16, 5, 6, 7, 8, 10, 12, 14][bits(self.op[0], &[11, 10, 9]) as usize]
    }
    /// A12: 1 = fast exit (DLL on during precharge power-down), 0 = slow exit.
    pub fn ppd_fast(&self) -> bool {
        self.bit(0, 12)
    }
    // ---- MR1
    pub fn dll_enable(&self) -> bool {
        !self.bit(1, 0)
    }
    pub fn dic(&self) -> u32 {
        bits(self.op[1], &[5, 1])
    }
    /// Rtt_Nom code A9 A6 A2.
    pub fn rtt_nom_code(&self) -> u32 {
        bits(self.op[1], &[9, 6, 2])
    }
    /// RTT_Nom in ohms (RZQ = 240); 0 = disabled; None = reserved code.
    pub fn rtt_nom(&self) -> Option<u32> {
        match self.rtt_nom_code() {
            0 => Some(0),
            1 => Some(60),
            2 => Some(120),
            3 => Some(40),
            4 => Some(20),
            5 => Some(30),
            _ => None,
        }
    }
    /// AL code A4 A3; None = reserved.
    pub fn al_code(&self) -> u32 {
        bits(self.op[1], &[4, 3])
    }
    pub fn al(&self) -> Option<i64> {
        let cl = self.cl()? as i64;
        match self.al_code() {
            0 => Some(0),
            1 => Some(cl - 1),
            2 => Some(cl - 2),
            _ => None,
        }
    }
    pub fn write_leveling(&self) -> bool {
        self.bit(1, 7)
    }
    pub fn tdqs(&self) -> bool {
        self.bit(1, 11)
    }
    pub fn qoff(&self) -> bool {
        self.bit(1, 12)
    }
    // ---- MR2
    pub fn pasr(&self) -> u32 {
        bits(self.op[2], &[2, 1, 0])
    }
    /// CWL = 5 + A5:A3.
    pub fn cwl(&self) -> u32 {
        5 + bits(self.op[2], &[5, 4, 3])
    }
    pub fn asr(&self) -> bool {
        self.bit(2, 6)
    }
    pub fn srt(&self) -> bool {
        self.bit(2, 7)
    }
    /// Rtt_WR code A10 A9.
    pub fn rtt_wr_code(&self) -> u32 {
        bits(self.op[2], &[10, 9])
    }
    /// RTT_WR in ohms; 0 = dynamic ODT off; None = reserved.
    pub fn rtt_wr(&self) -> Option<u32> {
        match self.rtt_wr_code() {
            0 => Some(0),
            1 => Some(60),
            2 => Some(120),
            _ => None,
        }
    }
    // ---- MR3
    pub fn mpr(&self) -> bool {
        self.bit(3, 2)
    }
    pub fn mpr_loc(&self) -> u32 {
        self.op[3] & 3
    }
}

/// MR0 CL code (A6 A5 A4 A2) -> CL.
pub fn cl_decode(code: u32) -> Option<u32> {
    Some(match code {
        0b0010 => 5,
        0b0100 => 6,
        0b0110 => 7,
        0b1000 => 8,
        0b1010 => 9,
        0b1100 => 10,
        0b1110 => 11,
        0b0001 => 12,
        0b0011 => 13,
        0b0101 => 14,
        _ => return None,
    })
}

/// CL -> MR0 address bits (A6 A5 A4 A2 placed at their positions).
pub fn cl_encode(cl: u32) -> u32 {
    let code = match cl {
        5 => 0b0010,
        6 => 0b0100,
        7 => 0b0110,
        8 => 0b1000,
        9 => 0b1010,
        10 => 0b1100,
        11 => 0b1110,
        12 => 0b0001,
        13 => 0b0011,
        14 => 0b0101,
        _ => panic!("no MR0 code for CL {cl}"),
    };
    ((code >> 3) & 1) << 6 | ((code >> 2) & 1) << 5 | ((code >> 1) & 1) << 4 | (code & 1) << 2
}

/// WR (cycles) -> MR0 A11 A10 A9.
pub fn wr_encode(wr: u32) -> u32 {
    let code = match wr {
        16 => 0,
        5 => 1,
        6 => 2,
        7 => 3,
        8 => 4,
        10 => 5,
        12 => 6,
        14 => 7,
        _ => panic!("no MR0 code for WR {wr}"),
    };
    code << 9
}

/// Compose an MR0 op code. `bl`: 0 BL8, 1 OTF, 2 BC4.
pub fn mr0(bl: u32, interleave: bool, cl: u32, wr: u32, dll_reset: bool, ppd_fast: bool) -> u32 {
    bl | (interleave as u32) << 3
        | cl_encode(cl)
        | wr_encode(wr)
        | (dll_reset as u32) << 8
        | (ppd_fast as u32) << 12
}

/// MR1: DLL enable, output driver code, Rtt_Nom code, AL code, write leveling, TDQS, Qoff.
pub fn mr1(
    dll_enable: bool,
    dic: u32,
    rtt_nom_code: u32,
    al_code: u32,
    wl: bool,
    tdqs: bool,
    qoff: bool,
) -> u32 {
    (!dll_enable) as u32
        | ((dic >> 1) & 1) << 5
        | (dic & 1) << 1
        | ((rtt_nom_code >> 2) & 1) << 9
        | ((rtt_nom_code >> 1) & 1) << 6
        | (rtt_nom_code & 1) << 2
        | al_code << 3
        | (wl as u32) << 7
        | (tdqs as u32) << 11
        | (qoff as u32) << 12
}

/// MR2: PASR, CWL, ASR, SRT, Rtt_WR code.
pub fn mr2(pasr: u32, cwl: u32, asr: bool, srt: bool, rtt_wr_code: u32) -> u32 {
    pasr | (cwl - 5) << 3 | (asr as u32) << 6 | (srt as u32) << 7 | rtt_wr_code << 9
}

/// MR3: MPR enable and location.
pub fn mr3(mpr: bool, loc: u32) -> u32 {
    (mpr as u32) << 2 | loc
}

/// Banks that keep their contents through self refresh for a PASR code (MR2 A2:A0, §3.4.4.1 Figure 11).
pub fn pasr_retained_banks(code: u32) -> Vec<u32> {
    match code & 7 {
        0 => (0..8).collect(),
        1 => (0..4).collect(),
        2 => (0..2).collect(),
        3 => vec![0],
        4 => (2..8).collect(),
        5 => (4..8).collect(),
        6 => (6..8).collect(),
        _ => vec![7],
    }
}
