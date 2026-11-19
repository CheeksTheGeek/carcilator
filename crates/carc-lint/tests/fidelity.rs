// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! End-to-end checks of the lint hook: source text in, Verilator-format diagnostics out.
//! Each expected result was confirmed against the reference Verilator 5.053.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static SEQ: AtomicU32 = AtomicU32::new(0);

use carc_options::options::Options;
use carc_util::Diag;

/// Lint `src` as a one-file design (`--lint-only`, plus `extra` flags); returns the output text.
fn lint(name: &str, src: &str, extra: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "carc-lint-test-{name}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.v");
    fs::write(&file, src).unwrap();
    let mut argv: Vec<String> = vec!["--lint-only".into()];
    argv.extend(extra.split_whitespace().map(str::to_string));
    argv.push(file.to_string_lossy().into_owned());
    let opts = Options::parse(&argv).unwrap_or_else(|e| panic!("option parse failed: {e}"));
    let mut diag = Diag::new_buffered();
    let _ = carc_front::compile_with_filter(
        &opts,
        &mut diag,
        Some(&mut carc_lint::hook),
        Some(&mut carc_lint::filter),
    );
    let out = diag.take_output();
    let _ = fs::remove_dir_all(&dir);
    out
}

fn codes(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.strip_prefix("%Warning-"))
        .filter_map(|l| l.split(':').next())
        .map(str::to_string)
        .collect()
}

fn has(src: &str, code: &str) -> bool {
    codes(&lint(
        "fid",
        src,
        "-Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN",
    ))
    .iter()
    .any(|c| c == code)
}

fn case_module(body: &str) -> String {
    format!(
        "module t(input logic [1:0] in, output logic [1:0] o);\n always_comb begin\n o = 0;\n {body}\n end\nendmodule\n"
    )
}

#[test]
fn caseoverlap_between_items_warns() {
    // V3Case.cpp:405-444: `2'b00` is already claimed by `2'b0?`.
    assert!(has(
        &case_module("casez (in) 2'b0?: o = 1; 2'b00: o = 2; default: o = 3; endcase"),
        "CASEOVERLAP"
    ));
}

#[test]
fn caseoverlap_within_one_item_is_legal() {
    // V3Case.cpp:400: "If it's within the same CaseItem, it is legal".
    let m = "module t(input logic [1:0] in, output logic [1:0] o);\n localparam logic [1:0] A = 2'b0?;\n localparam logic [1:0] B = 2'b0?;\n always_comb begin\n o = 0;\n unique casez (in) A, B: o = 1; 2'b1?: o = 2; default: o = 3; endcase\n end\nendmodule\n";
    assert!(!has(m, "CASEOVERLAP"));
}

#[test]
fn caseoverlap_disjoint_items_are_clean() {
    assert!(!has(
        &case_module("casez (in) 2'b0?: o = 1; 2'b1?: o = 2; endcase"),
        "CASEOVERLAP"
    ));
}

#[test]
fn caseoverlap_priority_only_when_item_adds_nothing() {
    // V3Case.cpp:410-421: a priority item is ignored only if every value is already taken.
    assert!(!has(
        &case_module("priority casez (in) 2'b0?: o = 1; 2'b?0: o = 2; default: o = 3; endcase"),
        "CASEOVERLAP"
    ));
    assert!(has(
        &case_module("priority casez (in) 2'b0?: o = 1; 2'b00: o = 2; default: o = 3; endcase"),
        "CASEOVERLAP"
    ));
}

#[test]
fn caseoverlap_not_checked_above_16_bits() {
    // V3Case.cpp:626 CASE_DETAILS_MAX_WIDTH.
    let m = "module t(input logic [19:0] in, output logic o);\n always_comb begin\n o = 0;\n casez (in) 20'b1???????????????????: o = 1; 20'b11??????????????????: o = 0; default: o = 0; endcase\n end\nendmodule\n";
    assert!(!has(m, "CASEOVERLAP"));
}

#[test]
fn unique_enum_case_checks_enum_patterns_not_all_values() {
    // V3Case.cpp:293 checkExhaustiveEnum: wildcard enum items are matched as patterns, and the
    // declared enum type counts even when the items are plain integers.
    let m = "module t;\n enum logic [1:0] { S00='b00, S01='b01, S10='b10, S0X=2'b0?, SX0=2'b?0 } st;\n int v = 0;\n initial begin\n unique case (st) 2'd0: $stop; 2'd1: v++; 2'd2: $stop; endcase\n end\nendmodule\n";
    assert!(!has(m, "CASEINCOMPLETE"));
    let bad = "module t;\n enum logic [1:0] { S00='b00, S01='b01, S10='b10 } st;\n int v = 0;\n initial begin\n unique case (st) 2'd0: $stop; 2'd1: v++; endcase\n end\nendmodule\n";
    assert!(has(bad, "CASEINCOMPLETE"));
}

