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

// ---- the stimulus of the class generator (Host `only`) and the quiesce control (`hold` / `allow`), from the mutation triage of hmc6

fn requests(s: &Sim) -> Vec<hmc::pkt::Packet> {
    s.packets(hmc::chk::H2C).into_iter().map(|(_, _, p)| p).filter(|p| p.kind() == Some(hmc::cmd::Kind::Request)).collect()
}

fn class_sim(names: &[&'static str]) -> Sim {
    run_class(Rev::V2_1, names)
}

#[test]
fn a_new_host_has_issued_nothing_and_holds_no_allowance() {
    let h = hmc::host::Host::new(hmc::host::HostCfg::new(Rev::V2_1));
    assert_eq!((h.issued_codes, h.allow, h.hold, h.issued), (0, 0, false, 0));
}

#[test]
fn hold_stops_new_requests_and_allow_lets_exactly_that_many_through() {
    let mut s = Sim::with_cfg(Rev::V2_1, 5, 400, |_, _| {});
    s.train();
    s.run(300);
    assert!(s.host.issued > 0);
    s.host.hold = true;
    s.run(300);
    let held = s.host.issued;
    s.run(400);
    assert_eq!(s.host.issued, held, "no request is issued while held");
    s.host.allow = 2;
    s.run(400);
    assert_eq!(s.host.issued, held + 2, "exactly the allowance goes out");
    assert_eq!(s.host.allow, 0);
    s.host.hold = false;
    s.run_until_done(400_000);
    assert!(s.host.done() && s.chk.violations.is_empty(), "{:?}", s.chk.violations);
}

#[test]
fn class_streams_carry_the_stimulus_the_generator_promises() {
    // MODE: every MD packet addresses the scratch register (mem.rs REG_SCRATCH, MODE address layout)
    let s = class_sim(&["MD_WR", "MD_RD"]);
    let r = requests(&s);
    let md: Vec<_> = r.iter().filter(|p| hmc::cmd::by_code(p.cmd()).is_some_and(|c| c.name.starts_with("MD_"))).collect();
    assert!(md.len() > 50);
    assert!(md.iter().all(|p| p.adrs() & 0x3F_FFFF == u64::from(hmc::mem::REG_SCRATCH)), "MODE register field");
    assert!(md.iter().any(|p| (p.adrs() >> 27) & 31 > 0) && md.iter().any(|p| (p.adrs() >> 22) & 31 > 0), "start and size vary");
    // WRITE: payload is random (not zero), including bytes 8..16
    let r = requests(&class_sim(&["WR32", "WR64"]));
    let w: Vec<_> = r.iter().filter(|p| !p.data.is_empty()).collect();
    assert!(w.len() > 100 && w.iter().all(|p| p.data.iter().any(|b| *b != 0) && p.data[8..16].iter().any(|b| *b != 0)));
    // READ: no payload, an address
    let r = requests(&class_sim(&["RD16", "RD32"]));
    assert!(r.iter().all(|p| p.data.is_empty()) && r.iter().any(|p| p.adrs() != 0));
    // arithmetic atomics: both operand halves are random, never zeroed (only BWR masks are)
    let r = requests(&class_sim(&["2ADD8", "ADD16"]));
    assert!(r.len() > 100 && r.iter().all(|p| p.data[8..16].iter().any(|b| *b != 0)));
    // BWR: the mask half is zero for about half of the packets, random otherwise
    let r = requests(&class_sim(&["BWR", "P_BWR"]));
    let zero = r.iter().filter(|p| p.data[8..16].iter().all(|b| *b == 0)).count();
    assert!(r.len() > 100 && zero > r.len() / 4 && zero < 3 * r.len() / 4, "{zero} of {}", r.len());
    assert!(r.iter().all(|p| p.data[..8].iter().any(|b| *b != 0)), "the data half is random");
}

#[test]
fn the_response_and_request_code_sets_are_exact() {
    let rd = hmc::cmd::RD_RS;
    let wr = hmc::cmd::WR_RS;
    let s = class_sim(&["2ADD8", "ADD16", "2ADDS8R", "INC8"]);
    assert_eq!(s.chk.stats.rsp_codes, 1u128 << rd | 1u128 << wr);
    assert_eq!(s.chk.stats.req_codes, ["2ADD8", "ADD16", "2ADDS8R", "INC8"].iter().fold(0u128, |a, n| a | 1u128 << hmc::cmd::by_name(n).code));
    let s = class_sim(&["MD_WR", "MD_RD"]);
    assert_eq!(s.chk.stats.rsp_codes, 1u128 << hmc::cmd::MD_RD_RS | 1u128 << hmc::cmd::MD_WR_RS | 1u128 << rd);
}

#[test]
fn a_mode_slot_is_freed_by_the_mode_request_not_by_the_type_of_the_response() {
    use hmc::pkt::Packet;
    let mut h = hmc::host::Host::new(hmc::host::HostCfg::new(Rev::V2_1));
    let mut wr = Packet::new(Rev::V2_1, hmc::cmd::by_name("WR16").code);
    wr.set_tag(7);
    let mut md = Packet::new(Rev::V2_1, hmc::cmd::by_name("MD_RD").code);
    md.set_tag(9);
    h.outstanding.insert(7, wr);
    h.outstanding.insert(9, md);
    h.mode_out = true;
    // a defective cube answers the write with a MODE WRITE response: the MODE access of tag 9 is still open
    let mut r = Packet::new(Rev::V2_1, hmc::cmd::MD_WR_RS);
    r.set_tag(7);
    h.on_response(&r);
    assert!(h.mode_out && h.completed == 1 && h.outstanding.len() == 1);
    // the answer of the MODE request frees the slot, whatever its type
    let mut r = Packet::new(Rev::V2_1, hmc::cmd::WR_RS);
    r.set_tag(9);
    h.on_response(&r);
    assert!(!h.mode_out && h.completed == 2 && h.outstanding.is_empty());
    // an ERROR response is an error, not a completion
    let e = Packet::new(Rev::V2_1, hmc::cmd::ERROR);
    h.on_response(&e);
    assert_eq!((h.errors, h.completed), (1, 2));
    // a response of an unknown tag changes nothing
    let mut r = Packet::new(Rev::V2_1, hmc::cmd::WR_RS);
    r.set_tag(100);
    h.on_response(&r);
    assert_eq!((h.errors, h.completed), (1, 2));
}
