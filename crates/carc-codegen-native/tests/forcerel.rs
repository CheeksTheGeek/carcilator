// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `release` of a variable or net that an instance output port (or a continuous assignment in
//! another instance) drives (lane v9-rel). IEEE 1800-2023 10.6.2: a released variable that a
//! continuous assignment drives "shall reestablish that assignment" and takes the driver's
//! *current* value; a released net takes the value its drivers give. An output port connection is a
//! continuous assignment (23.3.3). Each test checks the lines tagged `r:` against the value the
//! LRM gives (written out by hand, not taken from either engine), then that the interpreter and
//! the native code agree on the whole output, in both native layouts (event kernel with the
//! hierarchy kept, and the static partition).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src4(name: &str, src: &str, four_state: bool) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-forcerel");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    // four-state: the X and Z bits of a driver survive the release (LRM 6.8)
    let mut d = carc_elab::elaborate_with(
        &sd,
        &mut diag,
        carc_elab::ElabOptions {
            four_state,
            ..Default::default()
        },
    );
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

fn tagged(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.strip_prefix("r:").map(|s| s.trim().to_string()))
        .collect()
}

/// The `r:` lines of the interpreter equal `want`; native (both layouts) equals the interpreter.
fn check(name: &str, src: &str, want: &[&str]) {
    check4(name, src, want, true)
}

fn check4(name: &str, src: &str, want: &[&str], four_state: bool) {
    let d = elaborate_src4(name, src, four_state);
    let i = interp(&d);
    let got: Vec<String> = tagged(&i.1);
    assert_eq!(
        got, want,
        "{name}: interpreter differs from the LRM\n{}",
        i.1
    );
    let n = run_generated_hier(&d, name);
    assert_eq!(
        i, n,
        "{name}: native (event kernel) differs from the interpreter"
    );
    let s = run_generated(&d, &format!("{name}_s"));
    assert_eq!(
        i, s,
        "{name}: native (static partition) differs from the interpreter"
    );
}

/// The reducer of `docs/spikes/v9-tmo.md` (3): the child's flop is cleared before the force; the
/// released variable shows the child's value, not the forced one.
#[test]
fn port_driven_variable_takes_the_child_value_on_release() {
    check(
        "rel_reducer",
        r#"
module sub(input clk, output logic q);
  always_ff @(posedge clk) q <= 0;
endmodule
module top;
  logic clk = 0;
  logic w;
  sub s(clk, w);
  initial begin
    #1 clk = 1; #1 clk = 0;
    $display("r: a w=%b", w);
    force w = 1; $display("r: b w=%b", w);
    #1 release w; $display("r: c w=%b", w);
    #1 clk = 1; #1 clk = 0; $display("r: d w=%b", w);
    $finish;
  end
endmodule
"#,
        &["a w=0", "b w=1", "c w=0", "d w=0"],
    );
}

