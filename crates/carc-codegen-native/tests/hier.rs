// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchies on the event kernel (no static schedule): native output equals the interpreter's.
mod common;
use common::*;
use std::fmt::Write as _;
use std::path::PathBuf;

/// The tests that switch generator env vars (`CARC_*`) one at a time: the variables are
/// process-wide and `cargo test` runs the tests of this binary on several threads.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_static_units(),
        0,
        "{name}: expected the event-kernel hierarchy path"
    );
}

/// As [`same`], for designs whose clocked logic is static beside event-driven comb blocks (the
/// static/dynamic boundary): the output must equal the interpreter's whichever path was taken.
fn same_mixed(name: &str, src: &str) {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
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

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const WIDTHS: [u32; 7] = [1, 3, 8, 13, 32, 33, 70];

fn expr(r: &mut Rng, sigs: &[(String, u32)], w: u32, depth: u32) -> String {
    let leaf = |r: &mut Rng| {
        if r.below(5) == 0 {
            format!("{w}'d{}", r.next() % 1000)
        } else {
            let (n, _) = &sigs[r.below(sigs.len())];
            format!("{w}'({n})")
        }
    };
    if depth == 0 {
        return leaf(r);
    }
    let a = expr(r, sigs, w, depth - 1);
    let b = expr(r, sigs, w, depth - 1);
    match r.below(10) {
        0 => format!("({a} + {b})"),
        1 => format!("({a} - {b})"),
        2 => format!("({a} * {b})"),
        3 => format!("({a} & {b})"),
        4 => format!("({a} | {b})"),
        5 => format!("({a} ^ {b})"),
        6 => format!("(~{a})"),
        7 => format!("({a} << {})", r.below(5)),
        8 => format!("(({a} < {b}) ? {b} : {a})"),
        _ => leaf(r),
    }
}

/// A random module `m<k>` with a parameter, its own processes (clocked, combinational, initial,
/// final), a task, a nested child, and ports.
fn module_text(
    r: &mut Rng,
    k: usize,
    child: Option<(usize, u32, u32)>,
    out: &mut String,
) -> (u32, u32) {
    let iw = WIDTHS[r.below(WIDTHS.len())];
    let ow = WIDTHS[r.below(WIDTHS.len())];
    let mut sigs: Vec<(String, u32)> = vec![("a".into(), iw), ("b".into(), ow)];
    let mut body = String::new();
    let _ = writeln!(body, "  localparam int P = {};", 1 + r.below(9));
    let nreg = 1 + r.below(3);
    for i in 0..nreg {
        let rw = WIDTHS[r.below(WIDTHS.len())];
        let _ = writeln!(body, "  logic [{}:0] r{i} = {rw}'d{};", rw - 1, i + 1);
        sigs.push((format!("r{i}"), rw));
    }
    let ncomb = r.below(3);
    let mut combs = vec![];
    for i in 0..ncomb {
        let cw = WIDTHS[r.below(WIDTHS.len())];
        let _ = writeln!(body, "  logic [{}:0] c{i};", cw - 1);
        combs.push((format!("c{i}"), cw, sigs.clone()));
        sigs.push((format!("c{i}"), cw));
    }
    for (n, cw, vis) in &combs {
        let e = expr(r, vis, *cw, 2);
        if r.below(2) == 0 {
            let _ = writeln!(body, "  always @* {n} = {e} + {cw}'(P);");
        } else {
            let _ = writeln!(body, "  assign {n} = {e};");
        }
    }
    if let Some((c, cow, ciw)) = child {
        let _ = writeln!(body, "  logic [{}:0] cy;", cow - 1);
        let ce = expr(r, &sigs, ciw, 1);
        let _ = writeln!(
            body,
            "  m{c} #(.Q({})) u(.clk(clk), .a({ce}), .b({cow}'({})), .y(cy));",
            r.below(5),
            sigs[r.below(sigs.len())].0
        );
        sigs.push(("cy".into(), cow));
    }
    for i in 0..nreg {
        let rw = sigs.iter().find(|(n, _)| *n == format!("r{i}")).unwrap().1;
        let e = expr(r, &sigs, rw, 2);
        match r.below(3) {
            0 => {
                let c = expr(r, &sigs, 1, 1);
                let _ = writeln!(body, "  always @(posedge clk) if ({c}) r{i} <= {e};");
            }
            // A blocking write of a register that other processes read at the same edge is a race
            // (Verilator and the interpreter order it differently), so the blocking assignment is
            // to a local.
            1 => {
                let _ = writeln!(
                    body,
                    "  always @(posedge clk) begin automatic logic [{}:0] t; t = {e}; r{i} <= t; end",
                    rw - 1
                );
            }
            _ => {
                let _ = writeln!(body, "  always @(posedge clk) r{i} <= {e};");
            }
        }
    }
    let _ = writeln!(body, "  initial $display(\"init %m P=%0d Q=%0d\", P, Q);");
    let _ = writeln!(body, "  final $display(\"fin %m %h\", r0);");
    let ye = expr(r, &sigs, ow, 2);
    let _ = writeln!(body, "  assign y = {ye};");
    let _ = writeln!(
        out,
        "module m{k} #(parameter int Q = 0) (input logic clk, input logic [{}:0] a, input logic [{}:0] b, output logic [{}:0] y);\n{body}endmodule",
        iw - 1,
        ow - 1,
        ow - 1
    );
    (ow, iw)
}

fn random_hier(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let mut src = String::new();
    let depth = 1 + r.below(3);
    let mut prev = None;
    let mut ws = (1, 1);
    for k in 0..depth {
        ws = module_text(&mut r, k, prev, &mut src);
        prev = Some((k, ws.0, ws.1));
    }
    let (ow, iw) = ws;
    let top_m = depth - 1;
    let _ = write!(
        src,
        "module top;\n  logic clk = 0;\n  logic [63:0] x = 64'h1234;\n  logic [{}:0] y0, y1;\n  m{top_m} #(.Q(1)) i0(.clk(clk), .a({iw}'(x)), .b({ow}'(x >> {})), .y(y0));\n  m{top_m} #(.Q(2)) i1(.clk(clk), .a({iw}'(y0)), .b({ow}'(x >> 3)), .y(y1));\n  initial begin\n    repeat (10) begin\n      #1 clk = 1; #1 clk = 0;\n      x = x * 64'd6364136223846793005 + 64'd1442695040888963407;\n      $display(\"%h %h %h\", y0, y1, i0.r0);\n    end\n    $finish;\n  end\nendmodule\n",
        ow - 1,
        r.below(7)
    );
    src
}

#[test]
fn random_hierarchies_native_equals_interp() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let n: u64 = std::env::var("CARC_HIER_RANDOM")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let base: u64 = std::env::var("CARC_HIER_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut on_kernel = 0;
    for seed in base..base + n {
        let d = elaborate_src(&format!("rh{seed}"), &random_hier(seed));
        let want = interp(&d);
        let got = run_generated(&d, &format!("rh{seed}"));
        assert_eq!(
            want, got,
            "seed {seed}: native differs from the interpreter"
        );
        if last_static_units() == 0 {
            on_kernel += 1;
        }
        let got = run_generated_hier(&d, &format!("rh{seed}"));
        assert_eq!(
            want, got,
            "seed {seed}: native (no inlining) differs from the interpreter"
        );
    }
    eprintln!("{n} random hierarchies checked, {on_kernel} on the event-kernel path");
}

#[test]
fn classes_queues_and_assoc_arrays() {
    same(
        "hier_dyn",
        r#"
package p;
  int total = 5;
  function automatic int twice(int x); return 2 * x; endfunction
endpackage
class Base;
  int a;
  static int count = 0;
  function new(int v); a = v; count++; endfunction
  virtual function int get(); return a; endfunction
endclass
class Der extends Base;
  function new(int v); super.new(v + 1); endfunction
  virtual function int get(); return a * 10; endfunction
endclass
module top;
  int q[$];
  int aa[string];
  int dyn[];
  Base b;
  Der d;
  initial begin
    d = new(4);
    b = d;
    $display("%0d %0d %0d", b.get(), Base::count, p::twice(p::total));
    q.push_back(3); q.push_front(9); q.push_back(b.get());
    $display("%0d %0d %p", q.size(), q.pop_front(), q);
    aa["x"] = 1; aa["y"] = 2;
    $display("%0d %0d %p", aa.size(), aa["y"], aa.exists("z"));
    dyn = new[3];
    dyn[1] = 7;
    $display("%p %0d", dyn, dyn.sum());
    b = null;
    if (b == null) $display("null");
    $finish;
  end
endmodule
"#,
    );
}

/// `Callee::Virtual`'s handle operand must be remapped by value compaction (carc-ir
/// `operands_mut`); a dead local store made the optimiser leave it dangling.
#[test]
fn virtual_call_after_dead_store() {
    same(
        "hier_virt_dead",
        r#"
class A; virtual function int f(); return 1; endfunction endclass
class B extends A; virtual function int f(); return 2; endfunction endclass
module top;
  initial begin
    A x; int dead;
    dead = 3; dead = 4;
    x = B'(new);
    $display("%0d", x.f());
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn concatenation_assignment_targets() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  logic [7:0] a, b;
  logic [3:0] c;
  logic [15:0] m [0:3];
  logic [15:0] v = 16'hbeef;
  int i = 2;
  initial begin
    {a, b} = v;
    $display("%h %h", a, b);
    {c, a[3:0], m[i][7:4]} = 12'h5a3;
    $display("%h %h %h", c, a, m[2]);
    {m[7][3:0], c} <= 8'h6c;
    #1 $display("%h %h", m[1], c);
    {b[7:4], b[3:0]} = 8'h12;
    $display("%h", b);
  end
endmodule
"#;
    let d = elaborate_src("concat_target", src);
    let want = interp(&d);
    assert_eq!(want, run_generated(&d, "concat_target"));
}

#[test]
fn comb_process_reading_real_and_array() {
    same(
        "comb_nonbit",
        r#"
module top;
  real r = 1.5;
  logic [7:0] m [0:3];
  string s = "a";
  logic [7:0] y;
  integer cnt = 0;
  always_comb y = m[1] + (r > 2.0 ? 8'd10 : 8'd1);
  always_comb begin
    cnt = cnt + 1;
    $display("s=%s", s);
  end
  initial begin
    m[1] = 5; m[0] = 3;
    #1 $display("y=%0d", y);
    r = 3.0; #1 $display("y=%0d", y);
    m[2] = 9; #1 $display("y=%0d", y);
    m[1] = 6; #1 $display("y=%0d", y);
    s = "bb"; #1 $display("cnt=%0d", cnt);
  end
endmodule
"#,
    );
}

#[test]
fn string_operations() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  string a = "Hello", b = "hello", c;
  int n;
  real r;
  logic [31:0] bits;
  initial begin
    n = a.len(); $display("%0d", n);
    c = {a, " ", b}; $display("%s %0d", c, c.len());
    $display("%0d %0d %0d", a == b, a != b, a < b);
    $display("%0d %0d %0d", a <= b, a > b, a >= b);
    $display("%0d %0d", a.compare(b), a.icompare(b));
    $display("%s %s", a.toupper(), a.tolower());
    c = "123"; $display("%0d", c.atoi());
    c = "ff"; $display("%0d", c.atohex());
    c = "17"; $display("%0d", c.atooct());
    c = "101"; $display("%0d", c.atobin());
    c = "2.5"; r = c.atoreal(); $display("%f", r);
    $display("%s %0d", a.substr(1, 3), a.getc(0));
    c = a; c.putc(0, "J"); $display("%s", c);
    c.itoa(-42); $display("%s", c);
    c.hextoa(255); $display("%s", c);
    c.octtoa(8); $display("%s", c);
    c.bintoa(5); $display("%s", c);
    c.realtoa(1.25); $display("%s", c);
    bits = "ABCD"; c = string'(bits); $display("%s", c);
    $display("%s", {3{a}});
  end
endmodule
"#;
    let d = elaborate_src("str_ops", src);
    let want = interp(&d);
    assert_eq!(want, run_generated(&d, "str_ops"));
    assert!(want.1.contains("HELLO"), "{want:?}");
}

#[test]
fn files_sformatf_and_timeformat() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    let src = format!(
        r#"
module top;
  integer fd, c, n;
  string s;
  initial begin
    $timeformat(-9, 2, " ns", 10);
    s = $sformatf("%0d-%s-%h", 42, "x", 8'hab);
    $display("%s", s);
    fd = $fopen("{dir}/carc_fio.txt", "w");
    $fdisplay(fd, "line %0d", 1);
    $fwrite(fd, "tail");
    $fclose(fd);
    fd = $fopen("{dir}/carc_fio.txt", "r");
    n = 0;
    c = $fgetc(fd);
    while (c != -1) begin $write("%c", c[7:0]); c = $fgetc(fd); n++; end
    $display("|%0d eof=%0d", n, $feof(fd));
    $display("%0d", $ftell(fd));
    $display("%0d", $fseek(fd, 2, 0));
    c = $fgetc(fd); $display("%0d", c);
    $display("%0d", $rewind(fd));
    c = $fgetc(fd); $display("%0d", c);
    $fclose(fd);
    $display("missing=%0d", $fopen("{dir}/no/such/dir/x", "r"));
    #5 $display("%t", $time);
    $printtimescale;
  end
endmodule
"#
    );
    let d = elaborate_src("fio", &src);
    let want = interp(&d);
    assert!(want.1.contains("line 1"), "{want:?}");
    assert_eq!(want, run_generated(&d, "fio"));
}

#[test]
fn readmem_into_unpacked_arrays() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    std::fs::write(
        format!("{dir}/carc_rm.hex"),
        "// comment\n@2\nAB cd\n/* c */ 0_1\n@0\nff\n",
    )
    .unwrap();
    std::fs::write(format!("{dir}/carc_rm.bin"), "1010 x1z0\n0101\n").unwrap();
    std::fs::write(format!("{dir}/carc_rm_bad.hex"), "@a\n11\n").unwrap();
    let src = format!(
        r#"
module ram(input logic clk);
  logic [7:0] mem [0:7];
  logic [3:0] up [3:0];
  logic [7:0] seen;
  initial begin
    foreach (mem[i]) mem[i] = 8'h11 * i;
    $readmemh("{dir}/carc_rm.hex", mem);
    up[0] = 4'bx1z0; $display("direct %b", up[0]);
    $readmemb("{dir}/carc_rm.bin", up);
    $readmemh("{dir}/carc_rm.hex", mem, 5, 6);
    $readmemh("{dir}/carc_rm_missing.hex", mem);
    for (int i = 0; i < 8; i++) $write("%h ", mem[i]);
    $display("");
    for (int i = 0; i < 4; i++) $write("%b ", up[i]);
    $display("");
  end
endmodule
module top;
  logic clk = 0;
  ram r(.clk(clk));
  logic [7:0] big [9:0];
  initial begin
    #1 $readmemh("{dir}/carc_rm_bad.hex", big);
    $display("not reached");
  end
endmodule
"#
    );
    let d = elaborate_src("readmem", &src);
    let want = interp(&d);
    assert!(want.1.contains("ab"), "{want:?}");
    assert_eq!(want, run_generated(&d, "readmem"));
}

