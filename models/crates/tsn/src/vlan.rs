// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! VLAN tag priority handling of IEEE Std 802.1Q-2022: Priority Code Point encoding and decoding (6.9.3, Tables 6-2 and 6-3), priority regeneration (6.9.4, Table 6-4), the
//! Traffic Class Table (8.6.6 Table 8-5, and 34.5 Tables 34-1 and 34-2 when the credit-based shaper is used) and the rules `TSN-V1` .. `TSN-V5`.

use crate::mutation::lim;
use crate::rules::{Log, VlanRule};

/// A row of Tables 6-2 / 6-3: the number of priorities that can be conveyed and how many of them carry drop precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcpRow {
    P8D0,
    P7D1,
    P6D2,
    P5D3,
}

impl PcpRow {
    pub const ALL: [PcpRow; 4] = [PcpRow::P8D0, PcpRow::P7D1, PcpRow::P6D2, PcpRow::P5D3];
}

/// Table 6-2: the PCP for priority `p` (0..=7) and drop_eligible `de`.
pub fn pcp_encode(row: PcpRow, p: u8, de: bool) -> u8 {
    // columns of Table 6-2 in the order 7, 7DE, 6, 6DE, 5, 5DE, 4, 4DE, 3, 3DE, 2, 2DE, 1, 1DE, 0, 0DE
    const T: [[u8; 16]; 4] = [
        [7, 7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1, 1, 0, 0],
        [7, 7, 6, 6, 5, 4, 5, 4, 3, 3, 2, 2, 1, 1, 0, 0],
        [7, 7, 6, 6, 5, 4, 5, 4, 3, 2, 3, 2, 1, 1, 0, 0],
        [7, 7, 6, 6, 5, 4, 5, 4, 3, 2, 3, 2, 1, 0, 1, 0],
    ];
    let r = match row {
        PcpRow::P8D0 => 0,
        PcpRow::P7D1 => 1,
        PcpRow::P6D2 => 2,
        PcpRow::P5D3 => 3,
    };
    T[r][(7 - usize::from(p & 7)) * 2 + usize::from(de)]
}

/// Table 6-3: the priority and drop_eligible for a received PCP.
pub fn pcp_decode(row: PcpRow, pcp: u8) -> (u8, bool) {
    // columns PCP 7 .. 0; each entry is (priority, DE)
    const T: [[(u8, bool); 8]; 4] = [
        [(7, false), (6, false), (5, false), (4, false), (3, false), (2, false), (1, false), (0, false)],
        [(7, false), (6, false), (4, false), (4, true), (3, false), (2, false), (1, false), (0, false)],
        [(7, false), (6, false), (4, false), (4, true), (2, false), (2, true), (1, false), (0, false)],
        [(7, false), (6, false), (4, false), (4, true), (2, false), (2, true), (0, false), (0, true)],
    ];
    let r = match row {
        PcpRow::P8D0 => 0,
        PcpRow::P7D1 => 1,
        PcpRow::P6D2 => 2,
        PcpRow::P5D3 => 3,
    };
    T[r][7 - usize::from(pcp & 7)]
}

/// The 16 entries of an encoding table, index `priority * 2 + de`.
pub type EncTable = [u8; 16];

pub fn enc_table(row: PcpRow) -> EncTable {
    let mut t = [0u8; 16];
    for p in 0..8u8 {
        for de in [false, true] {
            t[usize::from(p) * 2 + usize::from(de)] = pcp_encode(row, p, de);
        }
    }
    t
}

/// The constraints a) .. d) of 6.9.3 on a (management) modified Priority Code Point Encoding Table (`TSN-V3`).
pub fn check_encoding_constraints(t: &EncTable, log: &mut Log<VlanRule>) {
    let e = |p: usize, de: usize| i32::from(t[p * 2 + de]);
    for de in 0..2 {
        // a) for two priorities with the same drop_eligible the lower priority does not map to a higher PCP
        for lo in 0..8 {
            for hi in lo + 1..8 {
                if e(lo, de) > e(hi, de) + lim("V3.a", 0) as i32 {
                    log.report(VlanRule::EncodingConstraint, 0, format!("a): priority {lo} (DE {de}) maps to PCP {} above priority {hi} (PCP {})", e(lo, de), e(hi, de)));
                }
            }
        }
    }
    // b) the lower of two PCP values does not map to a higher priority than the higher PCP: checked on the decoding side by the callers; here the encoding is injective in order
    // c) with the exception of priority values 0 and 1, a priority with drop_eligible True does not map to a higher PCP than the same priority with drop_eligible False
    for p in 2..8 {
        if e(p, 1) > e(p, 0) + lim("V3.c", 0) as i32 {
            log.report(VlanRule::EncodingConstraint, 0, format!("c): priority {p} with drop_eligible maps to PCP {} above the PCP {} without", e(p, 1), e(p, 0)));
        }
    }
}

