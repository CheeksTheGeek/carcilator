// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Language coverage of the Jam player: every instruction, operator, data format and error of the spec (version 0.9) without hardware.

use stapl::{JamError, JamJtag, Outcome, check_crc, execute, get_note, get_notes};

/// A hardware stub: records the TMS / TDI clocks and returns TDO low.
#[derive(Default)]
struct Null {
    tms: Vec<bool>,
    tdi: Vec<bool>,
    delays: Vec<u64>,
}

impl JamJtag for Null {
    fn clocks(&mut self, seq: &[(bool, bool)]) -> Vec<bool> {
        self.tms.extend(seq.iter().map(|c| c.0));
        self.tdi.extend(seq.iter().map(|c| c.1));
        vec![false; seq.len()]
    }
    fn delay_us(&mut self, us: u64) {
        self.delays.push(us);
    }
}

fn run(src: &str) -> Outcome {
    execute(src, &[], &mut Null::default())
}

fn exit(src: &str) -> i32 {
    let o = run(src);
    assert_eq!(o.error, None, "{src}: error at line {}", o.error_line);
    o.exit_code.expect("no EXIT")
}

fn err(src: &str) -> JamError {
    run(src).error.unwrap_or_else(|| panic!("expected an error: {src}"))
}

#[test]
fn arithmetic_precedence_and_wrapping() {
    assert_eq!(exit("EXIT 2 + 3 * 4;"), 14);
    assert_eq!(exit("EXIT (2 + 3) * 4;"), 20);
    assert_eq!(exit("EXIT 20 - 3 - 2;"), 15);
    assert_eq!(exit("EXIT 7 / 2;"), 3);
    assert_eq!(exit("EXIT -7 / 2;"), -3);
    assert_eq!(exit("EXIT 7 % 4;"), 3);
    assert_eq!(exit("EXIT 1 << 4 + 1;"), 32); // + binds tighter than <<
    assert_eq!(exit("EXIT 256 >> 4;"), 16);
    assert_eq!(exit("EXIT 12 & 10;"), 8);
    assert_eq!(exit("EXIT 12 ^ 10;"), 6);
    assert_eq!(exit("EXIT 12 | 3;"), 15);
    assert_eq!(exit("EXIT 4 | 3 ^ 5 & 6;"), 7); // 5 & 6 = 4, 3 ^ 4 = 7, 4 | 7 = 7
    assert_eq!(exit("EXIT 8 | 3 ^ 5 & 6;"), 15);
    assert_eq!(exit("EXIT ~0;"), -1);
    assert_eq!(exit("EXIT -(3);"), -3);
    assert_eq!(exit("INTEGER x = 2147483647; LET x = x + 1; EXIT x;"), i32::MIN);
    assert_eq!(exit("EXIT -2147483648;"), i32::MIN);
}

#[test]
fn functions() {
    assert_eq!(exit("EXIT ABS(-9);"), 9);
    assert_eq!(exit("EXIT LOG2(8);"), 3);
    assert_eq!(exit("EXIT LOG2(9);"), 4); // rounded up
    assert_eq!(exit("EXIT FLOOR(LOG2(9));"), 3);
    assert_eq!(exit("EXIT SQRT(17);"), 4); // rounded down
    assert_eq!(exit("EXIT CEIL(SQRT(17));"), 5);
    assert_eq!(exit("EXIT CEIL(7 / 2);"), 4);
    assert_eq!(exit("EXIT FLOOR(7 / 2);"), 3);
    assert_eq!(exit("EXIT CEIL(8 / 2);"), 4);
    assert_eq!(exit("EXIT CEIL(-7 / 2);"), -3);
    assert_eq!(exit("EXIT FLOOR(-7 / 2);"), -4);
    assert_eq!(err("EXIT SQRT(-1);"), JamError::Range);
    assert_eq!(err("EXIT LOG2(0);"), JamError::Range);
}

