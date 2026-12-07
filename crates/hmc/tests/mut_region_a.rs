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
    ("PRET", 0b0000011, Kind::Flow, 1, Resp::None, 0, false, false, 1),
    ("TRET", 0b0000101, Kind::Flow, 1, Resp::None, 0, false, false, 1),
    ("IRTRY", 0b0000111, Kind::Flow, 1, Resp::None, 0, false, false, 1),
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
    assert_eq!(cmd::PRET, 0b000_0011);
    assert_eq!(cmd::TRET, 0b000_0101);
    assert_eq!(cmd::IRTRY, 0b000_0111);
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
    assert!(tm::TRESP3_MIN < tm::TRESP3_TYP && tm::TRESP3_TYP < tm::TRESP3_MAX);
    assert!(tm::TINIT_TYP < tm::TINIT_MAX && tm::TPRBS_TYP < tm::TPRBS_MAX);
    assert!(tm::TLRP_MIN < tm::TLRP_MAX && tm::TLRTPRBS_MIN < tm::TLRTPRBS_MAX);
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
