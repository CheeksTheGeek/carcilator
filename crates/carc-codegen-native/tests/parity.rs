// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Designs the interpreter runs but the native generator once refused (lane v4-parity): native
//! output equals the interpreter's, with no fallback to the hybrid.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-parity");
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

fn same(name: &str, src: &str) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    got.1
}

#[test]
fn no_top_package_and_class() {
    same(
        "no_top_pkg",
        "package foo; class bar #(type T = int); endclass endpackage\n;\nimport foo::bar;\n",
    );
}

#[test]
fn no_top_udp_only() {
    same(
        "no_top_udp",
        "primitive p(output id_2, input id_1); table 1 : 0; 0 : 1; endtable endprimitive\n",
    );
}

#[test]
fn no_top_root_variable() {
    same("no_top_var", "logic root_var;\n");
}

fn scratch(name: &str) -> String {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-parity");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name).display().to_string()
}

#[test]
fn file_scan_fgets_and_sscanf() {
    let f = scratch("scan.txt");
    let out = same(
        "file_scan",
        &format!(
            r#"
module t;
  integer fd, n, a, b;
  string s, line;
  real r;
  reg [31:0] w;
  initial begin
    fd = $fopen("{f}", "w");
    $fdisplay(fd, "12 ab 3.5 hello");
    $fdisplay(fd, "second line");
    $fdisplay(fd, "41");
    $fclose(fd);
    fd = $fopen("{f}", "r");
    n = $fscanf(fd, "%d %h %f %s", a, b, r, s);
    $display("n=%0d a=%0d b=%0d r=%f s=%s", n, a, b, r, s);
    n = $fgets(line, fd);
    $display("fgets n=%0d [%s]", n, line);
    n = $fgets(w, fd);
    $display("fgets bits n=%0d w=%h", n, w);
    n = $fscanf(fd, "%d", a);
    $display("n=%0d a=%0d", n, a);
    n = $fscanf(fd, "%d", a);
    $display("at end n=%0d eof=%0d", n, $feof(fd));
    n = $sscanf("7 x9", "%d x%d", a, b);
    $display("sscanf n=%0d a=%0d b=%0d", n, a, b);
    n = $sscanf("zz", "%d", a);
    $display("sscanf mismatch n=%0d", n);
    $fclose(fd);
    $finish;
  end
endmodule
"#
        ),
    );
    assert!(out.contains("n=4 a=12 b=171"), "{out}");
    assert!(out.contains("sscanf n=2 a=7 b=9"), "{out}");
}

#[test]
fn system_returns_the_exit_status() {
    let out = same(
        "sys_system",
        r#"
module t;
  integer r;
  initial begin
    $display("before");
    r = $system("exit 3");
    $display("status %0d", r);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("status 3"), "{out}");
}

