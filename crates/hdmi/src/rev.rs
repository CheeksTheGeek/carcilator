// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Specification revisions of the HDMI rule set: 1.4 (the base, `docs/ref/hdmi/rules.md`), 2.0 and 2.1. Every rule has a revision it first
//! appears in ([`since`]) and the rules whose text or limit differs between revisions are listed in [`HISTORY`] (the shape of `usb::rev`).
//!
//! Defaults: [`Rev::default`] is [`Rev::V14`] so that every existing 1.4 checker, test and run keeps its expectation unchanged (the add-only
//! requirement); the 2.0 / 2.1 checkers take the revision as a parameter and report only the rules of that revision and older ones. Rule IDs
//! of the 1.4 catalogue (`HDMI-*`, `CEC-*`, `I2C-*`) are 1.4; `HDMI2-*` rules are 2.0; `HDMI21-*` rules are 2.1.

/// An HDMI specification revision, ordered by age.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rev {
    #[default]
    V14,
    V20,
    V21,
}

impl Rev {
    pub const ALL: [Rev; 3] = [Rev::V14, Rev::V20, Rev::V21];
    pub const LATEST: Rev = Rev::V21;
    pub fn name(self) -> &'static str {
        match self {
            Rev::V14 => "1.4",
            Rev::V20 => "2.0",
            Rev::V21 => "2.1",
        }
    }
    /// Does a checker held to `self` apply a rule that first appeared in `since`?
    pub fn applies(self, since: Rev) -> bool {
        self >= since
    }
}

/// The revision a rule ID first appears in.
pub fn since(id: &str) -> Rev {
    if id.starts_with("HDMI21-") {
        Rev::V21
    } else if id.starts_with("HDMI2-") {
        Rev::V20
    } else {
        Rev::V14
    }
}

/// How a rule's text or limit differs between revisions (rules not listed are identical in every revision).
pub struct History {
    pub id: &'static str,
    /// The 1.4 text.
    pub base: &'static str,
    /// (revision, what it changed), oldest first.
    pub changes: &'static [(Rev, &'static str)],
}

