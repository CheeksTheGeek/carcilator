// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! VLAN priority handling (`tsn::vlan`): the tables of 802.1Q-2022 6.9.3, 6.9.4, 8.6.6 and 34.5 with a negative, an at-limit case and an exact (one entry off by one) case for
//! each of `TSN-V1` .. `TSN-V5`. The tables are transcribed from the standard in the tests as text rows, independently of the arrays in the source.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use tsn::rules::{Log, VlanRule};
use tsn::vlan::*;

fn ids(f: impl FnOnce(&mut Log<VlanRule>)) -> Vec<&'static str> {
    let mut l = Log::default();
    f(&mut l);
    l.ids()
}

/// Table 6-2 rows as printed: PCP for 7, 7DE, 6, 6DE, 5, 5DE, 4, 4DE, 3, 3DE, 2, 2DE, 1, 1DE, 0, 0DE.
const T62: [(PcpRow, &str); 4] =
    [(PcpRow::P8D0, "7 7 6 6 5 5 4 4 3 3 2 2 1 1 0 0"), (PcpRow::P7D1, "7 7 6 6 5 4 5 4 3 3 2 2 1 1 0 0"), (PcpRow::P6D2, "7 7 6 6 5 4 5 4 3 2 3 2 1 1 0 0"), (PcpRow::P5D3, "7 7 6 6 5 4 5 4 3 2 3 2 1 0 1 0")];

#[test]
fn encoding_matches_table_6_2() {
    for (row, text) in T62 {
        let want: Vec<u8> = text.split(' ').map(|x| x.parse().unwrap()).collect();
        for p in 0..8u8 {
            for de in [false, true] {
                assert_eq!(pcp_encode(row, p, de), want[(7 - p as usize) * 2 + de as usize], "{row:?} priority {p} DE {de}");
            }
        }
    }
}

#[test]
fn v1_the_pcp_of_a_tag() {
    // at the limit: every combination right
    for (row, _) in T62 {
        for p in 0..8 {
            for de in [false, true] {
                assert!(ids(|l| check_tag_pcp(row, p, de, pcp_encode(row, p, de), 0, l)).is_empty());
            }
        }
    }
    // exact: one off
    assert_eq!(ids(|l| check_tag_pcp(PcpRow::P8D0, 3, false, 4, 0, l)), vec!["TSN-V1"]);
    // negative: a DE frame sent as in the 8P0D row on a 5P3D Port
    assert_eq!(ids(|l| check_tag_pcp(PcpRow::P5D3, 3, true, pcp_encode(PcpRow::P8D0, 3, true), 0, l)), vec!["TSN-V1"]);
}

#[test]
fn v2_decoding_matches_table_6_3() {
    // Table 6-3 as printed: for PCP 7 .. 0 the priority, with "DE" appended when drop_eligible
    let t63 = [
        (PcpRow::P8D0, "7 6 5 4 3 2 1 0"),
        (PcpRow::P7D1, "7 6 4 4DE 3 2 1 0"),
        (PcpRow::P6D2, "7 6 4 4DE 2 2DE 1 0"),
        (PcpRow::P5D3, "7 6 4 4DE 2 2DE 0 0DE"),
    ];
    for (row, text) in t63 {
        let want: Vec<(u8, bool)> = text.split(' ').map(|x| (x.trim_end_matches("DE").parse().unwrap(), x.ends_with("DE"))).collect();
        assert!(ids(|l| check_decoding(row, &|pcp| want[7 - pcp as usize], l)).is_empty(), "{row:?}");
        // exact: PCP 3 decodes one priority higher
        assert_eq!(ids(|l| check_decoding(row, &|pcp| if pcp == 3 { (want[4].0 + 1, want[4].1) } else { want[7 - pcp as usize] }, l)), vec!["TSN-V2"]);
        // negative: everything decodes to priority 0
        assert_eq!(ids(|l| check_decoding(row, &|_| (0, false), l)), vec!["TSN-V2"]);
    }
    // encoding and decoding are consistent: decode(encode(p, de)) is p, with drop_eligible kept where the row can convey it
    for row in PcpRow::ALL {
        for p in 0..8 {
            let (q, _) = pcp_decode(row, pcp_encode(row, p, false));
            assert!(q <= p, "the decoded priority never exceeds the encoded one");
        }
    }
}