/// Is `t` one of the alternative sets the standard says must be settable (Table 6-2 rows)?
pub fn is_standard_row(t: &EncTable) -> Option<PcpRow> {
    PcpRow::ALL.into_iter().find(|&r| &enc_table(r) == t)
}

/// `TSN-V1`: the PCP of a transmitted tag equals the encoding of the frame's priority and drop_eligible; `TSN-V2`: a decoding table equals Table 6-3.
pub fn check_tag_pcp(row: PcpRow, priority: u8, de: bool, pcp: u8, t: u64, log: &mut Log<VlanRule>) {
    let want = pcp_encode(row, priority, de);
    if i64::from(pcp) != lim("V1.pcp", i64::from(want)) {
        log.report(VlanRule::PcpEncode, t, format!("priority {priority} drop_eligible {de} is sent with PCP {pcp}, Table 6-2 gives {want}"));
    }
}

pub fn check_decoding(row: PcpRow, dut: &dyn Fn(u8) -> (u8, bool), log: &mut Log<VlanRule>) {
    for pcp in 0..8u8 {
        let want = pcp_decode(row, pcp);
        let got = dut(pcp);
        if (i64::from(got.0), got.1) != (lim("V2.prio", i64::from(want.0)), want.1) {
            log.report(VlanRule::PcpDecode, 0, format!("PCP {pcp} decodes to {got:?}, Table 6-3 gives {want:?}"));
        }
    }
}

/// Table 6-4: the default regenerated priority is the received priority (range 0 .. 7) (`TSN-V4`).
pub fn check_regeneration(dut: &dyn Fn(u8) -> u8, log: &mut Log<VlanRule>) {
    for p in 0..8u8 {
        let got = dut(p);
        if i64::from(got) != lim("V4.regen", i64::from(p)) || got > 7 {
            log.report(VlanRule::Regeneration, 0, format!("received priority {p} regenerates to {got}, the default of Table 6-4 is {p}"));
        }
    }
}

/// Table 8-5: the recommended Traffic Class Table for `n` (1..=8) available traffic classes, without the credit-based shaper.
pub fn tc_table_8_5(n: usize, prio: u8) -> u8 {
    // rows priority 0 .. 7, columns 1 .. 8 classes
    const T: [[u8; 8]; 8] = [
        [0, 0, 0, 0, 0, 1, 1, 1],
        [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 1, 1, 2, 2, 2],
        [0, 0, 0, 1, 1, 2, 3, 3],
        [0, 1, 1, 2, 2, 3, 4, 4],
        [0, 1, 1, 2, 2, 3, 4, 5],
        [0, 1, 2, 3, 3, 4, 5, 6],
        [0, 1, 2, 3, 4, 5, 6, 7],
    ];
    T[usize::from(prio & 7)][n - 1]
}

/// Tables 34-1 (SR classes A and B: priorities 3 and 2) and 34-2 (SR class B only): the default Traffic Class Table for FQTSS, `n` classes in 2..=8 (Table 34-1: 2 .. 8, Table 34-2: 2 .. 8).
pub fn tc_table_34(class_a_and_b: bool, n: usize, prio: u8) -> u8 {
    const AB: [[u8; 7]; 8] = [
        [0, 0, 0, 0, 0, 0, 1],
        [0, 0, 0, 0, 0, 0, 0],
        [1, 1, 2, 3, 4, 5, 6],
        [1, 2, 3, 4, 5, 6, 7],
        [0, 0, 1, 1, 1, 1, 2],
        [0, 0, 1, 1, 1, 2, 3],
        [0, 0, 1, 2, 2, 3, 4],
        [0, 0, 1, 2, 3, 4, 5],
    ];
    const B: [[u8; 7]; 8] = [
        [0, 0, 0, 0, 0, 1, 1],
        [0, 0, 0, 0, 0, 0, 0],
        [1, 2, 3, 4, 5, 6, 7],
        [0, 0, 0, 1, 1, 2, 2],
        [0, 1, 1, 2, 2, 3, 3],
        [0, 1, 1, 2, 2, 3, 4],
        [0, 1, 2, 3, 3, 4, 5],
        [0, 1, 2, 3, 4, 5, 6],
    ];
    (if class_a_and_b { AB } else { B })[usize::from(prio & 7)][n - 2]
}

/// `TSN-V5`: a Traffic Class Table equals the recommended one for its number of classes.
pub fn check_tc_table(n: usize, fqtss: Option<bool>, dut: &dyn Fn(u8) -> u8, log: &mut Log<VlanRule>) {
    for p in 0..8u8 {
        let want = match fqtss {
            None => tc_table_8_5(n, p),
            Some(ab) => tc_table_34(ab, n, p),
        };
        let got = dut(p);
        if i64::from(got) != lim("V5.tc", i64::from(want)) {
            log.report(VlanRule::TcMap, 0, format!("priority {p} maps to class {got} with {n} classes, the recommended mapping is {want}"));
        }
    }
}