fn cmp(expr: &str) -> Vec<String> {
    let src = format!(
        "module t(input logic [7:0] x, input logic signed [7:0] s, output logic o);\n initial begin\n o = {expr};\n end\nendmodule\n"
    );
    codes(&lint(
        "cmp",
        &src,
        "-Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN -Wno-WIDTH",
    ))
}

#[test]
fn cmpconst_only_for_all_ones_at_equal_width() {
    // V3Const.cpp:4454-4457 replaceNumLimited.
    // A signed operand against an unsigned constant is still an unsigned compare.
    for e in [
        "x > 8'hff",
        "x <= 8'hff",
        "8'hff < x",
        "8'hff >= x",
        "s > 8'hff",
    ] {
        assert_eq!(cmp(e), ["CMPCONST"], "{e}");
    }
    for e in [
        "x < 8'hff",
        "x >= 8'hff",
        "x >= 334",
        "x < 365",
        "x != x",
        "s > 8'sh7f",
    ] {
        assert!(!cmp(e).iter().any(|c| c == "CMPCONST"), "{e}");
    }
}

#[test]
fn unsigned_compare_against_zero() {
    // V3Const.cpp:4450-4453 replaceNumSigned: only unsigned compares.
    for e in ["x < 0", "x >= 0", "0 > x", "0 <= x"] {
        assert_eq!(cmp(e), ["UNSIGNED"], "{e}");
    }
    for e in ["x > 0", "0 < x", "s < 0", "s >= 0"] {
        assert!(cmp(e).is_empty(), "{e}");
    }
}

fn assign(decl: &str, stmt: &str) -> Vec<String> {
    let src = format!(
        "module t(input logic clk);\n logic [3:0] c; logic [7:0] b; integer i; int j; {decl}\n always @(posedge clk) begin\n {stmt}\n end\nendmodule\n"
    );
    codes(&lint(
        "asg",
        &src,
        "-Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN -Wno-MULTIDRIVEN",
    ))
}

#[test]
fn unsized_arithmetic_only_warns_when_widthmin_exceeds_target() {
    // V3Width.cpp:9475 widthBad: `c + 1` is an unsized 32-bit value whose widthMin is 4.
    for s in [
        "c <= c + 1;",
        "c <= 15;",
        "b <= c * 3;",
        "b <= clk ? 3 : 200;",
        "c <= clk ? 7 : c;",
        "c <= 'd10;",
    ] {
        assert!(assign("", s).is_empty(), "{s}");
    }
    for s in [
        "c <= 16;",
        "b <= clk ? 3 : 300;",
        "c <= i;",
        "c <= j;",
        "c <= b;",
    ] {
        assert_eq!(assign("", s), ["WIDTHTRUNC"], "{s}");
    }
}

#[test]
fn typeless_parameter_is_an_unsized_constant() {
    // A parameter without a type is an AstConst with widthMin = bits of its value.
    assert!(assign("parameter P = 5;", "c <= P;").is_empty());
    assert_eq!(assign("parameter P = 300;", "c <= P;"), ["WIDTHTRUNC"]);
}

#[test]
fn unsized_system_function_results_do_not_warn() {
    // $fgetc and friends have a Verilator type whose widthMin is 1.
    assert!(assign("integer f;", "b <= $fgetc(f);").is_empty());
    assert_eq!(assign("", "b <= $urandom;"), ["WIDTHTRUNC"]);
}

#[test]
fn unused_regexp_and_inout_ports_are_not_reported() {
    // V3Undriven.cpp:229 unusedMatch (default `*unused*`), :525-531 inout.
    let m = |decl: &str| {
        let src = format!("module t(inout wire io);\n {decl}\nendmodule\n");
        codes(&lint(
            "unused",
            &src,
            "-Wall -Wno-DECLFILENAME -Wno-PINCONNECTEMPTY",
        ))
    };
    assert!(m("wire other;").iter().any(|c| c == "UNUSEDSIGNAL"));
    assert!(!m("wire _unused_ok;").iter().any(|c| c == "UNUSEDSIGNAL"));
    assert!(
        !m("wire pub /*verilator public*/;")
            .iter()
            .any(|c| c == "UNUSEDSIGNAL")
    );
    // The inout port `io` itself is never reported.
    assert!(!m("").iter().any(|c| c == "UNDRIVEN" || c == "UNUSEDSIGNAL"));
}

