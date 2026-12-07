// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 2.1 Fixed Rate Link (FRL), written from the HDMI Specification Version 2.1, sections 6.4.2 (link training), 6.5 (link layer), 6.6 (character error
//! detection) and 10.4.1 (SCDC). Every anchor, every "defined here" choice and every UNVERIFIED item is in `docs/ref/hdmi/README-frl.md`; the rules are
//! `docs/ref/hdmi/rules2.md` (`HDMI21-F*` framing / coding, `HDMI21-T*` training, `HDMI21-R*` Reed-Solomon, `HDMI21-L*` lane lock / CED).
//!
//! * [`scr`]: the FRL scrambler (LFSR of Equation 6-3, 16 states per character, Table 6-59 / 6-60).
//! * [`c16b18b`]: 16b18b coding (Table 6-61 / 6-62). **UNVERIFIED**: the 9b10b / 7b8b lookup tables are in a companion spreadsheet that is not in the
//!   specification text, so the data code map is a documented construction (defined here); the special characters and every property the text states are exact.
//! * [`rs`]: RS(255,251) over GF(256) (6.5.4), encoder, corrector (t = 2) and the corrections counter.
//! * [`superblock`], [`lanes`]: character blocks, the Super Block, the mapping onto 3 / 4 lanes (Figures 6-42 .. 6-51), the SSB / SR schedule, lane lock (6.5.9).
//! * [`ced`]: FRL character error detection (6.6) and the SCDC 0x50 .. 0x5A register layout.
//! * [`packet`]: FRL packets (map characters, gap, active video, video blanking with repeat count coding), zero padding cases 1 .. 6.
//! * [`stream`]: `FrlSource` / `FrlSink`, a frame-level transmitter and receiver that round-trip a raster bit-exactly.
//! * [`train`]: the link training state machines (Figure 6-15, Table 6-34), the link training patterns (Table 6-32).
//! * [`rules`], [`check`]: the cited rules and the checker.

pub mod c16b18b;
pub mod ced;
pub mod check;
pub mod lanes;
pub mod packet;
pub mod rs;
pub mod rules;
pub mod scr;
pub mod stream;
pub mod superblock;
pub mod train;
pub mod unverified;

use crate::Ps;

/// FRL_Rate (SCDC 0x31 bits 3:0, 10.4.1.6) -> (lanes, Gbit/s per lane); `None` for 0 (FRL disabled) and the reserved values.
pub fn rate_info(frl_rate: u8) -> Option<(usize, u64)> {
    match frl_rate {
        1 => Some((3, 3)),
        2 => Some((3, 6)),
        3 => Some((4, 6)),
        4 => Some((4, 8)),
        5 => Some((4, 10)),
        6 => Some((4, 12)),
        _ => None,
    }
}

/// The duration of one FRL character period (18 bit times) in ps at `frl_rate` (nominal rate).
pub fn char_period_ps(frl_rate: u8) -> Option<Ps> {
    rate_info(frl_rate).map(|(_, g)| 18_000 / g)
}
