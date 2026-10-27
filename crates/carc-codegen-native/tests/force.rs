// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `force`/`release`, procedural `assign`/`deassign` and `$writemem` in generated code: native output equals the interpreter's.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-force");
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
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(last_static_units(), 0, "{name}: expected the event kernel");
}

#[test]
fn force_variable_whole_and_release() {
    same(
        "force_var",
        r#"
module top;
  logic [7:0] v = 8'h11;
  initial begin
    #1 v = 8'h22; $display("a %h", v);
    force v = 8'hAA; $display("b %h", v);
    #1 v = 8'h33; $display("c %h", v);
    release v; $display("d %h", v);
    #1 v = 8'h44; $display("e %h", v);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn force_part_select_keeps_other_bits_writable() {
    same(
        "force_part",
        r#"
module top;
  logic [7:0] v = 8'h00;
  always @(v) $display("chg %h", v);
  initial begin
    #1 force v[3:0] = 4'hF;
    #1 v = 8'hA0; $display("a %h", v);
    force v[7:6] = 2'b01; $display("b %h", v);
    #1 v = 8'hFF; $display("c %h", v);
    release v[3:0]; $display("d %h", v);
    #1 v = 8'h00; $display("e %h", v);
    release v[7:6]; v = 8'h5A; $display("f %h", v);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn force_net_overrides_continuous_driver() {
    same(
        "force_net",
        r#"
module top;
  logic [3:0] a = 4'h1;
  wire [3:0] w = a;
  wire [3:0] y;
  assign y = w + 1;
  initial begin
    #1 $display("a %h %h", w, y);
    force w = 4'h9;
    #1 a = 4'h2; $display("b %h %h", w, y);
    release w;
    #1 $display("c %h %h", w, y);
    a = 4'h3;
    #1 $display("d %h %h", w, y);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn force_struct_and_array_cells() {
    same(
        "force_comp",
        r#"
module top;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  s_t s = 8'h12;
  int arr [3] = '{1, 2, 3};
  initial begin
    force s.a = 4'h7; s = 8'hFF; $display("s %h", s);
    release s; s = 8'h21; $display("s %h", s);
    force arr[1] = 50; arr[1] = 7; arr[0] = 9; $display("%0d %0d %0d", arr[0], arr[1], arr[2]);
    release arr[1]; arr[1] = 8; $display("%0d %0d %0d", arr[0], arr[1], arr[2]);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn force_through_a_hierarchy_and_a_port() {
    same(
        "force_hier",
        r#"
module child(input logic [3:0] d, output logic [3:0] q);
  assign q = d + 1;
endmodule
module top;
  logic [3:0] x = 1;
  wire [3:0] y;
  child c(.d(x), .q(y));
  initial begin
    #1 $display("a %h", y);
    force c.q = 4'hE;
    #1 x = 5; $display("b %h", y);
    release c.q;
    #1 $display("c %h", y);
    force c.d = 4'h8;
    #1 $display("d %h", y);
    release c.d; x = 2;
    #1 $display("e %h", y);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn procedural_assign_and_deassign() {
    same(
        "proc_assign",
        r#"
module top;
  logic [3:0] q = 0;
  logic c = 0;
  always @(c) if (c) assign q = 4'h5; else deassign q;
  initial begin
    #1 c = 1; #1 $display("a %h", q);
    c = 0; #1 q = 4'h3; $display("b %h", q);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn writemem_of_an_unpacked_array() {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-force");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("mem.hex");
    let src = format!(
        r#"
module top;
  logic [11:0] m [4:2];
  logic [11:0] r [4:2];
  initial begin
    m[2] = 12'hA1; m[3] = 12'hB2; m[4] = 12'hC3;
    force m[3] = 12'h777;
    $writememh("{p}", m);
    $readmemh("{p}", r);
    $display("%h %h %h", r[2], r[3], r[4]);
    $writememh("{p}", m, 3, 4);
    $readmemh("{p}", r, 3, 4);
    $display("%h %h", r[3], r[4]);
    $finish;
  end
endmodule
"#,
        p = f.display()
    );
    same("force_writemem", &src);
}