#[test]
fn sized_constants_are_width_checked_even_when_the_value_fits() {
    // slang accepts `c <= 32'd3` (the value fits); Verilator's widthBad compares widths only.
    assert_eq!(assign("", "c <= 32'd3;"), ["WIDTHTRUNC"]);
    assert_eq!(assign("", "c <= 8'd3;"), ["WIDTHTRUNC"]);
    assert_eq!(assign("", "b <= 1'b1;"), ["WIDTHEXPAND"]);
    assert_eq!(
        assign("localparam bit [3:0] S = 3;", "b <= S;"),
        ["WIDTHEXPAND"]
    );
    assert_eq!(assign("localparam int Q = 5;", "c <= Q;"), ["WIDTHTRUNC"]);
    // Same width, unsized literals, unbased fills, strings and typeless parameters are clean.
    for s in ["c <= 4'd3;", "b <= 1;", "b <= '1;", "b <= \"a\";"] {
        assert!(assign("", s).is_empty(), "{s}");
    }
    assert!(assign("localparam P = 5;", "b <= P;").is_empty());
}

fn expr_codes(decl: &str, rhs: &str) -> Vec<String> {
    let src = format!(
        "module t(input logic [7:0] a, output wire [63:0] o);\n localparam U = 10; localparam int S = 10;\n {decl}\n assign o = {rhs};\nendmodule\n"
    );
    codes(&lint(
        "cc",
        &src,
        // LRM 11.4.12 makes an unsized concat operand an error by default; Verilator's warning is the compat behaviour
        "--verilator-compat -Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN -Wno-WIDTH",
    ))
}

#[test]
fn unsized_operands_in_concatenation_and_replication() {
    // V3Width.cpp:851 / :1080: an operand with widthMin != width makes the concat unsized.
    assert_eq!(expr_codes("", "{a, 5}"), ["WIDTHCONCAT"]);
    assert_eq!(expr_codes("", "{a, U}"), ["WIDTHCONCAT"]);
    assert_eq!(expr_codes("", "{4{U}}"), ["WIDTHCONCAT"]);
    assert!(expr_codes("", "{a, S}").is_empty());
    assert!(expr_codes("", "{a, 24'd5}").is_empty());
    assert!(expr_codes("", "{4{a}}").is_empty());
}

#[test]
fn replication_limit_counts_written_and_filled_replications() {
    // V3Number.cpp:1714 opRepl.
    assert_eq!(
        expr_codes("wire [20000:0] b = {10000{1'b1}};", "0"),
        ["WIDTHCONCAT"]
    );
    assert_eq!(expr_codes("wire [20000:0] b = '1;", "0"), ["WIDTHCONCAT"]);
    assert!(expr_codes("wire [8000:0] b = {8000{1'b1}};", "0").is_empty());
}

#[test]
fn constant_false_loop_condition_is_unusedloop() {
    // V3Const.cpp:4161.
    let l = |body: &str| {
        let src = format!("module t;\n logic x;\n initial begin\n {body}\n end\nendmodule\n");
        codes(&lint(
            "loop",
            &src,
            "-Wall -Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN",
        ))
    };
    assert_eq!(l("while (0) x = 1;"), ["UNUSEDLOOP"]);
    assert_eq!(l("for (int i = 0; 0; i++) x = 1;"), ["UNUSEDLOOP"]);
    assert!(l("while (x) x = 0;").is_empty());
    assert!(l("for (int i = 0; i < 2; i++) x = 1;").is_empty());
}

#[test]
fn procedural_write_to_initialised_variable_is_procassinit() {
    // V3Undriven.cpp:239: only a write inside an `always` counts.
    let p = |body: &str| {
        let src = format!("module t(input clk);\n logic x = 1;\n {body}\nendmodule\n");
        codes(&lint(
            "pai",
            &src,
            "-Wall -Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN",
        ))
    };
    assert_eq!(p("always @(posedge clk) x <= 0;"), ["PROCASSINIT"]);
    assert!(p("initial x = 0;").is_empty());
}

#[test]
fn string_plus_is_an_error() {
    // V3Width.cpp: `Operator ADD is not legal on string data types`.
    let src = "module t;\n string s;\n initial s = s + s;\nendmodule\n";
    let out = lint("str", src, "-Wno-DECLFILENAME");
    assert!(out.contains("%Error: ") && out.contains("Operator ADD is not legal on string"));
}

/// A sized constant whose value changes (`wire [3:0] foo = 6'h2e`) gets one WIDTHTRUNC, like
/// Verilator's single "Operator ASSIGNW expects 4 bits" (t_flag_werror_bad1), not two.
#[test]
fn value_changing_constant_warns_once() {
    let out = lint(
        "once",
        "module t;\n  wire [3:0] foo = 6'h2e;\nendmodule\n",
        "-Wno-DECLFILENAME -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN",
    );
    let n = codes(&out).iter().filter(|c| *c == "WIDTHTRUNC").count();
    assert_eq!(n, 1, "{out}");
}
