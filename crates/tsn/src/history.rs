// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Version history of every rule: which revision of the standards introduced or changed it. Every statement is taken from the text of the extracts in
//! `/mnt/ssd/carc-models-specs/ethernet` (the provenance table of IEEE Std 802.1Q-2022 that lists the amendment each clause came from, the "incorporates the text of the following
//! amendments" list, the history paragraph and the notes of IEEE Std 802.1AS-2025, the revision statements of the YANG modules of 802.1Qcw-2023 and 802.1Qdx-2024); where the
//! extract does not say, the entry says so. Earlier revisions of the standards are not part of the specification set.
//! `docs/ref/tsn/history.md` is generated from this table by `tests/catalogue.rs`.

use crate::rules::*;

pub type Entry = (&'static str, &'static str);

const Q2022: &str = "802.1Q-2022";
const QBV: Entry = ("802.1Qbv-2015", "Enhancements for scheduled traffic: 8.6.8.4, 8.6.9, 12.29 (MIB provenance table of 802.1Q-2022: IEEE8021-ST-MIB); incorporated by the 2018 revision into 802.1Q-2014 (front matter of 802.1Q-2022)");
const QBU: Entry = ("802.1Qbu-2016", "Frame preemption: 6.7.2, 8.6.8, 12.30 (IEEE8021-Preemption-MIB); the MAC part is 802.3br, Clause 99 of 802.3-2022; incorporated by the 2018 revision into 802.1Q-2014 (front matter of 802.1Q-2022)");
const QCI: Entry = ("802.1Qci-2017", "Per-Stream Filtering and Policing: 8.6.5.2 .. 8.6.5.5, 8.6.10, 12.31 (IEEE8021-PSFP-MIB); incorporated by the 2018 revision into 802.1Q-2014 (front matter of 802.1Q-2022)");
const QAV: Entry = ("802.1Qav-2009", "Forwarding and Queuing Enhancements for Time-Sensitive Streams: Clause 34 and the credit-based shaper 8.6.8.2 (IEEE8021-FQTSS-MIB); incorporated by the 2011 revision into 802.1Q-2005 (front matter of 802.1Q-2022)");
const QCW: Entry = ("802.1Qcw-2023", "YANG models for scheduled traffic, frame preemption and PSFP (sched, preemption and psfp modules, revisions 2018-03-07 .. 2023-10-22): a YANG data model (abstract of the amendment): configuration ranges and defaults; only the YANG text of the gate, preemption and psfp groupings was read, the editing instructions of the amendment were not reviewed for behavioural text");
const QDX: Entry = ("802.1Qdx-2024", "YANG model of the credit-based shaper (ieee802-dot1q-cbsa 2024-08-07): admin-idle-slope uint64 bits/second, oper-idle-slope read-only; the editing instructions (insert 48.2.13 .. 48.6.25, PICS rows A.5, A.47, A.55, B.5, B.21) contain no behavioural text");
const ASNONE: Entry = ("802.1AS-2020, 802.1AS-2011", "the extract of 802.1AS-2025 names the editions (2011 with Cor 1-2013 and Cor 2-2015, 2020 with Cor 1-2021, the 2025 roll-up of the 2020 edition with its corrigendum and the amendments 802.1ASdr-2024, 802.1ASdn-2024 and 802.1ASdm-2024) but does not give the clause-by-clause differences; backward compatibility with 2011 and 2020 is stated to be maintained");
const AS25: Entry = ("802.1AS-2025", "specified as in the text of the extract; the amendment 802.1ASed-2026 (fault-tolerant timing) is not modelled");

