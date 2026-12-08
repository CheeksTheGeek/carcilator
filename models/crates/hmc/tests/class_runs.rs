// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One run per command class of HMC 2.1 Table 23 (the Rust model against itself, back to back; the same classes run end to end against the SV reference in
//! `tools/hmc/run_all.sh`, `+CLASS=n`) and the revision 1.1 stream: every command of the class is issued, answered and judged, with no violation.
mod common;
use common::*;
use hmc::pkt::Rev;

const CLASSES: &[(&str, &[&str])] = &[
    ("write", &["WR16", "WR32", "WR48", "WR64", "WR80", "WR96", "WR112", "WR128"]),
    ("posted write", &["P_WR16", "P_WR32", "P_WR48", "P_WR64", "P_WR80", "P_WR96", "P_WR112", "P_WR128"]),
    ("read", &["RD16", "RD32", "RD48", "RD64", "RD80", "RD96", "RD112", "RD128"]),
    ("mode", &["MD_WR", "MD_RD"]),
    ("arithmetic atomics", &["2ADD8", "ADD16", "P_2ADD8", "P_ADD16", "2ADDS8R", "ADDS16R", "INC8", "P_INC8"]),
    ("boolean atomics", &["XOR16", "OR16", "NOR16", "AND16", "NAND16"]),
    ("comparison atomics", &["CASGT8", "CASLT8", "CASGT16", "CASLT16", "CASEQ8", "CASZERO16", "EQ16", "EQ8"]),
    ("bitwise atomics", &["BWR", "P_BWR", "BWR8R", "SWAP16"]),
    ("256 byte", &["WR256", "P_WR256", "RD256"]),
];

fn run_class(rev: Rev, names: &[&'static str]) -> Sim {
    let names: Vec<&'static str> = names.iter().copied().filter(|n| rev == Rev::V2_1 || hmc::cmd::by_name(n).since == 1).collect();
    let big = names.iter().any(|n| n.contains("256"));
    let mut s = Sim::with_cfg(rev, 5, 400, |h, c| {
        h.only = names.clone();
        if big {
            h.block = hmc::addr::MaxBlock::B256;
            c.block = hmc::addr::MaxBlock::B256;
        }
    });
    if big {
        s.chk.cfg.max_resp_flits = 17;
    }
    s.train();
    s.run_until_done(400_000);
    s
}

#[test]
fn every_command_class_is_issued_answered_and_judged_clean_in_2_1() {
    for (name, cmds) in CLASSES {
        let s = run_class(Rev::V2_1, cmds);
        assert!(s.chk.violations.is_empty(), "{name}: {:?}", s.chk.violations);
        assert!(s.host.done(), "{name}: not done");
        let issued: Vec<&str> = cmds.iter().copied().filter(|n| s.host.issued_codes >> hmc::cmd::by_name(n).code & 1 != 0).collect();
        assert_eq!(issued.len(), cmds.len(), "{name}: issued only {issued:?}");
        let nonposted: Vec<&str> = cmds.iter().copied().filter(|n| !hmc::cmd::by_name(n).posted).collect();
        let done = nonposted.iter().filter(|n| s.chk.stats.req_codes >> hmc::cmd::by_name(n).code & 1 != 0).count();
        // a MODE class also answers the RD16 filler issued while a MODE access is open
        assert!(done >= nonposted.len(), "{name}: judged {done} of {} non-posted commands", nonposted.len());
    }
}

#[test]
fn the_revision_1_1_commands_run_clean_per_class() {
    for (name, cmds) in CLASSES {
        let have: Vec<&str> = cmds.iter().copied().filter(|n| hmc::cmd::by_name(n).since == 1).collect();
        if have.is_empty() {
            continue;
        }
        let s = run_class(Rev::V1_1, cmds);
        assert!(s.chk.violations.is_empty(), "{name}: {:?}", s.chk.violations);
        assert!(s.host.done(), "{name}: not done");
        let issued = have.iter().filter(|n| s.host.issued_codes >> hmc::cmd::by_name(n).code & 1 != 0).count();
        assert_eq!(issued, have.len(), "{name}");
    }
}

#[test]
fn the_default_mixed_stream_of_revision_1_1_runs_clean_with_a_retry() {
    let mut s = Sim::new(Rev::V1_1, 9, 300);
    s.train();
    s.flip[hmc::chk::H2C] = Some((s.c + 150, 1u128 << 90));
    s.run_until_done(400_000);
    assert!(s.chk.violations.is_empty(), "{:?}", s.chk.violations);
    assert!(s.host.done());
    assert!(s.chk.stats.retries >= 1, "the flipped packet must be retried");
}
