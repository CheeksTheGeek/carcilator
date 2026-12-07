// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The catalogue gate: the rule IDs of `docs/ref/intel_gts_rules.md`, the checker's `RULES` and the negative tests below are the same set, the baseline scenario is clean,
//! and every negative makes exactly its own rule fire (and no other: fault isolation). Prints the counts.

mod common;
use common::*;
use gts_axis::check::{CheckCfg, Sample, RULES};
use gts_axis::{Side, Tlp};
use std::collections::BTreeSet;

type Neg = fn(&mut Vec<Sample>, &mut CheckCfg);

fn negatives() -> Vec<(&'static str, Neg)> {
    vec![
        ("GT-AX-01", |s, _| {
            let t = mwr(0x4000, 30);
            place(s, 100, false, &t, &Side::default());
            s[100].tx.ready = false; // the first beat is not accepted ...
            place(s, 101, false, &t, &Side::default()); // ... the TLP follows from the next cycle, but its first beat has changed
            s[101].tx.beat.tdata[40] ^= 1;
        }),
        ("GT-AX-02", |s, _| {
            place(s, 100, false, &mwr(0x4000, 1), &Side::default());
            s[100].tx.beat.tkeep = ((1u64 << 36) - 1) & !(1 << 3) | (1 << 36); // 36 valid bytes, but with a hole at byte 3
        }),
        ("GT-AX-03", |s, _| {
            let t = mrd(0x4000, 1, 9);
            place(s, 100, false, &t, &Side::default());
            s[100].tx.beat.tkeep = (1 << 16) - 1; // 16 bytes: the header is cut short
        }),
        ("GT-AX-04", |s, _| {
            let t = mrd(0x4000, 1, 9);
            place(s, 100, false, &t, &Side::default());
            s[100].tx.beat.tkeep = (1u64 << 36) - 1; // 4 bytes more than a header-only TLP has
        }),
        ("GT-AX-05", |s, _| {
            place(s, 100, false, &mwr(0x4000, 2), &Side::default());
            s[100].tx.beat.tdata[28] = 1; // a reserved bit of the header
        }),
        ("GT-AX-06", |s, _| {
            place(s, 100, false, &mwr(0x4000, 2), &Side::default());
            s[100].tx.beat.tdata[16] = 0x11; // a Prefix without Prefix Present
        }),
        ("GT-AX-07", |s, _| s[7].x_tx = true),
        ("GT-RX-01", |s, _| place(s, 200, true, &mwr(0xA000, 1), &Side { bar: 6, ..Default::default() })),
        ("GT-RD-01", |s, _| {
            for x in s[10..12].iter_mut() {
                x.link_up = false;
                x.dl_up = false;
                x.ltssm = 0;
            }
        }),
        ("GT-CR-01", |s, _| {
            s[50].crdt_valid = true;
            s[50].crdt_data = 0x100; // PH again, unchanged
        }),
        ("GT-CR-02", |s, _| {
            s[50].crdt_valid = true;
            s[50].crdt_data = 3 << 16 | 0x10;
        }),
        ("GT-CR-03", |s, _| {
            s[7].crdt_valid = false; // the Completion Data limit is never reported before the first TX TLP
        }),
        ("GT-CR-04", |s, c| {
            c.credit_slack = [0, 0];
            s[5].crdt_data = 4 << 16 | 0x2; // PD limit 2: the 10-credit write of cycle 40 overdraws it
        }),
        ("GT-ID-01", |s, _| place(s, 200, false, &mwr(0x4000, 2), &Side { pf: 3, ..Default::default() })),
        ("GT-ID-02", |s, _| {
            place(s, 200, false, &mrd(0x2000, 4, 7), &Side::default());
            place(s, 210, false, &mrd(0x2000, 4, 7), &Side::default()); // tag 7 is still outstanding
        }),
        ("GT-ID-03", |s, _| {
            for x in s.iter_mut() {
                x.mps = Some(128);
            }
            place(s, 200, false, &mwr(0x4000, 64), &Side::default());
        }),
        ("GT-FL-01", |s, _| {
            s[100].flr_rcvd_valid = true;
            s[100].flr_rcvd_data = 5; // PF 5 does not exist
        }),
        ("GT-FL-02", |s, _| {
            for at in [100, 102] {
                s[at].flr_rcvd_valid = true;
            }
            for at in [110, 111] {
                s[at].flr_cmpl_valid = true;
                s[at].flr_cmpl_ready = true;
            }
        }),
        ("GT-FL-03", |s, c| {
            c.flr_limit = 10;
            s[100].flr_rcvd_valid = true;
        }),
        ("GT-FL-04", |s, _| {
            s[110].flr_cmpl_valid = true;
            s[110].flr_cmpl_ready = true;
        }),
        ("GT-FL-05", |s, _| {
            s[100].flr_rcvd_valid = true;
            place(s, 200, true, &mwr(0xA000, 1), &bar0());
            s[300].flr_cmpl_valid = true;
            s[300].flr_cmpl_ready = true;
        }),
        ("GT-CS-01", |s, _| {
            s[150].csr.araddr = 0x9_0000; // beyond the register map: DECERR expected
        }),
        ("GT-CS-02", |s, _| {
            s[160].csr.arvalid = true;
            s[160].csr.arready = false;
            s[160].csr.araddr = 0x8_0000;
            s[161].csr.arvalid = true;
            s[161].csr.arready = true;
            s[161].csr.araddr = 0x8_0004; // changed before arready
            s[163].csr.rvalid = true;
            s[163].csr.rready = true;
        }),
        ("GT-CS-03", |s, _| {
            s[170].csr.rvalid = true;
            s[170].csr.rready = true;
        }),
        ("GT-ST-01", |s, _| {
            for x in s[10..12].iter_mut() {
                x.dl_up = false;
            }
        }),
        ("GT-SH-01", |s, _| {
            s[60].shadow_valid = true;
            s[60].shadow_data = 1 << 20; // Bus Master Enable
            s[70].shadow_valid = true;
            s[70].shadow_data = 1 << 20 | 1; // the same fields again (only the PF number differs)
        }),
        ("GT-ST-02", |s, _| {
            s[5].perst_n = false;
        }),
        ("GT-RS-01", |s, _| {
            s[50].syspll_locked = false;
            for x in s[50..53].iter_mut() {
                x.cold_rst_n = false;
            }
            for x in s[51..54].iter_mut() {
                x.cold_ack_n = false;
            }
        }),
        ("GT-RS-02", |s, _| {
            s[60].cold_ack_n = false;
            s[61].cold_ack_n = false;
        }),
        ("GT-RS-03", |s, _| s[50].cold_rst_n = false), // released again at 51 without cold_rst_ack_n having asserted
        ("GT-TL-01", |s, _| {
            let mut t = mwr(0x4000, 2);
            t.hdr[1] &= !0xf0; // 2-DW write with Last DW BE 0000b
            place(s, 200, false, &t, &Side::default());
        }),
        ("GT-TL-02", |s, _| place(s, 200, false, &mwr(0x4FF8, 4), &Side::default())),
        ("GT-TL-03", |s, _| place(s, 200, false, &Tlp { hdr: vec![dw0(0, 0b00010, 2), 0xf, 0x40], ..Default::default() }, &Side::default())),
        ("GT-TL-04", |s, _| place(s, 200, false, &Tlp { hdr: vec![dw0(2, 0b01100, 3), 0xff, 0x4000], data: vec![1, 2, 3], ..Default::default() }, &Side::default())),
        ("GT-TL-05", |s, _| place(s, 200, false, &Tlp { hdr: vec![dw0(1, 0b10100, 0) | 1 << 20, 0x20, 0, 0], ..Default::default() }, &Side::default())),
        ("GT-TL-06", |s, _| place(s, 220, true, &Tlp { hdr: vec![dw0(0, 0b01010, 0), 8, 9 << 8], ..Default::default() }, &bar0())),
        ("GT-TL-07", |s, _| place(s, 220, true, &Tlp { hdr: vec![dw0(2, 0b01010, 24), 128, 9 << 8], data: vec![0; 24], ..Default::default() }, &bar0())),
        ("GT-TL-08", |s, _| {
            place(s, 150, false, &mrd(0x2000, 4, 8), &Side::default());
            let mut c = cpld(8, 4);
            c.hdr[2] |= 0x10;
            place(s, 250, true, &c, &bar0());
        }),
    ]
}