#[test]
fn relational_and_boolean_operators() {
    let t = |c: &str| exit(&format!("INTEGER a = 5; INTEGER b = 7; BOOLEAN p = 1; BOOLEAN q = 0; IF {c} THEN EXIT 1; EXIT 0;"));
    assert_eq!(t("a < b"), 1);
    assert_eq!(t("a > b"), 0);
    assert_eq!(t("a <= 5"), 1);
    assert_eq!(t("a >= 6"), 0);
    assert_eq!(t("a == 5"), 1);
    assert_eq!(t("a != 5"), 0);
    assert_eq!(t("p && !q"), 1);
    assert_eq!(t("p && q"), 0);
    assert_eq!(t("q || p"), 1);
    assert_eq!(t("p == q"), 0);
    assert_eq!(t("p != q"), 1);
    assert_eq!(t("a < b && b < 10"), 1);
    assert_eq!(t("(a < b) == p"), 1);
    // && binds tighter than ||
    assert_eq!(t("p || q && q"), 1);
}

#[test]
fn integers_and_booleans_are_never_converted() {
    assert_eq!(err("INTEGER a = 3; BOOLEAN b = 1; IF a == b THEN EXIT 1; EXIT 0;"), JamError::Type);
    assert_eq!(err("INTEGER a = 3; IF a THEN EXIT 1; EXIT 0;"), JamError::Type);
    assert_eq!(err("BOOLEAN b = 1; LET b = b + 1; EXIT 0;"), JamError::Type);
    assert_eq!(err("INTEGER a = 3; BOOLEAN b = a; EXIT 0;"), JamError::Type);
    assert_eq!(err("BOOLEAN b = 5; EXIT 0;"), JamError::Type);
    // the literals 0 and 1 are either
    assert_eq!(exit("BOOLEAN b = 1; INTEGER a = 1; LET b = 0; LET a = 0; IF b == 0 THEN EXIT 7; EXIT 0;"), 7);
    // the only conversion is a relational operator
    assert_eq!(exit("INTEGER a = 3; BOOLEAN b = a > 1; IF b THEN EXIT 1; EXIT 0;"), 1);
}

#[test]
fn literal_limits_and_div_zero() {
    assert_eq!(err("EXIT 2147483648;"), JamError::Range);
    assert_eq!(err("EXIT 1 / 0;"), JamError::DivZero);
    assert_eq!(err("EXIT 1 % 0;"), JamError::DivZero);
    assert_eq!(err("EXIT 1 << 32;"), JamError::Range);
}

#[test]
fn case_insensitive_names_comments_and_rem() {
    assert_eq!(exit("integer Abc = 4; ' a comment ; with a semicolon\nLET aBC = ABC + 1;\nExit abc;"), 5);
    assert_eq!(exit("REM this ends here;\n EXIT 3;"), 3);
    assert_eq!(exit("REM two\nlines ' with a ; in a comment\n and a \"quoted ; string\" ; EXIT 4;"), 4);
    assert_eq!(exit("INTEGER x;\nx_1: LET x = 6; EXIT X;"), 6);
    assert_eq!(err("INTEGER 1abc; EXIT 0;"), JamError::Syntax);
    assert_eq!(err("INTEGER a_name_that_is_far_too_long_for_the_limit_of_32; EXIT 0;"), JamError::Syntax);
    assert_eq!(err("INTEGER idle; EXIT 0;"), JamError::Syntax); // a state name is reserved
    assert_eq!(err("INTEGER for; EXIT 0;"), JamError::Syntax);
}

#[test]
fn declarations() {
    assert_eq!(exit("INTEGER x; EXIT x;"), 0);
    assert_eq!(exit("INTEGER x = -32767; EXIT x;"), -32767);
    assert_eq!(exit("INTEGER x = 3; INTEGER y = x * 2; EXIT y;"), 6);
    assert_eq!(exit("INTEGER a[4] = 10, 20, 30, 40; EXIT a[2];"), 30);
    assert_eq!(exit("INTEGER a[3]; LET a[1] = 9; EXIT a[1] + a[0];"), 9);
    assert_eq!(err("INTEGER a[3] = 1, 2; EXIT 0;"), JamError::Size);
    assert_eq!(err("INTEGER x; INTEGER x; EXIT 0;"), JamError::Redeclared);
    assert_eq!(err("EXIT y;"), JamError::Undeclared);
    assert_eq!(err("INTEGER a[3]; EXIT a[3];"), JamError::Index);
    assert_eq!(err("INTEGER a[3]; EXIT a[-1];"), JamError::Index);
    assert_eq!(err("INTEGER a[3] = 1, 2, 3; LET a[0] = 5; EXIT 0;"), JamError::ReadOnly);
    assert_eq!(err("BOOLEAN a[3] = BIN 101; LET a[0] = 0; EXIT 0;"), JamError::ReadOnly);
    assert_eq!(exit("BOOLEAN a[3]; LET a[1] = 1; IF a[1] THEN EXIT 5; EXIT 0;"), 5);
    assert_eq!(exit("INTEGER n = 4; BOOLEAN a[n * 2]; LET a[7] = 1; IF a[7] == 1 THEN EXIT 8; EXIT 0;"), 8);
    assert_eq!(exit("BOOLEAN a[4] = 1, 0, 1, 1; IF a[2] THEN EXIT 6; EXIT 0;"), 6);
}

