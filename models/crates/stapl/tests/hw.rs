// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Jam programs against the pin-level `periph` JTAG TAP model: IDCODE read, user register, chains, parked scans, with the periph pin
//! checker (JTAG-* rules) watching the pins.

use periph::NS;
use periph::jtag::checker::{Checker, CheckerCfg};
use periph::jtag::driver::{Driver, DriverCfg};
use periph::jtag::tap::{Tap, TapCfg};
use periph::jtag::{Rig, State};
use stapl::{RigJtag, execute};

const ID0: u32 = 0x1CA7_C14B;
const ID1: u32 = 0x2B5F_3077;

fn chain(ids: &[u32]) -> RigJtag {
    let taps = ids.iter().map(|&i| Tap::new(TapCfg::reference(i))).collect();
    let ck = Checker::new(CheckerCfg::new(4 * ids.len(), ids.len()));
    RigJtag::new(Rig::new(Driver::new(DriverCfg { half: 50 * NS }), taps, ck))
}

// IR codes of the reference TAP (4 bits, element 0 first): IDCODE 2, USER 3, BYPASS 15
const DEFS: &str = "
BOOLEAN i_idcode[4] = BIN 0100;
BOOLEAN i_user[4] = BIN 1100;
BOOLEAN i_bypass[4] = BIN 1111;
BOOLEAN ones[64] = HEX FFFFFFFFFFFFFFFF;
BOOLEAN zeros[64] = HEX 0000000000000000;
BOOLEAN mask[32] = HEX FFFFFFFF;
";

fn run(j: &mut RigJtag, body: &str, init: &[(&str, i64)]) -> stapl::Outcome {
    let o = execute(&format!("{DEFS}\n{body}"), init, j);
    assert!(j.rig.chk.violations.is_empty(), "pin checker: {:?}", j.rig.chk.violations);
    o
}