fn doc_ids() -> BTreeSet<String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/intel_gts_rules.md")).expect("rules.md");
    t.lines().filter_map(|l| l.strip_prefix("| ").and_then(|r| r.split(' ').next()).filter(|id| id.starts_with("GT-")).map(String::from)).collect()
}

#[test]
fn baseline_is_clean() {
    let (s, cfg) = baseline();
    let c = run(&s, cfg);
    assert!(c.violations().is_empty(), "{:#?}", c.violations());
}

#[test]
fn catalogue_is_the_document_is_the_negatives() {
    let doc = doc_ids();
    let cat: BTreeSet<String> = RULES.iter().map(|r| r.0.to_string()).collect();
    let neg: BTreeSet<String> = negatives().iter().map(|n| n.0.to_string()).collect();
    assert_eq!(RULES.len(), cat.len(), "duplicate IDs in RULES");
    assert_eq!(negatives().len(), neg.len(), "duplicate negatives");
    assert_eq!(doc, cat, "docs/ref/intel_gts_rules.md vs RULES");
    assert_eq!(cat, neg, "RULES vs negative tests");
    println!("GATE: {} rules, {} negatives, {} in the document", cat.len(), neg.len(), doc.len());
}

/// Every negative makes its rule fire and no other rule.
#[test]
fn every_negative_fires_exactly_its_rule() {
    let mut bad = Vec::new();
    for (id, f) in negatives() {
        let (mut s, mut cfg) = baseline();
        f(&mut s, &mut cfg);
        let c = run(&s, cfg);
        let got: BTreeSet<&str> = c.violations().iter().map(|v| v.rule).collect();
        if !(got.len() == 1 && got.contains(id)) {
            bad.push(format!("{id}: fired {got:?}\n{:#?}", c.violations().iter().take(3).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `spec_rev`: every negative at every Base revision. A rule of the Base Specification that did not exist at the revision (the I/O and Configuration restrictions before 2.0, AtomicOp
/// before 3.0, FLR before 2.0) is off there and fires from the revision that has it; a rule of the interface guide fires at every revision.
#[test]
fn every_negative_follows_the_spec_rev() {
    let mut bad = Vec::new();
    let (mut off, mut on) = (0, 0);
    for (id, f) in negatives() {
        for rev in pcie_rev::SpecRev::ALL {
            let (mut s, mut cfg) = baseline();
            f(&mut s, &mut cfg);
            cfg.spec_rev = rev;
            let c = run(&s, cfg);
            let want = pcie_rev::oracle::applies(id, rev);
            if fired(&c, id) != want {
                bad.push(format!("{id} at spec_rev {rev}: fired {} want {want}", fired(&c, id)));
            }
            if want {
                on += 1
            } else {
                off += 1
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(off > 0 && on > 0, "the sweep never saw a rule switched off ({off}) or on ({on})");
    println!("SPEC-REV: {on} negatives fired, {off} correctly silent across 6 revisions");
}

/// The default revision is 6.0 and every rule of the catalogue applies at it.
#[test]
fn the_default_spec_rev_is_6_0() {
    assert_eq!(CheckCfg::new(A).spec_rev, pcie_rev::SpecRev::V6_0);
    for (id, _) in RULES {
        assert!(pcie_rev::applies(id, pcie_rev::SpecRev::V6_0), "{id}");
    }
}