#[test]
fn comb_process_calls_package_function() {
    let out = same(
        "comb_pkg_call",
        r#"
package p;
  function automatic int num_bytes(input int size); return 1 << size; endfunction
endpackage
module t;
  typedef struct packed { logic [31:0] addr; logic [2:0] size; } meta_t;
  meta_t rd_meta_q, rd_meta;
  always_comb begin
    rd_meta = rd_meta_q;
    rd_meta.addr = rd_meta_q.addr + p::num_bytes(int'(rd_meta_q.size));
  end
  initial begin
    rd_meta_q.addr = 32'h100;
    rd_meta_q.size = 3'd2;
    #1;
    $display("addr=%h", rd_meta.addr);
    rd_meta_q.size = 3'd3;
    #1;
    $display("addr=%h", rd_meta.addr);
    $finish;
  end
endmodule
"#,
    );
    assert!(
        out.contains("addr=00000104") && out.contains("addr=00000108"),
        "{out}"
    );
}

#[test]
fn comb_process_reads_package_variable_through_function() {
    let out = same(
        "comb_pkg_var",
        r#"
package p;
  int base = 5;
  function automatic int plus(input int x); return x + base; endfunction
endpackage
module t;
  int a, y;
  always_comb y = p::plus(a);
  initial begin
    a = 1; #1 $display("y=%0d", y);
    p::base = 10; #1 $display("y=%0d", y);
    a = 2; #1 $display("y=%0d", y);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("y=6") && out.contains("y=12"), "{out}");
}

#[test]
fn wait_on_events_in_associative_and_dynamic_arrays() {
    let out = same(
        "event_arrays",
        r#"
module t;
  int stage;
  event e[int];
  event es[string];
  event ed[];
  initial begin @(e[3]); $display("e3 stage=%0d", stage); stage = 2; end
  initial begin @(es["run"]); $display("run stage=%0d", stage); stage = 3; end
  initial begin ed = new[2]; @(ed[1]); $display("ed1 stage=%0d", stage); stage = 4; end
  initial begin
    #1 stage = 1; ->e[3];
    #1 ->es["run"];
    #1 ->ed[1];
    #1 $display("end stage=%0d", stage);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("end stage=4"), "{out}");
}

#[test]
fn fork_join_none_with_process_handles() {
    let out = same(
        "fork_process",
        r#"
module t;
  process job[] = new[3];
  initial begin
    foreach (job[j]) begin
      fork begin $display("job started"); job[j] = process::self(); end join_none
      #0;
    end
    foreach (job[j]) wait (job[j]);
    $display("all started");
    foreach (job[j]) job[j].await();
    $display("all finished");
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("all finished"), "{out}");
}

#[test]
fn class_method_reads_module_variable_driven_by_static_logic() {
    let out = same(
        "class_reads_module_var",
        r#"
module t;
  bit [2:0] y;
  bit [2:0] z;
  assign z[0] = 1'b1;
  assign z[1] = !(y[0]);
  assign z[2] = !(|y[1:0]);
  class Foo;
    task run();
      $display("z=%b", z);
      if (z !== 3'b001) $display("bad %0b", z);
    endtask
  endclass
  initial begin
    static Foo foo = new;
    #10 y = 3'b111;
    #1 foo.run();
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("z=001") && !out.contains("bad"), "{out}");
}

/// Drive strengths (LRM 28.11-28.12) resolve in generated code as in the interpreter: the
/// strongest driver wins, equal strengths that disagree give the unknown, a pull holds a released net.
#[test]
fn drive_strengths_resolve_natively() {
    let out = same(
        "drive_strengths",
        r#"module t;
  wire sw, ss, pz, p0, pp, sup;
  assign (strong0, strong1) sw = 1'b1;
  assign (weak0, weak1) sw = 1'b0;
  assign (strong0, strong1) ss = 1'b1;
  assign (strong0, strong1) ss = 1'b0;
  assign (pull0, pull1) pz = 1'b1;
  assign pz = 1'bz;
  assign (pull0, pull1) p0 = 1'b1;
  assign p0 = 1'b0;
  assign (pull0, pull1) pp = 1'b1;
  assign (pull0, pull1) pp = 1'b0;
  assign (supply0, supply1) sup = 1'b0;
  assign sup = 1'b1;
  wire pu;
  pullup (pu);
  reg e = 0;
  assign pu = e ? 1'b0 : 1'bz;
  initial begin
    #1 $display("%b %b %b %b %b %b %b", sw, ss, pz, p0, pp, sup, pu);
    e = 1;
    #1 $display("%b", pu);
    $finish;
  end
endmodule
"#,
    );
    // x (equal strengths in conflict) reads 0 in the two-state domain of a Verilator-model run
    assert!(out.starts_with("1 0 1 0 0 0 1\n0\n"), "{out}");
}

/// Verilator's two-state tristate model: enabled drivers that disagree resolve to their OR
/// (t_tri_inout's expectation model), the same in generated code and the interpreter.
#[test]
fn conflicting_tristate_drivers_or_natively() {
    let out = same(
        "tri_conflict_or",
        r#"module t;
  wire pad, lone;
  reg e0 = 1, e1 = 1, d0 = 1, d1 = 0;
  assign pad = e0 ? d0 : 1'bz;
  assign pad = e1 ? d1 : 1'bz;
  assign lone = e1 ? d1 : 1'bz;
  initial begin
    #1 $display("%b %b", pad, lone);
    e0 = 0;
    #1 $display("%b", pad);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1 0\n0\n"), "{out}");
}

/// Z reaches a `logic` variable through a continuous assign and a port connection, and a
/// procedural block that case-compares a tri net sees the Z (`zset`), in generated code too.
#[test]
fn z_reaches_plain_variables_and_case_compares_natively() {
    let out = same(
        "z_plain_var",
        r#"module sub (output logic [7:0] val);
  assign val = $root.t.bus;
endmodule
module t;
  tri [7:0] bus;
  logic we;
  assign bus = we ? 8'hCC : 8'hzz;
  logic [7:0] rb;
  sub u (.val(rb));
  initial begin
    we = 0;
    #1 $display("%b %b", bus === 8'hzz, rb === 8'hzz);
    we = 1;
    #1 $display("%b %b", bus === 8'hzz, rb === 8'hcc);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1 1\n0 1\n"), "{out}");
}

/// An input declared `tri1`/`tri0` pulls when unconnected or connected to Z, in generated code
/// as in the interpreter (t_tri_unconn).
#[test]
fn tri_inputs_pull_when_unconnected_or_z_natively() {
    let out = same(
        "tri_input_pull",
        r#"module leaf (input a, input b);
  tri1 a;
  tri0 b;
  initial #1 $display("%b %b", a, b);
endmodule
module t;
  wire z = 'z;
  wire z0 = 'z;
  leaf miss (.a(), .b());
  leaf zin (.a(z), .b(z0));
  leaf one (.a(1'b0), .b(1'b1));
  initial #2 $finish;
endmodule
"#,
    );
    // Same-module instances start their `initial` blocks last-declared first (`Design::vl_order`);
    // the reference prints `0 1 / 1 0 / 1 0` for the same hierarchy written with `input tri1 a`.
    assert!(out.starts_with("0 1\n1 0\n1 0\n"), "{out}");
}

/// A thread waiting on a variable the static partition writes sees the first change of it
/// (lane v6-eh2, VeeR-EH2 hart arbiter): the static side told waiters only when it had last
/// notified a different value (`np`), and `np` stayed at its initial 0 while the first
/// evaluation had set the variable to 1 with nobody watching, so the 1 -> 0 change was dropped.
#[test]
fn waiter_sees_first_change_of_static_output_natively() {
    let out = same(
        "waiter_first_change",
        r#"module t;
  bit clk;
  logic f;
  logic x;
  int cyc;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    cyc <= cyc + 1;
    f <= (cyc >= 3);
  end
  assign x = ~f;
  always @(x) $display("%0t x=%b", $time, x);
  always @(negedge clk) if (cyc == 6) $finish;
endmodule
"#,
    );
    assert!(out.contains("x=1\n") && out.contains("x=0\n"), "{out}");
}

/// Three `always @*` blocks that share one module-level loop variable (HummingbirdV2-E203
/// `sirv_plic_man`). Each writes `ii` before it reads it, so only the other inputs matter, yet the
/// implicit event list contains `ii` (IEEE 1800-2023 9.4.2.2): every run of one block changed `ii`
/// under the other two and woke them for ever. The settled outputs must be reached, and time must
/// move on.
#[test]
fn star_blocks_sharing_loop_variable_settle() {
    let out = same(
        "star_shared_loop_var",
        r#"module t;
  reg [3:0] a, b, c;
  reg [3:0] x, y, z;
  integer ii;
  always @* begin : mx
    x = 4'd0;
    for (ii = 0; ii < 4; ii = ii + 1) x = x | (a[ii] ? 4'd1 : 4'd0);
  end
  always @* begin : my
    y = 4'd0;
    for (ii = 0; ii < 2; ii = ii + 1) y = y + (b[ii] ? 4'd1 : 4'd0);
  end
  always @* begin : mz
    z = 4'd0;
    for (ii = 0; ii < 3; ii = ii + 1) z = z + (c[ii] ? 4'd2 : 4'd0);
  end
  initial begin
    a = 4'b0100; b = 4'b0111; c = 4'b1111;
    #1 $display("%0t x=%0d y=%0d z=%0d", $time, x, y, z);
    #1 a = 4'b0000; b = 4'b0001;
    #1 $display("%0t x=%0d y=%0d z=%0d", $time, x, y, z);
    $finish;
  end
endmodule
"#,
    );
    assert!(
        out.contains("x=1 y=2 z=6") && out.contains("x=0 y=1 z=6"),
        "{out}"
    );
}

/// `$readmem` into a multi-dimensional unpacked array (Caliptra `caliptra_sram`:
/// `logic [7:0] ram [DEPTH][BYTES]`): the file fills the flat row-major storage, `@addr` counts
/// flat elements, as Verilator and the interpreter do.
#[test]
fn readmem_into_nested_unpacked_array_natively() {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-parity");
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("nested_a.hex");
    let b = dir.join("nested_b.hex");
    std::fs::write(&a, "@00000000\n11 22 33 44 55 66 77 88\n").unwrap();
    std::fs::write(&b, "@00000002\n11 22 33 44\n").unwrap();
    let out = same(
        "readmem_nested",
        &format!(
            r#"module t;
  logic [7:0] ram [4][2];
  logic [7:0] r3 [2][3][2:0];
  initial begin
    ram = '{{default:8'h0}};
    $readmemh("{a}", ram, 0, 7);
    $display("A %h %h %h %h %h %h %h %h", ram[0][0], ram[0][1], ram[1][0], ram[1][1], ram[2][0], ram[2][1], ram[3][0], ram[3][1]);
    ram = '{{default:8'h0}};
    $readmemh("{b}", ram);
    $display("B %h %h %h %h %h %h %h %h", ram[0][0], ram[0][1], ram[1][0], ram[1][1], ram[2][0], ram[2][1], ram[3][0], ram[3][1]);
    $readmemh("{a}", r3);
    $display("C %h %h %h %h %h", r3[0][0][2], r3[0][0][1], r3[0][0][0], r3[0][1][2], r3[1][0][2]);
    $finish;
  end
endmodule
"#,
            a = a.display(),
            b = b.display()
        ),
    );
    assert!(
        out.contains("A 11 22 33 44 55 66 77 88\n") && out.contains("B 00 00 11 22 33 44 00 00\n"),
        "{out}"
    );
}
