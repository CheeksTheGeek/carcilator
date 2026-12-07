// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-die termination (JESD79-5 2020 Jul 5.1-5.3): the termination state of the DQ and DQS pins as a function of time.
//!
//! DDR5 has no ODT pin: the DRAM switches its termination from the WR / RD / MRR commands (target) and from the CS_n pulse in the second
//! cycle of such a command to the other rank (non-target, NT), with latencies counted in clocks from the command edge (Table 387):
//! * WR: RTT_WR from WL + ODTLon_WR_Offset to WL + BL/2 + ODTLoff_WR_Offset (MR37);
//! * NT WR: RTT_NOM_WR from WL + ODTLon_WR_NT_Offset to WL + BL/2 + ODTLoff_WR_NT_Offset (MR38);
//! * RD / MRR: data termination disabled (the DRAM drives) from RL - 1 to RL + BL/2; strobe termination disabled from RL - 1 - tRPRE
//!   to RL + BL/2 + tRPST - 0.5 (Read DQS offset MR40 = 0);
//! * NT RD: RTT_NOM_RD from RL + ODTLon_RD_NT_Offset to RL + BL/2 + ODTLoff_RD_NT_Offset (MR39).
//!
//! Otherwise RTT_PARK (DQ, MR34) / DQS_RTT_PARK (DQS, MR33), or off. The priority of overlapping windows is Table 384's: drive, RTT_WR,
//! RTT_NOM_RD, RTT_NOM_WR, RTT_PARK. The model changes the reported state exactly at the latency edge; the settling of the resistance
//! (tADC, 0.2-0.8 tCK, Table 387 note 3) is analog and not modelled.

/// Termination state of a DQ / DQS pin group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Odt {
    /// Termination off (Hi-Z), also the state in self refresh.
    #[default]
    Off = 0,
    Park = 1,
    Wr = 2,
    NomWr = 3,
    NomRd = 4,
    /// The DRAM drives the pins (data / strobe termination disabled during a read burst).
    Drive = 5,
    /// A non-target ODT command whose RTT_NOM is disabled: Hi-Z for the window, independent of RTT_PARK (Table 384 note 5). Reported as Off.
    HiZ = 6,
}

impl Odt {
    pub fn code(self) -> u8 {
        self as u8
    }

    /// The code the model reports on `PinsOut::odt_dq` / `odt_dqs` (Hi-Z is "termination off").
    pub fn out_code(self) -> u8 {
        if self == Odt::HiZ { 0 } else { self as u8 }
    }

    pub fn from_code(c: u8) -> Odt {
        match c {
            1 => Odt::Park,
            2 => Odt::Wr,
            3 => Odt::NomWr,
            4 => Odt::NomRd,
            5 => Odt::Drive,
            6 => Odt::HiZ,
            _ => Odt::Off,
        }
    }

    /// Table 384 priority (higher wins).
    fn prio(self) -> u8 {
        match self {
            Odt::Drive => 5,
            Odt::Wr => 4,
            Odt::NomRd => 3,
            Odt::NomWr | Odt::HiZ => 2,
            Odt::Park => 1,
            Odt::Off => 0,
        }
    }
}

/// A termination window: `state` applies from `t0` (inclusive) to `t1` (exclusive), in ps.
#[derive(Clone, Copy, Debug)]
pub struct Win {
    pub t0: i64,
    pub t1: i64,
    pub state: Odt,
}

/// The state at `t` given the base state and the windows: the highest-priority window that is active, else the base.
pub fn state_at(base: Odt, wins: &[Win], t: i64) -> Odt {
    let mut best: Option<Odt> = None;
    for w in wins {
        if w.t0 <= t && t < w.t1 && best.is_none_or(|b| w.state.prio() > b.prio()) {
            best = Some(w.state);
        }
    }
    best.unwrap_or(base)
}

/// RTT resistance in ohms of a 3-bit RTT code (MR33 OP[5:3], MR34, MR35; 0 = off): RZQ = 240 ohm divided by 1, 2, 3, 4, 5, 6, 7 (Table 385).
pub fn rtt_ohms(code: u8) -> u32 {
    match code & 7 {
        0 => 0,
        c => 240 / c as u32,
    }
}

/// ODTLon_WR_Offset / ODTLon_WR_NT_Offset (MR37 / MR38 OP[2:0], Tables 97 / 99): -4..+2 clocks, code 000 RFU.
pub fn wr_on_offset(code: u8) -> Option<i64> {
    match code & 7 {
        0 => None,
        c => Some(c as i64 - 5),
    }
}

/// ODTLoff_WR_Offset / ODTLoff_WR_NT_Offset (MR37 / MR38 OP[5:3]): +4..-2 clocks, code 000 RFU.
pub fn wr_off_offset(code: u8) -> Option<i64> {
    match code & 7 {
        0 => None,
        c => Some(5 - c as i64),
    }
}

/// ODTLon_RD_NT_Offset (MR39 OP[2:0], Table 101): -3..+1 clocks (codes 010..110), others RFU.
pub fn rd_nt_on_offset(code: u8) -> Option<i64> {
    match code & 7 {
        c @ 2..=6 => Some(c as i64 - 5),
        _ => None,
    }
}

/// ODTLoff_RD_NT_Offset (MR39 OP[5:3]): +3..-1 clocks (codes 010..110), others RFU.
pub fn rd_nt_off_offset(code: u8) -> Option<i64> {
    match code & 7 {
        c @ 2..=6 => Some(5 - c as i64),
        _ => None,
    }
}

/// Table 386: an offset pair is valid when ODTLoff - ODTLon >= BL/2 holds for every burst length, i.e. off_offset >= on_offset.
pub fn offsets_valid(on: i64, off: i64) -> bool {
    off >= on
}
