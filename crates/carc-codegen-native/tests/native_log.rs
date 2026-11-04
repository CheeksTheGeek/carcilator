// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `CARC_NATIVE_LOG=1`: the diagnostics the generator prints must not panic. This file holds one
//! test so that setting the variable cannot race another test of the process.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-log");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// A unit of a child Definition that cannot be emitted and writes a hierarchical slot (the
/// grandchild's `w`): the log line names its writes through the slot table, not as variables of
/// the Definition (a slot number past the variables indexed `vars` out of bounds).
#[test]
fn log_of_a_unit_that_cannot_be_emitted_names_hierarchical_writes() {
    // SAFETY: the only test of this process; nothing else reads the environment concurrently.
    unsafe { std::env::set_var("CARC_NATIVE_LOG", "1") };
    let d = elaborate_src(
        "log_hier_write",
        r#"
module gc; logic [7:0] w; endmodule
module child(input logic clk, input logic [7:0] n);
  logic [7:0] v;
  int aa[string];
  gc g();
  always @(posedge clk) begin
    g.w <= n;
    aa["x"] = n;
    v <= aa["x"][7:0];
  end
endmodule
module top;
  logic clk = 0;
  int n = 0;
  child c(clk, n[7:0]);
  always #5 clk = ~clk;
  always @(posedge clk) n <= n + 1;
  initial begin #100 $display("%0d %0d", n, c.v); $finish; end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "log_hier_write");
    assert_eq!(want, got);
}