#[test]
fn array_formats_bin_hex_rlc_aca() {
    // BIN: the first character is element 0
    assert_eq!(exit("BOOLEAN a[4] = BIN 0100; IF a[1] THEN EXIT 1; EXIT 0;"), 1);
    assert_eq!(exit("BOOLEAN a[4] = BIN 0100; IF a[0] THEN EXIT 1; EXIT 0;"), 0);
    // HEX: the last digit holds elements 0-3
    assert_eq!(exit("BOOLEAN a[8] = HEX 5A; IF a[1] && a[3] && a[4] && a[6] && !a[0] && !a[2] THEN EXIT 1; EXIT 0;"), 1);
    assert_eq!(err("BOOLEAN a[8] = HEX 5; EXIT 0;"), JamError::Size);
    assert_eq!(err("BOOLEAN a[4] = BIN 01; EXIT 0;"), JamError::Size);
    // RLC example of the spec: 170 ones then 86 random bits
    assert_eq!(exit("BOOLEAN v[256] = RLC J2gR1My@x_Vl@NpvTs@h2; IF v[0] && v[169] THEN EXIT 1; EXIT 0;"), 1);
    assert_eq!(err("BOOLEAN v[255] = RLC J2gR1My@x_Vl@NpvTs@h2; EXIT 0;"), JamError::Size);
    // constant zero block of 12 bits: ID 'B' = 010 0 0 001? A = count 1: 'A' + ... (type 0, value 0, 1 count char), count char 'C' = 12
    assert_eq!(exit("BOOLEAN v[12] = RLC AC; IF v[0] || v[11] THEN EXIT 1; EXIT 0;"), 0);
    // a constant-one block ('I' = value 1, 1 count char) of 6 bits, then a random block ('Q' = type 1, 1 count char) of 6 bits = 0b101010
    assert_eq!(exit("BOOLEAN v[12] = RLC I6Q6g; IF v[5] && !v[6] && v[7] && !v[8] && v[9] && !v[10] THEN EXIT 1; EXIT 0;"), 1);
    // ACA: Table 3 of the spec ("abcdefabcdefghijkldefabc", 24 bytes) packed six bits per character, LSB first
    let aca = aca_text(&[0x18, 0, 0, 0, 0xC2, 0xC4, 0xC6, 0x90, 0x95, 0x99, 0xB5, 0x81, 0x33, 0xB4, 0x34, 0x6A, 0x6B, 0x6C, 0x9F, 0x01]);
    // element 0 is bit 0 of 'a' = 0x61: a[0]=1, a[1..5]=0, a[5]=1, a[6]=1, a[7]=0
    let src = format!("BOOLEAN d[192] = ACA {aca}; IF d[0] && !d[1] && d[5] && d[6] && !d[7] THEN EXIT 1; EXIT 0;");
    assert_eq!(exit(&src), 1);
}

fn aca_text(bytes: &[u8]) -> String {
    const ALPHA: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_@";
    let (mut acc, mut nb, mut s) = (0u32, 0, String::new());
    for &b in bytes {
        acc |= u32::from(b) << nb;
        nb += 8;
        while nb >= 6 {
            s.push(ALPHA[(acc & 63) as usize] as char);
            acc >>= 6;
            nb -= 6;
        }
    }
    if nb > 0 {
        s.push(ALPHA[acc as usize] as char);
    }
    s
}

#[test]
fn initialisation_list_overrides_scalars() {
    let mut j = Null::default();
    let o = execute("INTEGER DO_PROGRAM = 0; BOOLEAN do_verify = 1; INTEGER other = 4; EXIT DO_PROGRAM * 10 + other;", &[("do_program", 3)], &mut j);
    assert_eq!(o.exit_code, Some(34));
    let o = execute("BOOLEAN do_verify = 1; IF do_verify THEN EXIT 1; EXIT 0;", &[("DO_VERIFY", 0)], &mut j);
    assert_eq!(o.exit_code, Some(0));
    let o = execute("BOOLEAN b; EXIT 0;", &[("B", 2)], &mut j);
    assert_eq!(o.error, Some(JamError::Range));
}

