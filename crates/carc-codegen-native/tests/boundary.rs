// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The static/dynamic boundary (docs/perf-dynamic.md): testbench-style event-driven code around
//! statically scheduled logic must behave exactly like the interpreter, with the static logic
//! still static. Hand-written shapes first, then a seeded generator of the same shapes
//! (`CARC_BOUNDARY_CASES=<n>` runs more seeds).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("boundary");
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
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// Native equals the interpreter, and at least `min_static` units took the static path.
fn check(name: &str, src: &str, min_static: usize) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{src}"
    );
    let n = last_static_units();
    assert!(
        n >= min_static,
        "{name}: {n} static units, wanted at least {min_static}\n{src}"
    );
    got.1
}

/// A dynamic monitor on the clock edge reads a static flop and a static comb output: it must see
/// the values from before the edge's non-blocking commit, as the interpreter's monitor does.
#[test]
fn monitor_reads_flop_and_comb_before_commit() {
    let out = check(
        "bnd_monitor",
        r#"module top;
  logic clk = 0;
  logic [7:0] cnt, nxt, y;
  logic [7:0] in;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= nxt;
  assign nxt = cnt + in;
  assign y = cnt ^ 8'h55;
  always @(posedge clk) begin
    $display("%0t mon cnt=%0d y=%0d", $time, cnt, y);
    #1;
  end
  initial begin
    in = 1;
    #23 in = 3;
    #30 in = 0;
    #40 $finish;
  end
endmodule
"#,
        // flop, `y`, and `nxt` (which wire substitution folds into the flop)
        2,
    );
    assert!(out.contains("mon cnt=0 y=85"), "{out}");
    assert!(out.lines().count() >= 6, "{out}");
}

