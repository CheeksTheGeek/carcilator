// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests that kill the region-mode mutation survivors of cmd.rs and timing_gen.rs (lane hmcsurvA).
//! Each table below is written out independently of the source: command codes in binary as the CMD[6:0] columns of HMC 2.1 Tables 23 / 100 / 101
//! (checked mechanically against the spec text: every symbol, 7-bit code and request length), ERRSTAT codes from Tables 17 .. 22, limits from Tables 108 / 112 / 113.
use hmc::cmd::{self, Kind, Resp};
use hmc::timing_gen as tm;

type Row = (&'static str, u8, Kind, u8, Resp, u16, bool, bool, u8);

/// (symbol, CMD[6:0], class, packet length in FLITs, response, data bytes, posted, atomic, first revision)
const TABLE: &[Row] = &[
("WR16", 0b0001000, Kind::Request, 2, Resp::Wr, 16, false, false, 1),
    ("WR32", 0b0001001, Kind::Request, 3, Resp::Wr, 32, false, false, 1),
    ("WR48", 0b0001010, Kind::Request, 4, Resp::Wr, 48, false, false, 1),
    ("WR64", 0b0001011, Kind::Request, 5, Resp::Wr, 64, false, false, 1),
    ("WR80", 0b0001100, Kind::Request, 6, Resp::Wr, 80, false, false, 1),
    ("WR96", 0b0001101, Kind::Request, 7, Resp::Wr, 96, false, false, 1),
    ("WR112", 0b0001110, Kind::Request, 8, Resp::Wr, 112, false, false, 1),
    ("WR128", 0b0001111, Kind::Request, 9, Resp::Wr, 128, false, false, 1),
    ("WR256", 0b1001111, Kind::Request, 17, Resp::Wr, 256, false, false, 2),
    ("MD_WR", 0b0010000, Kind::Request, 2, Resp::MdWr, 16, false, false, 1),
    ("P_WR16", 0b0011000, Kind::Request, 2, Resp::None, 16, true, false, 1),
    ("P_WR32", 0b0011001, Kind::Request, 3, Resp::None, 32, true, false, 1),
    ("P_WR48", 0b0011010, Kind::Request, 4, Resp::None, 48, true, false, 1),
    ("P_WR64", 0b0011011, Kind::Request, 5, Resp::None, 64, true, false, 1),
    ("P_WR80", 0b0011100, Kind::Request, 6, Resp::None, 80, true, false, 1),
    ("P_WR96", 0b0011101, Kind::Request, 7, Resp::None, 96, true, false, 1),
    ("P_WR112", 0b0011110, Kind::Request, 8, Resp::None, 112, true, false, 1),
    ("P_WR128", 0b0011111, Kind::Request, 9, Resp::None, 128, true, false, 1),
    ("P_WR256", 0b1011111, Kind::Request, 17, Resp::None, 256, true, false, 2),
    ("RD16", 0b0110000, Kind::Request, 1, Resp::Rd, 16, false, false, 1),
    ("RD32", 0b0110001, Kind::Request, 1, Resp::Rd, 32, false, false, 1),
    ("RD48", 0b0110010, Kind::Request, 1, Resp::Rd, 48, false, false, 1),
    ("RD64", 0b0110011, Kind::Request, 1, Resp::Rd, 64, false, false, 1),
    ("RD80", 0b0110100, Kind::Request, 1, Resp::Rd, 80, false, false, 1),
    ("RD96", 0b0110101, Kind::Request, 1, Resp::Rd, 96, false, false, 1),
    ("RD112", 0b0110110, Kind::Request, 1, Resp::Rd, 112, false, false, 1),
    ("RD128", 0b0110111, Kind::Request, 1, Resp::Rd, 128, false, false, 1),
    ("RD256", 0b1110111, Kind::Request, 1, Resp::Rd, 256, false, false, 2),
    ("MD_RD", 0b0101000, Kind::Request, 1, Resp::MdRd, 4, false, false, 1),
    ("2ADD8", 0b0010010, Kind::Request, 2, Resp::Wr, 16, false, true, 1),
    ("ADD16", 0b0010011, Kind::Request, 2, Resp::Wr, 16, false, true, 1),
    ("P_2ADD8", 0b0100010, Kind::Request, 2, Resp::None, 16, true, true, 1),
    ("P_ADD16", 0b0100011, Kind::Request, 2, Resp::None, 16, true, true, 1),
    ("2ADDS8R", 0b1010010, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("ADDS16R", 0b1010011, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("INC8", 0b1010000, Kind::Request, 1, Resp::Wr, 8, false, true, 2),
    ("P_INC8", 0b1010100, Kind::Request, 1, Resp::None, 8, true, true, 2),
    ("XOR16", 0b1000000, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("OR16", 0b1000001, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("NOR16", 0b1000010, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("AND16", 0b1000011, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("NAND16", 0b1000100, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("CASGT8", 0b1100000, Kind::Request, 2, Resp::Rd, 8, false, true, 2),
    ("CASLT8", 0b1100001, Kind::Request, 2, Resp::Rd, 8, false, true, 2),
    ("CASGT16", 0b1100010, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("CASLT16", 0b1100011, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("CASEQ8", 0b1100100, Kind::Request, 2, Resp::Rd, 8, false, true, 2),
    ("CASZERO16", 0b1100101, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("EQ16", 0b1101000, Kind::Request, 2, Resp::Wr, 16, false, true, 2),
    ("EQ8", 0b1101001, Kind::Request, 2, Resp::Wr, 8, false, true, 2),
    ("BWR", 0b0010001, Kind::Request, 2, Resp::Wr, 8, false, true, 1),
    ("P_BWR", 0b0100001, Kind::Request, 2, Resp::None, 8, true, true, 1),
    ("BWR8R", 0b1010001, Kind::Request, 2, Resp::Rd, 8, false, true, 2),
    ("SWAP16", 0b1101010, Kind::Request, 2, Resp::Rd, 16, false, true, 2),
    ("RD_RS", 0b0111000, Kind::Response, 0, Resp::None, 0, false, false, 1),
    ("WR_RS", 0b0111001, Kind::Response, 1, Resp::None, 0, false, false, 1),
    ("MD_RD_RS", 0b0111010, Kind::Response, 2, Resp::None, 0, false, false, 1),
    ("MD_WR_RS", 0b0111011, Kind::Response, 1, Resp::None, 0, false, false, 1),
    ("ERROR", 0b0111110, Kind::Response, 1, Resp::None, 0, false, false, 1),
    ("NULL", 0b0000000, Kind::Flow, 1, Resp::None, 0, false, false, 1),
    ("PRET", 0b0000001, Kind::Flow, 1, Resp::None, 0, false, false, 1),
    ("TRET", 0b0000010, Kind::Flow, 1, Resp::None, 0, false, false, 1),
    ("IRTRY", 0b0000011, Kind::Flow, 1, Resp::None, 0, false, false, 1),
];

#[test]
fn cmd_table_every_field_of_every_command_matches_tables_23_100_101() {
    assert_eq!(cmd::CMDS.len(), TABLE.len(), "HMC 2.1 Tables 23, 100, 101: command count");
    for (c, e) in cmd::CMDS.iter().zip(TABLE) {
        let got: Row = (c.name, c.code, c.kind, c.lng, c.resp, c.data, c.posted, c.atomic, c.since);
        assert_eq!(got, *e, "HMC 2.1 Tables 23/100/101: {}", e.0);
    }
}

#[test]
fn cmd_lookups_by_code_name_and_revision_follow_the_table() {
    for e in TABLE {
        let c = cmd::by_code(e.1).unwrap_or_else(|| panic!("by_code {:#b}", e.1));
        assert_eq!(c.name, e.0);
        assert_eq!(cmd::by_name(e.0).code, e.1);
        // revision gating: a revision-2 command is invalid in a 1.x cube (Table 23 CMD[6] commands exist only in 2.x)
        assert_eq!(cmd::valid_in(e.1, 1), e.8 <= 1, "{}", e.0);
        assert!(cmd::valid_in(e.1, 2), "{}", e.0);
    }
    // codes outside the tables are not commands
    for code in 0..=127u8 {
        assert_eq!(cmd::by_code(code).is_some(), TABLE.iter().any(|e| e.1 == code), "code {code:#b}");
        if cmd::by_code(code).is_none() {
            assert!(!cmd::valid_in(code, 2));
        }
    }
}

#[test]
fn cmd_named_codes_of_responses_and_flow_commands_are_tables_100_101() {
    assert_eq!(cmd::NULL, 0b000_0000);
    assert_eq!(cmd::PRET, 0b000_0001);
    assert_eq!(cmd::TRET, 0b000_0010);
    assert_eq!(cmd::IRTRY, 0b000_0011);
    assert_eq!(cmd::RD_RS, 0b011_1000);
    assert_eq!(cmd::WR_RS, 0b011_1001);
    assert_eq!(cmd::MD_RD_RS, 0b011_1010);
    assert_eq!(cmd::MD_WR_RS, 0b011_1011);
    assert_eq!(cmd::ERROR, 0b011_1110);
}

#[test]
fn errstat_codes_follow_tables_17_to_22() {
    use cmd::errstat as e;
    // Table 17 warnings (bits 6:4 = 000)
    assert_eq!(e::NONE, 0b000_0000);
    assert_eq!(e::TEMP_WARN, 0b000_0001);
    assert_eq!(e::HOST_TOKEN_OVERFLOW, 0b000_0010);
    assert_eq!(e::POISONED_DATA, 0b000_0011);
    assert_eq!(e::REPAIR_WARN, 0b000_0101);
    assert_eq!(e::REPAIR_ALARM, 0b000_0110);
    assert_eq!(e::CUBE_ATTENTION, 0b000_0111);
    // Table 18 DRAM errors
    assert_eq!(e::SBE, 0b001_0000);
    assert_eq!(e::MUE, 0b001_1111);
    // Table 19 link retry in progress (link 0 + n) and Table 20 protocol errors
    assert_eq!(e::LINK_RETRY, 0b010_0000);
    assert_eq!(e::INVALID_CMD, 0b011_0000);
    assert_eq!(e::INVALID_LENGTH, 0b011_0001);
    assert_eq!(e::NONEXISTENT_CUBE, 0b011_0010);
    // Table 22 fatal errors (link retry failed 111_0000 + n, input buffer overrun 111_1000 + n, then the two fatal codes)
    assert_eq!(e::LINK_RETRY_FAILED, 0b111_0000);
    assert_eq!(e::INPUT_OVERRUN, 0b111_1000);
    assert_eq!(e::LENGTH_FATAL, 0b111_1110);
    assert_eq!(e::INTERNAL_FATAL, 0b111_1111);
}

/// Table 112 / 113 / Warm Reset limit `v1000` thousandths of `unit`, in picoseconds
const fn ps(v1000: u64, unit: &str) -> u64 {
    let u = unit.as_bytes();
    let per = if u[0] == b'n' {
        1_000
    } else if u[0] == b'u' {
        1_000_000
    } else {
        1_000_000_000
    };
    v1000 * per / 1000
}

#[test]
fn timing_limits_are_the_picosecond_values_of_tables_112_113() {
    let t: &[(u64, u64, &str)] = &[
        (tm::TRST_MIN, 20000, "ns"),
        (tm::TINIT_TYP, 20000, "ms"),
        (tm::TINIT_MAX, 40000, "ms"),
        (tm::TPRBS_TYP, 25000, "ms"),
        (tm::TPRBS_MAX, 50000, "ms"),
        (tm::TRESP1_MAX, 1000, "ms"),
        (tm::TRESP2_MAX, 4000, "us"),
        (tm::TRESP3_MIN, 10000, "ns"),
        (tm::TRESP3_TYP, 50000, "ns"),
        (tm::TRESP3_MAX, 200000, "ns"),
        (tm::TDD_MAX, 200000, "ms"),
        (tm::TPST_MAX, 1500, "us"),
        (tm::TIS_MIN, 10000, "ns"),
        (tm::TSS_MAX, 500000, "ns"),
        (tm::TSME_MAX, 400000, "ns"),
        (tm::TSD_MAX, 150000, "us"),
        (tm::TSREF_MIN, 1000, "ms"),
        (tm::TOP_MIN, 1000, "ms"),
        (tm::TRXD_MAX, 50000, "us"),
        (tm::TTXD_MAX, 50000, "us"),
        (tm::TSIGDET_MAX, 50000, "us"),
        (tm::TLRP_MIN, 100000, "ns"),
        (tm::TLRP_MAX, 250000, "ns"),
        (tm::TLRT_MAX, 1500, "us"),
        (tm::TLRE_MAX, 400000, "ns"),
        (tm::TLRTPRBS_MIN, 25000, "ms"),
        (tm::TLRTPRBS_MAX, 50000, "ms"),
        (tm::THW_MIN, 200000, "ms"),
    ];
    assert_eq!(t.len(), 28);
    for (got, v1000, unit) in t {
        assert_eq!(*got, ps(*v1000, unit), "limit of {v1000} thousandths {unit}");
    }
}

#[test]
fn timing_limits_keep_their_min_typ_max_ordering() {
    // Table 112: min <= typ <= max wherever the table gives more than one column
    const { assert!(tm::TRESP3_MIN < tm::TRESP3_TYP && tm::TRESP3_TYP < tm::TRESP3_MAX) };
    const { assert!(tm::TINIT_TYP < tm::TINIT_MAX && tm::TPRBS_TYP < tm::TPRBS_MAX) };
    const { assert!(tm::TLRP_MIN < tm::TLRP_MAX && tm::TLRTPRBS_MIN < tm::TLRTPRBS_MAX) };
}

#[test]
fn unit_interval_is_the_reciprocal_of_each_table_108_bit_rate() {
    assert_eq!(tm::RATES_X10, [125, 150, 250, 280, 300], "Table 108: 12.5, 15, 25, 28 and 30 Gb/s");
    assert_eq!(tm::UI_FS.len(), tm::RATES_X10.len());
    for (r, ui) in tm::RATES_X10.iter().zip(tm::UI_FS) {
        // UI = 1 / (r / 10 Gb/s) = 1e7 / r femtoseconds, rounded to the nearest fs
        let exact = 10_000_000f64 / f64::from(*r);
        assert_eq!(ui, exact.round() as u64, "rate {r}");
    }
}

// ---- host.rs: the seeded request stream. The stream is stimulus, so every test states what the host itself promises (HMC 2.1 tag rule, window book-keeping,
// the rev 1.1 command subset, the address width of the density) and what a coverage-minded stream must include.

mod common;
use common::*;
use hmc::addr::Density;
use hmc::host::{HostCfg, Rng};
use hmc::pkt::{Packet, Rev};
use std::collections::HashSet;

#[test]
fn host_rng_is_xorshift64_star_known_answers() {
    // xorshift64* (Vigna 2014: shifts 12, 25, 27; multiplier 0x2545F4914F6CDD1D), values computed by an independent script. Defined here: the host's stimulus generator.
    let mut r = Rng(1);
    assert_eq!([r.next(), r.next(), r.next(), r.next()], [0x47e4ce4b896cdd1d, 0xabcfa6a8e079651d, 0xb9d10d8feb731f57, 0x4db418a0bb1b019d]);
    assert_eq!(r.0, 0x200340a005480e81);
    let mut r = Rng(0x0123_4567_89AB_CDEF);
    assert_eq!([r.next(), r.next(), r.next(), r.next()], [0x7c9482472cb6708c, 0xd5705692bf1f28de, 0x88b71e3ba5e005c0, 0x5e5d8a88f0c0cbe6]);
    // below(n) = (next >> 11) mod n; n = 0 behaves as 1 (never divides by zero)
    let mut r = Rng(1);
    assert_eq!([r.below(7), r.below(7), r.below(7), r.below(7)], [3, 2, 2, 6]);
    assert_eq!(Rng(1).below(0), 0);
    assert_eq!(Rng(1).below(1), 0);
}

#[test]
fn host_default_configuration_is_the_documented_one() {
    let c = HostCfg::new(Rev::V2_1);
    assert_eq!((c.cub, c.seed, c.total, c.window, c.pool, c.slid), (1, 1, 200, 16, 48, 0));
    assert_eq!(c.sizes, vec![16, 32, 48, 64, 80, 96, 112, 128]);
    assert!(c.atomics && c.mode && c.posted);
}

#[derive(Default)]
struct Stats {
    reqs: Vec<Packet>,
    max_out: usize,
    max_queued: usize,
    max_md_out: usize,
}

fn is_mode(p: &Packet) -> bool {
    p.cmd() == 0x10 || p.cmd() == 0x28
}

fn run_stream(rev: Rev, seed: u64, total: usize, f: impl FnOnce(&mut HostCfg, &mut hmc::cube::CubeCfg)) -> (Sim, Stats) {
    let mut s = Sim::with_cfg(rev, seed, total, f);
    s.train();
    let mut st = Stats::default();
    let mut n = 0u64;
    while !(s.host.done() && s.host.link.idle() && s.cube.link.idle()) && n < 40 * total as u64 + 20_000 {
        s.step();
        n += 1;
        st.max_out = st.max_out.max(s.host.outstanding.len());
        st.max_queued = st.max_queued.max(s.host.link.queued());
        let md = s.host.outstanding.values().filter(|p| is_mode(p)).count();
        st.max_md_out = st.max_md_out.max(md);
    }
    s.run(300);
    st.reqs = wire_packets(&s, 0).into_iter().filter(|p| p.kind() == Some(hmc::cmd::Kind::Request)).collect();
    (s, st)
}

/// The packets of one direction in log order. `Sim::packets` reads LNG as 5 bits, which misparses revision 1.1 (4-bit LNG), so the length mask follows the revision here.
fn wire_packets(s: &Sim, d: usize) -> Vec<Packet> {
    let rev = s.chk.cfg.rev;
    let mask = if rev == Rev::V2_1 { 0x1F } else { 0xF };
    let (mut out, mut cur, mut want) = (vec![], vec![], 0usize);
    for (_, dd, f) in &s.log {
        if *dd != d || (cur.is_empty() && *f == 0) {
            continue;
        }
        if cur.is_empty() {
            want = ((*f as u64 >> 7) & mask) as usize;
        }
        cur.push(*f);
        if cur.len() == want.max(1) {
            out.push(Packet::from_flits(rev, &cur));
            cur.clear();
        }
    }
    out
}

fn info(p: &Packet) -> &'static hmc::cmd::CmdInfo {
    hmc::cmd::by_code(p.cmd()).unwrap()
}

#[test]
fn host_stream_rev2_obeys_window_tags_and_mix_of_the_configuration() {
    let total = 2600;
    let (s, st) = run_stream(Rev::V2_1, 5, total, |h, _| h.sizes.push(256));
    assert_eq!(s.host.issued, total);
    assert!(s.host.done());
    let bad_mode = st.reqs.iter().filter(|p| is_mode(p) && p.adrs() & 0x3F_FFFF == 0x777).count();
    assert!(bad_mode > 0 && s.host.errors <= bad_mode, "accesses to the unmapped MODE register 0x777 may be answered by an ERROR response");
    let posted = st.reqs.iter().filter(|p| info(p).posted).count();
    assert_eq!(st.reqs.len(), total, "every issued request reached the wire");
    assert_eq!(s.host.completed, total - posted, "every non-posted request completed through its tag");
    // window and queue book-keeping: the window is reached and never exceeded, at most 3 packets wait in the link queue
    assert_eq!(st.max_out, s.host.cfg.window);
    assert!(st.max_queued <= 3 && st.max_queued >= 1, "queued {}", st.max_queued);
    // HMC 2.1 tag rule: a non-posted tag is not reused until its response returned; tags are 11 bits and the allocator starts at 0 and wraps at 2048
    let mut max_tag = 0;
    for p in &st.reqs {
        assert!(p.tag() < 2048);
        assert_eq!(p.cub(), 1);
        assert_eq!(p.req_slid(), 0);
        if !info(p).posted {
            max_tag = max_tag.max(p.tag());
        }
    }
    assert_eq!(max_tag, 2047, "the tag space wraps at 2048 (11-bit TAG)");
    assert_eq!(st.reqs.iter().find(|p| !info(p).posted).unwrap().tag(), 0);
    // the stream contains every class of the configuration: 256 B transfers (rev 2.x), atomics of both revisions, MODE reads and writes, posted writes, poisoned writes
    let names: HashSet<&str> = st.reqs.iter().map(|p| info(p).name).collect();
    for n in ["RD16", "RD128", "RD256", "WR16", "WR128", "WR256", "P_WR16", "P_WR256", "MD_RD", "MD_WR", "2ADD8", "SWAP16", "CASZERO16", "P_BWR", "BWR8R", "INC8", "P_INC8"] {
        assert!(names.contains(n), "{n} never issued");
    }
    assert!(st.reqs.iter().any(|p| p.pb()), "Pb (poisoned) writes of revision 2.x");
    assert!(st.max_md_out <= 1, "a MODE access is issued only when none is outstanding");
    let errs = wire_packets(&s, 1).iter().filter(|p| p.cmd() == hmc::cmd::ERROR).count();
    assert_eq!(s.host.errors, errs, "every ERROR response the cube sent was counted once");
    // posted requests carry arbitrary 11-bit tags (the TAG of a posted request is not returned)
    let ptags: Vec<u16> = st.reqs.iter().filter(|p| info(p).posted).map(|p| p.tag()).collect();
    assert!(ptags.iter().any(|t| t & 1 == 1) && ptags.iter().any(|t| *t >= 1536) && ptags.iter().collect::<HashSet<_>>().len() > 100);
    assert!(st.reqs.iter().filter(|p| !is_mode(p)).all(|p| p.adrs() < (1 << 32)), "4 GB cube: 32-bit addresses");
    assert!(st.reqs.iter().any(|p| !is_mode(p) && p.adrs() >= (1 << 31)));
}

#[test]
fn host_stream_rev1_uses_only_rev1_commands_and_9_bit_tags() {
    let total = 1500;
    let (s, st) = run_stream(Rev::V1_1, 9, total, |h, _| h.sizes.push(256));
    assert_eq!((s.host.issued, s.host.errors), (total, 0));
    let mut max_tag = 0;
    for p in &st.reqs {
        assert!(hmc::cmd::valid_in(p.cmd(), 1), "{} is not a revision 1.x command", info(p).name);
        assert!(!info(p).name.ends_with("256"));
        assert!(p.tag() < 512);
        if !info(p).posted {
            max_tag = max_tag.max(p.tag());
        }
    }
    assert_eq!(max_tag, 511, "rev 1.1 tags are 9 bits");
    let names: HashSet<&str> = st.reqs.iter().map(|p| info(p).name).collect();
    assert!(["RD16", "RD128", "WR128", "P_WR128"].iter().all(|n| names.contains(n)), "rev 1.1 reaches its largest transfer, 128 bytes");
    let ptags: Vec<u16> = st.reqs.iter().filter(|p| info(p).posted).map(|p| p.tag()).collect();
    assert!(ptags.iter().any(|t| t & 1 == 1) && ptags.iter().any(|t| *t >= 384) && ptags.iter().collect::<HashSet<_>>().len() > 30);
    assert!(st.reqs.iter().any(|p| info(p).atomic && !info(p).posted) && st.reqs.iter().any(|p| info(p).atomic && info(p).posted));
    assert!(st.max_md_out <= 1);
}

#[test]
fn host_stream_respects_the_atomics_mode_and_posted_switches() {
    let (s, st) = run_stream(Rev::V2_1, 11, 500, |h, _| {
        h.atomics = false;
        h.mode = false;
        h.posted = false;
    });
    assert_eq!((s.host.issued, s.host.completed, s.host.errors), (500, 500, 0));
    assert!(st.reqs.iter().all(|p| !info(p).atomic && !info(p).posted && !is_mode(p)));
    assert!(st.reqs.iter().any(|p| info(p).name.starts_with("RD")) && st.reqs.iter().any(|p| info(p).name.starts_with("WR")));
    let (_, st) = run_stream(Rev::V2_1, 12, 500, |h, _| h.posted = false);
    assert!(st.reqs.iter().all(|p| !info(p).posted), "no posted command when posted is off, atomics included");
    assert!(st.reqs.iter().any(|p| info(p).atomic));
    let (_, st) = run_stream(Rev::V2_1, 13, 500, |h, _| h.atomics = false);
    assert!(st.reqs.iter().all(|p| !info(p).atomic));
    assert!(st.reqs.iter().any(|p| info(p).posted));
    let (_, st) = run_stream(Rev::V2_1, 14, 500, |h, _| h.mode = false);
    assert!(st.reqs.iter().all(|p| !is_mode(p)));
}

#[test]
fn host_stream_g8_addresses_use_33_bits_and_mode_accesses_are_well_formed() {
    let (_s, st) = run_stream(Rev::V2_1, 21, 3000, |h, c| {
        h.density = Density::G8;
        c.density = Density::G8;
    });
    let mem: Vec<&Packet> = st.reqs.iter().filter(|p| !is_mode(p)).collect();
    assert!(mem.iter().all(|p| p.adrs() < (1 << 33)));
    assert!(mem.iter().any(|p| p.adrs() >= (1 << 32)), "8 GB cube: the 33rd address bit is used");
    assert!(mem.iter().all(|p| p.adrs() & 0xF == 0), "16-byte aligned starts");
    let (mut scratch, mut other, mut wr, mut rd) = (0, 0, 0, 0);
    let (mut max_start, mut max_end) = (0, 0);
    for p in st.reqs.iter().filter(|p| is_mode(p)) {
        let a = p.adrs();
        let (reg, size, start) = (a & 0x3F_FFFF, (a >> 22) & 31, (a >> 27) & 31);
        assert!(size >= 1 && start < 24 && start + size <= 32, "start {start} size {size}");
        max_start = max_start.max(start);
        max_end = max_end.max(start + size);
        if reg == 2 {
            scratch += 1;
        } else {
            assert_eq!(reg, 0x777);
            other += 1;
        }
        if p.cmd() == 0x10 {
            wr += 1;
        } else {
            rd += 1;
        }
    }
    assert_eq!((max_start, max_end), (23, 32), "MODE accesses reach the last start bit and the end of the 32-bit register");
    assert!(scratch > other && wr > 0 && rd > 0, "MODE mix {scratch} {other} {wr} {rd}");
}

#[test]
fn host_atomic_operands_are_16_bytes_and_bit_writes_sometimes_have_a_zero_mask() {
    let (_, st) = run_stream(Rev::V2_1, 31, 2000, |_, _| {});
    let bw: Vec<&Packet> = st.reqs.iter().filter(|p| info(p).name.contains("BWR")).collect();
    assert!(bw.len() > 20);
    assert!(bw.iter().any(|p| p.data[8..16] == [0u8; 8]) && bw.iter().any(|p| p.data[8..16] != [0u8; 8]));
    assert!(st.reqs.iter().filter(|p| info(p).atomic && !info(p).name.contains("BWR") && p.data.len() >= 16).all(|p| p.data[8..16] != [0u8; 8]), "only bit writes get the zero mask");
    let wr: Vec<&Packet> = st.reqs.iter().filter(|p| info(p).name.starts_with("WR") || info(p).name.starts_with("P_WR")).collect();
    assert!(wr.iter().all(|p| p.data.len() == info(p).data as usize));
    assert!(wr.iter().any(|p| p.pb()) && wr.iter().any(|p| !p.pb()));
}

#[test]
fn host_seed_zero_still_gives_a_varied_stream() {
    // the seed is mixed with an odd constant and forced odd, so seed 0 is not the all-zero xorshift state
    let (_, st) = run_stream(Rev::V2_1, 0, 600, |_, _| {});
    let names: HashSet<&str> = st.reqs.iter().map(|p| info(p).name).collect();
    assert!(names.len() >= 12, "{} distinct commands", names.len());
}

#[test]
fn host_puts_its_source_link_id_in_every_rev2_request() {
    let (_, st) = run_stream(Rev::V2_1, 41, 300, |h, _| h.slid = 5);
    assert!(st.reqs.iter().all(|p| p.req_slid() == 5));
    let (_, st) = run_stream(Rev::V2_1, 42, 300, |h, _| h.slid = 2);
    assert!(st.reqs.iter().all(|p| p.req_slid() == 2));
}

/// A host against a bare link peer that answers everything except the first request with TAG 0: the tag allocator must never hand TAG 0 out again while it is
/// outstanding ("must not be used in another request packet until a response tag with the same tag number is returned"), also when it wraps.
fn tag_reuse_while_tag0_is_outstanding(rev: Rev, total: usize) -> (usize, usize) {
    use hmc::cube::{Cube, CubeCfg};
    use hmc::link::{Ev, LinkCfg, LinkEnd};
    let mut hc = HostCfg::new(rev);
    hc.total = total;
    hc.atomics = false;
    hc.mode = false;
    hc.posted = false;
    hc.sizes = vec![16];
    let mut host = hmc::host::Host::new(hc);
    let mut peer = LinkEnd::new(LinkCfg::new(rev));
    let mut cube = Cube::new(CubeCfg::new(rev));
    let (mut w_h, mut w_c) = (0, 0);
    let (mut held, mut seen, mut dup) = (false, 0, 0);
    for _ in 0..200_000 {
        let h = host.step(w_c);
        let c = peer.tx();
        for e in peer.rx(w_h) {
            if let Ev::Rx(p) = e {
                peer.release(p.flits() as u32);
                seen += 1;
                if p.tag() == 0 {
                    if held {
                        dup += 1;
                    }
                    held = true;
                } else if let Some(r) = cube.execute_golden(p) {
                    peer.send(r);
                }
            }
        }
        w_h = h;
        w_c = c;
        if seen >= total {
            break;
        }
    }
    (seen, dup)
}

#[test]
fn host_tag_allocator_never_reuses_an_outstanding_tag_across_the_wrap() {
    let (seen, dup) = tag_reuse_while_tag0_is_outstanding(Rev::V2_1, 2200);
    assert_eq!((seen >= 2200, dup), (true, 0), "rev 2.1: 11-bit tags wrap at 2048");
    let (seen, dup) = tag_reuse_while_tag0_is_outstanding(Rev::V1_1, 700);
    assert_eq!((seen >= 700, dup), (true, 0), "rev 1.1: 9-bit tags wrap at 512");
}

#[test]
fn host_sends_its_initial_tokens_before_the_first_request() {
    // HMC 2.1 transaction-layer initialization: "After the TRET packets are transmitted ... the requester can now start sending": every FLIT of the host's input buffer is
    // announced before the first request leaves, in either revision.
    for rev in [Rev::V2_1, Rev::V1_1] {
        let (s, st) = run_stream(rev, 7, 50, |_, _| {});
        let all = wire_packets(&s, 0);
        let first = all.iter().position(|p| p.kind() == Some(hmc::cmd::Kind::Request)).expect("a request");
        let announced: u32 = all[..first].iter().filter(|p| p.cmd() == hmc::cmd::TRET).map(|p| if rev == Rev::V2_1 { hmc::pkt::rtc_tokens(p.rtc()) as u32 } else { p.rtc() as u32 }).sum();
        assert_eq!(announced, s.host.cfg.link.rx_tokens, "{rev:?}");
        assert_eq!(st.reqs.len(), 50);
    }
}
