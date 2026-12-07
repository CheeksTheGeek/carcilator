// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller-side fault knobs. A fault changes ONE scheduling limit of the controller; the device checker must then report exactly the rule
//! that limit enforces (`Lim::rule`) and no other.

/// One scheduling limit of the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lim {
    Trcd,
    Trp,
    Tras,
    TrrdS,
    TrrdL,
    Tfaw,
    TccdS,
    TccdL,
    TccdLWr,
    TwtrS,
    TwtrL,
    Trtw,
    Trtp,
    Twr,
    Tppd,
    Trfc,
    Trfcsb,
    Trefsbrd,
}

impl Lim {
    pub const ALL: [Lim; 18] = [
        Lim::Trcd,
        Lim::Trp,
        Lim::Tras,
        Lim::TrrdS,
        Lim::TrrdL,
        Lim::Tfaw,
        Lim::TccdS,
        Lim::TccdL,
        Lim::TccdLWr,
        Lim::TwtrS,
        Lim::TwtrL,
        Lim::Trtw,
        Lim::Trtp,
        Lim::Twr,
        Lim::Tppd,
        Lim::Trfc,
        Lim::Trfcsb,
        Lim::Trefsbrd,
    ];

    /// The device checker rule (`ddr5::Rule::name`) that enforces this limit. `TccdLWr` is `tCCD_L_WR2` on x8/x16 and `tCCD_L_WR` on x4;
    /// `Trfc` is `tRFC1` in normal refresh mode and `tRFC2` in fine granularity mode.
    pub fn rule(self, x4: bool, fgr: bool) -> &'static str {
        match self {
            Lim::Trcd => "tRCD",
            Lim::Trp => "tRP",
            Lim::Tras => "tRAS",
            Lim::TrrdS => "tRRD_S",
            Lim::TrrdL => "tRRD_L",
            Lim::Tfaw => "tFAW",
            Lim::TccdS => "tCCD_S",
            Lim::TccdL => "tCCD_L",
            Lim::TccdLWr => {
                if x4 {
                    "tCCD_L_WR"
                } else {
                    "tCCD_L_WR2"
                }
            }
            Lim::TwtrS => "tWTR_S",
            Lim::TwtrL => "tWTR_L",
            Lim::Trtw => "tRTW",
            Lim::Trtp => "tRTP",
            Lim::Twr => "tWR",
            Lim::Tppd => "tPPD",
            Lim::Trfc => {
                if fgr {
                    "tRFC2"
                } else {
                    "tRFC1"
                }
            }
            Lim::Trfcsb => "tRFCsb",
            Lim::Trefsbrd => "tREFSBRD",
        }
    }
}

/// A controller fault (at most one per run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// The limit is one nCK too short.
    Short(Lim),
    /// The same-bank-group limit is replaced by the different-bank-group one (`TccdL` -> tCCD_S, `TrrdL` -> tRRD_S, `TwtrL` -> tWTR_S,
    /// `TccdLWr` -> tCCD_S): the wrong bank group spacing.
    BgConfuse(Lim),
    /// No refresh is issued after the first `after` refresh commands (tREFI(postpone), JESD79-5 4.13).
    RefSkip { after: u32 },
    /// After the `at`-th refresh, `extra` more all-bank refreshes follow back to back (tREFI(burst): at most 5 REFab in one tREFI1).
    RefBurst { at: u32, extra: u32 },
}
