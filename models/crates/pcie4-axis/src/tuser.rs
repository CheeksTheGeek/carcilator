// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! tuser field maps per interface and width. Every row is a row of the PG213 tuser tables as extracted in
//! `docs/ref/pg213-axis.md` section 1 (CQ 1.2, CC 1.3, RQ 1.4, RC 1.5; tags [A] v1.3 / [B] v1.1). Widths of the generated
//! ports come from `docs/ref/pcie4_uscale_plus_ports.md`.

use crate::{Interface, Width};

/// One tuser field: `lo` is the LSB position, `width` the number of bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub lo: usize,
    pub width: usize,
}

const fn f(name: &'static str, lo: usize, width: usize) -> Field {
    Field { name, lo, width }
}

/// CQ 64/128/256 [B Table 2-7]: defines bits 84:0 only; port is 88 wide (KNOWN_GAPS: bits 87:85).
static CQ_NARROW: [Field; 9] = [
    f("first_be", 0, 4),
    f("last_be", 4, 4),
    f("byte_en", 8, 32),
    f("sop", 40, 1),
    f("discontinue", 41, 1),
    f("tph_present", 42, 1),
    f("tph_type", 43, 2),
    f("tph_st_tag", 45, 8),
    f("parity", 53, 32),
];
/// CQ 512 [A/B Table 2-15], width 183.
static CQ_512: [Field; 14] = [
    f("first_be", 0, 8),
    f("last_be", 8, 8),
    f("byte_en", 16, 64),
    f("is_sop", 80, 2),
    f("is_sop0_ptr", 82, 2),
    f("is_sop1_ptr", 84, 2),
    f("is_eop", 86, 2),
    f("is_eop0_ptr", 88, 4),
    f("is_eop1_ptr", 92, 4),
    f("discontinue", 96, 1),
    f("tph_present", 97, 2),
    f("tph_type", 99, 4),
    f("tph_st_tag", 103, 16),
    f("parity", 119, 64),
];
/// CC 64/128/256 [B Table 2-9], width 33.
static CC_NARROW: [Field; 2] = [f("discontinue", 0, 1), f("parity", 1, 32)];
/// CC 512 [A/B Table 2-17], width 81.
static CC_512: [Field; 8] = [
    f("is_sop", 0, 2),
    f("is_sop0_ptr", 2, 2),
    f("is_sop1_ptr", 4, 2),
    f("is_eop", 6, 2),
    f("is_eop0_ptr", 8, 4),
    f("is_eop1_ptr", 12, 4),
    f("discontinue", 16, 1),
    f("parity", 17, 64),
];
/// RQ 64/128/256 [B Table 2-11], width 62.
static RQ_NARROW: [Field; 11] = [
    f("first_be", 0, 4),
    f("last_be", 4, 4),
    f("addr_offset", 8, 3),
    f("discontinue", 11, 1),
    f("tph_present", 12, 1),
    f("tph_type", 13, 2),
    f("tph_indirect_tag_en", 15, 1),
    f("tph_st_tag", 16, 8),
    f("seq_num_lo", 24, 4),
    f("parity", 28, 32),
    f("seq_num_hi", 60, 2),
];
/// RQ 512 [A/B Table 2-19], width 137.
static RQ_512: [Field; 17] = [
    f("first_be", 0, 8),
    f("last_be", 8, 8),
    f("addr_offset", 16, 4),
    f("is_sop", 20, 2),
    f("is_sop0_ptr", 22, 2),
    f("is_sop1_ptr", 24, 2),
    f("is_eop", 26, 2),
    f("is_eop0_ptr", 28, 4),
    f("is_eop1_ptr", 32, 4),
    f("discontinue", 36, 1),
    f("tph_present", 37, 2),
    f("tph_type", 39, 4),
    f("tph_indirect_tag_en", 43, 2),
    f("tph_st_tag", 45, 16),
    f("seq_num0", 61, 6),
    f("seq_num1", 67, 6),
    f("parity", 73, 64),
];
/// RC 64/128/256 [B Table 2-13], width 75.
static RC_NARROW: [Field; 7] = [
    f("byte_en", 0, 32),
    f("is_sof_0", 32, 1),
    f("is_sof_1", 33, 1),
    f("is_eof_0", 34, 4),
    f("is_eof_1", 38, 4),
    f("discontinue", 42, 1),
    f("parity", 43, 32),
];
/// RC 512 [A/B Table 2-21], width 161.
static RC_512: [Field; 13] = [
    f("byte_en", 0, 64),
    f("is_sop", 64, 4),
    f("is_sop0_ptr", 68, 2),
    f("is_sop1_ptr", 70, 2),
    f("is_sop2_ptr", 72, 2),
    f("is_sop3_ptr", 74, 2),
    f("is_eop", 76, 4),
    f("is_eop0_ptr", 80, 4),
    f("is_eop1_ptr", 84, 4),
    f("is_eop2_ptr", 88, 4),
    f("is_eop3_ptr", 92, 4),
    f("discontinue", 96, 1),
    f("parity", 97, 64),
];

/// The field map of `iface` at `width`.
pub fn fields(iface: Interface, width: Width) -> &'static [Field] {
    let wide = width == Width::W512;
    match (iface, wide) {
        (Interface::Cq, false) => &CQ_NARROW,
        (Interface::Cq, true) => &CQ_512,
        (Interface::Cc, false) => &CC_NARROW,
        (Interface::Cc, true) => &CC_512,
        (Interface::Rq, false) => &RQ_NARROW,
        (Interface::Rq, true) => &RQ_512,
        (Interface::Rc, false) => &RC_NARROW,
        (Interface::Rc, true) => &RC_512,
    }
}

/// Width of the generated tuser port (`docs/ref/pcie4_uscale_plus_ports.md`).
pub fn tuser_width(iface: Interface, width: Width) -> usize {
    let wide = width == Width::W512;
    match (iface, wide) {
        (Interface::Cq, false) => 88,
        (Interface::Cq, true) => 183,
        (Interface::Cc, false) => 33,
        (Interface::Cc, true) => 81,
        (Interface::Rq, false) => 62,
        (Interface::Rq, true) => 137,
        (Interface::Rc, false) => 75,
        (Interface::Rc, true) => 161,
    }
}

/// Look a field up by name.
pub fn field(iface: Interface, width: Width, name: &str) -> Option<Field> {
    fields(iface, width).iter().copied().find(|x| x.name == name)
}

/// Number of tuser bits covered by the field map (equals the port width except where KNOWN_GAPS says otherwise).
pub fn defined_bits(iface: Interface, width: Width) -> usize {
    fields(iface, width).iter().map(|x| x.width).sum()
}

pub(crate) fn fl(iface: Interface, width: Width, name: &str) -> (usize, usize) {
    let x = field(iface, width, name).expect("tuser field name is a compile-time constant of the map");
    (x.lo, x.width)
}