pub const HISTORY: &[History] = &[
    History {
        id: "HDMI2-L2",
        base: "(1.4 has no HF-VSIF; the H14b-VSIF is HDMI-K7)",
        changes: &[
            (Rev::V20, "HF-VSIF PB5 = Rsvd(0) in bits 7:1 and 3D_Valid in bit 0 (H20 10.2 Table 10-4)"),
            (Rev::V21, "PB5 = CCBPC (7:4), Rsvd (3:2), ALLM_Mode (1), 3D_Valid (0): only bits 3:2 stay reserved (10.2 Table 10-4)"),
        ],
    },
    History {
        id: "HDMI-K5",
        base: "AVI InfoFrame version 2, length 13, Y1 Y0 = RGB / 4:2:2 / 4:4:4 (8.2.1)",
        changes: &[(Rev::V20, "Y2 Y1 Y0 = 0 1 1 is YCbCr 4:2:0 with pixel repetition 0 and the VIC field is 8 bits (H20 7.1.2, 10.1); a version 3 AVI InfoFrame is never sent")],
    },
    History {
        id: "HDMI-E7",
        base: "Max_TMDS_Clock of the HDMI VSDB (5 MHz units) is non-zero when Deep Color or DVI_Dual is set (8.3.2)",
        changes: &[(Rev::V20, "an HF-VSDB Max_TMDS_Character_Rate (5 MHz units) above 340 MHz needs SCDC_Present and, above 340 Mcsc, LTE_340Mcsc_Scramble (H20 10.3.2)")],
    },
    History {
        id: "HDMI-P4",
        base: "an extended control period of at least 32 characters at least every 50 ms (5.2.1.2, Table 5-4)",
        changes: &[(Rev::V20, "unchanged for the unscrambled path; with scrambling the 8-character SSCP of every field replaces the character synchronisation role (H20 6.1.2.4)")],
    },
    History {
        id: "HDMI-C3",
        base: "the video encoder disparity count Cnt starts at zero at each video data period (5.4.4.1)",
        changes: &[(Rev::V20, "with scrambling the guard bands go through the encoder too: Cnt is zero during control periods and starts at the leading guard band (H20 6.1.2.3; the TERC4 characters between leave it unchanged: defined here)")],
    },
    History {
        id: "HDMI-S1",
        base: "an E-DDC segment pointer write is followed by a repeated START to 0xA0 (8.4.2)",
        changes: &[(Rev::V20, "the DDC bus also carries SCDC at 0xA8 / 0xA9; a Read Request START by the sink may precede any transaction (H20 10.4.4)")],
    },
    History {
        id: "HDMI2-S6",
        base: "the Update Flags are Status_Update, CED_Update and RR_Test (offset 0x10); a 1 written to a flag clears it (H20 10.4.1.3)",
        changes: &[(Rev::V21, "adds Source_Test_Update, FRL_start, FLT_update and RSED_Update; all flags clear on a written 1 (10.4.1.3)")],
    },
    History {
        id: "HDMI2-S4",
        base: "offsets 0x01, 0x02, 0x10, 0x20, 0x21, 0x30, 0x40, 0x50 .. 0x56, 0xC0, 0xD0 .. 0xFF are defined; every other offset reads 0 (H20 Table 10-15)",
        changes: &[(Rev::V21, "also defined: 0x11, 0x31, 0x35, 0x41, 0x42 and 0x57 .. 0x5A (Table 10-15)")],
    },
    History {
        id: "HDMI2-S7",
        base: "polling: at least once per 250 ms when video is active (H20 10.4.1.3.1)",
        changes: &[(Rev::V21, "or when the Source intends to start FRL")],
    },
    History {
        id: "HDMI2-S11",
        base: "the one-byte sum of the 7 CED registers 0x50..0x56 is zero (H20 10.4.1.8)",
        changes: &[(Rev::V21, "in 4-lane FRL mode the sum of the 9 registers 0x50..0x58 is zero (the Reed-Solomon counter registers follow)")],
    },
    History {
        id: "HDMI2-S13",
        base: "CED_Update is set when any channel error counter increments by more than 4 in one second or reaches its maximum (H20 10.4.1.8)",
        changes: &[(Rev::V21, "lanes (FRL) as well as channels; the Reed-Solomon corrections counter raises RSED_Update on the same rule")],
    },
    History {
        id: "HDMI2-E4",
        base: "a non-zero Max_TMDS_Character_Rate needs SCDC_Present (H20 10.3.2)",
        changes: &[(Rev::V21, "Max_FRL_Rate 1 needs Max_TMDS_Character_Rate >= 60, 2 or more needs 120 (10.3.2)")],
    },
];

/// The `vers` text of a rule: `all` when no revision changed it.
pub fn vers(id: &str) -> String {
    match HISTORY.iter().find(|h| h.id == id) {
        None => "all".to_string(),
        Some(h) => {
            let mut s = format!("{}: {}", since(h.id).name(), h.base);
            for (r, c) in h.changes {
                s.push_str(&format!("; {}: {c}", r.name()));
            }
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_base_revision_so_no_existing_run_changes() {
        assert_eq!(Rev::default(), Rev::V14);
        assert!(Rev::V20.applies(Rev::V14) && !Rev::V14.applies(Rev::V20) && Rev::V21.applies(Rev::V20));
    }

    #[test]
    fn since_follows_the_id_prefix() {
        assert_eq!(since("HDMI-C1"), Rev::V14);
        assert_eq!(since("CEC-T1"), Rev::V14);
        assert_eq!(since("HDMI2-S1"), Rev::V20);
        assert_eq!(since("HDMI21-F1"), Rev::V21);
    }

    #[test]
    fn history_rows_name_distinct_ids_in_order() {
        for h in HISTORY {
            assert!(!h.changes.is_empty());
            let mut prev = Rev::V14;
            for (r, _) in h.changes {
                assert!(*r > prev || prev == Rev::V14 && *r > Rev::V14, "{}: revisions out of order", h.id);
                prev = *r;
            }
            assert!(vers(h.id).starts_with(&format!("{}: ", since(h.id).name())));
        }
        assert_eq!(vers("HDMI-C1"), "all");
    }
}
