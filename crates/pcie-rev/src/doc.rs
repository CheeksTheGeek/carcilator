// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Renders `docs/ref/pcie-versions.md` from the data of this crate (the test `doc_is_current` compares the file with [`render`]).

use crate::{DECISIONS, HISTORY, Hist, Kind, MSG_CODES, RUNS, SETTINGS, SPEC_RATES, SpecRev};
use std::fmt::Write;

/// One group of the catalogue tables: title, source of the rules, ID prefix test.
type Group = (&'static str, &'static str, fn(&str) -> bool);

const GROUPS: &[Group] = &[
    ("Lane checker: 8b/10b, 128b/130b, training sets, loopback, compliance, Retimer lane rules", "`crates/pcievhost/src/specphy` (`checker.rs`, `checker8.rs`, `retfwd.rs`, `retltssm.rs`), `docs/ref/pcie-phy/rules.md`", |i| i.starts_with("PHY-")),
    ("Lane checker: Flit Mode, 1b/1b, 64.0 GT/s, L0p", "`crates/pcievhost/src/specphy` (`checker.rs`, `l0plink.rs`)", |i| i.starts_with("PHY6-")),
    ("Flit Mode checker (TL, PL, DL, FC, LP, NG)", "`crates/pcie-flit/src/check.rs`, `docs/ref/pcie-flit/rules.md`", |i| {
        ["TL-", "PL-", "DL-", "FC-", "LP-", "NG-"].iter().any(|p| i.starts_with(p))
    }),
    ("PIPE protocol checker", "`crates/pcie-pipe/src/rules.rs`, `regrules.rs`, `docs/ref/pipe/rules.md`", |i| i.starts_with("PIPE-")),
    ("CHK-TL: PG213 AXI4-Stream checker", "`crates/pcie4-axis/src/check.rs` (`Rule`), `docs/ref/pcie-tl`", |i| i.starts_with("CHK-TL:")),
    ("P-tile Avalon-ST checker", "`crates/ptile-axis/src/check.rs`, `docs/ref/intel_ptile_rules.md`", |i| i.starts_with("PT-")),
    ("R-tile Avalon-ST checker", "`crates/rtile-axis/src/check.rs`, `docs/ref/intel_rtile_rules.md`", |i| i.starts_with("RT-")),
    ("F-tile Avalon-ST checker", "`crates/ftile-axis/src/check.rs`, `docs/ref/intel_ftile_rules.md`", |i| i.starts_with("FT-")),
    ("GTS AXI Streaming checker", "`crates/gts-axis/src/check.rs`, `docs/ref/intel_gts_rules.md`", |i| i.starts_with("GT-")),
    ("Configuration space rules", "`crates/pcie4-carc/src/cfgrules.rs`", |i| i.starts_with("CS-")),
];

fn cell(h: &Hist, r: usize) -> &'static str {
    let c = h.clause[r];
    if c.is_empty() { "-" } else { c }
}

fn row(out: &mut String, h: &Hist) {
    let mut chg = String::new();
    for c in h.changes {
        let _ = write!(chg, "{}: {} (\"{}\"); ", c.rev, c.what, c.quote.replace('|', "/"));
    }
    if !h.shared.is_empty() {
        let _ = write!(chg, "shares its sentence with {}; ", h.shared.join(", "));
    }
    if !h.note.is_empty() {
        let _ = write!(chg, "note: {}", h.note);
    }
    let gone = match (h.gone, h.eff != h.intro) {
        (Some(g), _) => format!(" (gone {g})"),
        (None, true) => format!(" (applied from {})", h.eff),
        _ => String::new(),
    };
    let quote = if !h.quote.is_empty() {
        format!("\"{}\"", h.quote.replace('|', "/"))
    } else if !h.feature.is_empty() {
        format!("(feature, not the rule's own text) \"{}\"", h.feature.replace('|', "/"))
    } else {
        String::new()
    };
    let _ = writeln!(
        out,
        "| {} | {} | {}{} | {} | {} | {} | {} | {} | {} | {} | {} |",
        h.id,
        h.kind.label(),
        h.intro,
        gone,
        cell(h, 0),
        cell(h, 1),
        cell(h, 2),
        cell(h, 3),
        cell(h, 4),
        cell(h, 5),
        quote,
        chg.trim_end_matches("; ").trim_end()
    );
}

