// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A whole-variable read whose only use is a constant `Extract` is read in place by the extract
//! (`CARC_NO_LAZY_READ=1` = a clone). The in-place form must not be taken when the extract is
//! emitted as an integer shift of the read's own local (`(v2 >> 1) & 1`): the local was then never
//! assigned and the unit read 0 (Caliptra hello: the core took an exception at 898 us).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-lazyread");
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
fn narrow_extract_of_a_forced_variable_uses_the_read() {
    let d = elaborate_src(
        "narrow_net",
        r#"
module top;
  logic clk = 0;
  bit [3:0] f = 4'b0010;
  bit en = 1;
  logic y; assign y = en & f[1];
  logic [1:0] z; assign z = {y, f[3]} & {en, 1'b1};
  always #5 clk = ~clk;
  int cyc = 0;
  initial begin #12 force f = 4'b1110; #30 release f; end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    en <= cyc != 5;
    if (cyc == 8) f <= 4'b0000;
    $display("%0d f=%h y=%b z=%b", cyc, f, y, z);
    if (cyc == 12) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "lazyread");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("y=1"), "{}", got.1);
}