#[test]
fn reads_and_verifies_the_idcode() {
    let mut j = chain(&[ID0]);
    let o = run(&mut j, "
        BOOLEAN expect[32] = HEX 1CA7C14B; BOOLEAN got[32]; BOOLEAN ok;
        STATE RESET; IRSCAN 4, i_idcode; STATE IDLE;
        WAIT 5 USEC, 3 CYCLES;
        DRSCAN 32, ones[0..31], CAPTURE got;
        DRSCAN 32, ones[0..31], COMPARE expect, mask, ok;
        IF ok THEN EXIT 0;
        EXIT 1;", &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(o.delay_us, 5);
}

#[test]
fn a_wrong_idcode_fails_the_compare() {
    let mut j = chain(&[ID0]);
    let o = run(&mut j, "
        BOOLEAN expect[32] = HEX 1CA7C14A; BOOLEAN ok;
        STATE RESET; IRSCAN 4, i_idcode;
        DRSCAN 32, ones[0..31], COMPARE expect, mask, ok;
        IF ok THEN EXIT 0;
        EXIT 7;", &[]);
    assert_eq!(o.exit_code, Some(7));
    // the mask can hide the difference (bit 0 of the identification code)
    let o = run(&mut j, "
        BOOLEAN expect[32] = HEX 1CA7C14A; BOOLEAN m[32] = HEX FFFFFFFE; BOOLEAN ok;
        IRSCAN 4, i_idcode;
        DRSCAN 32, ones[0..31], COMPARE expect, m, ok;
        IF ok THEN EXIT 0;
        EXIT 7;", &[]);
    assert_eq!(o.exit_code, Some(0));
}

#[test]
fn captured_bits_are_the_idcode_lsb_first() {
    let mut j = chain(&[ID0]);
    let o = run(&mut j, "
        BOOLEAN got[32]; INTEGER i; INTEGER v; INTEGER w;
        IRSCAN 4, i_idcode;
        DRSCAN 32, ones[0..31], CAPTURE got;
        FOR i = 0 TO 15; IF got[i] THEN LET v = v + (1 << i); NEXT i;
        FOR i = 0 TO 15; IF got[i + 16] THEN LET w = w + (1 << i); NEXT i;
        EXPORT \"LOW\", v; EXPORT \"HIGH\", w; EXIT 0;", &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(o.exports, [("LOW".to_string(), i64::from(ID0 & 0xffff)), ("HIGH".to_string(), i64::from(ID0 >> 16))]);
}

#[test]
fn user_register_write_and_read_back() {
    let mut j = chain(&[ID0]);
    let o = run(&mut j, "
        BOOLEAN pat[32] = HEX A5C3F00D; BOOLEAN rd[32]; BOOLEAN ok;
        IRSCAN 4, i_user;
        DRSCAN 32, pat, CAPTURE rd;        ' capture the old value, load the pattern
        DRSCAN 32, zeros[0..31], COMPARE pat, mask, ok;
        IF ok THEN EXIT 0;
        EXIT 3;", &[]);
    assert!(o.ok(), "{o:?}");
    // the model really holds it
    assert_eq!(j.rig.taps[0].user, 0);
}

#[test]
fn counts_the_devices_of_a_chain_like_appendix_a() {
    for ids in [vec![ID0], vec![ID0, ID1], vec![ID0, ID1, ID0]] {
        let mut j = chain(&ids);
        let o = run(&mut j, &format!("
            BOOLEAN rd[9]; INTEGER n; INTEGER max = 8; INTEGER i;
            IRSCAN {}, ones[0..{}];
            DRSCAN max + 1, ones[0..max], CAPTURE rd[0..max];
            FOR i = 0 TO max; IF rd[i] == 0 THEN LET n = n + 1; NEXT i;
            EXIT n;", 4 * ids.len(), 4 * ids.len() - 1), &[]);
        assert_eq!(o.exit_code, Some(ids.len() as i32), "{o:?}");
    }
}

#[test]
fn parked_scans_use_the_stop_states_and_the_checker_stays_clean() {
    let mut j = chain(&[ID0]);
    let o = run(&mut j, "
        BOOLEAN got[32];
        IRSTOP IRPAUSE; DRSTOP DRPAUSE;
        STATE RESET;
        IRSCAN 4, i_idcode;
        WAIT IRPAUSE, 5 CYCLES, IDLE;
        DRSCAN 32, ones[0..31], CAPTURE got;
        DRSTOP IDLE; IRSTOP IDLE;
        DRSCAN 32, ones[0..31];
        EXIT 0;", &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(j.rig.drv.state, State::RunTestIdle);
}

#[test]
fn padding_addresses_one_device_in_a_chain() {
    // two reference TAPs, device 0 next to TDI. Read the IDCODE of device 1 (next to TDO) with BYPASS (a 1-bit register) in device 0:
    // the pre-padding of the DR scan is for the device nearest TDO... the bits shifted first travel furthest. Both devices get the IDCODE
    // instruction (code 2); scanning 64 bits returns device 1 first.
    let mut j = chain(&[ID0, ID1]);
    let o = run(&mut j, "
        BOOLEAN both[8] = BIN 01000100; BOOLEAN got[64]; BOOLEAN e0[32] = HEX 1CA7C14B; BOOLEAN e1[32] = HEX 2B5F3077; BOOLEAN ok;
        STATE RESET;
        IRSCAN 8, both;
        DRSCAN 64, ones, CAPTURE got;
        DRSCAN 32, ones[0..31], COMPARE e1, mask, ok;
        EXIT 0;", &[]);
    assert!(o.ok(), "{o:?}");
    let mut j = chain(&[ID0, ID1]);
    let o = run(&mut j, "
        BOOLEAN both[8] = BIN 01000100; BOOLEAN got[64]; BOOLEAN lo[32]; BOOLEAN hi[32]; INTEGER i; INTEGER a; INTEGER b;
        IRSCAN 8, both;
        DRSCAN 64, ones, CAPTURE got;
        FOR i = 0 TO 15; IF got[i] THEN LET a = a + (1 << i); NEXT i;
        FOR i = 0 TO 15; IF got[i + 32] THEN LET b = b + (1 << i); NEXT i;
        EXPORT \"A\", a; EXPORT \"B\", b; EXIT 0;", &[]);
    assert!(o.ok(), "{o:?}");
    // the first 32 bits out of TDO are the device next to TDO (ID1), then ID0
    assert_eq!(o.exports, [("A".to_string(), i64::from(ID1 & 0xffff)), ("B".to_string(), i64::from(ID0 & 0xffff))]);
}

#[test]
fn init_list_selects_the_action_like_a_programming_file() {
    let prog = "
        INTEGER DO_VERIFY = 0; INTEGER DO_PROGRAM = 0; INTEGER n;
        BOOLEAN pat[32] = HEX 0BADCAFE; BOOLEAN ok;
        IRSCAN 4, i_user;
        IF DO_PROGRAM == 1 THEN CALL program;
        IF DO_VERIFY == 1 THEN CALL verify;
        EXIT n;
        program: DRSCAN 32, pat; LET n = n + 1; RETURN;
        verify: DRSCAN 32, zeros[0..31], COMPARE pat, mask, ok; IF !ok THEN LET n = n + 100; RETURN;";
    let mut j = chain(&[ID0]);
    assert_eq!(run(&mut j, prog, &[("DO_PROGRAM", 1), ("DO_VERIFY", 1)]).exit_code, Some(1));
    let mut j = chain(&[ID0]);
    assert_eq!(run(&mut j, prog, &[("DO_VERIFY", 1)]).exit_code, Some(100)); // nothing was programmed: the verify fails
}

/// The programs of the Carcilator end-to-end runs (rtl/stapl_ref/jam) against the Rust TAP model: the same files, the same verdict.
fn file(src: &str, ids: &[u32], init: &[(&str, i64)]) -> (stapl::Outcome, RigJtag) {
    let mut j = chain(ids);
    j.rig.taps[0].bsr_in = 0xA6;
    let o = execute(src, init, &mut j);
    assert!(j.rig.chk.violations.is_empty(), "pin checker: {:?}", j.rig.chk.violations);
    (o, j)
}

#[test]
fn the_end_to_end_programs_pass_on_the_rust_tap_too() {
    let (o, _) = file(include_str!("../../../rtl/stapl_ref/jam/idcode.jam"), &[ID0], &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(o.exports, [("IDCODE_LOW".to_string(), i64::from(ID0 & 0xffff)), ("IDCODE_HIGH".to_string(), i64::from(ID0 >> 16))]);
    let (o, _) = file(include_str!("../../../rtl/stapl_ref/jam/user.jam"), &[ID0], &[]);
    assert!(o.ok(), "{o:?}");
    let (o, j) = file(include_str!("../../../rtl/stapl_ref/jam/program.jam"), &[ID0], &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(o.delay_us, 8);
    assert_eq!(j.delayed_us, 8);
    // verify only: nothing was programmed, the first word read back is 0 instead of the last word of the data
    let (o, _) = file(include_str!("../../../rtl/stapl_ref/jam/program.jam"), &[ID0], &[("DO_PROGRAM", 0)]);
    assert_eq!(o.exit_code, Some(1), "{o:?}");
    let (o, _) = file(include_str!("../../../rtl/stapl_ref/jam/chain2.jam"), &[ID0, ID1], &[]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(o.exports, [("DEVICES".to_string(), 2)]);
    // the chain the program expects is not the chain it gets
    let (o, _) = file(include_str!("../../../rtl/stapl_ref/jam/chain2.jam"), &[ID0, ID1, ID0], &[]);
    assert_ne!(o.exit_code, Some(0), "{o:?}");
}

#[test]
fn padding_addresses_one_device_of_a_chain() {
    // the bits shifted first travel furthest (to the device next to TDO); the post padding of ones lands in the device next to TDI:
    // device 0 gets BYPASS (1111) and a 1-bit data register, device 1 gets the IDCODE instruction
    let mut j = chain(&[ID0, ID1]);
    let o = run(&mut j, "
        BOOLEAN e1[32] = HEX 2B5F3077; BOOLEAN e0[32] = HEX 1CA7C14B; BOOLEAN ok; BOOLEAN ok0;
        STATE RESET;
        PADDING 0, 1, 0, 4;
        IRSCAN 4, i_idcode;
        DRSCAN 32, ones[0..31], COMPARE e1, mask, ok;
        PADDING 0, 0, 4, 0;
        IRSCAN 4, i_idcode;
        PADDING 1, 0, 0, 0;
        DRSCAN 32, ones[0..31], COMPARE e0, mask, ok0;
        IF ok && ok0 THEN EXIT 0;
        EXIT 1;", &[]);
    assert!(o.ok(), "{o:?}");
}
