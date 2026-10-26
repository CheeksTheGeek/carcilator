// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchies on the event kernel (no static schedule): native output equals the interpreter's.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-hier");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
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
    carc_ir::verify(&d).expect("verifies");
    d
}

fn same(name: &str, src: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(last_static_units(), 0, "{name}: expected the event-kernel hierarchy path");
}

#[test]
fn child_with_own_processes_and_ports() {
    same(
        "hier_basic",
        r#"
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
  logic [7:0] y0, y1;
  child #(.K(3)) c0 (.clk(clk), .a(x), .y(y0));
  child #(.K(5)) c1 (.clk(clk), .a(y0), .y(y1));
  always #1 clk = ~clk;
  initial begin
    repeat (8) begin
      @(posedge clk); x = x + 8'd7;
      #0 $display("%h %h %h", x, y0, y1);
    end
    $display("%h", c0.r);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn hierarchical_refs_tasks_and_nets() {
    same(
        "hier_refs",
        r#"
module leaf(input wire [3:0] d, output wire [3:0] q);
  logic [3:0] mem = 4'h3;
  task automatic bump(input logic [3:0] n); mem = mem + n; endtask
  assign q = d & mem;
endmodule
module mid(input wire [3:0] d, output wire [3:0] q);
  wire [3:0] t;
  leaf l(.d(d), .q(t));
  assign q = t ^ 4'h9;
  always @(d) l.bump(4'd1);
endmodule
module top;
  wire [3:0] bus;
  tri1 [3:0] pull;
  logic [3:0] a = 4'hf, b = 4'hz;
  logic en = 0;
  assign bus = en ? a : 4'bz;
  assign bus = en ? 4'bz : b;
  assign pull = en ? 4'h5 : 4'bz;
  wire [3:0] q;
  mid m(.d(a), .q(q));
  initial begin
    $display("%b %b %b", bus, pull, q);
    #1 a = 4'h6; #1 en = 1; #1 $display("%b %b %b %h", bus, pull, q, m.l.mem);
    m.l.bump(4'd2); #1 $display("%h %h", m.l.mem, q);
    a = 4'h3; #1 $display("%h %h", m.l.mem, q);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn generate_arrays_and_final() {
    same(
        "hier_gen",
        r#"
module cel #(parameter int ID = 0) (input logic clk, input logic [7:0] in, output logic [7:0] out);
  always_ff @(posedge clk) out <= in + ID[7:0];
  final $display("final %m %0d", ID);
endmodule
module top;
  logic clk = 0;
  logic [7:0] seed = 8'd1;
  wire [7:0] w0, w1, w2, w3, w4;
  assign w0 = seed;
  cel #(.ID(1)) c1 (.clk(clk), .in(w0), .out(w1));
  cel #(.ID(2)) c2 (.clk(clk), .in(w1), .out(w2));
  for (genvar i = 0; i < 2; i++) begin : g
    wire [7:0] o;
    cel #(.ID(i + 3)) c (.clk(clk), .in(i == 0 ? w2 : g[0].o), .out(o));
  end
  assign w3 = g[0].o;
  assign w4 = g[1].o;
  always #1 clk = ~clk;
  initial begin
    repeat (12) begin
      @(posedge clk); seed <= seed + 8'd3;
      #0 $display("%h %h %h %h %h", w0, w1, w2, w3, w4);
    end
    $finish;
  end
endmodule
"#,
    );
}