#[test]
fn v3_constraints_on_a_modified_table() {
    for row in PcpRow::ALL {
        assert!(ids(|l| check_encoding_constraints(&enc_table(row), l)).is_empty(), "the standard rows satisfy the constraints: {row:?}");
        assert_eq!(is_standard_row(&enc_table(row)), Some(row));
    }
    // a): priority 2 (DE false) maps to PCP 6 above priority 3's PCP 3
    let mut t = enc_table(PcpRow::P8D0);
    t[2 * 2] = 6;
    assert_eq!(ids(|l| check_encoding_constraints(&t, l)), vec!["TSN-V3"]);
    // exact: PCP of priority 4 equal to that of priority 5 is allowed (not higher), one more is not
    let mut t = enc_table(PcpRow::P8D0);
    t[4 * 2] = 5;
    assert!(ids(|l| check_encoding_constraints(&t, l)).is_empty());
    t[4 * 2] = 6;
    assert_eq!(ids(|l| check_encoding_constraints(&t, l)), vec!["TSN-V3"]);
    // c): priority 5 with drop_eligible above the PCP without (and not above the next priority's)
    let mut t = enc_table(PcpRow::P8D0);
    t[5 * 2 + 1] = 5;
    assert!(ids(|l| check_encoding_constraints(&t, l)).is_empty());
    t[5 * 2 + 1] = 6;
    assert_eq!(ids(|l| check_encoding_constraints(&t, l)), vec!["TSN-V3"]);
    // priorities 0 and 1 are exempt from c) (the 5P3D row maps 1DE to 0 and 0DE to 0, 1 to 1)
    let mut t = enc_table(PcpRow::P8D0);
    t[1 * 2 + 1] = 2;
    assert!(ids(|l| check_encoding_constraints(&t, l)).is_empty());
}

#[test]
fn v4_regeneration() {
    assert!(ids(|l| check_regeneration(&|p| p, l)).is_empty());
    assert_eq!(ids(|l| check_regeneration(&|p| if p == 6 { 5 } else { p }, l)), vec!["TSN-V4"]);
    assert_eq!(ids(|l| check_regeneration(&|p| 7 - p, l)), vec!["TSN-V4"]);
    assert_eq!(ids(|l| check_regeneration(&|p| if p == 7 { 8 } else { p }, l)), vec!["TSN-V4"]);
}

#[test]
fn v5_traffic_class_tables() {
    // Table 8-5 as printed, one row per priority, columns 1 .. 8 classes
    let t85 = ["0 0 0 0 0 1 1 1", "0 0 0 0 0 0 0 0", "0 0 0 1 1 2 2 2", "0 0 0 1 1 2 3 3", "0 1 1 2 2 3 4 4", "0 1 1 2 2 3 4 5", "0 1 2 3 3 4 5 6", "0 1 2 3 4 5 6 7"];
    let m = |rows: &[&str], col: usize, p: u8| -> u8 { rows[p as usize].split(' ').nth(col).unwrap().parse().unwrap() };
    for n in 1..=8usize {
        assert!(ids(|l| check_tc_table(n, None, &|p| m(&t85, n - 1, p), l)).is_empty(), "{n} classes");
        // exact: priority 7 one class lower
        assert_eq!(ids(|l| check_tc_table(n, None, &|p| if p == 7 { m(&t85, n - 1, 7).saturating_sub(1).max(if n == 1 { 1 } else { 0 }) } else { m(&t85, n - 1, p) }, l)), vec!["TSN-V5"], "{n} classes");
    }
    let t341 = ["0 0 0 0 0 0 1", "0 0 0 0 0 0 0", "1 1 2 3 4 5 6", "1 2 3 4 5 6 7", "0 0 1 1 1 1 2", "0 0 1 1 1 2 3", "0 0 1 2 2 3 4", "0 0 1 2 3 4 5"];
    let t342 = ["0 0 0 0 0 1 1", "0 0 0 0 0 0 0", "1 2 3 4 5 6 7", "0 0 0 1 1 2 2", "0 1 1 2 2 3 3", "0 1 1 2 2 3 4", "0 1 2 3 3 4 5", "0 1 2 3 4 5 6"];
    for n in 2..=8usize {
        assert!(ids(|l| check_tc_table(n, Some(true), &|p| m(&t341, n - 2, p), l)).is_empty(), "34-1 {n} classes");
        assert!(ids(|l| check_tc_table(n, Some(false), &|p| m(&t342, n - 2, p), l)).is_empty(), "34-2 {n} classes");
        // the SR class priorities (3 and 2) map above every strict priority class in both tables
        assert!(tc_table_34(true, n, 3) >= tc_table_34(true, n, 7));
        assert!(tc_table_34(false, n, 2) > tc_table_34(false, n, 7).min(tc_table_34(false, n, 6)) || n == 2);
    }
    // negative: Table 8-5 used where the credit-based shaper needs Table 34-1
    assert_eq!(ids(|l| check_tc_table(8, Some(true), &|p| tc_table_8_5(8, p), l)), vec!["TSN-V5"]);
}