/// The whole document.
pub fn render() -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. GENERATED from crates/pcie-rev (data.rs, limits.rs) by `cargo run -p pcie-rev --example gen_doc`; do not edit. Data summarised from the PCI Express Base Specification revisions 1.0 to 6.0 (PCI-SIG) with short cited quotes only; the specification text is licensed and is not reproduced. -->\n"
    );
    let _ = writeln!(o, "# PCIe Base Specification version history of every PCIe rule\n");
    let _ = writeln!(
        o,
        "Every rule ID of the PCIe catalogues (lane, Retimer, Flit, PIPE, TL, P-tile, R-tile, configuration space) has an entry below: the Base revision that introduced it,\nits clause in each revision, and the later revisions that changed its text, limit or applicability. The checkers take a `spec_rev` setting (`pcie_rev::SpecRev`, default 6.0,\nbehaviour at the default identical to before): a rule that did not exist at the chosen revision is off, a limit that changed takes the revision's value.\n"
    );
    let _ = writeln!(o, "Revisions read: Base 1.0, 2.0, 3.0, 4.0, 5.0 (full text extracts in `/mnt/ssd/carc-models-specs/pcie-base/versions/`) and 6.0 (`.../tl/pcie6.txt`). Base 1.1 and the 2.1 / 3.1 / 4.0a-type point releases are not in the text set: `spec_rev 1.1` is rejected, a Gen1 core built to 1.1 is checked at 1.0 and the gap is a decision below; an ECN that a later full revision contains (AtomicOp, TLP Prefix, LTR, OBFF: ECNs to 2.1, in 3.0) is dated at the revision that contains it.\n");
    let _ = writeln!(o, "Evidence: `tools/pcie-rev/gen.py` looks the rule's section up by heading title in the text of each revision (the clause columns), checks the rule's OWN normative sentence (`anchor`, one regex per rule in `tools/pcie-rev/anchors.py`) against every revision (the quote column is the first match in the introducing revision; the generator fails if the anchor is absent there or present earlier (a rule whose text is a table row or a figure caption is anchored to that row; no rule is dated by a later wording); it also fails when two rules end on the same sentence unless the specification sentence genuinely covers both and they are declared as sharing it: the changes column then says `shares its sentence with ...`). Dating criterion: `from` is the first revision whose extract carries the rule's own sentence; where the figures of the 1.0 PDF carry what the extract lacks (read from the rendered pages: the I/O Request format of Figure 2-11 is a 3 DW header with a 32-bit address, so CHK-TL:IoAddr32 is 1.0; the Completion header of Figure 2-17 has no Byte Count and no Lower Address, so the rules of those fields are 2.0) `from` follows the PDF, where the content itself is first written later (the No_Soft_Reset bit and PM version 011b of CS-PM-01, the contiguous Byte Enables rule) `from` is that revision. Contents and list-of-figures lines are not specification text and never serve as a quote. A PIPE or interface-guide rule has no Base sentence of its own: where Base defines the behaviour at the pins (Detect.Quiet, Beacon, equalization coefficients, L1 substates, Lane Margining) it is anchored like a Base rule, otherwise the quote column shows `feature` evidence, the Base text that first mentions the feature the rule needs (it dates `from`, it is not the rule's text) and checks the text of every change entry in the revision it names (a removal: present in the previous revision, absent in this one). `tools/pcie-rev/sect.py` is the manual probe.\n");
    let _ = writeln!(o, "Notation: `-` = the rule does not exist in that revision. `kind`: **base** = a rule of the Base Specification; **pipe** = a rule of the PIPE interface specification (Rev 7.1), only the Base revision that first needs the feature is recorded; **vendor** = a rule of an interface guide (Xilinx PG213, Intel Avalon-ST), the revision of the underlying feature, 1.0 where the rule has no Base text; pipe and vendor rules are never switched by `spec_rev` (their `from` is informational); **model** = defined by this model.\n");

    // summary
    let _ = writeln!(o, "## Summary\n");
    let _ = writeln!(o, "| revision | rules introduced (all kinds) | of which Base rules |");
    let _ = writeln!(o, "|---|---|---|");
    for r in SpecRev::ALL {
        let all = HISTORY.iter().filter(|h| h.intro == r).count();
        let base = HISTORY.iter().filter(|h| h.intro == r && h.kind == Kind::Base).count();
        let _ = writeln!(o, "| {r} | {all} | {base} |");
    }
    let _ = writeln!(o, "\n{} rules in total; {} carry at least one change entry.\n", HISTORY.len(), HISTORY.iter().filter(|h| !h.changes.is_empty()).count());

    // limits
    let _ = writeln!(o, "## Limits that differ between revisions (`SpecRev::limits`)\n");
    let _ = writeln!(o, "| limit | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | source |");
    let _ = writeln!(o, "|---|---|---|---|---|---|---|---|");
    type Pick = fn(&crate::Limits) -> String;
    let rows: &[(&str, Pick, &str)] = &[
        ("highest data rate (GT/s)", |l| format!("{}", l.max_rate_x10 as f32 / 10.0), "Link Data Rate Negotiation: 4.2.4.7 (1.0), 4.2.4.8 (2.0), 4.2.4.9 (3.0, 4.0), 4.2.4.10 (5.0), 4.2.5.10 (6.0); \"5.0 GT/s\" first in 2.0, \"8.0 GT/s\" in 3.0, \"16.0 GT/s\" in 4.0, \"32.0 GT/s\" in 5.0, \"64.0 GT/s\" in 6.0"),
        ("Detect.Quiet timeout (ms)", |l| l.detect_quiet_ms.to_string(), "Detect.Quiet: 4.2.6.1.1 (1.0 to 5.0), 4.2.7.1.1 (6.0); 1.0 \"Next state is Detect.Active after a 64 ms timeout\", 2.0 \"after a 12 ms timeout or if Electrical Idle is broken\""),
        ("Polling.Active timeout (ms)", |l| l.polling_active_ms.map_or("none".into(), |v| v.to_string()), "Polling.Active: 4.2.6.2.2 (1.0), 4.2.6.2.1 (2.0 to 5.0), 4.2.7.2.1 (6.0); 2.0 \"after a 24 ms timeout the next state is\""),
        ("Completion Timeout must not expire before", |l| if l.cto_min_us >= 1000 { format!("{} ms", l.cto_min_us / 1000) } else { format!("{} us", l.cto_min_us) }, "Completion Timeout Mechanism: 2.12 (1.0) / 2.8 (2.0 on); 1.0 \"must not expire ... in less than 10 ms\", 2.0 Device Control 2 \"Default range: 50 us to 50 ms\""),
        ("Completion Timeout must expire by (ms)", |l| l.cto_max_ms.to_string(), "1.0 \"must expire if a Request is not completed in 50 ms\"; 6.0 Flit Mode Functions \"40 ms to 50 ms\" (Device Control 2, 7.5.3.16)"),
        ("Completion Timeout ranges A to D programmable", |l| l.cto_ranges.to_string(), "Device Control 2 / Device Capabilities 2: 7.8.16 (2.0); \"Range A: 50 us to 10 ms\" first in 2.0"),
        ("Tag bits a Requester can use", |l| l.max_tag_bits.to_string(), "Extended Tag Field Enable (8 bit) in every revision; \"10-Bit Tag Requester Enable\" first in 4.0 (Device Control 2 bit 12)"),
        ("PCI Express Capability Version", |l| l.pcie_cap_version.to_string(), "PCI Express Capabilities Register: 5.8.2 (1.0) 7.8.2 (2.0, 3.0) 7.5.3.2 (4.0 on); 1.0 \"Must be 1h for this specification\", 2.0 \"hardwired to 2h\""),
        ("SKP Ordered Set interval at 8b/10b (Symbol Times)", |l| format!("{} to {}", l.skp_8b10b.0, l.skp_8b10b.1), "Clock Tolerance Compensation: 4.2.7 (1.0 on); \"scheduled for insertion at an interval between 1180 and 1538 Symbol Times\" in every revision"),
        ("SKP Ordered Set interval at 128b/130b (blocks)", |l| l.skp_128b130b.map_or("none".into(), |(a, b)| format!("{a} to {b}")), "Clock Tolerance Compensation: 4.2.7.3 (3.0 on); \"370 to 375 blocks when using 128b/130b encoding\" first in 3.0"),
        ("x12 and x32 are Link widths", |l| l.x12_x32_widths.to_string(), "Link Width and Lane Sequence Negotiation: 4.2.4.8 (1.0) .. 4.2.4.11 (5.0); \"x8, x12, x16, and x32 Links\" present in 1.0 to 5.0, absent in 6.0"),
    ];
    for (name, f, src) in rows {
        let _ = write!(o, "| {name} |");
        for r in SpecRev::ALL {
            let _ = write!(o, " {} |", f(&r.limits()));
        }
        let _ = writeln!(o, " {src} |");
    }
    let _ = writeln!(o, "\nData rates (`SPEC_RATES`, 0.1 GT/s): {}.", SPEC_RATES.iter().map(|(r, v)| format!("{} from {v}", *r as f32 / 10.0)).collect::<Vec<_>>().join(", "));
    let _ = writeln!(o, "\nMessage codes of the fixed-definition rule (`MSG_CODES`; Tables 2-xx \"Message Codes\"): {}.\n", {
        let mut s = Vec::new();
        for m in MSG_CODES.iter().filter(|m| m.intro > SpecRev::V1_0) {
            s.push(format!("{} ({:#04x}) from {}", m.name, m.code, m.intro));
        }
        format!("all of INTx, PM, error, Unlock, Set_Slot_Power_Limit are 1.0; {}", s.join(", "))
    });

    // catalogue tables
    for (title, src, pred) in GROUPS {
        let rows: Vec<&Hist> = HISTORY.iter().filter(|h| pred(h.id)).collect();
        let _ = writeln!(o, "## {title}\n");
        let _ = writeln!(o, "Source: {src}. {} rules.\n", rows.len());
        let _ = writeln!(o, "| id | kind | from | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 6.0 | quote of the introducing text | changes |");
        let _ = writeln!(o, "|---|---|---|---|---|---|---|---|---|---|---|");
        for h in rows {
            row(&mut o, h);
        }
        let _ = writeln!(o);
    }

    let _ = writeln!(o, "## The `spec_rev` setting of each checker\n");
    let _ = writeln!(o, "Default 6.0: every rule, every limit as before the setting existed (the single-function diff of `tools/pcie4/run_all.sh` is identical). A rule that does not exist at the revision is not reported; the limits of the revision replace the 6.0 ones. Every negative test of every checker runs the same defect at all six revisions and expects exactly its own rule ID where the rule exists and nothing where it does not, against the hand-written `pcie_rev::oracle`.\n");
    let _ = writeln!(o, "| checker | setting | what the revision changes beyond switching rules off |");
    let _ = writeln!(o, "|---|---|---|");
    for (c, h, w) in SETTINGS {
        let _ = writeln!(o, "| {c} | {h} | {w} |");
    }
    let _ = writeln!(o, "\n## Carcilator runs per era\n");
    let _ = writeln!(o, "Reading of \"a fault run per revision that only that revision flags\": a limit that changed at a revision and a rule that exists from it are step functions, so a fault run is one whose rule ID is reported at the revision and not at the revision before it (each is also run at the revision before, to the end, and its ID must be absent).\n");
    let _ = writeln!(o, "| run | result |");
    let _ = writeln!(o, "|---|---|");
    for (r, x) in RUNS {
        let _ = writeln!(o, "| {r} | {x} |");
    }
    let _ = writeln!(o);

    // decisions
    let _ = writeln!(o, "## Where the 6.0-based model contradicts an older revision (decisions)\n");
    let _ = writeln!(o, "| topic | the contradiction | older IP | decision |");
    let _ = writeln!(o, "|---|---|---|---|");
    for d in DECISIONS {
        let _ = writeln!(o, "| {} | {} | {} | {} |", d.topic, d.contradiction.replace('|', "/"), d.older_ip.replace('|', "/"), d.decision.replace('|', "/"));
    }
    let _ = writeln!(o);
    o
}
