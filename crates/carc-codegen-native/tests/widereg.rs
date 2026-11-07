// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A 19 320-bit shift register (the Caliptra NTT `add_res_delay`) is a native field: it was over the
//! 16 384-bit limit and its clocked unit ran on the event kernel (`CARC_MAX_WIDE=16384` = old).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-widereg");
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
fn shift_register_over_16384_bits_is_native() {
    let d = elaborate_src(
        "shiftreg",
        r#"
module top;
  logic clk = 0;
  logic [19319:0] sr = '0;
  logic [8:0] cnt = 0;
  logic [31:0] tap = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    sr <= {sr[19318:0], cnt[0] ^ cnt[3]};
    cnt <= cnt + 1;
  end
  always_comb tap = {sr[19319], sr[19000 +: 8], sr[5000 +: 8], sr[0 +: 8], sr[12345 +: 7]};
  always @(posedge clk) begin
    $display("%0d tap=%h top=%b", cnt, tap, sr[19319 -: 4]);
    if (cnt == 40) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "widereg");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_source().contains("[u64; 302]"),
        "the register is not a native wide field"
    );
}