#[test]
fn control_flow_goto_call_return() {
    assert_eq!(exit("GOTO skip; EXIT 1; skip: EXIT 2;"), 2); // forward
    assert_eq!(exit("INTEGER n; again: LET n = n + 1; IF n < 5 THEN GOTO again; EXIT n;"), 5); // backward
    assert_eq!(exit("CALL f; EXIT 9; f: PRINT \"in f\"; RETURN;"), 9);
    assert_eq!(exit("INTEGER n; CALL a; EXIT n; a: LET n = n + 1; CALL b; RETURN; b: LET n = n + 10; RETURN;"), 11);
    assert_eq!(exit("INTEGER n; CALL f; CALL f; EXIT n; f: LET n = n + 1; IF n == 1 THEN RETURN; LET n = n + 100; RETURN;"), 102);
    assert_eq!(err("RETURN;"), JamError::Stack);
    assert_eq!(err("GOTO nowhere; EXIT 0;"), JamError::Label);
    assert_eq!(err("a: EXIT 0; a: EXIT 1;"), JamError::Label);
    assert_eq!(err("PUSH 1; RETURN;"), JamError::Stack);
    // the program must end with EXIT
    assert_eq!(err("INTEGER x;"), JamError::NoExit);
    // the statement after EXIT is never reached
    assert_eq!(exit("EXIT 0; EXIT 1;"), 0);
}

#[test]
fn for_next() {
    assert_eq!(exit("INTEGER i; INTEGER s; FOR i = 1 TO 10; LET s = s + i; NEXT i; EXIT s;"), 55);
    assert_eq!(exit("INTEGER i; INTEGER s; FOR i = 0 TO 10 STEP 5; LET s = s + 1; NEXT i; EXIT s;"), 3);
    assert_eq!(exit("INTEGER i; INTEGER s; FOR i = 10 TO 1 STEP -3; LET s = s + i; NEXT i; EXIT s;"), 10 + 7 + 4 + 1);
    assert_eq!(exit("INTEGER i; INTEGER j; INTEGER s; FOR i = 1 TO 3; FOR j = 1 TO 4; LET s = s + 1; NEXT j; NEXT i; EXIT s;"), 12);
    // the terminal value is an expression, evaluated again at NEXT
    assert_eq!(exit("INTEGER i; INTEGER m = 3; INTEGER s; FOR i = 1 TO m; LET s = s + 1; IF i == 2 THEN LET m = 5; NEXT i; EXIT s;"), 5);
    // the body runs once even when the start is past the end (the check is at NEXT)
    assert_eq!(exit("INTEGER i; INTEGER s; FOR i = 5 TO 1; LET s = s + 1; NEXT i; EXIT s;"), 1);
    assert_eq!(err("INTEGER i; FOR i = 1 TO 3; NEXT j; EXIT 0;"), JamError::Stack);
    assert_eq!(err("INTEGER i; INTEGER j; FOR i = 1 TO 3; NEXT j; EXIT 0;"), JamError::Stack);
    assert_eq!(err("INTEGER i; NEXT i; EXIT 0;"), JamError::Stack);
    assert_eq!(err("INTEGER i; FOR i = 1 TO 3 STEP 0; NEXT i; EXIT 0;"), JamError::Range);
    assert_eq!(err("BOOLEAN i; FOR i = 1 TO 3; NEXT i; EXIT 0;"), JamError::Type);
}

#[test]
fn push_pop_and_if() {
    assert_eq!(exit("INTEGER a; PUSH 3 + 2; POP a; EXIT a;"), 5);
    assert_eq!(exit("BOOLEAN b; PUSH 3 > 2; POP b; IF b THEN EXIT 1; EXIT 0;"), 1);
    assert_eq!(err("BOOLEAN b; PUSH 5; POP b; EXIT 0;"), JamError::Range);
    assert_eq!(err("INTEGER a; POP a; EXIT 0;"), JamError::Stack);
    assert_eq!(exit("INTEGER a; PUSH 1; PUSH 2; POP a; EXIT a;"), 2);
    assert_eq!(exit("INTEGER a = 3; IF a == 3 THEN LET a = 9; EXIT a;"), 9);
    assert_eq!(exit("INTEGER a = 3; IF a == 4 THEN LET a = 9; EXIT a;"), 3);
    assert_eq!(exit("IF 1 == 1 THEN CALL f; EXIT 4; f: RETURN;"), 4);
    assert_eq!(exit("IF 2 > 1 THEN EXIT 6; EXIT 7;"), 6);
}