/// The child's value changes while the parent's variable is forced: the release gives the value
/// at the release (not at the force), also with X and Z bits.
#[test]
fn release_gives_the_current_child_value_four_state() {
    check(
        "rel_current",
        r#"
module sub(input clk, output logic [7:0] q, output logic [3:0] f);
  logic [7:0] c = 0;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
  assign f = (c == 8'd2) ? 4'bx0z1 : c[3:0];
endmodule
module top;
  logic clk = 0;
  logic [7:0] w; logic [3:0] wf;
  sub s(clk, w, wf);
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin
    #1 $display("r: a %h %b", w, wf);
    force w = 8'hF0; force wf = 4'b1111;
    tick; tick;
    $display("r: b %h %b", w, wf);
    release w; release wf;
    #1 $display("r: c %h %b", w, wf);
    tick; #1 $display("r: d %h %b", w, wf);
    $finish;
  end
endmodule
"#,
        &[
            "a 00 0000",
            "b f0 1111",
            // w and wf follow the child (c == 2)
            "c 02 x0z1",
            "d 03 0011",
        ],
    );
}

/// A net driven by a child's port resolves to the driver at the release, immediately
/// ("the net shall immediately be assigned the value determined by the drivers"); a variable
/// follows in the same time step. Both through two hierarchy levels, an `inout` and a plain
/// `assign` in the parent.
#[test]
fn net_variable_inout_and_two_levels() {
    check(
        "rel_levels",
        r#"
module cnt(input clk, output logic [7:0] qv, output wire [7:0] qn, inout wire [7:0] io);
  logic [7:0] c = 0;
  always_ff @(posedge clk) c <= c + 1;
  assign qv = c;
  assign qn = c;
  assign io = c;
endmodule
module mid(input clk, output logic [7:0] qv, output wire [7:0] qn, inout wire [7:0] io);
  cnt u(clk, qv, qn, io);
endmodule
module top;
  logic clk = 0;
  logic [7:0] v1, v2, r = 8'h10, a;
  wire [7:0] n1, n2, i1, i2;
  cnt a1(clk, v1, n1, i1);
  mid b1(clk, v2, n2, i2);
  assign a = r;
  task show(string t);
    $display("r: %s v1=%h n1=%h i1=%h v2=%h n2=%h i2=%h a=%h", t, v1, n1, i1, v2, n2, i2, a);
  endtask
  initial begin
    #1 show("init");
    force v1 = 8'hF0; force n1 = 8'hF1; force i1 = 8'hF2; force a = 8'hF3;
    force v2 = 8'hE0; force n2 = 8'hE1; force i2 = 8'hE2;
    #1 clk = 1; #1 clk = 0; r = 8'h20; #1 show("forced");
    release n1; release i1; release n2; release i2;
    show("nets");
    release v1; release v2; release a;
    #1 show("vars");
    #1 clk = 1; #1 clk = 0; #1 show("edge");
    $finish;
  end
endmodule
"#,
        &[
            "init v1=00 n1=00 i1=00 v2=00 n2=00 i2=00 a=10",
            "forced v1=f0 n1=f1 i1=f2 v2=e0 n2=e1 i2=e2 a=f3",
            "nets v1=f0 n1=01 i1=01 v2=e0 n2=01 i2=01 a=f3",
            "vars v1=01 n1=01 i1=01 v2=01 n2=01 i2=01 a=20",
            "edge v1=02 n1=02 i1=02 v2=02 n2=02 i2=02 a=20",
        ],
    );
}

/// `release` through a hierarchical reference from a module that is neither the driver's nor the
/// variable's: of a variable driven through a port, of one driven by an `assign` of its own
/// instance, and of a net bit-select (10.6.2 allows constant bit and part selects of nets).
#[test]
fn release_by_hierarchical_reference() {
    check(
        "rel_hier",
        r#"
module sub(input clk, output logic [7:0] q);
  logic [7:0] c = 0;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
endmodule
module dut(input clk, input [7:0] r, output wire [7:0] n);
  logic [7:0] a, w;
  assign a = r;
  sub s(clk, w);
  sub t(clk, n);
endmodule
module tb(output logic clk, output logic [7:0] r);
  initial begin clk = 0; r = 1; end
  initial begin
    #1 force top.d.a = 8'hF0; force top.d.w = 8'hF1; force top.d.n[3:0] = 4'hF; force top.d.n[7:4] = 4'h5;
    #1 clk = 1; #1 clk = 0; r = 7; #1;
    $display("r: a a=%h w=%h n=%h", top.d.a, top.d.w, top.d.n);
    release top.d.n[3:0];
    $display("r: b n=%h", top.d.n);
    release top.d.a; release top.d.w; release top.d.n[7:4];
    #1 $display("r: c a=%h w=%h n=%h", top.d.a, top.d.w, top.d.n);
    $finish;
  end
endmodule
module top;
  wire clk; wire [7:0] r, n;
  tb t(clk, r);
  dut d(clk, r, n);
endmodule
"#,
        &["a a=f0 w=f1 n=5f", "b n=51", "c a=07 w=01 n=01"],
    );
}

/// A variable of an instance array / generate loop: each instance's driver is re-run for the
/// instance that was released, the others stay forced.
#[test]
fn release_one_of_several_instances() {
    check(
        "rel_inst",
        r#"
module sub(input clk, output logic [7:0] q);
  logic [7:0] c = 8'd10;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
endmodule
module top;
  logic clk = 0;
  logic [7:0] w0, w1;
  sub s0(clk, w0);
  sub s1(clk, w1);
  initial begin
    #1 force w0 = 8'h00; force w1 = 8'h01;
    #1 clk = 1; #1 clk = 0;
    release w1;
    #1 $display("r: a w0=%h w1=%h", w0, w1);
    release w0;
    #1 $display("r: b w0=%h w1=%h", w0, w1);
    $finish;
  end
endmodule
"#,
        &["a w0=00 w1=0b", "b w0=0b w1=0b"],
    );
}

/// An interface variable driven by a continuous assignment in the interface, forced and released
/// through the module that uses it (the port is an alias of the interface's storage).
#[test]
fn interface_variable_driven_by_assign() {
    check(
        "rel_ifc",
        r#"
interface bus(input logic clk);
  logic [7:0] data;
  logic [7:0] src = 8'd5;
  assign data = src;
  always_ff @(posedge clk) src <= src + 1;
endinterface
module top;
  logic clk = 0;
  bus b(clk);
  initial begin
    #1 force b.data = 8'hF0;
    #1 clk = 1; #1 clk = 0;
    $display("r: a %h", b.data);
    release b.data;
    #1 $display("r: b %h", b.data);
    $finish;
  end
endmodule
"#,
        &["a f0", "b 06"],
    );
}

/// LRM 10.6.2 (lane v9-acrel): a variable written by an `always_comb` keeps the released value
/// until the always_comb next runs, i.e. until one of its inputs changes; a clock edge that
/// changes none of them must not recompute it.
const ACREL_CHILD: &str = r#"
module ch(input clk, output logic [7:0] q);
  logic [7:0] c = 8'd1;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
endmodule
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k, q;
  always_comb k = m + 1;
  ch u(clk, q);
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 $display("r: a k=%h", k);
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: b k=%h q=%h", k, q);
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: c k=%h", k);
    TAIL
    $finish;
  end
endmodule
"#;

#[test]
fn released_always_comb_holds_across_clock_with_child_flop() {
    check(
        "acrel_child",
        &ACREL_CHILD.replace("TAIL", ""),
        &["a k=aa", "b k=aa q=02", "c k=aa"],
    );
}

#[test]
fn released_always_comb_recomputes_when_input_changes() {
    check(
        "acrel_child_m",
        &ACREL_CHILD.replace("TAIL", "#1 m = 8'd9; #1 $display(\"r: d k=%h\", k);"),
        &["a k=aa", "b k=aa q=02", "c k=aa", "d k=0a"],
    );
}

#[test]
fn released_always_comb_holds_across_clock_without_child() {
    check(
        "acrel_nochild",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k;
  always_comb k = m + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h", k);
    #1 m = 8'd5; #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa", "b k=06"],
    );
}

#[test]
fn released_always_comb_holds_across_clock_with_flop_in_same_module() {
    check(
        "acrel_same",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k, c = 8'd0;
  always_comb k = m + 1;
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h c=%h", k, c);
    #1 m = 8'd5; #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa c=01", "b k=06"],
    );
}

/// The same on a two-state elaboration (plain native fields, the `_f` form of the unit).
#[test]
fn released_always_comb_holds_across_clock_two_state() {
    check4(
        "acrel_2s",
        &ACREL_CHILD.replace("TAIL", "#1 m = 8'd9; #1 $display(\"r: d k=%h\", k);"),
        &["a k=aa", "b k=aa q=02", "c k=aa", "d k=0a"],
        false,
    );
}

/// Gap 1 (lane v9-acrel2): the `always_comb` writes a forced and an unforced variable; the unit is
/// emitted again with direct in-place targets for the unforced one, which must keep the hold.
#[test]
fn released_always_comb_two_targets_holds() {
    check4(
        "acrel_two",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k, j, c = 8'd0;
  always_comb begin k = m + 1; j = m + 2; end
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h j=%h c=%h", k, j, c);
    #1 m = 8'd5; #1 $display("r: b k=%h j=%h", k, j);
    $finish;
  end
endmodule
"#,
        &["a k=aa j=05 c=01", "b k=06 j=07"],
        false,
    );
}

/// Gap 3: the `always_comb` reads an array element.
#[test]
fn released_always_comb_reading_array_holds() {
    check(
        "acrel_arr",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m [0:3], k, c = 8'd0;
  always_comb k = m[1] + 1;
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    m[0] = 3; m[1] = 4; m[2] = 5; m[3] = 6;
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h c=%h", k, c);
    #1 m[1] = 8'd9; #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa c=01", "b k=0a"],
    );
}

/// Gap 3: the `always_comb` reads a variable of a child instance by hierarchical reference.
#[test]
fn released_always_comb_reading_child_holds() {
    check(
        "acrel_hier",
        r#"
module ch(input clk);
  logic [7:0] c = 8'd1;
  always_ff @(posedge clk) c <= c + 1;
endmodule
module top;
  logic clk = 0;
  logic [7:0] k;
  ch u(clk);
  always_comb k = u.c + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 $display("r: a k=%h", k);
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa", "b k=03"],
    );
}

#[test]
fn released_always_comb_two_targets_holds_four_state() {
    check(
        "acrel_two4",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k, j, c = 8'd0;
  always_comb begin k = m + 1; j = m + 2; end
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h j=%h c=%h", k, j, c);
    #1 m = 8'd5; #1 $display("r: b k=%h j=%h", k, j);
    $finish;
  end
endmodule
"#,
        &["a k=aa j=05 c=01", "b k=06 j=07"],
    );
}

/// Gap 3: the `always_comb` reads the output of a child through a port connection and a wide vector.
#[test]
fn released_always_comb_reading_wide_holds() {
    check(
        "acrel_wide",
        r#"
module top;
  logic clk = 0;
  logic [99:0] m = 100'd3, k;
  logic [7:0] c = 8'd0;
  always_comb k = m + 1;
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    #1 force k = 100'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h c=%h", k, c);
    #1 m = 100'd9; #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &[
            "a k=00000000000000000000000aa c=01",
            "b k=000000000000000000000000a",
        ],
    );
}

