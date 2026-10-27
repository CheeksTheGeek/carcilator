// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `max_ops_per_fn` splitting: with a tiny limit every process body, static unit, start-up list
//! and World initialiser is cut into many functions, and the output still equals the
//! interpreter's (static path, event-kernel hierarchy path and the planned single-Definition path).
mod common;
use common::*;
use std::path::{Path, PathBuf};

fn elaborate_file(path: &Path) -> carc_ir::Design {
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

const HIER: &str = r#"
module child #(parameter int K = 3) (input logic clk, input logic [7:0] a, output logic [7:0] y);
  logic [7:0] r = 0;
  function automatic logic [7:0] f(logic [7:0] v); return v * K[7:0] + 1; endfunction
  always @(posedge clk) r <= f(a) + r;
  assign y = r ^ 8'h5a;
  initial $display("child %m K=%0d", K);
endmodule
module top;
  logic clk = 0;
  logic [7:0] x = 1;
  logic [7:0] y [0:3];
  for (genvar g = 0; g < 4; g++) begin : gen
    child #(.K(g + 2)) c (.clk(clk), .a(g == 0 ? x : y[g-1]), .y(y[g]));
  end
  always #1 clk = ~clk;
  initial begin
    repeat (8) begin
      @(posedge clk); x = x + 8'd7;
      #0 $display("%h %h %h %h %h", x, y[0], y[1], y[2], y[3]);
    end
    $display("%h", gen[2].c.r);
    $finish;
  end
endmodule
"#;

#[test]
fn tiny_max_ops_equals_interpreter() {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-split");
    std::fs::create_dir_all(&dir).unwrap();
    let emit = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../carc-emit/tests/designs");
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv");
    let hier = dir.join("split_hier.sv");
    std::fs::write(&hier, HIER).unwrap();
    for (name, path) in [
        ("split_hier", hier),
        ("split_counter", emit.join("counter.sv")),
        ("split_fsm", emit.join("fsm.sv")),
        ("split_alu", emit.join("alu.sv")),
        ("split_pipeline3", emit.join("pipeline3.sv")),
        ("split_hier_noarr", local.join("hier_noarr.sv")),
        ("split_concat", local.join("concat_lvalue.sv")),
        ("split_mem", local.join("mem_static.sv")),
    ] {
        let d = elaborate_file(&path);
        let want = interp(&d);
        for max in [1, 5] {
            for hier_path in [false, true] {
                let got = run_generated_split(&d, name, max, hier_path);
                assert_eq!(
                    want, got,
                    "{name}: max_ops_per_fn={max} hier_path={hier_path} differs from the interpreter"
                );
            }
        }
    }
}
