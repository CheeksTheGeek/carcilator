// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A wide register that a body only writes by queued non-blocking stores is read in place (the
//! shadow takes the stores, so the field keeps the old value): a loop of `r[3*i +: 3] <= ..` used
//! to copy the whole register once per iteration (Caliptra hello: 46-iteration loops over a
//! 4 232-bit register, 39 % of the run in memcpy). `CARC_NO_NBA_ALIAS=1` restores the copy.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-nbaalias");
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

#[test]
fn queued_stores_to_a_wide_register_read_it_in_place() {
    let d = elaborate_src(
        "wide_nba",
        r#"
module top;
  logic clk = 0;
  bit [299:0] r;
  bit [299:0] q;
  int cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    for (int i = 0; i < 99; i++)
      r[3*i +: 3] <= r[((i == 0) ? 98 : i - 1) * 3 +: 3] ^ 3'(i + cyc);
    q <= r;
    cyc <= cyc + 1;
    if (cyc == 0) r[119:0] <= 120'h123456789abcdef0123456789abcdef;
  end
  // a forced register keeps a shadow (its stores are masked when the commit pass copies them)
  initial begin #23 force r[200] = 1'b1; #41 release r[200]; end
  always @(posedge clk) if (cyc == 9) begin $display("r=%h q=%h", r, q); $finish; end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "nbaalias");
    assert_eq!(want, got, "native differs from the interpreter");
    // red with CARC_NO_NBA_ALIAS=1: the select works on `w_get(&v7, ..)`, a per-iteration copy
    assert!(
        last_source().contains("w_get(&s.v"),
        "the register is copied before the select"
    );
}
