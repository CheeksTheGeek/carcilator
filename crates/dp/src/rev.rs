// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The revision history of the DisplayPort rules: for every rule the DisplayPort revision whose specification text first contains its feature, and the clause of every revision's text
//! that mentions it first. The feature of a rule is fixed here (an exhaustive `match`: a rule without a feature does not compile); which revisions contain a feature and where is
//! generated from the specification texts by `tools/dp/gen_versions.py` into `docs/ref/dp/versions-data.tsv` (embedded below) and rendered into `docs/ref/dp/versions.md`, which
//! `tests/versions.rs` gates.
//!
//! Revisions in hand: DP 1.0, 1.1, 1.1a, 1.2, 1.4 and 2.0 (DP 1.3 is not: what 1.3 introduced is first seen in 1.4; DP 2.0 folds in 1.4a). The clause column is the nearest numbered
//! heading or table caption above the first occurrence of a phrase of the feature in the normative part of that text: a locator, not a quotation, and for DPCD features usually the DPCD
//! table that defines the register.
//!
//! `spec_rev` (`Checker::spec_rev`, default [`Rev::V20`], which leaves every trace as it was): a rule of a feature that its revision does not have is not applied, a feature used
//! that the revision does not have is reported as `DP-Y1`, and the rules whose limits or applicability differ between revisions (`differences`) follow the selected revision.

use crate::rules::Rule;
use std::sync::OnceLock;

/// A DisplayPort revision, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rev {
    V10,
    V11,
    V11a,
    V12,
    V14,
    V20,
}

impl Rev {
    pub const ALL: [Rev; 6] = [Rev::V10, Rev::V11, Rev::V11a, Rev::V12, Rev::V14, Rev::V20];

    pub fn name(self) -> &'static str {
        match self {
            Rev::V10 => "1.0",
            Rev::V11 => "1.1",
            Rev::V11a => "1.1a",
            Rev::V12 => "1.2",
            Rev::V14 => "1.4",
            Rev::V20 => "2.0",
        }
    }

    pub fn parse(s: &str) -> Option<Rev> {
        Rev::ALL.iter().copied().find(|r| r.name() == s)
    }
}

/// One row of the generated table: a feature, a revision whose text has it, the locator of its first occurrence.
#[derive(Clone, Debug)]
pub struct Row {
    pub feature: String,
    pub rev: Rev,
    pub clause: String,
    pub heading: String,
}

pub fn rows() -> &'static Vec<Row> {
    static R: OnceLock<Vec<Row>> = OnceLock::new();
    R.get_or_init(|| {
        include_str!("../../../docs/ref/dp/versions-data.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                Some(Row { feature: f.first()?.to_string(), rev: Rev::parse(f.get(1)?)?, clause: f.get(2)?.to_string(), heading: f.get(3)?.to_string() })
            })
            .collect()
    })
}

/// The first revision whose text has the feature `key`.
pub fn feature_since(key: &str) -> Option<Rev> {
    rows().iter().filter(|r| r.feature == key).map(|r| r.rev).min()
}

/// The feature (a key of the generated table) a rule belongs to.
pub fn feature(r: Rule) -> &'static str {
    use Rule::*;
    match r {
        UiBounds | PreSync | SyncEnd | StopPattern | ByteAligned | BusPark | RequestCommand | RequestLength | AddressOnly | RequestBody | ReplyCommand | ReplyKind | ReadReplyLength | UnsupportedAccess | I2cReply | StatusUpdate | MalformedRequest => "aux_manchester",
        ReplyLatency | RequestSpacing => "aux_reply_400us",
        DeferLimit => "aux_defer",
        ReadOnlyWrite | ReservedBits | CapabilityValues | LinkConfigValues | StatusConsistency | AdjustRequestLimits => "dpcd_caps",
        EnhancedFraming => "enhanced_framing",
        LaneSetWithPattern | ConfigBeforeTraining | StartLevel | CrWait | HonourAdjust | DriveCombination | CrLoopLimit | EqLoopLimit | FallbackOrder | ScramblingBit | EndOfTraining | MainLinkPattern | SinkCrDone => "lt_cr",
        EqWait => "lt_aux_rd_interval",
        PatternSelect => "lt_tps3",
        LaneSkew | LaneAlign => "lane_skew",
        HpdPulse | IrqSpacing | CapsAfterPlug | StatusAfterIrq => "hpd_irq",
        StatusReadTime | LinkMaintenance => "link_status_update",
        SymbolSet | BsSequence | LineFraming | LineLength | TuStuffing | DummyData => "tu_stuffing",
        VbidTriplet | VbidBits | IdlePattern => "vbid",
        ScramblerReset => "sr_512",
        MsaPacket => "msa",
        SdpFraming | EccHeader | EccPayload => "sdp_ecc",
        InterlaceFlag | FieldId | FieldLines | InterlaceMsa => "interlace",
        SyncSymbol | SyncInterval | LtScramblerReset | CdiField | ControlSymbolFormat | SymbolTypeVector | LtDataZero | CodingSelect | NoSkew128 | Tps1Pattern | LinkCycleTypes128 | RsParity128 | RsBlockLayout | LinkFrame128 | UnallocatedZero128 | PixelPacking128 | VbidMapping128 | SdpMapping128 | FreqAccuracy128 | AllocTable128 | ActLlcp128 | VcpfFill128 | PbnSlots128 => "g128",
        FecParity | FecPm | FecCdAdj | FecEnableSeq | FecDisableSeq | FecEnableGuard | FecReady | FecDuringTraining | FecRunning | FecCapability | FecCountRead | FecBandwidth => "fec",
        LttprRecognition | LttprMode | LttprTransparent | LttprHopOrder | LttprDprxWait | LttprPatterns | LttprCapsFirst | LttprRdInterval | LttprCapValues | LttprAck | LttprHpdDelay => "lttpr",
        PowerStateValue | LinkAfterWake => "power_state",
        WakeRetry | WakeLatency | WakeGrant | LttprWakeRequest => "ext_wake",
        SdpHeader | AudioTimestampRatio | SdpSchedule => "sdp_audio_ts",
        DscEnable | DscCaps => "dsc",
        AudioSubframe | AudioPreamble | AudioParity => "sdp_audio_stream",
        InfoFrameBody | InfoFrameReserved | AudioInfoRef => "sdp_infoframe",
        PrVscPayload | PrConfig | PrEntry | PrVscTiming | PrFullFrame | PrSuTiming | PrCrc | PrSinkRegs => "panel_replay",
        SbRequestFormat | SbReserved | SbParameters | SbReplyFormat | SbPairing | SbNakReason | SbAckContent | SbRouting | SbOutstanding | SbBufferStart | SbReadyClear => "mst_sideband",
        SbVersion => "mst_version_msg",
        MtpStructure | SrInterval | PayloadCompact | UnallocatedFill | PbnSlots | MstVideo => "mst",
        ActSequence | ActKeepout | ActAfterUpdate => "mst_act",
        SidebandCrc4 | SidebandCrc8 | SidebandFraming | BranchPayload | BranchRad => "mst_sideband",
        EcfFraming => "mst_ecf",
        FeatureNotInRevision => "aux_manchester",
    }
}