#[test]
fn readmem_into_associative_arrays() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    std::fs::write(format!("{dir}/carc_ra.hex"), "@10\nAB cd\n@ffff0000\n01\n").unwrap();
    let src = format!(
        r#"
module mem;
  bit [7:0] m [bit [31:0]];
  logic [3:0] n [int];
  initial begin
    $readmemh("{dir}/carc_ra.hex", m);
    $readmemh("{dir}/carc_ra.hex", n, 16, 16);
    $display("%0d %h %h %h %h", m.num(), m[32'h10], m[32'h11], m[32'hffff0000], n[16]);
  end
endmodule
module top;
  mem a();
  mem b();
endmodule
"#
    );
    let d = elaborate_src("readmem_assoc", &src);
    let want = interp(&d);
    assert!(want.1.contains("ab"), "{want:?}");
    assert_eq!(want, run_generated(&d, "readmem_assoc"));
}

#[test]
fn event_list_with_computed_constant_indices() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // The index values live in the body, outside the event list: the optimiser must keep them
    // and the arming function must evaluate constant arithmetic (`prefill_consts`).
    let src = r#"
module top;
  localparam int LO = 1;
  logic [7:0] a = 0;
  int n = 0;
  always @(a[LO+1], a[7-LO]) begin
    n = n + 1;
    $display("woke n=%0d a=%b", n, a);
  end
  initial begin
    #1 a[0] = 1;
    #1 a[2] = 1;
    #1 a[6] = 1;
    #1 a[3] = 1;
    #1 $finish;
  end
endmodule
"#;
    let mut d = elaborate_src("evidx", src);
    let _ = carc_opt::optimize(&mut d, &carc_opt::Options::default());
    let want = interp(&d);
    assert!(want.1.contains("woke n=2"), "{want:?}");
    assert_eq!(want, run_generated(&d, "evidx"));
}