#[test]
fn print_export_and_exit() {
    let o = run("INTEGER a = 65; PRINT \"a is \", a, \" = \", CHR$(a), \"!\"; EXPORT \"Percent done\", (a * 100) / 130; EXIT 3;");
    assert_eq!(o.messages, ["a is 65 = A!"]);
    assert_eq!(o.exports, [("Percent done".to_string(), 50)]);
    assert_eq!(o.exit_code, Some(3));
    assert!(!o.ok());
    assert!(run("EXIT 0;").ok());
    let o = run("PRINT \"one\";\nPRINT \"two\", 1 + 1;\nEXIT 0;");
    assert_eq!(o.messages, ["one", "two2"]);
    // a Boolean prints as 0 / 1
    assert_eq!(run("BOOLEAN b = 1; PRINT b; EXIT 0;").messages, ["1"]);
}

#[test]
fn errors_report_their_line() {
    let o = run("INTEGER a;\n\nLET a = 1 / 0;\nEXIT 0;");
    assert_eq!(o.error, Some(JamError::DivZero));
    assert_eq!(o.error_line, 3);
    assert_eq!(o.exit_code, None);
    assert_eq!(run("EXIT 0").error, Some(JamError::Syntax)); // no terminating semicolon
    assert_eq!(err("PRINT \"open;"), JamError::Syntax);
    assert_eq!(err("FOO 1;"), JamError::Syntax);
}

#[test]
fn step_limit_stops_an_endless_loop() {
    let mut j = Null::default();
    let o = stapl::execute_with("l: GOTO l;", &[], &mut j, stapl::Config { step_limit: 1000 });
    assert_eq!(o.error, Some(JamError::StepLimit));
}

#[test]
fn notes_and_crc() {
    let src = "NOTE DEVICE \"EPM7128S\";\nNOTE date 5/19/97;\nNOTE \"CREATOR\" \"A tool; v1.0\";\nEXIT 0;\n";
    let n = get_notes(src).unwrap();
    assert_eq!(n.len(), 3);
    assert_eq!(get_note(src, "device").as_deref(), Some("EPM7128S"));
    assert_eq!(get_note(src, "DATE").as_deref(), Some("5/19/97"));
    assert_eq!(get_note(src, "creator").as_deref(), Some("A tool; v1.0"));
    assert_eq!(get_note(src, "TITLE"), None);
    // NOTE has no effect on execution
    assert_eq!(exit(src), 0);
    // a CRC statement: the CRC is of everything before it, carriage returns excluded
    let body = "EXIT 0;\n";
    let (none, crc) = check_crc(body).unwrap();
    assert_eq!(none, None);
    let with = format!("{body}CRC {crc:04X};\n");
    assert_eq!(check_crc(&with).unwrap(), (Some(crc), crc));
    let bad = format!("{body}CRC {:04X};\n", crc ^ 1);
    let (e, a) = check_crc(&bad).unwrap();
    assert_ne!(e, Some(a));
    let dos = with.replace('\n', "\r\n");
    assert_eq!(check_crc(&dos).unwrap().1, crc);
    // executing a CRC statement is an error
    assert_eq!(err("CRC 1234; EXIT 0;"), JamError::CrcStatement);
}

fn tms_of(src: &str) -> Vec<bool> {
    let mut j = Null::default();
    let o = execute(src, &[], &mut j);
    assert_eq!(o.error, None, "{src}");
    strip_sync(j.tms)
}

/// The first use of the TAP forces Test-Logic-Reset with five TMS-high clocks (the state at the start of a program is unknown).
fn strip_sync(tms: Vec<bool>) -> Vec<bool> {
    assert!(tms.len() >= 5 && tms[..5].iter().all(|&t| t), "no initial reset: {tms:?}");
    tms[5..].to_vec()
}

fn bits(s: &str) -> Vec<bool> {
    s.chars().map(|c| c == '1').collect()
}