/// Gap 3: the `always_comb` is in a child instance (the force and release are hierarchical).
#[test]
fn released_always_comb_in_child_holds() {
    check(
        "acrel_inchild",
        r#"
module ch(input clk, input [7:0] m, output logic [7:0] q);
  logic [7:0] c = 8'd1, k;
  always_ff @(posedge clk) c <= c + 1;
  always_comb k = m + 1;
  assign q = c;
endmodule
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, q;
  ch u(clk, m, q);
  initial begin
    #1 force u.k = 8'hAA;
    #1 release u.k;
    #1 $display("r: a k=%h", u.k);
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: b k=%h q=%h", u.k, q);
    #1 m = 8'd9; #1 $display("r: c k=%h", u.k);
    $finish;
  end
endmodule
"#,
        &["a k=aa", "b k=aa q=02", "c k=0a"],
    );
}

/// Gap 3: two instances of one child, only one is forced and released.
#[test]
fn released_always_comb_in_one_of_two_children_holds() {
    check(
        "acrel_two_inst",
        r#"
module ch(input clk, input [7:0] m, output logic [7:0] q);
  logic [7:0] c = 8'd1, k;
  always_ff @(posedge clk) c <= c + 1;
  always_comb k = m + 1;
  assign q = c + k;
endmodule
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, q1, q2;
  ch u1(clk, m, q1);
  ch u2(clk, m, q2);
  initial begin
    #1 force u1.k = 8'hAA;
    #1 release u1.k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a %h %h q=%h %h", u1.k, u2.k, q1, q2);
    #1 m = 8'd9; #1 $display("r: b %h %h", u1.k, u2.k);
    $finish;
  end
endmodule
"#,
        &["a aa 04 q=ac 06", "b 0a 0a"],
    );
}