#[test]
fn wait_condition() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  logic [3:0] a = 0;
  int n = 0;
  event e;
  initial begin
    wait (a == 4'd3);
    $display("a is 3 at %0t n=%0d", $time, n);
    wait (a == 4'd3) $display("immediate");
    wait (n >= 2);
    $display("n>=2 at %0t", $time);
    $finish;
  end
  initial begin
    #5 a = 1;
    #5 a = 3;
    #5 n = 1;
    #5 n = 2;
  end
endmodule
"#;
    let d = elaborate_src("waitc", src);
    let want = interp(&d);
    assert!(want.1.contains("a is 3 at 10"), "{want:?}");
    assert_eq!(want, run_generated(&d, "waitc"));
}

#[test]
fn unpacked_array_port_and_aggregate_parameter() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module sub #(parameter int P[3] = '{1, 2, 3}) (input logic [3:0] a [2], output logic [3:0] y [2]);
  assign y[0] = a[1] + P[0];
  assign y[1] = a[0] + P[2];
endmodule
module top;
  logic [3:0] x [2];
  logic [3:0] z [2];
  sub #(.P('{4, 5, 6})) u (.a(x), .y(z));
  initial begin
    x[0] = 4'd1; x[1] = 4'd7;
    #1 $display("%0d %0d", z[0], z[1]);
    x[0] = 4'd2;
    #1 $display("%0d %0d", z[0], z[1]);
  end
endmodule
"#;
    let d = elaborate_src("arrport", src);
    let want = interp(&d);
    assert!(want.1.contains("11 7"), "{want:?}");
    assert_eq!(want, run_generated(&d, "arrport"));
}

