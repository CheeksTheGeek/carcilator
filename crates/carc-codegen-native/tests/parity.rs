// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Designs the interpreter runs but the native generator once refused (lane v4-parity): native
//! output equals the interpreter's, with no fallback to the hybrid.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src_with(name: &str, src: &str, flags: &[&str]) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-parity");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let mut args = vec!["--binary".to_string()];
    args.extend(flags.iter().map(|f| f.to_string()));
    args.push(path.display().to_string());
    let opts = carc_options::options::Options::parse(&args).expect("options");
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
    same_with(name, src, &[])
}

fn same_with(name: &str, src: &str, flags: &[&str]) -> String {
    let d = elaborate_src_with(name, src, flags);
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

/// The same with one whole-variable `assign` (not bit selects): a fusion local would never reach
/// the storage the class task reads (the base printed `z=111 bad 111`).
#[test]
fn class_method_reads_module_variable_written_whole_by_static_logic() {
    let out = same(
        "class_reads_whole_var",
        r#"
module t;
  bit [2:0] y;
  bit [2:0] z;
  assign z = {!(|y[1:0]), !(y[0]), 1'b1};
  class Foo;
    task run();
      $display("z=%b", z);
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
    assert!(out.contains("z=001"), "{out}");
}

/// Drive strengths (LRM 28.11-28.12) resolve in generated code as in the interpreter: the
/// strongest driver wins, equal strengths that disagree give the unknown (LRM) or, in Verilator's
/// two-state domain, the OR of the drivers (V3Tristate: the value-1 assignment of the strongest
/// strength survives `removeNotStrongerAssignments`), a pull holds a released net.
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
    // equal strengths in conflict read 1: the OR of the drivers (`ss`, `pp`)
    assert!(out.starts_with("1 1 1 0 1 0 1\n0\n"), "{out}");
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
    // The `1 -> 0` change is the one the bug dropped. `x` keeps the 1 the first evaluation gave it
    // (Verilator master since #8911 prints no time-0 line; 5.053 printed `0 x=1` for it).
    assert_eq!(
        out.lines()
            .filter(|l| l.contains(" x="))
            .collect::<Vec<_>>(),
        ["35 x=0"],
        "{out}"
    );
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

/// Each process that drives a `logic` variable with Z is a separate driver of it (V3Tristate;
/// t_tri_assigndly_nba, t_tri_proc_reassign): two `always` blocks resolve like two `assign`s, a
/// partial write keeps the other bits of that process's driver at Z, and a timed write samples its
/// Z-ness before the delay (t_tri_proc_reassign_timing).
#[test]
fn procedural_z_drivers_resolve_natively() {
    let out = same(
        "proc_z_drivers",
        r#"module t;
  logic clk = 0;
  logic tribus;
  logic [3:0] part;
  logic [1:0] timed;
  logic e1 = 0, e2 = 0, d1 = 0, d2 = 0, lo = 0, hi = 0;
  always @(negedge clk) tribus <= e1 ? d1 : 1'bz;
  always @(negedge clk) tribus <= e2 ? d2 : 1'bz;
  always_comb begin
    part = 'z;
    if (lo) part[1:0] = 2'b01;
    if (hi) part[3:2] = 2'b10;
  end
  initial begin
    timed = 'z;
    timed[0] = #2 e1 ? 1'b1 : 1'bz;
    #1 $display("%b", timed === 2'bzz);
    timed[1] = #1 1'b1;
    #1 $display("%b", timed === 2'b1z);
    timed[0] = #1 1'bz;
    #1 $display("%b", timed === 2'b1z);
  end
  initial begin
    #1 e1 = 1;
    #1 e1 = 0;
  end
  task tick;
    #1 clk = 1; #1 clk = 0; #1;
  endtask
  initial begin
    #10;
    {e1, d1} = 2'b11; {e2, d2} = 2'b00;
    tick;
    $display("%b", tribus === 1'b1);
    {e1, d1} = 2'b01;
    tick;
    $display("%b", tribus === 1'bz);
    {e1, d1} = 2'b10; {e2, d2} = 2'b11;
    tick;
    $display("%b", tribus === 1'b1);
    lo = 1;
    #1 $display("%b", part === 4'bzz01);
    hi = 1;
    #1 $display("%b", part === 4'b1001);
    lo = 0;
    #1 $display("%b", part === 4'b10zz);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1\n1\n1\n1\n1\n1\n1\n1\n1\n"), "{out}");
}

/// A checker module compares an interface net through its port (`===` sees the Z), and a process
/// that drives an interface variable with Z through a hierarchical name or an interface port
/// makes it a net (t_tri_iface_semantics, t_tri_proc_reassign).
#[test]
fn interface_tristate_seen_through_ports_natively() {
    let out = same(
        "iface_tri_ports",
        r#"interface ifc_cmp;
  logic we;
  tri [7:0] d;
  logic [3:0] part;
endinterface
module drv_cmp (ifc_cmp io_ifc);
  assign io_ifc.d = io_ifc.we ? 8'h5A : 8'hzz;
  always_comb begin
    io_ifc.part = 'z;
    if (io_ifc.we) io_ifc.part[2:1] = 2'b10;
  end
endmodule
module chk_cmp (ifc_cmp io_ifc, output logic is_z, output logic is_5a, output logic p);
  assign is_z = (io_ifc.d === 8'hzz);
  assign is_5a = (io_ifc.d === 8'h5A);
  assign p = (io_ifc.part === 4'bz10z);
endmodule
module t;
  ifc_cmp i_cmp ();
  logic is_z, is_5a, p;
  drv_cmp u_drv_cmp (.io_ifc(i_cmp));
  chk_cmp u_chk_cmp (.io_ifc(i_cmp), .is_z(is_z), .is_5a(is_5a), .p(p));
  initial begin
    i_cmp.we = 1'b0;
    #1 $display("%b %b %b", is_z, is_5a, i_cmp.part === 4'bzzzz);
    i_cmp.we = 1'b1;
    #1 $display("%b %b %b", is_z, is_5a, p);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1 0 1\n0 1 1\n"), "{out}");
}

/// A task's output/inout argument of a different kind than the actual (a `real` actual for a
/// `bit [7:0]` formal) goes through a temporary of the formal's type, converted on the way in
/// and out (t_inout_pin_resizing).
#[test]
fn real_actual_for_integral_task_argument_natively() {
    let out = same(
        "real_task_arg",
        r#"module t;
  real dst_r;
  bit unsigned [7:0] su;
  bit signed [7:0] ss;
  task cp_u(output bit unsigned [7:0] dst, input bit unsigned [7:0] src); dst = src; endtask
  task cp_s(output bit signed [7:0] dst, input bit signed [7:0] src); dst = src; endtask
  task io_s(inout bit signed [7:0] io, input bit signed [7:0] src); io = io + src; endtask
  initial begin
    su = 7; cp_u(dst_r, su); $display("%0.1f", dst_r);
    ss = -7; cp_s(dst_r, ss); $display("%0.1f", dst_r);
    dst_r = -3.0; ss = -7; io_s(dst_r, ss); $display("%0.1f", dst_r);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("7.0\n-7.0\n-10.0\n"), "{out}");
}

/// An `inout` port connected to an interface net by hierarchical name shares its storage, so the
/// drivers on both sides resolve together (t_interface_inout_tristate).
#[test]
fn inout_port_aliases_a_hierarchical_net_natively() {
    let out = same(
        "inout_hier_alias",
        r#"interface ifc;
  wire [7:0] data;
endinterface
module dut (inout wire [7:0] data, input bit oe, input logic [7:0] val);
  assign data = oe ? val : 8'hzz;
endmodule
module t;
  ifc ifc0 ();
  bit oe, top_oe;
  logic [7:0] val, topval;
  assign ifc0.data = top_oe ? topval : 8'hzz;
  dut u (.data(ifc0.data), .oe(oe), .val(val));
  initial begin
    oe = 1; val = 8'hA5; top_oe = 0; topval = 0;
    #1 $display("%b", ifc0.data === 8'hA5);
    oe = 0; top_oe = 1; topval = 8'h3C;
    #1 $display("%b", ifc0.data === 8'h3C);
    top_oe = 0;
    #1 $display("%b", ifc0.data === 8'hzz);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1\n1\n1\n"), "{out}");
}

/// An `inout` port connected to a bit or part select of a net names those bits of the net: the
/// child's drivers and the parent's resolve together, pulls included (t_strength_buf_not,
/// t_tri_array_pull).
#[test]
fn inout_port_aliases_a_select_natively() {
    let out = same(
        "inout_select_alias",
        r#"module drv1 (inout wire b);
  reg v = 1;
  buf (strong0, pull1) u (b, v);
endmodule
module drv2 (input oe, input [1:0] d, inout wire [1:0] z);
  assign z = oe ? d : 2'bzz;
endmodule
module t;
  wire [3:0] bus;
  wire [5:0] wide;
  reg oe = 0;
  pullup pu0 (bus[0]);
  pullup pu1 (bus[1]);
  drv1 a (.b(bus[0]));
  drv1 b (.b(bus[3]));
  drv2 c (.oe(oe), .d(2'b10), .z(wide[4:3]));
  assign wide[3] = 1'b0;
  assign wide[1:0] = 2'bzz;
  initial begin
    #1 $display("%b %b", bus[1:0], bus[3]);
    $display("%b", wide[4:3] === 2'bz0);
    oe = 1;
    #1 $display("%b", wide[4:3] === 2'b10);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("11 1\n1\n1\n"), "{out}");
}

/// An output `wire` of a child and the parent's `wire` it drives are one net (IEEE 1800-2023
/// 23.3.3.1): a pull inside the child stays a pull next to the parent's strong driver, and the
/// two-state OR of disagreeing strong drivers is back for a design that has strengths.
#[test]
fn output_net_collapses_into_parent_net_natively() {
    let out = same(
        "out_net_collapse",
        r#"module c (output wire y);
  pulldown (y);
endmodule
module c1 (output wire y);
  pullup (y);
endmodule
module t;
  wire w, v, a;
  reg en = 0;
  c u (.y(w));
  c1 u1 (.y(v));
  assign w = en ? 1'b1 : 1'bz;
  assign v = en ? 1'b0 : 1'bz;
  assign a = en ? 1'b0 : 1'bz;
  assign a = 1'b1;
  initial begin
    #1 $display("%b %b", w === 1'b0, v === 1'b1);
    en = 1;
    #1 $display("%b %b %b", w === 1'b1, v === 1'b0, a === 1'b1);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1 1\n1 1 1\n"), "{out}");
}

/// A variable of unpacked struct type connected to `inout` ports aliases the child's port (slang
/// calls it an error and hands back an `Invalid` wrapper; Verilator accepts it), and a struct
/// with a 2-state member is a legal port type (t_tri_struct). A packed struct port is dropped as
/// Verilator drops it (issue #4925, t_tri_struct_packed): nothing crosses it.
#[test]
fn struct_variable_on_inout_ports_natively() {
    // variables on inout ports are illegal (23.3.3.3); Verilator accepts them
    let out = same_with(
        "tri_struct_inout",
        r#"typedef struct {bit x;} u_t;
typedef struct packed {logic [1:0] y;} p_t;
module mh (inout u_t i, inout u_t o, inout p_t pi, inout p_t po);
  assign o.x = i.x;
  assign po.y = pi.y;
endmodule
module t;
  u_t i, o;
  p_t pi, po;
  mh m (i, o, pi, po);
  initial begin
    i.x = 1; pi.y = 2'b10;
    #1 $display("%b %b", o.x, po.y);
    i.x = 0; pi.y = 2'b01;
    #1 $display("%b %b", o.x, po.y);
    $finish;
  end
endmodule
"#,
        &["--verilator-compat"],
    );
    assert!(out.starts_with("1 00\n0 00\n"), "{out}");
}

/// `assign W[i] = ...` drives one bit at a time: the bit driven for the previous index is
/// released, `pullup` on a vector pulls every bit, and two strong drivers of one strength
/// disagreeing resolve to their OR in a design with strengths (t_tri_select).
#[test]
fn variable_index_driver_and_vector_pullup_natively() {
    let out = same(
        "tri_select_dyn",
        r#"module top (input oe1, input oe2, input [1:0] a1, input [1:0] a2,
             output [3:0] w, output [1:0] y);
  assign w[a1] = oe2 ? a2[0] : 1'bz;
  assign w[a2] = oe1 ? a2[1] : 1'bz;
  wire [1:0] pad;
  assign pad = oe1 ? a1 : 2'bz;
  assign pad = oe2 ? a2 : 2'bz;
  assign y = pad;
  pullup p (pad);
endmodule
module t;
  reg oe1, oe2; reg [1:0] a1, a2;
  wire [3:0] w; wire [1:0] y;
  top d (oe1, oe2, a1, a2, w, y);
  initial begin
    oe1 = 0; oe2 = 1; a1 = 1; a2 = 0; #1 $display("%b %b", w, y);
    a1 = 2; a2 = 3; #1 $display("%b %b", w, y);
    oe1 = 1; a1 = 1; a2 = 2; #1 $display("%b %b", w, y);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("0000 00\n0100 11\n0100 11\n"), "{out}");
}

/// A constant net initialiser is in place before the variable initialisers that read the net,
/// Z bits included (t_tri_select_eqcase).
#[test]
fn net_initialiser_before_variable_initialiser_natively() {
    let out = same(
        "tri_net_init_order",
        r#"module t;
  wire [3:0] a = 4'b11z1;
  wire [3:0] k = 4'b1101;
  logic b = 1'bz === a[1];
  logic c = 1'bz === a[2];
  logic d = k[0];
  logic e = k[1];
  initial begin
    $display("%b%b%b%b", b, c, d, e);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1010\n"), "{out}");
}

/// An `inout` port tied to a concatenation of net bits carries the child's drivers to them.
#[test]
fn inout_port_on_a_concatenation_natively() {
    let out = same(
        "tri_inout_concat",
        r#"module a (input oe, inout [1:0] z);
  assign z = oe ? 2'b01 : 2'bzz;
endmodule
module t;
  wire [3:0] z10;
  reg oe = 0;
  pullup pu [3:0] (z10);
  a u0 (.oe(oe), .z({z10[0], z10[1]}));
  a u1 (.oe(~oe), .z({z10[2], z10[0]}));
  initial begin
    #1 $display("%b", z10);
    oe = 1;
    #1 $display("%b", z10);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.starts_with("1011\n1110\n"), "{out}");
}
