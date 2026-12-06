// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Which FRL rules may not be part of a compliance claim: those whose verdict depends on a table of the HDMI 2.1 specification that is in a companion spreadsheet (Table 4-1
//! of the specification), not in the specification text, and was not available. The model's version of such a table is a documented construction
//! (`docs/ref/hdmi/README-frl.md` section 3), so nothing is claimed about a real device for these rules; they are tested against the construction only.
//! `docs/ref/hdmi/rules2.md` lists them in its last section (generated from here).

use super::rules::Rule;

impl Rule {
    /// The missing table the rule depends on, or `None` when it uses only values printed in the specification text.
    pub fn unverified_input(&self) -> Option<&'static str> {
        use Rule::*;
        match self {
            // everything judged on decoded data characters needs the real 9b10b / 7b8b data code map
            MapType | GapLength | PacketLength | SuperBlockSum | GuardBand | BlankingEarly | ZeroPadding | BlankingChar | RepeatCount | LtpContent => {
                Some("16b18b data code map: sheets 9b10b and 7b8b of HDMI_16b18b_Coding_v1.xlsx (6.5.8, Table 4-1)")
            }
            // the Reed-Solomon verdicts need the symbol feed order and the parity order of the encoder
            RsUncorrectable | RsccCount => Some("RS symbol feed order and parity order: the vectors of HDMI_ReedSolomon_TestVectors_v1.xlsx (6.5.4.4, Table 4-1)"),
            _ => None,
        }
    }
}