/// The revision a rule's feature first appears in (DP 1.0 for the rules of the AUX_CH, the link layer and the link training; later for the features added since).
pub fn since(r: Rule) -> Rev {
    if r == Rule::FeatureNotInRevision {
        return Rev::V10;
    }
    feature_since(feature(r)).unwrap_or(Rev::V10)
}

/// The locator of the feature of `r` in every revision whose text has it.
pub fn clauses(r: Rule) -> Vec<(Rev, String)> {
    let f = feature(r);
    let mut v: Vec<(Rev, String)> = rows().iter().filter(|x| x.feature == f).map(|x| (x.rev, format!("{} {}", x.clause, x.heading.chars().take(48).collect::<String>().trim_end()))).collect();
    v.sort_by_key(|x| x.0);
    v
}

/// How the checker's behaviour differs between revisions (rules whose limit, applicability or values follow `spec_rev`): the rule and what changes. Every row has a negative test per
/// side of the change (`tests/revs.rs`).
pub fn differences() -> Vec<(Rule, &'static str)> {
    vec![
        (Rule::EnhancedFraming, "Enhanced Framing Mode is mandatory for a DPRX of DPCD r1.2 or higher (DP 1.2 2.2.1.1: \"must enable\"); in DP 1.0 .. 1.1a it is optional (mandatory only for a DPTX with HDCP)"),
        (Rule::EqWait, "TRAINING_AUX_RD_INTERVAL (DPCD 0000Eh) exists from DP 1.2; before, the equalization status wait is not specified, so the rule does not apply"),
        (Rule::RequestSpacing, "the AUX reply timeout is 400 us; 3.2 ms after a hot plug, a wake or with LT-tunable PHY repeaters in the link from DP 1.4 (LTTPRs are first in DP 1.4)"),
        (Rule::ReplyLatency, "the 350 us an LTTPR adds to the reply latency exists from DP 1.4"),
        (Rule::CapabilityValues, "the maximum link rate of the receiver capability field: 06h, 0Ah (DP 1.0 .. 1.1a), 14h from DP 1.2, 1Eh from DP 1.4"),
        (Rule::LinkConfigValues, "LINK_BW_SET: 06h, 0Ah (DP 1.0 .. 1.1a), 14h from DP 1.2, 1Eh from DP 1.4"),
        (Rule::SbVersion, "the Message_Transaction_Version_Number is 01h for DP v1.2a and 02h from DP v1.3 (Table 2-203): a DP v1.2 device may answer 01h"),
        (Rule::PatternSelect, "equalization uses TPS2; TPS3 from DP 1.2 (HBR2); TPS4 from DP 1.4"),
    ]
}

/// Render `docs/ref/dp/versions.md`.
pub fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# DisplayPort rules by revision\n\nGenerated by `crates/dp/tests/versions.rs` (`DP_WRITE_VERSIONS=1`) from `crates/dp/src/rev.rs` and `versions-data.tsv`; the test fails if this file and its sources disagree.\n\
`Since` is the first revision whose specification text contains the feature of the rule (DP 1.3 is not in hand: its additions are first seen in 1.4). Each revision column is the clause locator of the first mention of the feature in that revision's text (nearest numbered heading or table caption), `-` where the text does not have it.\n\
\n## Revision-dependent behaviour (`spec_rev`)\n\n| Rule | What changes between revisions |\n|------|--------------------------------|\n",
    );
    for (r, t) in differences() {
        s.push_str(&format!("| {} {:?} | {} |\n", r.id(), r, t));
    }
    s.push_str("\n## Every rule\n\n| ID | Feature | Since |");
    for r in Rev::ALL {
        s.push_str(&format!(" {} |", r.name()));
    }
    s.push_str("\n|----|---------|-------|");
    for _ in Rev::ALL {
        s.push_str("------|");
    }
    s.push('\n');
    for r in Rule::ALL {
        let c = clauses(*r);
        s.push_str(&format!("| {} | {} | {} |", r.id(), feature(*r), since(*r).name()));
        for rev in Rev::ALL {
            let cell = c.iter().find(|x| x.0 == rev).map_or("-".to_string(), |x| x.1.clone());
            s.push_str(&format!(" {cell} |"));
        }
        s.push('\n');
    }
    s
}