/// Gap 3: the `always_comb` reads a child's output through a port connection and a function.
#[test]
fn released_always_comb_reading_port_output_holds() {
    check(
        "acrel_portrd",
        r#"
module ch(input clk, output logic [7:0] q);
  logic [7:0] c = 8'd1;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
endmodule
module top;
  logic clk = 0;
  logic [7:0] q, k;
  logic [3:0] sel = 0;
  ch u(clk, q);
  always_comb k = q + sel;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 $display("r: a k=%h", k);
    #1 sel = 4'd1; #1 $display("r: b k=%h", k);
    #1 force k = 8'hBB;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: c k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa", "b k=02", "c k=03"],
    );
}

fn hold_case(
    name: &str,
    decls: &str,
    comb: &str,
    init: &str,
    change: &str,
    kshow: &str,
    ab: (&str, &str),
) {
    let src = format!(
        r#"
module ch(input clk, output logic [7:0] q);
  logic [7:0] c = 8'd1;
  always_ff @(posedge clk) c <= c + 1;
  assign q = c;
endmodule
module top;
  logic clk = 0;
  logic [7:0] q;
  {decls}
  ch u(clk, q);
  {comb}
  initial begin
    {init}
    #1 force k = {kshow};
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%0d", k);
    #1 {change}
    #1 $display("r: b k=%0d", k);
    $finish;
  end
endmodule
"#
    );
    let (a, b) = ab;
    check(name, &src, &[&format!("a k={a}"), &format!("b k={b}")]);
}