/// The history of rule `id` (never empty).
pub fn history(id: &str) -> Vec<Entry> {
    let q = (Q2022, "specified as in the text of the extract (the consolidated revision)");
    match id {
        i if GclRule::ALL.iter().any(|r| r.id() == i) => {
            let mut v = vec![QBV, q, QCW];
            if i == "TSN-G6" || i == "TSN-G7" || i == "TSN-G8" {
                v.push(("802.1Qcw-2023", "the YANG constraints admin-cycle-time denominator 1..4294967295, supported-list-max and time-interval-value <= supported-interval-max are stated here"));
            }
            v
        }
        i if SelRule::ALL.iter().any(|r| r.id() == i) => vec![q, ("earlier revisions", "not in the specification set")],
        i if CbsRule::ALL.iter().any(|r| r.id() == i) => {
            let mut v = vec![QAV, q];
            if i == "TSN-C6" {
                v.push(("802.1Qbv-2015", "the idleSlope of a queue with a gate control list is scaled by OperCycleTime / GateOpenTime (8.6.8.2 d): interaction with scheduled traffic"));
            }
            if i == "TSN-C2" || i == "TSN-C3" {
                v.push(QDX);
            }
            v
        }
        i if VlanRule::ALL.iter().any(|r| r.id() == i) => vec![q, ("802.1Qcw-2023", "dot1q-types pcp-selection-type 8P0D, 7P1D, 6P2D, 5P3D and the default priority maps of the YANG model; no change of the tables"), ("earlier revisions", "not in the specification set")],
        i if PreRule::ALL.iter().any(|r| r.id() == i) => vec![QBU, QBV, q, QCW],
        i if PsfpRule::ALL.iter().any(|r| r.id() == i) => vec![QCI, ("802.1Qcr-2020", "ATS Asynchronous Traffic Shaping shares the stream filter, stream gate and max SDU elements with PSFP (8.6.5.2, 8.6.5.3); incorporated by the 2022 revision into 802.1Q-2018 (front matter)"), q, QCW],
        i if BridgeRule::ALL.iter().any(|r| r.id() == i) => vec![QCI, q],
        i if EndRule::ALL.iter().any(|r| r.id() == i) => vec![QAV, q],
        "TSN-A1" => vec![ASNONE, ("802.1AS-2020", "the extract: majorSdoId was named transportSpecific in 2011 (its value 0x1 from Corrigendum 1), minorSdoId did not exist in 2011 (a reserved field transmitted as 0); the sdoId of a domain is majorSdoId and minorSdoId (8.1)"), AS25],
        "TSN-A5" => vec![ASNONE, ("802.1AS-2020", "multiple gPTP domains (domainNumber 0 .. 127) were added in the 2020 edition; 2011 has domain 0 only (the extract: 'domainNumber is zero, which is required for support of the 2011 edition')"), AS25],
        "TSN-A14" => vec![ASNONE, ("802.1AS-2025 11.2.13.7 NOTE", "meanLinkDelayThresh was named neighborPropDelayThresh and meanLinkDelay neighborPropDelay in the 2011 edition (names only)"), AS25],
        "TSN-A16" => vec![ASNONE, ("802.1AS-2025 11.2.2 NOTE 2", "asCapable condition f) 2) (domainNumber 0 and peer sdoId 0x100) exists for backward compatibility with 2011; neighborGptpCapable (gPTP-capable TLV) is the newer condition"), AS25],
        "TSN-A8" | "TSN-A9" | "TSN-A18" => vec![ASNONE, ("802.1AS-2025 11.5.2.2 NOTE 4", "the MDPdelayReq state machine keeps the interval between Pdelay_Req messages not smaller than the nominal; the 0.9 factor is the margin for LocalClock offset"), AS25],
        i if GptpRule::ALL.iter().any(|r| r.id() == i) => vec![ASNONE, AS25],
        i if BmcaRule::ALL.iter().any(|r| r.id() == i) => vec![ASNONE, ("802.1AS-2020 / 2025", "the terms timeTransmitter / timeReceiver replace master / slave (names only); external port configuration is an alternative to the BTCA since the 2020 edition (10.3.1.3)"), AS25],
        "TSN-U1" => vec![("defined here", "four-state pin check of this library, not a standard rule")],
        _ => vec![],
    }
}

/// `docs/ref/tsn/history.md` as text.
pub fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# TSN rule history across the standards and amendments\n\nGenerated from `tsn::history` by `tests/catalogue.rs` (`TSN_WRITE_CATALOGUE=1`). Every statement is taken from the text of the extracts; the revisions before the ones in the specification set are named as such.\n\n| Rule | Revision | What |\n|------|----------|------|\n");
    let mut ids: Vec<&str> = Vec::new();
    macro_rules! add {
        ($t:ty) => {
            ids.extend(<$t>::ALL.iter().map(|r| r.id()));
        };
    }
    add!(GclRule);
    add!(SelRule);
    add!(CbsRule);
    add!(VlanRule);
    add!(PreRule);
    add!(PsfpRule);
    add!(BridgeRule);
    add!(EndRule);
    add!(GptpRule);
    add!(BmcaRule);
    add!(PinRule);
    for id in ids {
        for (rev, what) in history(id) {
            s.push_str(&format!("| {id} | {rev} | {what} |\n"));
        }
    }
    s
}