#[test]
fn state_paths_follow_table_14() {
    // RESET -> RESET: one TCK with TMS=1; RESET -> IDLE: 0
    assert_eq!(tms_of("STATE RESET; EXIT 0;"), bits(""));
    assert_eq!(tms_of("STATE IDLE; EXIT 0;"), bits("0"));
    // RESET -> DRPAUSE: IDLE, DRSELECT, DRCAPTURE, DREXIT1, DRPAUSE
    assert_eq!(tms_of("STATE DRPAUSE; EXIT 0;"), bits("01010"));
    assert_eq!(tms_of("STATE IRPAUSE; EXIT 0;"), bits("011010"));
    // IDLE -> RESET: three TMS=1
    assert_eq!(tms_of("STATE IDLE; STATE RESET; EXIT 0;"), bits("0111"));
    // IDLE -> IDLE: one TCK with TMS=0
    assert_eq!(tms_of("STATE IDLE; STATE IDLE; EXIT 0;"), bits("00"));
    // DRPAUSE -> IDLE, DRPAUSE -> DRPAUSE
    assert_eq!(tms_of("STATE DRPAUSE; STATE IDLE; EXIT 0;"), bits("01010110"));
    assert_eq!(tms_of("STATE DRPAUSE; STATE DRPAUSE; EXIT 0;"), bits("010100"));
    // DRPAUSE -> IRPAUSE: DREXIT2, DRUPDATE, DRSELECT, IRSELECT, IRCAPTURE, IREXIT1, IRPAUSE
    assert_eq!(tms_of("STATE DRPAUSE; STATE IRPAUSE; EXIT 0;"), bits("010101111010"));
    // IRPAUSE -> DRPAUSE
    assert_eq!(tms_of("STATE IRPAUSE; STATE DRPAUSE; EXIT 0;").len(), 6 + 6);
    // an explicit path: every state is one TMS step
    assert_eq!(tms_of("STATE IDLE DRSELECT IRSELECT IRCAPTURE IRSHIFT IREXIT1 IRUPDATE IDLE; EXIT 0;"), bits("01100110"));
    assert_eq!(err("STATE IDLE IRSHIFT; EXIT 0;"), JamError::State);
}

#[test]
fn wait_cycles_usec_and_end_state() {
    let mut j = Null::default();
    let o = execute("STATE IDLE; WAIT 3 CYCLES, 10000 USEC; EXIT 0;", &[], &mut j);
    assert!(o.ok());
    assert_eq!(strip_sync(j.tms.clone()), bits("0000"));
    assert_eq!(j.delays, [10000]);
    // WAIT DRPAUSE, 10 CYCLES: go to DRPAUSE, wait, then the (default IDLE) end state
    let t = tms_of("WAIT DRPAUSE, 4 CYCLES; EXIT 0;");
    assert_eq!(&t[..5], &bits("01010")[..]);
    assert_eq!(&t[5..9], &bits("0000")[..]);
    assert_eq!(&t[9..], &bits("110")[..]); // DREXIT2, DRUPDATE, IDLE
    // WAIT 10 CYCLES, DRSELECT: cycles in IDLE, then DRSELECT
    let t = tms_of("STATE IDLE; WAIT 2 CYCLES, DRSELECT; EXIT 0;");
    assert_eq!(t, bits("0001"));
    // cycles and time in order of appearance
    let mut j = Null::default();
    execute("WAIT 1 USEC, 2 CYCLES, 3 USEC; EXIT 0;", &[], &mut j);
    assert_eq!(j.delays, [1, 3]);
    // a wait state must be stable
    assert_eq!(err("WAIT DRSHIFT, 1 CYCLES; EXIT 0;"), JamError::State);
}