#[test]
fn released_always_comb_reading_real_holds() {
    hold_case(
        "acrel_real",
        "real r = 2.5; real k;",
        "always_comb k = r * 2.0;",
        "",
        "r = 4.0;",
        "1.0",
        ("1", "8"),
    );
}

#[test]
fn released_always_comb_reading_struct_holds() {
    hold_case(
        "acrel_struct",
        "typedef struct packed { logic [3:0] a; logic [3:0] b; } st_t; st_t r = 8'h12; logic [7:0] k;",
        "always_comb k = r.a + r.b;",
        "",
        "r = 8'h34;",
        "8'd99",
        ("99", "7"),
    );
}

#[test]
fn released_always_comb_reading_signed_and_narrow_holds() {
    hold_case(
        "acrel_sgn",
        "logic signed [3:0] r = -2; logic [0:0] e = 1; logic [7:0] k;",
        "always_comb k = e ? r : 8'sd7;",
        "",
        "r = -3;",
        "8'd99",
        ("99", "253"),
    );
}

#[test]
fn released_always_comb_reading_string_holds() {
    hold_case(
        "acrel_str",
        "string r = \"ab\"; logic [7:0] k;",
        "always_comb k = r.len();",
        "",
        "r = \"abcde\";",
        "8'd99",
        ("99", "5"),
    );
}

#[test]
fn released_always_comb_reading_unpacked_struct_holds() {
    hold_case(
        "acrel_ustruct",
        "typedef struct { int a; logic [7:0] b; } st_t; st_t r = '{3, 8'd4}; logic [7:0] k;",
        "always_comb k = r.a + r.b;",
        "",
        "r.b = 8'd10;",
        "8'd99",
        ("99", "13"),
    );
}

#[test]
fn released_always_comb_reading_fourstate_array_holds() {
    hold_case(
        "acrel_arr4",
        "logic [7:0] ar [0:1]; logic [7:0] k; int i = 1;",
        "always_comb k = ar[i] + 8'd1;",
        "ar[0] = 8'd1; ar[1] = 8'd2;",
        "ar[1] = 8'd7;",
        "8'd99",
        ("99", "8"),
    );
}

/// Gap 3: an input read only inside a function the `always_comb` calls (LRM 9.2.2.2.1) is an input.
#[test]
fn released_always_comb_input_read_in_function_recomputes() {
    check(
        "acrel_func",
        r#"
module top;
  logic clk = 0;
  logic [7:0] m = 8'd3, k, c = 8'd0;
  function automatic logic [7:0] f(input logic [7:0] x);
    return m + x;
  endfunction
  always_comb k = f(8'd1);
  always_ff @(posedge clk) c <= c + 1;
  initial begin
    #1 force k = 8'hAA;
    #1 release k;
    #1 clk = 1; #1 clk = 0;
    #1 $display("r: a k=%h", k);
    #1 m = 8'd5; #1 $display("r: b k=%h", k);
    $finish;
  end
endmodule
"#,
        &["a k=aa", "b k=06"],
    );
}