#[test]
fn two_tops() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module t1; initial #2 $display("t1 %m"); endmodule
module t2; initial #1 $display("t2 %m"); endmodule
"#;
    let d = elaborate_src("twotops", src);
    assert_eq!(d.tops.len(), 2);
    let want = interp(&d);
    assert!(want.1.contains("t2 t2"), "{want:?}");
    assert_eq!(want, run_generated(&d, "twotops"));
}

#[test]
fn concatenation_targets_in_composite_storage() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  logic [7:0] m [4];
  logic [3:0] q [$];
  logic [3:0] a [int];
  logic [3:0] x;
  int i = 2;
  initial begin
    q.push_back(0);
    q.push_back(0);
    {m[1], x} = 12'hABC;
    {m[i], m[3]} = 16'h1234;
    {q[1], a[7], x} = 12'h567;
    $display("%h %h %h %h %h %h %h", m[1], m[2], m[3], q[1], a[7], x, a.num());
  end
endmodule
"#;
    let d = elaborate_src("concat_composite", src);
    let want = interp(&d);
    assert!(want.1.contains("ab 12 34"), "{want:?}");
    assert_eq!(want, run_generated(&d, "concat_composite"));
}

/// A queue living in a composite (here an unpacked array of queues) is reached through path steps
/// that are used twice (read the aggregate, store it back): the step values must be cloned.
#[test]
fn queue_in_composite_storage_and_keyword_port_names() {
    same(
        "hier_qelem",
        r#"
module top;
  int qa[2][$];
  logic in, type_;
  initial begin
    qa[0].push_back(5); qa[0].push_back(6); qa[1].push_front(1);
    $display("%0d %0d %0d %p", qa[0].size(), qa[0].pop_front(), qa[1].size(), qa[0]);
    in = 1; type_ = ~in;
    $display("%b %b", in, type_);
    $finish;
  end
endmodule
"#,
    );
}

