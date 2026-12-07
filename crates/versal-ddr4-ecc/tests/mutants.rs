// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that close the survivors of the first mutation run of crates/versal-ddr4-ecc/src/lib.rs (docs/ref/memshell/versal-ddr4-ecc-mutation-report.md).
use versal_ddr4_ecc::{set_fault, Cfg, EccRegs, ErrEvent, Fault, DEAD};

const C72: Cfg = Cfg { dq_width: 72, onoff_reset: true, ecc_test: true };
const C144: Cfg = Cfg { dq_width: 144, onoff_reset: true, ecc_test: true };

fn ev(a: u64, m: u8, d: u32) -> ErrEvent {
    ErrEvent { addr: a, burst_mask: m, data: [d, d + 1, d + 2, d + 3], ecc: 0x10a5 }
}

#[test]
fn uncorrectable_data_words_and_ecc_of_a_144_bit_memory() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C144);
    r.uncorrectable(ev(0x00aa_bbcc_ddee_ff00, 0x3c, 0x50));
    assert_eq!([r.read(0x200), r.read(0x204), r.read(0x208), r.read(0x20c)], [0x50, 0x51, 0x52, 0x53]);
    assert_eq!(r.read(0x280), 0x10a5);
    assert_eq!([r.read(0x2c0), r.read(0x2c4)], [0xddee_ff00, 0x3caa_bbcc]);
    // in a 72-bit memory words 2 and 3 are reserved, the ECC is one byte
    let mut r = EccRegs::new(C72);
    r.uncorrectable(ev(0, 0, 0x50));
    assert_eq!([r.read(0x200), r.read(0x204), r.read(0x208), r.read(0x20c)], [0x50, 0x51, DEAD, DEAD]);
    assert_eq!(r.read(0x280), 0xa5);
}

#[test]
fn registers_are_word_addressed() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C72);
    r.write(0x0d, 0x45);
    assert_eq!(r.read(0x0c), 0x45);
    r.write(0x0e, 0x44);
    assert_eq!(r.read(0x0c), 0x44);
    assert_eq!(r.read(0x0f), 0x44);
    r.correctable(ev(0x1234, 1, 7));
    assert_eq!(r.read(0x101), r.read(0x100));
    assert_eq!(r.read(0x1c3), r.read(0x1c0));
    r.write(0x0a, 0);
    assert_eq!(r.read(0x08), 0, "a write to 0x0a is a write to ECC_ON_OFF");
}

#[test]
fn status_bits_clear_independently() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C72);
    r.correctable(ev(1, 1, 1));
    r.uncorrectable(ev(2, 1, 2));
    r.write(0x00, 1);
    assert_eq!(r.read(0x00), 2, "writing 1 to UE_STATUS leaves CE_STATUS");
    r.uncorrectable(ev(3, 1, 3));
    r.write(0x00, 2);
    assert_eq!(r.read(0x00), 1, "writing 1 to CE_STATUS leaves UE_STATUS");
    assert_eq!(r.read(0x2c0), 3, "the uncorrectable capture re-armed by the first clear holds the second error");
}

#[test]
fn fault_injection_needs_ecc_test_even_for_a_144_bit_memory() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(Cfg { ecc_test: false, ..C144 });
    for o in [0x300, 0x304, 0x308, 0x30c, 0x380] {
        r.write(o, 0xffff_ffff);
    }
    assert_eq!((r.fi_d, r.fi_ecc), ([0; 4], 0));
    let mut r = EccRegs::new(Cfg { ecc_test: true, ..C72 });
    for o in [0x300, 0x304, 0x308, 0x30c] {
        r.write(o, 0xffff_ffff);
    }
    assert_eq!(r.fi_d, [0xffff_ffff, 0xffff_ffff, 0, 0], "words 2 and 3 exist only for 144 bits");
}

/// V4-ECC-11: an injection is pending when either FI_D or FI_ECC (alone) is set (closes the `&&` -> `||` mutant of `injection()`).
#[test]
fn injection_is_pending_with_either_register_alone() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C72);
    assert_eq!(r.injection(), None);
    r.write(0x300, 0x40);
    assert_eq!(r.injection(), Some(([0x40, 0, 0, 0], 0)));
    r.injected();
    r.write(0x380, 0x02);
    assert_eq!(r.injection(), Some(([0; 4], 2)));
    r.injected();
    assert_eq!(r.injection(), None);
    // FI_D is not writable while ECC_ON_OFF = 0 and FI_ECC is
    r.write(0x08, 0);
    r.write(0x304, 5);
    r.write(0x380, 3);
    assert_eq!(r.injection(), Some(([0; 4], 3)));
}