/// A dynamic thread waits on a static output and writes a static input in reaction.
#[test]
fn wait_on_static_output_and_drive_static_input() {
    let out = check(
        "bnd_wait",
        r#"module top;
  logic clk = 0;
  logic [7:0] cnt, nxt;
  logic go;
  logic [3:0] hits;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= nxt;
  assign nxt = go ? cnt + 8'd1 : cnt;
  initial begin
    go = 0;
    #12 go = 1;
    wait (cnt == 8'd4);
    $display("%0t reached cnt=%0d", $time, cnt);
    go = 0;
    #25 go = 1;
    wait (cnt == 8'd7);
    $display("%0t reached cnt=%0d", $time, cnt);
    #20 $finish;
  end
endmodule
"#,
        // flop; `nxt` is folded into it by wire substitution (was 2 units)
        1,
    );
    assert!(out.contains("reached cnt=4"), "{out}");
    assert!(out.contains("reached cnt=7"), "{out}");
}

/// A static flop makes a derived clock; a dynamic thread waits on its edge.
#[test]
fn dynamic_waiter_on_static_derived_clock() {
    let out = check(
        "bnd_derived",
        r#"module top;
  logic clk = 0;
  logic div = 0;
  logic [7:0] n, m;
  always #5 clk = ~clk;
  always @(posedge clk) div <= ~div;
  always @(posedge div) m <= m + 8'd1;
  always @(posedge div) begin
    $display("%0t div edge m=%0d", $time, m);
    #1;
  end
  initial begin
    m = 0;
    #100 $finish;
  end
endmodule
"#,
        2,
    );
    assert!(out.lines().count() >= 4, "{out}");
}

/// A dynamic non-blocking write to a static flop's input is sampled by the flop in the next cycle.
#[test]
fn dynamic_nba_into_static_flop() {
    let out = check(
        "bnd_nba",
        r#"module top;
  logic clk = 0;
  logic [7:0] d, q;
  always #5 clk = ~clk;
  always @(posedge clk) q <= d + 8'd1;
  always @(posedge clk) begin
    d <= d + 8'd3;
    #1;
  end
  always @(negedge clk) $display("%0t d=%0d q=%0d", $time, d, q);
  initial begin
    d = 0;
    #60 $finish;
  end
endmodule
"#,
        1,
    );
    assert!(out.lines().count() >= 5, "{out}");
}

// ---- seeded generator ------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }
    fn chance(&mut self, pct: usize) -> bool {
        self.below(100) < pct
    }
}

fn operand(r: &mut Rng, names: &[String]) -> String {
    if names.is_empty() || r.chance(20) {
        format!("8'd{}", r.below(256))
    } else {
        names[r.below(names.len())].clone()
    }
}

fn expr(r: &mut Rng, names: &[String], depth: u32) -> String {
    if depth == 0 || r.chance(35) {
        return operand(r, names);
    }
    let a = expr(r, names, depth - 1);
    let b = expr(r, names, depth - 1);
    match r.below(6) {
        0 => format!("({a} + {b})"),
        1 => format!("({a} ^ {b})"),
        2 => format!("({a} & {b})"),
        3 => format!("({a} | {b})"),
        4 => format!("({a} - {b})"),
        _ => format!("(({a}) > ({b}) ? {a} : {b})"),
    }
}

/// A design with a `#` clock, static flops and comb logic, testbench stimulus away from the clock
/// edges, dynamic monitors on the edge (with a delay, so they stay event-driven) and a `wait`.
fn gen_sv(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let nin = 1 + r.below(2);
    let nreg = 2 + r.below(3);
    let ncomb = 1 + r.below(3);
    let ins: Vec<String> = (0..nin).map(|i| format!("in{i}")).collect();
    let regs: Vec<String> = (0..nreg).map(|i| format!("r{i}")).collect();
    let combs: Vec<String> = (0..ncomb).map(|i| format!("w{i}")).collect();
    let mut s = String::from("module top;\n  logic clk = 0;\n  always #5 clk = ~clk;\n");
    for n in ins.iter().chain(&regs).chain(&combs) {
        s += &format!("  logic [7:0] {n};\n");
    }
    // comb logic reads inputs, registers and earlier comb outputs
    let mut avail: Vec<String> = ins.iter().chain(&regs).cloned().collect();
    for c in &combs {
        s += &format!("  assign {c} = {};\n", expr(&mut r, &avail, 2));
        avail.push(c.clone());
    }
    // flops
    let derived = r.chance(30);
    for (i, reg) in regs.iter().enumerate() {
        let e = expr(&mut r, &avail, 2);
        let clk = if derived && i == nreg - 1 {
            "dclk"
        } else {
            "clk"
        };
        if clk == "dclk" {
            s += "  logic dclk = 0;\n  always @(posedge clk) dclk <= ~dclk;\n";
        }
        s += &format!("  always @(posedge {clk}) {reg} <= {e};\n");
    }
    // monitors: dynamic (a delay inside), reading registers and comb outputs
    let nmon = 1 + r.below(2);
    for m in 0..nmon {
        let edge = if r.chance(50) {
            "posedge clk"
        } else {
            "negedge clk"
        };
        let rd: Vec<&String> = regs.iter().chain(&combs).collect();
        let a = rd[r.below(rd.len())];
        let b = rd[r.below(rd.len())];
        s += &format!(
            "  always @({edge}) begin\n    $display(\"m{m} %0t {a}=%0d {b}=%0d\", $time, {a}, {b});\n    #1;\n  end\n"
        );
    }
    // stimulus away from the clock edges (edges are at 5 mod 10)
    s += "  initial begin\n";
    for i in &ins {
        s += &format!("    {i} = 8'd{};\n", r.below(256));
    }
    let steps = 4 + r.below(4);
    s += "    #2\n";
    for _ in 0..steps {
        // multiples of 10 after #2: always 2 mod 10, away from the edges (5 mod 10)
        s += &format!("    #{}\n", 10 * (1 + r.below(3)));
        let i = &ins[r.below(nin)];
        s += &format!("    {i} = 8'd{};\n", r.below(256));
    }
    s += "    #200 $finish;\n  end\n";
    if r.chance(60) {
        let reg = &regs[r.below(nreg)];
        // a `wait` that may never fire is fine: the run ends at $finish
        s += &format!(
            "  initial begin\n    wait ({reg} > 8'd{});\n    $display(\"wait %0t {reg}=%0d\", $time, {reg});\n  end\n",
            r.below(200)
        );
    }
    s += "endmodule\n";
    s
}

#[test]
fn random_testbench_shapes_match_the_interpreter() {
    let n: u64 = std::env::var("CARC_BOUNDARY_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    for seed in 1..=n {
        let src = gen_sv(seed);
        check(&format!("bnd_rand{seed}"), &src, 1);
    }
}
