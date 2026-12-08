// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write interamble (JESD79-5 4.5.2): two writes closer together than a full postamble plus preamble share DQS. At tCCD_S = BL/2 the postamble of the first
//! burst and the preamble of the second disappear (seamless), at larger spacings a postamble and a preamble that overlap leave the toggles. The bench drives the
//! pins the way a controller's PHY does and the device checks the preamble pattern (tWPRE) of the second burst: for every spacing from tCCD_S to the first one with
//! a full postamble and preamble apart, in every MR8 preamble length, the second write must be accepted without a violation, and both bursts must read back.
mod common;
use common::*;

fn pat(base: u16) -> Vec<u16> {
    (0..16).map(|i| base + i as u16).collect()
}

fn run(spacing: i64, mr8: u8, same_bg: bool) {
    let mut b = ready(x8());
    b.mrw(8, mr8);
    b.idle(50);
    let second = if same_bg { bank(0, 1) } else { bank(1, 0) };
    b.act(bank(0, 0), 5);
    b.idle(b.dev.nck("tRRD_L(1K)").max(b.dev.nck("tRRD_S(1K)")));
    b.act(second, 6);
    b.idle(b.dev.nck("tRCD") + 2);
    let c0 = b.cyc;
    b.wr(bank(0, 0), 0, false, false, false, &pat(0x10), None);
    gap(&mut b, c0, spacing);
    b.wr(second, 16, false, false, false, &pat(0x40), None);
    b.idle(200);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "spacing {spacing}, MR8 {mr8:#x}, same bank group {same_bg}: {v:?}");
    let a = read_uis(&mut b, bank(0, 0), 0, false, 16);
    assert_eq!(a.iter().map(|x| x.0).collect::<Vec<_>>(), (0x10..0x20).collect::<Vec<u32>>(), "first burst, spacing {spacing}, MR8 {mr8:#x}");
    let s = read_uis(&mut b, second, 16, false, 16);
    assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), (0x40..0x50).collect::<Vec<u32>>(), "second burst, spacing {spacing}, MR8 {mr8:#x}");
    assert!(a.iter().chain(s.iter()).all(|x| x.1 == 0), "no unknown data bits, spacing {spacing}, MR8 {mr8:#x}");
}

#[test]
fn back_to_back_writes_of_different_bank_groups_are_clean_at_every_spacing_and_preamble() {
    let s = ready(x8()).dev.nck("tCCD_S");
    for mr8 in [0x08u8, 0x10, 0x18] {
        for spacing in s..s + 12 {
            run(spacing, mr8, false);
        }
    }
}

#[test]
fn back_to_back_writes_of_one_bank_group_are_clean_at_every_spacing_from_the_limit() {
    let l = ready(x8()).dev.nck("tCCD_L_WR2");
    for mr8 in [0x08u8, 0x10, 0x18] {
        for spacing in l..l + 6 {
            run(spacing, mr8, true);
        }
    }
}
