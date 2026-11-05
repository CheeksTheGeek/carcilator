// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! State fields nothing names are not emitted (`tidy::drop_dead_fields`, lane v8-veer). Red with
//! `CARC_NO_DEADFIELD=1`.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-deadfield");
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
fn a_field_nothing_names_is_not_declared() {
    let src = r#"
module gcell(input logic clk, input logic se, input logic [7:0] unused_in, input logic [7:0] d, output logic [7:0] q);
  logic en; logic [7:0] spare;
  assign en = d[0] | se;
  assign spare = d ^ 8'h5a;
  always @(posedge clk) if (en) q <= d + 8'd1; else q <= q;
endmodule
module top;
  reg clk = 0;
  reg [7:0] d = 0;
  wire [7:0] q0, q1;
  reg [31:0] sum = 0;
  gcell c0(.clk(clk), .se(1'b0), .unused_in(d), .d(d), .q(q0));
  gcell c1(.clk(clk), .se(1'b0), .unused_in(q0), .d(q0), .q(q1));
  always @(posedge clk) begin d <= d + 8'd3; sum <= sum + {24'b0, q1}; end
  initial begin
    repeat (200) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%0d", sum);
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("deadfield", src);
    let want = interp(&d);
    assert!(want.1.contains("sum="), "{}", want.1);
    let got = run_generated(&d, "deadfield");
    assert_eq!(want, got, "native differs from the interpreter");
    let text = last_source();
    // every declared `v<N>` / `n<N>` field is named somewhere
    let mut unnamed = Vec::new();
    for l in text.lines() {
        let Some(f) = l.trim().strip_prefix("pub ") else {
            continue;
        };
        let Some((name, _)) = f.split_once(": ") else {
            continue;
        };
        let var = (name.starts_with('v') || name.starts_with('n'))
            && name.len() > 1
            && name[1..].bytes().all(|c| c.is_ascii_digit());
        if var && !text.contains(&format!(".{name}")) {
            unnamed.push(name.to_string());
        }
    }
    assert!(unnamed.is_empty(), "declared but never named: {unnamed:?}");
}