#[test]
fn scan_clocking_padding_and_stop_states() {
    // IRSCAN of 4 bits from reset: IDLE, DRSELECT, IRSELECT, IRCAPTURE, then 4 shift clocks (last with TMS=1), update, idle
    let mut j = Null::default();
    let o = execute("BOOLEAN i[4] = BIN 1010; IRSCAN 4, i; EXIT 0;", &[], &mut j);
    assert!(o.ok());
    assert_eq!(strip_sync(j.tms.clone()), bits("01100000110"));
    assert_eq!(&j.tdi[10..14], &bits("1010")[..]); // element 0 first
    // IRSTOP IRPAUSE parks in Pause-IR (Exit1 -> Pause: TMS=0)
    let mut j = Null::default();
    execute("BOOLEAN i[2] = BIN 11; IRSTOP IRPAUSE; IRSCAN 2, i; EXIT 0;", &[], &mut j);
    assert_eq!(&j.tms[j.tms.len() - 1..], &bits("0")[..]);
    assert_eq!(j.tms.len(), 5 + 5 + 2 + 1);
    // DRSTOP RESET parks in Test-Logic-Reset
    let mut j = Null::default();
    execute("BOOLEAN d[2] = BIN 11; DRSTOP RESET; DRSCAN 2, d; EXIT 0;", &[], &mut j);
    assert_eq!(&j.tms[j.tms.len() - 4..], &bits("1111")[..]);
    // PADDING 1, 2, 3, 4: ones before and after
    let mut j = Null::default();
    execute("BOOLEAN d[2] = BIN 00; PADDING 1, 2, 3, 4; DRSCAN 2, d; EXIT 0;", &[], &mut j);
    assert_eq!(&j.tdi[9..14], &bits("10011")[..]); // after IDLE, DRSELECT, DRCAPTURE, DRSHIFT entry: pre (1), data (00), post (11)
    let mut j = Null::default();
    execute("BOOLEAN i[1] = BIN 0; PADDING 0, 0, 3, 4; IRSCAN 1, i; EXIT 0;", &[], &mut j);
    assert_eq!(&j.tdi[10..18], &bits("11101111")[..]);
    assert_eq!(err("PADDING -1, 0, 0, 0; EXIT 0;"), JamError::Range);
    // the end state must be one of IDLE, RESET, DRPAUSE, IRPAUSE
    assert_eq!(err("DRSTOP DRSHIFT; EXIT 0;"), JamError::State);
}

#[test]
fn scan_argument_checks() {
    assert_eq!(err("BOOLEAN d[4]; IRSCAN 5, d; EXIT 0;"), JamError::Size);
    assert_eq!(err("BOOLEAN d[4]; IRSCAN 0, d; EXIT 0;"), JamError::Size);
    assert_eq!(err("INTEGER d[4]; IRSCAN 4, d; EXIT 0;"), JamError::Type);
    assert_eq!(err("IRSCAN 4, nothere; EXIT 0;"), JamError::Undeclared);
    assert_eq!(exit("BOOLEAN d[8]; IRSCAN 4, d[2..5]; EXIT 0;"), 0);
    assert_eq!(exit("BOOLEAN d[8]; IRSCAN 4, d[5..2]; EXIT 0;"), 0);
    assert_eq!(err("BOOLEAN d[8]; IRSCAN 4, d[2..8]; EXIT 0;"), JamError::Index);
    assert_eq!(err("BOOLEAN d[8]; IRSCAN 5, d[2..5]; EXIT 0;"), JamError::Size);
    // a hexadecimal literal beginning with a digit
    assert_eq!(exit("IRSCAN 8, 0FF; EXIT 0;"), 0);
    assert_eq!(exit("IRSCAN 12, 0FF; EXIT 0;"), 0);
    assert_eq!(err("IRSCAN 16, 0FF; EXIT 0;"), JamError::Size);
    // CAPTURE needs a writable array; COMPARE needs a Boolean result variable
    assert_eq!(err("BOOLEAN d[4] = BIN 0000; DRSCAN 4, d, CAPTURE d; EXIT 0;"), JamError::ReadOnly);
    assert_eq!(err("BOOLEAN d[4]; INTEGER r; DRSCAN 4, d, COMPARE d, d, r; EXIT 0;"), JamError::Type);
    assert_eq!(err("BOOLEAN d[4]; DRSCAN 4, d, SOMETHING d; EXIT 0;"), JamError::Syntax);
}

#[test]
fn compare_with_mask_sets_the_result() {
    // the stub returns TDO = 0, so the captured data is all zeros
    let t = |cmp: &str, mask: &str| exit(&format!("BOOLEAN o[4]; BOOLEAN c[4] = BIN {cmp}; BOOLEAN m[4] = BIN {mask}; BOOLEAN r; DRSCAN 4, o, COMPARE c, m, r; IF r THEN EXIT 1; EXIT 0;"));
    assert_eq!(t("0000", "1111"), 1);
    assert_eq!(t("0100", "1111"), 0);
    assert_eq!(t("0100", "1011"), 1); // the differing bit is masked out
    assert_eq!(t("1111", "0000"), 1);
}
