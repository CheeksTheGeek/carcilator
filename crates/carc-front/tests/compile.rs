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
