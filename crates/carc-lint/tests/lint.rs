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

fn latch(body: &str) -> bool {
    let src = format!(
        "module t(input logic s, input logic [1:0] st, input logic d, output logic y, output logic ta);\n always_comb begin\n {body}\n end\nendmodule\n"
    );
    let out = lint("latch", &src, "");
    out.contains("%Warning-LATCH")
}

#[test]
fn plain_if_without_else_is_a_latch() {
    assert!(latch("if (s) ta = d; y = 0;"));
}

#[test]
fn case_with_default_never_latches() {
    // V3Case.cpp:1217-1220
    assert!(!latch(
        "y=0; case (st) 2'd0: ta = d; default: y = 1; endcase"
    ));
    assert!(!latch(
        "y=0; case (st) 2'd0: if (s) ta = d; default: ; endcase"
    ));
}

#[test]
fn exhaustive_case_without_default_never_latches() {
    assert!(!latch("y=0; case (s) 1'b0: ta = d; 1'b1: y = 1; endcase"));
}

#[test]
fn incomplete_case_still_latches() {
    assert!(latch("y=0; case (st) 2'd0: ta = d; 2'd1: y = 1; endcase"));
    assert!(latch("y=0; unique case (s) 1'b0: ta = d; endcase"));
}

#[test]
fn unique_if_without_else_is_exhaustive() {
    // V3Active.cpp:359-366
    assert!(!latch("y=0; unique if (s) ta = d; else if (!s) ta = 1;"));
    assert!(latch("y=0; if (s) ta = d; else if (!s) ta = 1;"));
    // A nested plain `if` inside a unique branch does not inherit the exhaustive chain
    // (t_lint_latch_unique_bad `o3`).
    assert!(latch("y=0; unique if (s) begin if (d) ta = 1; end"));
}

#[test]
fn assignment_before_finish_is_not_a_latch() {
    // slang ends the flow at `$finish` and reports the variable unassigned; Verilator's graph
    // sees the unconditional assignment (t_unpack_array_no_expand).
    assert!(!latch("y = 0; ta = d; if (s) $stop; $finish;"));
}

#[test]
fn array_filled_in_loop_with_if_else_is_not_a_latch() {
    // t_sv_cpu: both arms of the `if` inside the loop assign the array.
    assert!(!latch(
        "y = 0; begin : B reg [3:0] arr [0:3]; integer i; for (i = 0; i < 4; i++) if (s) arr[i] = 1; else arr[i] = 0; ta = arr[st]; end"
    ));
}
