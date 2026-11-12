// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tests for `carc_front::compile` and the slang -> Verilator diagnostic routing.
//!
//! Every test runs inside a private scratch directory made the process's working
//! directory (include resolution and file names are CWD-relative), so the tests
//! serialise on one lock.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use carc_front::compile;
use carc_options::options::Options;
use carc_util::Diag;

static CWD_LOCK: Mutex<()> = Mutex::new(());

/// A scratch directory, entered for the test's duration and removed on drop.
struct Sandbox {
    dir: PathBuf,
    old: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let guard = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::current_dir().unwrap();
        let mut dir = std::env::temp_dir();
        dir.push(format!("carc-front-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        std::env::set_current_dir(&dir).unwrap();
        Sandbox {
            dir,
            old,
            _guard: guard,
        }
    }
    fn write(&self, rel: &str, text: &str) {
        let p = self.dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.old);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Parse `args`, compile, and return the design plus the captured diagnostic text.
fn run(args: &str) -> (Option<sv_lang::Design>, Diag, String) {
    let argv: Vec<String> = args.split_whitespace().map(str::to_string).collect();
    let opts = Options::parse(&argv).unwrap_or_else(|e| panic!("option parse failed: {e}"));
    let mut diag = Diag::new_buffered();
    let design = compile(&opts, &mut diag);
    let out = diag.take_output();
    (design, diag, out)
}

#[test]
fn syntax_error_exits_1() {
    let sb = Sandbox::new("syntax");
    sb.write("t.v", "module t; wire x = ; endmodule\n");
    let (_design, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 1, "output:\n{out}");
    assert!(out.starts_with("%Error: t.v:1:"), "output:\n{out}");
}

#[test]
fn width_warning_routed() {
    let sb = Sandbox::new("width");
    sb.write(
        "t.v",
        "module t; logic [7:0] a; logic [3:0] b; assign b = a; endmodule\n",
    );
    let (_design, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert_eq!(diag.warn_count(), 1, "output:\n{out}");
    assert!(
        out.starts_with("%Warning-WIDTHTRUNC: t.v:1:"),
        "output:\n{out}"
    );
}

#[test]
fn width_warning_suppressed_by_wno() {
    let sb = Sandbox::new("wno");
    sb.write(
        "t.v",
        "module t; logic [7:0] a; logic [3:0] b; assign b = a; endmodule\n",
    );
    let argv: Vec<String> = "--lint-only -Wno-WIDTHTRUNC t.v"
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let opts = Options::parse(&argv).unwrap();
    let mut diag = Diag::new_buffered();
    diag.set_warn_enabled(carc_util::Code::WIDTHTRUNC, false);
    let design = compile(&opts, &mut diag);
    assert!(design.is_some());
    assert_eq!(diag.warn_count(), 0);
    assert_eq!(diag.error_count(), 0);
}

#[test]
fn define_and_incdir() {
    let sb = Sandbox::new("incdir");
    sb.write("inc/inc.vh", "wire [`W-1:0] from_inc;\n");
    sb.write(
        "t.v",
        "module t;\n`include \"inc.vh\"\nassign from_inc = '0;\nendmodule\n",
    );
    let (design, diag, out) = run("--lint-only -DW=4 -Iinc t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    let design = design.expect("design");
    let top = design.top_instances().next().expect("top instance");
    let body = top.instance_body().expect("body");
    let net = body
        .find("from_inc")
        .expect("from_inc declared via include");
    assert_eq!(net.value_type().expect("type").bit_width(), 4);
}

#[test]
fn unresolved_include_is_an_error() {
    let sb = Sandbox::new("noinc");
    sb.write("t.v", "module t;\n`include \"missing.vh\"\nendmodule\n");
    let (_design, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 1, "output:\n{out}");
    assert!(out.starts_with("%Error: t.v:2:"), "output:\n{out}");
}

// Verilator resolves an include relative to the CURRENT DIRECTORY, not to the
// including file, unless --relative-includes is given (exe_verilator.rst L1864).
#[test]
fn include_is_cwd_relative_by_default() {
    let sb = Sandbox::new("cwdrel");
    sb.write("sub/x.vh", "wire only_in_sub;\n");
    sb.write("sub/t.v", "module t;\n`include \"x.vh\"\nendmodule\n");
    let (_design, diag, out) = run("--lint-only sub/t.v");
    assert_eq!(diag.error_count(), 1, "output:\n{out}");
    assert!(out.starts_with("%Error: sub/t.v:2:"), "output:\n{out}");
}

#[test]
fn cwd_copy_wins_over_file_relative() {
    let sb = Sandbox::new("cwdwins");
    sb.write("x.vh", "wire from_cwd;\n");
    sb.write("sub/x.vh", "wire from_sub;\n");
    sb.write("sub/t.v", "module t;\n`include \"x.vh\"\nendmodule\n");
    let (design, diag, out) = run("--lint-only sub/t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    let design = design.unwrap();
    let body = design
        .top_instances()
        .next()
        .unwrap()
        .instance_body()
        .unwrap();
    assert!(body.find("from_cwd").is_some());
    assert!(body.find("from_sub").is_none());
}

#[test]
fn relative_includes_uses_including_file_directory() {
    let sb = Sandbox::new("relinc");
    sb.write("sub/x.vh", "wire only_in_sub;\n");
    sb.write("sub/t.v", "module t;\n`include \"x.vh\"\nendmodule\n");
    let (design, diag, out) = run("--lint-only --relative-includes sub/t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    let design = design.unwrap();
    let body = design
        .top_instances()
        .next()
        .unwrap()
        .instance_body()
        .unwrap();
    assert!(body.find("only_in_sub").is_some());
}

#[test]
fn top_module_and_param_override() {
    let sb = Sandbox::new("top");
    sb.write(
        "t.v",
        "module a #(parameter int P = 1) (output logic [P-1:0] o); assign o = '0; endmodule\n\
         module b; endmodule\n",
    );
    let (design, diag, out) = run("--lint-only --top-module a -GP=6 t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    let design = design.unwrap();
    let tops: Vec<_> = design.top_instances().collect();
    assert_eq!(tops.len(), 1);
    assert_eq!(tops[0].name(), "a");
    let o = tops[0].instance_body().unwrap().find("o").unwrap();
    assert_eq!(o.value_type().unwrap().bit_width(), 6);
}

#[test]
fn language_version_1364_rejects_systemverilog_keywords() {
    let sb = Sandbox::new("lang");
    sb.write("t.v", "module t; logic x; endmodule\n");
    let (_d, diag, out) = run("--lint-only --language 1364-2005 t.v");
    assert!(diag.error_count() >= 1, "output:\n{out}");
}

#[test]
fn missing_file_is_a_single_error() {
    let _sb = Sandbox::new("nofile");
    let (design, diag, out) = run("--lint-only nosuch.v");
    assert!(design.is_none(), "output:\n{out}");
    assert_eq!(diag.error_count(), 1, "output:\n{out}");
    assert!(out.starts_with("%Error: "), "output:\n{out}");
    assert!(out.contains("nosuch.v"), "output:\n{out}");
}

#[test]
fn clean_design_has_no_diagnostics() {
    let sb = Sandbox::new("clean");
    sb.write(
        "t.v",
        "module t(input logic a, output logic y); assign y = a; endmodule\n",
    );
    let (design, diag, out) = run("--lint-only t.v");
    assert!(design.is_some());
    assert_eq!(diag.error_count() + diag.warn_count(), 0, "output:\n{out}");
    assert_eq!(out, "");
}

#[test]
fn unmapped_slang_error_keeps_slang_text() {
    let sb = Sandbox::new("unmapped");
    sb.write("t.v", "module t; wire w; assign w = y; endmodule\n");
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 1, "output:\n{out}");
    assert!(out.starts_with("%Error: t.v:1:"), "output:\n{out}");
    assert!(out.contains("'y'"), "output:\n{out}");
}

#[test]
fn routing_table_rows_are_unique_and_complete() {
    use carc_front::routing_table::{ROUTES, lookup};
    let mut seen = std::collections::HashSet::new();
    for r in ROUTES {
        assert!(seen.insert(r.slang), "duplicate row for {}", r.slang.name());
        assert_eq!(lookup(r.slang).map(|x| x.code), Some(r.code));
    }
    assert!(ROUTES.len() >= 90, "{}", ROUTES.len());
}

#[test]
fn analysis_lints_are_routed() {
    let sb = Sandbox::new("analysis");
    sb.write(
        "t.v",
        "module t(input logic a, output logic y); logic unused_n; assign y = a; endmodule\n",
    );
    let (_design, diag, out) = run("--lint-only -Wall t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert!(out.contains("%Warning-UNUSED"), "output:\n{out}");
}

// ---- warning policy: slang-only diagnostics, compat options, lint pragmas ----

/// Slang's `unnamed generate block` / `extra ;` style warnings have no Verilator equivalent and
/// must not change the exit status or the output by default.
#[test]
fn slang_only_warning_is_silent_and_not_fatal() {
    let sb = Sandbox::new("slangonly");
    sb.write(
        "t.v",
        "module t(input logic a, output logic y);\n  assign y = a;;\n  generate begin end endgenerate\nendmodule\n",
    );
    let (design, diag, out) = run("--lint-only t.v");
    assert!(design.is_some());
    assert_eq!(diag.error_count() + diag.warn_count(), 0, "output:\n{out}");
    assert_eq!(out, "");
}

/// `-Wall` shows them as non-fatal `-Info:` lines, never as `%Warning` or `%Error`.
#[test]
fn slang_only_warning_under_wall_is_info() {
    let sb = Sandbox::new("slangonly-wall");
    sb.write(
        "t.v",
        "module t(input logic a, output logic y);\n  assign y = a;;\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only -Wall t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert!(!out.contains("%Warning-USERWARN"), "output:\n{out}");
    assert!(!out.contains("%Error"), "output:\n{out}");
}

/// Verilator's predefined macros (V3PreShell.cpp:44-80).
#[test]
fn verilator_predefined_macros() {
    let sb = Sandbox::new("predef");
    sb.write(
        "t.v",
        "`ifndef VERILATOR\n`error \"no VERILATOR\"\n`endif\n`ifndef SYSTEMVERILOG\n`error \"no SYSTEMVERILOG\"\n`endif\nmodule t; endmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
}

/// Verilator accepts a variable used before its declaration (V3LinkDot.cpp:3841)...
#[test]
fn use_before_declare_of_variable_is_accepted() {
    let sb = Sandbox::new("ubd-var");
    sb.write("t.v", "module t; assign y = 1'b1; wire y; endmodule\n");
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
}

/// ...but rejects a type used before its declaration (t_typedef_fwd_bad).
#[test]
fn use_before_declare_of_type_is_rejected() {
    let sb = Sandbox::new("ubd-type");
    sb.write(
        "t.v",
        "module t; later_t x; typedef logic [3:0] later_t; endmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert!(diag.error_count() >= 1, "output:\n{out}");
}

/// Mixing ordered and named parameter assignments is accepted by Verilator's grammar.
#[test]
fn mixed_ordered_and_named_params_accepted() {
    let sb = Sandbox::new("mixparam");
    sb.write(
        "t.v",
        "module s #(parameter A=1, parameter B=2)(); endmodule\nmodule t; s #(3, .B(4)) u(); endmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
}

/// `int` -> enum is rejected by Verilator (ENUMVALUE); no `--relax-enum-conversions`.
#[test]
fn int_to_enum_assignment_still_rejected() {
    let sb = Sandbox::new("enumconv");
    sb.write(
        "t.v",
        "module t; typedef enum {A, B} e_t; e_t e; int i; initial e = i; endmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert!(diag.error_count() >= 1, "output:\n{out}");
}

#[test]
fn lint_off_pragma_suppresses_width_family() {
    let sb = Sandbox::new("lintoff");
    sb.write(
        "t.v",
        "module t; logic [7:0] a; logic [3:0] b;\n  /* verilator lint_off WIDTH */\n  assign b = a;\n  /* verilator lint_on WIDTH */\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.warn_count(), 0, "output:\n{out}");
    sb.write(
        "u.v",
        "module u; logic [7:0] a; logic [3:0] b;\n  assign b = a;\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only u.v");
    assert_eq!(diag.warn_count(), 1, "output:\n{out}");
}

/// A signedness-only or value-only conversion is not a WIDTH warning in Verilator.
#[test]
fn sign_only_conversion_is_not_a_width_warning() {
    let sb = Sandbox::new("signconv");
    sb.write(
        "t.v",
        "module t; integer i; logic [31:0] u; initial u = i; endmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.warn_count(), 0, "output:\n{out}");
}

#[test]
fn ignored_return_only_for_user_function() {
    let sb = Sandbox::new("ignret");
    sb.write(
        "t.v",
        "module t; int q[$]; function int f(); return 1; endfunction\n  initial begin q.push_back(1); q.pop_front(); end\nendmodule\n",
    );
    let (_d, _diag, out) = run("--lint-only -Wwarn-IGNOREDRETURN t.v");
    assert!(!out.contains("pop_front"), "output:\n{out}");
    sb.write(
        "u.v",
        "module u; function int f(); return 1; endfunction\n  initial begin f(); end\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only -Wwarn-IGNOREDRETURN u.v");
    assert_eq!(diag.warn_count(), 1, "output:\n{out}");
    assert!(out.contains("IGNOREDRETURN"), "output:\n{out}");
}

#[test]
fn misindent_matches_verilator_rule() {
    let sb = Sandbox::new("misindent");
    sb.write(
        "t.v",
        "module t; logic [3:0] r[2]; int i;\n  initial begin\n    for (i = 0; i < 2; i = i + 1)\n    r[i] = 0;\n\n    i = 0;\n  end\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.warn_count(), 0, "output:\n{out}");
}

#[test]
fn command_line_file_found_via_incdir() {
    let sb = Sandbox::new("ydir");
    sb.write("lib/top.v", "module t; endmodule\n");
    let (design, diag, out) = run("--lint-only -y lib top.v");
    assert!(design.is_some());
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
}

/// Compile `src` as t.v and return the diagnostic text.
fn lint(name: &str, src: &str) -> String {
    let sb = Sandbox::new(name);
    sb.write("t.v", src);
    run("--lint-only --verilator-compat t.v").2
}

/// Without `--verilator-compat` the front end follows the LRM: a chandle used as an integer
/// (6.14), two continuous drivers of a variable or a continuous plus a procedural one (6.5), and
/// a reversed part-select (7.4.6) are errors.
#[test]
fn lrm_default_rejects_what_verilator_accepts() {
    for (n, src) in [
        (
            "lrm_chandle",
            "module t; chandle c; bit [63:0] b; initial b = c; endmodule\n",
        ),
        (
            "lrm_multi_cont",
            "module t; logic v; assign v = 1; assign v = 0; endmodule\n",
        ),
        (
            "lrm_mixed",
            "module t; logic v; assign v = 1; initial v = 0; endmodule\n",
        ),
        (
            "lrm_reversed",
            "module t; logic [7:0] v; logic [3:0] r; initial r = v[0:3]; endmodule\n",
        ),
    ] {
        let sb = Sandbox::new(n);
        sb.write("t.v", src);
        let out = run("--lint-only t.v").2;
        assert!(out.contains("%Error"), "{n}:\n{out}");
        let compat = run("--lint-only --verilator-compat t.v").2;
        assert!(!compat.contains("%Error"), "{n} compat:\n{compat}");
    }
}

/// V3Undriven.cpp:548-566: a constant-LSB select never visits the VarRef, so PROCASSWIRE
/// does not fire; the whole variable, a variable index and an unpacked element still do
/// (all measured against the reference binary).
#[test]
fn procasswire_matches_verilator_select_rule() {
    for (n, src, warns) in [
        (
            "pw_whole",
            "module t; wire [1:0] w; initial w = 1; endmodule\n",
            true,
        ),
        (
            "pw_bit",
            "module t; wire [1:0] w; initial w[0] = 1; endmodule\n",
            false,
        ),
        (
            "pw_part",
            "module t; wire [1:0] w; initial w[1:0] = 1; endmodule\n",
            false,
        ),
        (
            "pw_var_idx",
            "module t; wire [1:0] w; int i; initial w[i] = 1; endmodule\n",
            true,
        ),
        (
            "pw_param_idx",
            "module t; parameter P=1; wire [1:0] w; initial w[P] = 1; endmodule\n",
            true,
        ),
        (
            "pw_unpacked",
            "module t; wire w [1:0]; initial w[0] = 1; endmodule\n",
            true,
        ),
        (
            "pw_genvar",
            "module t(input c); wire [3:0] w; genvar g;\n\
             for (g=0;g<2;g++) always @(posedge c) w[g*2 +: 2] <= 1; endmodule\n",
            false,
        ),
        (
            "pw_inline_genvar",
            "module t(input c); wire [7:0] w;\n\
             for (genvar i = 0; i < 2; ++i) always @(posedge c) w[4 * i +: 4] <= 1; endmodule\n",
            false,
        ),
    ] {
        let out = lint(n, src);
        assert_eq!(out.contains("PROCASSWIRE"), warns, "{n}:\n{out}");
    }
}

/// Constructs slang rejects and the reference Verilator accepts (each measured against the
/// reference binary): the codes are listed in `routing_table::ACCEPTED_ERRORS`.
#[test]
fn slang_only_errors_are_accepted() {
    for (n, src) in [
        (
            "ac_kw",
            "`begin_keywords \"VAMS-2.3\"\nmodule t; endmodule\n",
        ),
        ("ac_const", "module t; const int c; endmodule\n"),
        (
            "ac_enum",
            "module t; typedef enum logic [2:0] { A = 1'b1 } e_t; endmodule\n",
        ),
        (
            "ac_final_task",
            "module t; task k; $display(\"x\"); #1; endtask final k(); endmodule\n",
        ),
    ] {
        let out = lint(n, src);
        assert!(!out.contains("%Error"), "{n}:\n{out}");
    }
}

/// V3LinkParse.cpp:1488-1503, V3Width.cpp:2273, verilog.y:7237-7324: covergroup constructs that
/// Verilator parses and ignores warn COVERIGN; the supported neighbours do not (each pair
/// measured against the reference binary).
#[test]
fn covergroup_unsupported_constructs_warn_coverign() {
    let wrap = |body: &str, group: &str| {
        format!(
            "module t; int value; bit enabled;\n covergroup cg;\n coverpoint value {{\n{body}\n}}\n\
             {group}\n endgroup\n cg inst = new;\n endmodule\n"
        )
    };
    for (n, body, group, warns) in [
        ("cg_opt_bad", "option.detect_overlap = 1;", "", true),
        ("cg_opt_ok", "option.at_least = 2;", "", false),
        ("cg_dist1", "", "type_option.distribute_first = 1;", true),
        ("cg_dist0", "", "type_option.distribute_first = 0;", false),
        ("cg_iff_tr", "bins n = (0 => 1) iff (enabled);", "", true),
        ("cg_iff_def", "bins d = default iff (!enabled);", "", true),
        ("cg_plain_tr", "bins n = (0 => 1);", "", false),
        ("cg_goto", "bins n = (0 [-> 2]);", "", true),
        ("cg_nonconsec", "bins n = (1 [= 2]);", "", true),
        ("cg_wildcard", "wildcard bins n = (2 => 3);", "", true),
        // Unknown names are an error in Verilator, never this warning (guard: the regress
        // test t_covergroup_option_bad).
        ("cg_opt_unknown", "option.at_lest = 2;", "", false),
    ] {
        let out = lint(n, &wrap(body, group));
        assert_eq!(out.contains("COVERIGN"), warns, "{n}:\n{out}");
    }
}

/// V3Undriven.cpp:620-640: MULTIDRIVEN needs two whole-variable writes of a non-hierarchical
/// reference, and is gated on the lint_off state at the variable's declaration.
#[test]
fn multidriven_matches_verilator_whole_write_rule() {
    for (n, src, warns) in [
        (
            "md_whole",
            "module t; logic [1:0] a;\n always_comb a = 1;\n always_comb a = 2; endmodule\n",
            true,
        ),
        (
            "md_select",
            "module t; logic [1:0] a; initial a = 0;\n always_comb a[0] = 1; endmodule\n",
            false,
        ),
        (
            "md_decl_off",
            "module t;\n // verilator lint_off MULTIDRIVEN\n logic [1:0] a;\n // verilator lint_on MULTIDRIVEN\n \
             always_comb a = 1;\n always_comb a = 2; endmodule\n",
            false,
        ),
        (
            "md_xref",
            "interface i; int v; endinterface\n\
             module m(input clk, i c); always_ff @(posedge clk) c.v <= 1; endmodule\n\
             module t(input clk); i x(); m a(clk, x); m b(clk, x); endmodule\n",
            false,
        ),
    ] {
        let out = lint(n, src);
        assert_eq!(out.contains("MULTIDRIVEN"), warns, "{n}:\n{out}");
    }
}

/// verilog.y:107-110 and 1482: `m_varDeclTyped` set by an earlier typed ANSI port stays set,
/// so a later untyped output (a net per IEEE 23.2.2.3) is assignable procedurally.
#[test]
fn procasswire_ansi_port_inherits_decl_typed() {
    for (n, src, warns) in [
        (
            "pa_first",
            "module t(output o); initial o = 1; endmodule\n",
            true,
        ),
        (
            "pa_after_typed",
            "module t(output logic x, input a, output o); initial o = 1; endmodule\n",
            false,
        ),
        (
            "pa_after_wire",
            "module t(output wire x, output o); initial o = 1; endmodule\n",
            true,
        ),
        (
            "pa_nonansi",
            "module t(o, p); output [1:0] o; output reg p; initial o = 1; endmodule\n",
            true,
        ),
    ] {
        let out = lint(n, src);
        assert_eq!(out.contains("PROCASSWIRE"), warns, "{n}:\n{out}");
    }
}

/// V3Width.cpp:7878-7883: NORETURN needs the return variable to be unreferenced; no
/// control-flow analysis.
#[test]
fn noreturn_only_when_return_var_unreferenced() {
    for (n, src, warns) in [
        (
            "nr_none",
            "module t; function int f(); endfunction initial void'(f()); endmodule\n",
            true,
        ),
        (
            "nr_partial",
            "module t; function int f(input a); if (a) f = 1; endfunction initial void'(f(1)); endmodule\n",
            false,
        ),
        (
            "nr_elem",
            "module t; typedef int q_t[2]; function q_t f(); f[0] = 1; endfunction initial void'(f()); endmodule\n",
            false,
        ),
    ] {
        let out = lint(n, src);
        assert_eq!(out.contains("NORETURN"), warns, "{n}:\n{out}");
    }
}

/// Context-dependent slang errors Verilator accepts (slang_accepts.rs); each source was run
/// through the reference binary: the first group exits 0, the `kept` group still errors.
#[test]
fn slang_errors_verilator_accepts_are_dropped_but_siblings_kept() {
    for (n, src) in [
        (
            "acc_assign_index",
            "module t(input clk); logic [1:0] tab; assign tab[clk ? 1 : 0] = 1; endmodule\n",
        ),
        (
            "acc_enum_range",
            "module t; typedef enum [2:0] {A=1} e_t; endmodule\n",
        ),
        (
            "acc_dpi_bit8",
            "module t; import \"DPI-C\" function bit [7:0] f(); endmodule\n",
        ),
        ("acc_final_null", "module t; final ; endmodule\n"),
        (
            "acc_port_default",
            "module t(input wire i, input wire j = i); endmodule\n",
        ),
        (
            "acc_chandle",
            "module t; chandle c; bit [63:0] b; initial b = c; endmodule\n",
        ),
    ] {
        let out = lint(n, src);
        assert!(!out.contains("%Error"), "{n}:\n{out}");
    }
    for (n, src) in [
        (
            "kept_dpi_bit33",
            "module t; import \"DPI-C\" function bit [32:0] g(); endmodule\n",
        ),
        (
            "kept_iface_array_index",
            "interface i; logic a; endinterface module t(input [1:0] b); i foos[2](); assign foos[b].a = 1; endmodule\n",
        ),
    ] {
        let out = lint(n, src);
        assert!(out.contains("%Error"), "{n}:\n{out}");
    }
}

/// V3AstNodes.cpp:1990 and V3LinkLevel.cpp:127-143 give these two slang errors Verilator codes.
#[test]
fn unbounded_inside_and_missing_timescale_are_warnings() {
    let out = lint(
        "insidetrue",
        "module t; logic x; initial if (!(x inside {[$:$]})) $stop; endmodule\n",
    );
    assert!(out.contains("%Warning-INSIDETRUE"), "{out}");
    assert!(
        out.contains("Unbounded on both sides of inside range [$:$] is always true"),
        "{out}"
    );
    let out = lint(
        "tsmod",
        "module a; endmodule\n`timescale 1ns/1ps\nmodule t; endmodule\n",
    );
    assert!(out.contains("%Warning-TIMESCALEMOD"), "{out}");
}

/// V3LinkLevel.cpp:130-136: `--timescale` supplies the unit, so TIMESCALEMOD is not raised.
#[test]
fn timescale_option_suppresses_timescalemod() {
    let sb = Sandbox::new("tsopt");
    sb.write(
        "t.v",
        "module a; endmodule\n`timescale 1ns/1ps\nmodule t; endmodule\n",
    );
    let out = run("--lint-only --timescale 1ns/1ns t.v").2;
    assert!(!out.contains("TIMESCALEMOD"), "{out}");
    let out = run("--lint-only t.v").2;
    assert!(out.contains("TIMESCALEMOD"), "{out}");
}

/// Verilator's MULTIDRIVEN (V3Undriven/V3DfgSynthesize) never fires on a struct member or bit
/// driven by one `assign` plus a procedural write (t_cover_toggle `strl.a`); slang's
/// MultipleContAssigns/MixedVarAssigns are dropped until an own order-sensitive check exists.
#[test]
fn slang_mixed_driver_errors_are_not_multidriven() {
    let out = lint(
        "mixdrv",
        "module t(input clk); typedef struct packed {logic a; logic b;} s_t; s_t s;\n  initial s = '0;\n  assign s.a = clk;\nendmodule\n",
    );
    assert!(
        !out.contains("MULTIDRIVEN") && !out.contains("%Error"),
        "{out}"
    );
}

/// Duplicate declarations are plain errors with Verilator's per-kind wording (V3LinkDot
/// reportDuplicate); slang reports them as warnings only.
#[test]
fn duplicate_declaration_is_an_error() {
    let out = lint("dupdecl", "module t;\n  int a;\n  int a;\nendmodule\n");
    assert!(
        out.contains("%Error: ") && out.contains("Duplicate declaration of signal: 'a'"),
        "{out}"
    );
}

/// A function's body may redeclare its own name (the return variable); Verilator accepts.
#[test]
fn function_name_local_is_not_a_duplicate() {
    let out = lint(
        "fnlocal",
        "module t;\n  function string f(input int x);\n    string f = \"a\";\n    return f;\n  endfunction\nendmodule\n",
    );
    assert!(!out.contains("Duplicate declaration"), "{out}");
}

/// `ref` on a static subroutine is only an error when the body has timing control
/// (V3LinkParse.cpp:407-413 makes the port static only then).
#[test]
fn ref_arg_static_needs_timing_control() {
    let ok = lint(
        "refok",
        "module t;\n  function void f(ref int x);\n    x = 1;\n  endfunction\nendmodule\n",
    );
    assert!(!ok.contains("%Error"), "{ok}");
    let bad = lint(
        "refbad",
        "module t;\n  task f(ref int x);\n    x = #1 1;\n  endtask\nendmodule\n",
    );
    assert!(
        bad.contains("argument passing by reference for subroutines with a lifetime of static"),
        "{bad}"
    );
}

/// WIDTHDIGITS vs WIDTHTRUNC for oversize literals (V3Number.cpp:259-263, 2587-2591).
#[test]
fn oversize_literal_codes() {
    let out = lint(
        "lits",
        "module t;\n  localparam A = 8'd256;\n  localparam B = 8'habc;\n  localparam C = 4'sd8;\n  localparam D = 21'h91040C;\nendmodule\n",
    );
    assert!(
        out.contains("WIDTHTRUNC") && out.contains("Value too large for 8 bit number: 256"),
        "{out}"
    );
    assert!(
        out.contains("WIDTHDIGITS") && out.contains("'8'habc'"),
        "{out}"
    );
    assert!(
        !out.contains("4 bit number") && !out.contains("21 bit number"),
        "{out}"
    );
}

/// STMTDLY is raised only under --no-timing (V3Width.cpp:919); ASCRANGE is on by default
/// (measured against the reference).
#[test]
fn own_lints_stmtdly_and_ascrange() {
    let sb = Sandbox::new("ownlints");
    sb.write(
        "t.v",
        "module t;\n  reg [0:1] r;\n  initial begin #1 r = 0; end\nendmodule\n",
    );
    let plain = run("--lint-only t.v").2;
    assert!(
        !plain.contains("STMTDLY") && plain.contains("%Warning-ASCRANGE: t.v:2:7:"),
        "{plain}"
    );
    let nt = run("--lint-only --no-timing t.v").2;
    assert!(
        nt.contains("%Warning-STMTDLY: t.v:3:")
            && nt.contains("Ignoring delay on this statement due to --no-timing"),
        "{nt}"
    );
    sb.write(
        "u.v",
        "module u;\n  initial begin\n    /*verilator lint_off STMTDLY*/\n    #1;\n    /*verilator lint_on STMTDLY*/\n  end\nendmodule\n",
    );
    let off = run("--lint-only --no-timing u.v").2;
    assert!(!off.contains("STMTDLY"), "{off}");
}

/// `$c` takes any number of string/expression arguments (verilog.y `yD_C '(' cStrList ')'`).
#[test]
fn dollar_c_is_variadic() {
    let sb = Sandbox::new("dollar_c");
    sb.write(
        "t.v",
        "module t; int x; initial begin x = $c(\"1\", \"+\", \"2\"); $c(\"f(\", x, \")\"); end endmodule\n",
    );
    let (design, diag, out) = run("--lint-only t.v");
    assert!(design.is_some());
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
}

/// slang rejects a type named through an instance (`TypeHierarchical`); the front end rewrites the
/// sources and the design compiles clean, and the original file is untouched (docs/errty-triage.md).
#[test]
fn hierarchical_type_reference_compiles_and_leaves_sources_alone() {
    let sb = Sandbox::new("hiertype");
    let src = "interface x_if #(parameter int W = 4) ();\n  typedef logic [W-1:0] t;\nendinterface\n\
               module top;\n  x_if #(.W(9)) i ();\n  localparam type T = i.t;\n  T v;\n  \
               initial if ($bits(v) != 9 || $bits(i.t) != 9) $stop;\nendmodule\n";
    sb.write("t.v", src);
    let (_d, diag, out) = run("--lint-only t.v");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert!(!out.contains("__carc_tv_"), "dummy names leaked:\n{out}");
    assert_eq!(std::fs::read_to_string("t.v").unwrap(), src);
}

/// A class specialization first created inside another specialization's method (BR-freeze-1)
/// made slang's analysis pass abort the process before sv-lang rev ef2df4364 (101 of 104 sv-tests
/// UVM tests). The analysis now runs directly: its lints (here an inferred latch) are reported
/// and it does not fail.
#[test]
fn analysis_runs_on_nested_specialization() {
    let sb = Sandbox::new("nested-spec");
    sb.write(
        "t.sv",
        "class B #(type T=int, int K=1);\n  function void h(); lbl: if (1) ; endfunction\nendclass\n\
         class A #(type T=int);\n  function void f(); B#(T,3) b; endfunction\nendclass\n\
         module top;\n  A#(shortint) a;\n  logic c, y;\n  always_comb if (c) y = 1'b1;\nendmodule\n",
    );
    let (design, diag, out) = run("--lint-only -Wall t.sv");
    assert!(design.is_some());
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert!(!out.contains("slang analysis failed"), "output:\n{out}");
    assert!(out.contains("LATCH"), "analysis lints missing:\n{out}");
}

/// 6.19: a sized literal enum value of a different width is Verilator's WIDTHTRUNC (an error
/// under `-Werror-WIDTH`), not silently accepted (sv-tests 6.19--enum_value_inv).
#[test]
fn enum_item_with_wrong_sized_literal_is_widthtrunc() {
    let sb = Sandbox::new("enumwidth");
    sb.write(
        "t.sv",
        "module top;\n  enum logic [2:0] {\n    Global = 4'h2,\n    Local = 4'h3\n  } myenum;\nendmodule\n",
    );
    let (_d, diag, out) = run("--lint-only -Werror-WIDTH t.sv");
    assert_eq!(diag.error_count(), 2, "output:\n{out}");
    assert!(
        out.contains(
            "%Error-WIDTHTRUNC: t.sv:3:14: Operator ENUMITEM 'Global' expects 3 bits on the Enum value, but Enum value's CONST '4'h2' generates 4 bits."
        ),
        "output:\n{out}"
    );
    let (_d, diag, out) = run("--lint-only t.sv");
    assert_eq!(diag.error_count(), 0, "output:\n{out}");
    assert_eq!(diag.warn_count(), 2, "output:\n{out}");
}