/// t_order_multialways: combinational blocks that read a variable before the same block assigns
/// it, ordered only by sensitivity (an `always @(f2, g2)` that writes g2 after reading it).
#[test]
fn comb_blocks_with_read_before_write_order() {
    same_mixed(
        "hier_order_multi",
        r#"
module top;
  reg clk = 0;
  reg [31:0] in_a, e2, f2, g2, h2;
  always @(f2, g2) begin
    h2 = {g2[15:0], g2[31:16]};
    g2 = {f2[15:0], f2[31:16]};
  end
  always @(in_a, e2) begin
    f2 = {e2[15:0], e2[31:16]};
    e2 = in_a;
  end
  integer cyc = 1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    $display("%0d %h %h %h", cyc, in_a, g2, h2);
    if (cyc == 1) in_a <= 32'h89a14fab;
    if (cyc == 2) in_a <= 32'hf4c11a42;
    if (cyc == 5) $finish;
  end
endmodule
"#,
    );
}

#[test]
fn finish_inside_a_loop_ends_the_process() {
    same(
        "finish_in_loop",
        r#"
module t;
  int loops;
  initial begin
    #1;
    while (1'b1) begin
      $write("*-* All Finished *-*\n");
      $finish;
      if (++loops > 100) $stop;
    end
  end
endmodule
"#,
    );
}

#[test]
fn unpacked_array_variable_initialiser() {
    same(
        "unpacked_var_init",
        r#"
module t;
  function automatic int g(int a); return a * 3; endfunction
  int a [3] = '{g(1), g(2), 7};
  logic [7:0] b [2][2] = '{'{8'h1, 8'h2}, '{8'h3, 8'h4}};
  initial begin
    $display("%0d %0d %0d %h %h", a[0], a[1], a[2], b[0][1], b[1][0]);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn array_ref_arguments() {
    same(
        "array_ref_args",
        r#"
module t;
  task automatic fun_array(ref int af[2], const ref int cf[2]);
    af[0] = cf[1] + 1;
    af[1] = cf[0] + 2;
  endtask
  initial begin
    int ca[2];
    int ra[2];
    ca[0] = 32'h1234;
    ca[1] = 32'h2345;
    fun_array(ra, ca);
    $display("%h %h", ra[0], ra[1]);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn explicit_list_loop_settles_at_time_zero() {
    same(
        "combo_loop_settle",
        r#"
module t;
  logic clk = 0;
  integer cyc = 1;
  reg [31:0] runner = 5;
  reg [31:0] runnerm1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (cyc != 0) begin
      cyc <= cyc + 1;
      if (cyc == 1) $display("r1=%0d", runner);
      if (cyc == 2) runner = 20;
      if (cyc == 3) begin $display("r3=%0d", runner); $finish; end
    end
  end
  always @(runner) runnerm1 = runner - 32'd1;
  always @(runnerm1) begin
    if (runner > 0) begin
      runner = runnerm1;
      $display("[%0t] runner=%0d", $time, runner);
    end
  end
endmodule
"#,
    );
}

#[test]
fn fork_join_any_and_tasks_that_wait() {
    same(
        "hier_fork_tasks",
        r#"
module t;
  int x;
  task automatic w(int d); #d; x += d; $display("w %0d at %0t", d, $time); endtask
  task automatic nest(int d); w(d); w(d + 1); endtask
  initial begin
    fork
      w(3);
      begin w(1); w(5); end
    join_any
    $display("after any %0t x=%0d", $time, x);
    fork w(2); nest(4); join
    $display("done %0t x=%0d", $time, x);
    fork w(1); w(2); join_none
    $display("none %0t", $time);
    #10 disable fork;
    $display("end %0t", $time);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn fork_branches_copy_locals() {
    same(
        "hier_fork_locals",
        r#"
module t;
  initial begin
    for (int i = 0; i < 3; i++) begin
      automatic int j = i * 10;
      fork
        begin #(i + 1); $display("a i=%0d j=%0d at %0t", i, j, $time); end
        begin #(i + 2); j = j + 1; $display("b j=%0d at %0t", j, $time); end
      join_none
    end
    #20 $display("end");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn always_on_event_retriggers_itself() {
    same(
        "hier_event_self",
        r#"
module t;
  int cyc;
  event e;
  always @(e) begin
    $display("e=%0d", e.triggered);
    ->e;
    cyc = cyc + 1;
    if (cyc >= 5) begin $display("Fin"); $finish; end
  end
  initial begin #1; ->e; #1; end
endmodule
"#,
    );
}

#[test]
fn events_in_arrays_and_class_fields() {
    same(
        "hier_event_loc",
        r#"
class C;
  event ev;
  int n;
  task waiter(string nm);
    @(ev); $display("%s woke at %0t", nm, $time);
  endtask
  task wait_n(int v);
    @(n); $display("n=%0d at %0t (want %0d)", n, $time, v);
  endtask
endclass
module t;
  event arr[3];
  C c = new;
  initial begin
    fork
      begin @(arr[1]); $display("arr1 %0t", $time); end
      begin @(arr[2]); $display("arr2 %0t", $time); end
      c.waiter("w1");
      c.wait_n(7);
    join_none
    #1 ->arr[2];
    #1 ->arr[1];
    #1 ->c.ev;
    #1 c.n = 7;
    #1 $finish;
  end
endmodule
"#,
    );
}

#[test]
fn process_self_status_kill() {
    same(
        "hier_process_self",
        r#"
module t;
  process p1, p2;
  initial begin
    p1 = process::self();
    $display("self status %0d", p1.status());
    #5 $display("end");
    $finish;
  end
  initial begin
    p2 = process::self();
    #100 $display("not reached");
  end
  initial begin
    #1;
    $display("p2 %0d", p2.status());
    p2.kill();
    $display("p2 %0d", p2.status());
    #1 $display("p1 %0d", p1.status());
  end
endmodule
"#,
    );
}

/// A per-instance storage struct with thousands of owning fields must not get a drop glue
/// (`ManuallyDrop`): its single function with an unwind edge per field took 7 of 8.5 minutes of
/// rustc on VeeR-EL2 (`docs/spikes/v6-codesize.md`). Here the threshold is lowered to 4 fields;
/// the result must still equal the interpreter's, and a struct under the threshold keeps its glue.
#[test]
fn huge_instance_storage_is_not_dropped() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module child(input logic go);
  logic [7:0] a = 1, b = 2, c = 3, e = 4, f = 5, g = 6;
  logic [31:0] sum;
  initial begin
    #1;
    a = a + 1; b = b + 1; c = c + 1; e = e + 1; f = f + 1; g = g + 1;
    sum = a + b + c + e + f + g;
    $display("sum=%0d", sum);
  end
endmodule
module t;
  logic go = 0;
  child c(.go(go));
  initial begin
    #1 go = 1;
    #2 $finish;
  end
endmodule
"#;
    let d = elaborate_src("hier_nodrop", src);
    let want = interp(&d);
    assert!(want.1.contains("sum=27"), "unexpected output: {want:?}");
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(|p| PathBuf::from(p).join("native-tests"))
        .unwrap_or_else(|| tmp.join("carc-cn-target"));
    let generate = |no_drop_fields: usize, tag: &str| {
        let dir = tmp.join(format!("carc-cn-hier-nodrop-{tag}"));
        let opts = carc_codegen_native::GenOptions {
            crate_prefix: format!("n_nodrop_{tag}"),
            inline_hier: false,
            no_drop_fields,
            ..Default::default()
        };
        let rep = carc_codegen_native::generate(&d, &opts, &dir).expect("generates");
        let text =
            std::fs::read_to_string(dir.join(format!("c/n_nodrop_{tag}_top/src/main.rs"))).unwrap();
        (rep, text)
    };
    let (_, dflt) = generate(1024, "dflt");
    assert!(
        !dflt.contains("ManuallyDrop<WI"),
        "a small storage struct lost its drop glue"
    );
    let (rep, low) = generate(4, "low");
    assert!(
        low.contains("ManuallyDrop<WI1>"),
        "a storage struct over the threshold keeps its drop glue"
    );
    // the design with the lowered threshold builds and prints what the interpreter prints
    let exe = carc_codegen_native::build(&rep, &target).expect("builds");
    let out = std::process::Command::new(&exe).output().expect("runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("sum=27"), "native output: {text}");
}

/// Triggers on wide (> 128 bit) values are static: an edge looks at bit 0 of the vector (word 0),
/// a change compares the whole vector, and the units that wait on them run on the static schedule, not
/// on the event kernel (C906 has them).
#[test]
fn triggers_on_wide_values_are_static() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module tb;
  logic clk = 0;
  // zero while `clk` is 0: the time-0 settle does not move `bus` (the interpreter fires no
  // settle edges, native fires them for a net with several readers: divergences.md)
  wire [199:0] bus = {49'b0, clk, 146'b0, clk, 2'b0, clk};
  logic [7:0] pc = 0, cc = 0;
  always @(posedge bus) pc <= pc + 1;
  always @(bus) cc <= cc + 1;
  initial forever #5 clk = ~clk;
  initial begin
    #52;
    $display("pc=%0d cc=%0d", pc, cc);
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("wide_trigger", src);
    let want = interp(&d);
    // `cc` counts the ten changes of `clk` (5.053 also ran `@(bus)` once at time 0: 11).
    assert!(want.1.contains("pc=5 cc=10"), "unexpected output: {want:?}");
    let got = run_generated(&d, "wide_trigger");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_static_units() > 0,
        "the wide triggers kept the units on the event kernel"
    );
}

/// Level-sensitive processes over elements of an unpacked array (`always @(mem[1] or mem[2])`)
/// and over the whole array (`always @*` with a variable index) run on the static schedule: the
/// sample is the element, or a copy of the elements compared with the previous one (C906's debug
/// module has `always @(... or progbuf[4] or progbuf[5] ...)`).
#[test]
fn level_triggers_on_an_unpacked_array_are_static() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module tb;
  bit clk = 0;
  bit [7:0] mem [0:3];
  bit [1:0] idx = 0;
  bit [7:0] rd = 0, n = 1, tot = 0, sum = 0;
  always @(posedge clk) begin mem[idx] <= n; idx <= idx + 1; n <= n + 3; end
  always @(mem[1] or mem[2]) tot <= mem[1] + mem[2];
  always @* rd = mem[idx];
  always @(rd) sum <= sum + rd;
  initial forever #5 clk = ~clk;
  initial begin
    #82;
    $display("rd=%0d idx=%0d tot=%0d sum=%0d", rd, idx, tot, sum);
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("array_level", src);
    let want = interp(&d);
    assert!(want.1.contains("tot="), "unexpected output: {want:?}");
    let got = run_generated(&d, "array_level");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_static_units() > 0,
        "the array level term kept the unit on the event kernel"
    );
}

/// Three `always @*` blocks of a child share one module-level loop variable (HummingbirdV2-E203
/// `sirv_plic_man`): each writes it before reading it, so it must not wake the others (the event
/// kernel ran them for ever, each run changing the variable under the other two).
#[test]
fn star_blocks_sharing_loop_variable() {
    same(
        "hier_star_shared_loop_var",
        r#"
module child(output logic [3:0] x, output logic [3:0] y, output logic [3:0] z);
  logic [3:0] a, b, c;
  integer ii;
  initial begin
    a = 4'b0100; b = 4'b0111; c = 4'b1111;
    #2 a = 4'b0000; b = 4'b0001;
  end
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
endmodule
module t;
  logic [3:0] x, y, z;
  child u(.*);
  initial begin
    #1 $display("%0t x=%0d y=%0d z=%0d", $time, x, y, z);
    #2;
    #1 $display("%0t x=%0d y=%0d z=%0d", $time, x, y, z);
    $finish;
  end
endmodule
"#,
    );
}

/// Read-only methods of an associative array (`exists`, `size`, `first`/`next`) must look at the
/// stored array in place: a copy of the whole array per call made a memory model with
/// `logic [7:0] mem [int]` (BlackParrot's DRAM) clone its image every cycle.
#[test]
fn read_only_assoc_methods_do_not_copy_the_array() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let name = "hier_assoc_peek";
    let src = r#"
module top;
  logic [7:0] mem [int];
  int k;
  int n;
  initial begin
    mem[3] = 8'h11; mem[9] = 8'h22; mem[40] = 8'h33;
    n = 0;
    if (mem.exists(9)) n += 1;
    if (!mem.exists(10)) n += 10;
    n += mem.size() * 100;
    if (mem.first(k)) n += k * 1000;
    if (mem.next(k)) n += k * 100000;
    $display("%0d %0d %p", n, k, mem.exists(40));
    $finish;
  end
endmodule
"#;
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "native differs from the interpreter");
    let s = last_source();
    assert!(
        s.contains("peek_steps"),
        "read-only aggregate methods should peek at the array in place"
    );
}

/// A big instance's storage struct is cut into groups (`i0.g<j>.s<v>`): rustc looks a field up by
/// name in the struct's field list (the flat OpenTitan's 177 000-field `WI0` took 265 s of type
/// checking). `CARC_WI_GROUP=1` reaches the shape with a small instance; the output equals the
/// interpreter's and `CARC_NO_WI_GROUP=1` gives one flat struct.
#[test]
fn big_instance_storage_is_grouped() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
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
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("wi_group", src);
    let want = interp(&d);
    // SAFETY: tests of this binary run with --test-threads 1 (CARC env switches)
    unsafe { std::env::set_var("CARC_WI_GROUP", "1") };
    let got = run_generated_hier(&d, "wi_group_on");
    let grouped = last_source();
    unsafe { std::env::remove_var("CARC_WI_GROUP") };
    assert_eq!(want, got, "grouped storage differs from the interpreter");
    assert!(
        grouped.contains("g0 {\n"),
        "no group struct: {}",
        grouped
            .lines()
            .filter(|l| l.contains("WI"))
            .take(12)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(grouped.contains("pub g0: WI"), "no group field");
    unsafe { std::env::set_var("CARC_WI_GROUP", "1") };
    unsafe { std::env::set_var("CARC_NO_WI_GROUP", "1") };
    let got2 = run_generated_hier(&d, "wi_group_off");
    let flat = last_source();
    unsafe { std::env::remove_var("CARC_WI_GROUP") };
    unsafe { std::env::remove_var("CARC_NO_WI_GROUP") };
    assert_eq!(want, got2);
    assert!(
        !flat.contains("pub g0: WI"),
        "switch did not turn grouping off"
    );
}

/// Constant initial storage of a grouped instance is a table (`ops::init_bitvecs`, hex varints in
/// one string) instead of a `write` statement per field: wide, four-state and zero-width-gap
/// parameters and variables, with `string`/`real` variables sharing groups with the `BitVec`
/// ones (those keep their statements; the group is `#[repr(C)]` with the `BitVec`s first). Native
/// output equals the interpreter's with the table, with groups of 1 and 2 fields, and without it
/// (`CARC_NO_INIT_TABLE=1`).
#[test]
fn constant_initial_storage_is_a_table() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module child #(parameter logic [99:0] P = 100'hx1234_5678_9abc_def0_1234_5678,
               parameter bit [7:0] Q = 8'h3c, parameter int R = 5,
               parameter logic [3:0] Z = 4'bz01x)
  (input logic clk, output logic [99:0] y);
  logic [99:0] r;
  bit [130:0] wide;
  logic [2:0] sm;
  string s;
  real f;
  always @(posedge clk) r <= (r === 100'bx) ? P : r + R;
  assign y = r;
  initial begin
    s = "child";
    f = 1.5;
    $display("%s %m P=%h Q=%h R=%0d Z=%b wide=%h r=%h sm=%b f=%f", s, P, Q, R, Z, wide, r, sm, f);
  end
endmodule
module top;
  logic clk = 0;
  logic [99:0] y0, y1;
  child #(.R(3)) c0 (.clk(clk), .y(y0));
  child #(.P(100'h7f_0000_0000_0000_0000_0001), .Q(8'hff), .Z(4'b1010)) c1 (.clk(clk), .y(y1));
  always #1 clk = ~clk;
  initial begin
    repeat (6) begin
      @(posedge clk); #0 $display("%h %h", y0, y1);
    end
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("init_tab", src);
    let want = interp(&d);
    for (group, name) in [("1", "init_tab_g1"), ("2", "init_tab_g2")] {
        // SAFETY: tests of this binary run with --test-threads 1 (CARC env switches)
        unsafe { std::env::set_var("CARC_WI_GROUP", group) };
        let got = run_generated_hier(&d, name);
        let on = last_source();
        unsafe { std::env::remove_var("CARC_WI_GROUP") };
        assert_eq!(
            want, got,
            "table (groups of {group}) differs from the interpreter"
        );
        assert!(
            on.contains("ops::init_bitvecs("),
            "no table (groups of {group}): {}",
            on.lines()
                .filter(|l| l.contains("WI") || l.contains("winit") || l.contains("_init"))
                .take(30)
                .collect::<Vec<_>>()
                .join("\n")
        );
        assert!(
            on.contains("#[repr(C)]\npub struct WI"),
            "group is not repr(C)"
        );
    }
    unsafe { std::env::set_var("CARC_WI_GROUP", "2") };
    unsafe { std::env::set_var("CARC_NO_INIT_TABLE", "1") };
    let got = run_generated_hier(&d, "init_tab_off");
    let off = last_source();
    unsafe { std::env::remove_var("CARC_WI_GROUP") };
    unsafe { std::env::remove_var("CARC_NO_INIT_TABLE") };
    assert_eq!(want, got);
    assert!(
        !off.contains("ops::init_bitvecs("),
        "switch did not turn the table off"
    );
}

/// The same for the flat model's `WG<j>` field groups (`CARC_WGROUP`): wide four-state and
/// two-state state of a statically scheduled design lives in the world.
#[test]
fn constant_initial_world_storage_is_a_table() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top(input logic clk);
  parameter logic [199:0] P = 200'hx1234_5678_9abc_def0_1234_5678_9abc_def0_1234_5678;
  parameter bit [70:0] Q = 71'h7f_0000_0000_0000_0001;
  logic [199:0] a;
  bit [199:0] b;
  logic [2:0] c;
  logic [64:0] d;
  logic [199:0] e = P;
  always @(posedge clk) begin
    a <= (a === 200'bx) ? P : a + 200'd3;
    b <= b + {129'd0, Q};
    d <= {c, 62'd7} ^ d;
    c <= c + 3'd1;
  end
  always @(posedge clk) e <= {e[198:0], e[199]} ^ a;
endmodule
module tb;
  logic clk = 0;
  top t(.clk(clk));
  always #1 clk = ~clk;
  initial begin
    repeat (7) begin
      @(posedge clk); #0 $display("%h %h %b %h %h", t.a, t.b, t.c, t.d, t.e);
    end
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("init_tab_world", src);
    let want = interp(&d);
    // SAFETY: tests of this binary run with --test-threads 1 (CARC env switches)
    unsafe { std::env::set_var("CARC_WGROUP", "1") };
    let got = run_generated(&d, "init_tab_world_on");
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_INIT_TABLE", "1") };
    let got_off = run_generated(&d, "init_tab_world_off");
    let off = last_source();
    unsafe { std::env::remove_var("CARC_WGROUP") };
    unsafe { std::env::remove_var("CARC_NO_INIT_TABLE") };
    assert_eq!(want, got, "table differs from the interpreter");
    assert_eq!(want, got_off);
    assert!(
        on.contains("ops::init_bitvecs("),
        "no table: {}",
        on.lines()
            .filter(|l| l.contains("struct W") || l.contains("winit"))
            .take(20)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        on.contains("#[repr(C)]\npub struct WG"),
        "group is not repr(C)"
    );
    assert!(
        !off.contains("ops::init_bitvecs("),
        "switch did not turn the table off"
    );
}
