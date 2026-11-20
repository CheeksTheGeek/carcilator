// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The static (typed, scheduled) path against the interpreter, with the path asserted taken:
//! the carc-emit designs with hierarchy, and randomly generated hierarchical clocked/comb designs.
mod common;
use common::*;
use std::fmt::Write as _;
use std::path::PathBuf;

/// The tests here set process-wide environment switches (`CARC_*`) and read global
/// statistics, so they must not overlap: every test holds this lock, which also makes the file
/// correct under the default parallel test runner.
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_file(path: &std::path::Path) -> carc_ir::Design {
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

fn tmp() -> PathBuf {
    std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-static")
}

#[test]
fn emit_hierarchy_designs_run_static() {
    let _env = env_lock();
    let emit = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../carc-emit/tests/designs");
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv");
    for (name, path, static_expected) in [
        ("hier_noarr", local.join("hier_noarr.sv"), true),
        ("hier", emit.join("hier.sv"), true),
        ("counter", emit.join("counter.sv"), true),
        ("fsm", emit.join("fsm.sv"), true),
        // `pipeline3` prints from its clocked stages (system tasks in static units).
        ("pipeline3", emit.join("pipeline3.sv"), true),
        // Tasks and functions called from static units (calls) and an `initial` write beside a
        // clocked writer (initial_once).
        ("alu", emit.join("alu.sv"), true),
    ] {
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, name);
        assert_eq!(want, got, "{name}: native differs from the interpreter");
        assert_eq!(
            last_static_units() > 0,
            static_expected,
            "{name}: static path taken = {}",
            last_static_units() > 0
        );
    }
}

#[test]
fn unpacked_arrays_run_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/mem_static.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "mem_static");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
    let lines: std::collections::BTreeSet<&str> = got.1.lines().collect();
    assert!(
        lines.len() >= 30,
        "the fixture prints varying values: {}",
        got.1
    );
}

#[test]
fn ram_lane_writers_testbench_load_and_x_compare_run_static() {
    let _env = env_lock();
    // The testbench RAM model of the RTLMeter cores: byte-lane clocked writers of one array, an
    // `initial` loading it through a hierarchical name, `=== 1'bx` on the read data. Every unit
    // is static (the plan used to keep the writers, their readers and the loader dynamic).
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/ram_lanes_static.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "ram_lanes_static");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("lane 3"), "{}", got.1);
    assert!(got.1.contains("rd 15"), "{}", got.1);
    assert_eq!(
        last_static_units(),
        22,
        "only the clock generator and the stimulus stay dynamic"
    );
}

/// Write `name.sv` with `$readmem` initials over the data files in a scratch directory.
fn readmem_design(name: &str, decls: &str, init: &str, body: &str) -> (PathBuf, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let files = [
        ("a.hex", "// rows\n1f 2e\n@4 abc_d\n3\n"),
        ("c.hex", "1f 2e 3d 4c\n"),
        ("b.bin", "101\n110\n@2\n001\n"),
        (
            "w.hex",
            "00000000000000000000000000000001 ffff_ffff_ffff_ffff_0000_0000_0000_0002\n",
        ),
    ];
    let mut init = init.to_string();
    for (n, c) in files {
        std::fs::write(dir.join(n), c).unwrap();
        init = init.replace(&format!("<{n}>"), &format!("\"{}\"", dir.join(n).display()));
    }
    let src = format!(
        "module {name};\n  logic clk = 0;\n  always #5 clk = ~clk;\n  bit [3:0] ra;\n{decls}\n  initial begin\n{init}\n  end\n  always @(posedge clk) begin\n    ra <= ra + 1;\n{body}\n    if (ra == 12) $finish;\n  end\nendmodule\n"
    );
    let f = dir.join(format!("{name}.sv"));
    std::fs::write(&f, src).unwrap();
    (f, name.to_string())
}

#[test]
fn readmem_into_arrays_runs_static() {
    let _env = env_lock();
    let (f, name) = readmem_design(
        "readmem_static",
        "  bit [15:0] m [0:7];\n  bit [2:0] up [3:0];\n  bit [127:0] wide [1:0];\n  bit [7:0] pre [0:4];\n  bit [15:0] mo; bit [2:0] uo; bit [127:0] wo; bit [7:0] po;",
        "    pre[1] = 8'h77;\n    $readmemh(<a.hex>, m);\n    $readmemb(<b.bin>, up);\n    $readmemh(<w.hex>, wide);\n    $readmemh(<c.hex>, pre, 1, 2);",
        "    mo <= m[ra[2:0]];\n    uo <= up[ra[1:0]];\n    wo <= wide[ra[0]];\n    po <= pre[ra[1:0]];\n    $display(\"%0d m=%h up=%b wide=%h pre=%h\", ra, mo, uo, wo, po);",
    );
    let d = elaborate_file(&f);
    let want = interp(&d);
    let got = run_generated(&d, &name);
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
    assert!(got.1.contains("m=001f"), "{}", got.1);
}

#[test]
fn readmem_short_file_name_runs_static() {
    let _env = env_lock();
    // A file name of at most 16 characters is an ordinary 128-bit constant, not a wide string.
    std::fs::write("/dev/shm/cs_rm.hex", "5a 6b\n").unwrap();
    let (f, name) = readmem_design(
        "readmem_short",
        "  bit [7:0] m [0:3]; bit [7:0] mo;",
        "    $readmemh(\"/dev/shm/cs_rm.hex\", m);",
        "    mo <= m[ra[1:0]];\n    $display(\"%0d %h\", ra, mo);",
    );
    let d = elaborate_file(&f);
    let want = interp(&d);
    let got = run_generated(&d, &name);
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
    assert!(got.1.contains("6b"), "{}", got.1);
}

#[test]
fn readmem_flattens_every_dimension() {
    let _env = env_lock();
    // Verilator's order: every dimension from its lowest index, rightmost fastest.
    let (f, name) = readmem_design(
        "readmem_2d",
        "  bit [7:0] two [1:0][0:2];\n  bit [7:0] t2 [3:2][1:0];\n  bit [7:0] to; bit [7:0] t2o;",
        "    $readmemh(<a.hex>, two);\n    $readmemh(<c.hex>, t2);",
        "    to <= two[ra[0]][ra[2:1] % 3];\n    t2o <= t2[2 + ra[1]][ra[0]];\n    $display(\"%0d %h %h\", ra, to, t2o);",
    );
    let d = elaborate_file(&f);
    let got = run_generated(&d, &name);
    assert!(last_static_units() > 0, "static path not taken");
    // File rows: 0:1f 1:2e 4:cd(abcd truncated) 5:03, others 0. two[i][j] is row 3*i+j and
    // t2[2+i][j] is c.hex row 2*i+j; the display shows the values registered one cycle earlier.
    let rows = [0x1fu32, 0x2e, 0, 0, 0xcd, 3];
    let c = [0x1fu32, 0x2e, 0x3d, 0x4c];
    for ra in 1..=12usize {
        let p = ra - 1;
        let to = rows[3 * (p & 1) + (p >> 1 & 3) % 3];
        let t2o = c[2 * (p >> 1 & 1) + (p & 1)];
        let want = format!("{ra} {to:02x} {t2o:02x}");
        assert!(got.1.contains(&want), "missing {want} in {}", got.1);
    }
}

#[test]
fn file_display_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fd_static.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "fd_static");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
    assert!(got.1.contains("w3 d=03"), "{}", got.1);
}

#[test]
fn lvalue_concat_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/concat_lvalue.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "concat_lvalue");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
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

const WIDTHS: [u32; 9] = [1, 3, 8, 13, 16, 32, 33, 64, 100];

/// A random expression of width `w` over `sigs` (name, width).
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
    match r.below(14) {
        0 => format!("({a} + {b})"),
        1 => format!("({a} - {b})"),
        2 => format!("({a} * {b})"),
        3 => format!("({a} & {b})"),
        4 => format!("({a} | {b})"),
        5 => format!("({a} ^ {b})"),
        6 => format!("(~{a})"),
        7 => format!("({a} << {})", r.below(5)),
        8 => format!("({a} >> {})", r.below(5)),
        9 => {
            let c = expr(r, sigs, w, depth - 1);
            format!("(({a} < {b}) ? {c} : {a})")
        }
        10 => format!("{w}'(({a} == {b}))"),
        11 => format!("{w}'(^{a})"),
        12 => {
            let (n, nw) = &sigs[r.below(sigs.len())];
            let hi = r.below(*nw as usize);
            let lo = r.below(hi + 1);
            format!("{w}'({n}[{hi}:{lo}])")
        }
        _ => leaf(r),
    }
}

/// One random module family `m<tag>_<k>`; returns its source and the top-level instance text.
fn family(r: &mut Rng, tag: usize, out: &mut String) -> (String, u32, u32) {
    let depth = 1 + r.below(3);
    let mut ow: Vec<u32> = vec![];
    let mut iws: Vec<u32> = vec![];
    for k in 0..depth {
        let w = WIDTHS[r.below(WIDTHS.len())];
        ow.push(w);
        let name = format!("m{tag}_{k}");
        let iw = WIDTHS[r.below(WIDTHS.len())];
        iws.push(iw);
        let mut sigs: Vec<(String, u32)> = vec![("a".into(), iw), ("b".into(), w)];
        let mut body = String::new();
        let nreg = 1 + r.below(3);
        for i in 0..nreg {
            let rw = WIDTHS[r.below(WIDTHS.len())];
            let _ = writeln!(body, "  logic [{}:0] r{i} = {rw}'d{};", rw - 1, i + 1);
            sigs.push((format!("r{i}"), rw));
        }
        let ncomb = r.below(3);
        let mut comb = vec![];
        for i in 0..ncomb {
            let cw = WIDTHS[r.below(WIDTHS.len())];
            let _ = writeln!(body, "  logic [{}:0] c{i};", cw - 1);
            comb.push((format!("c{i}"), cw, sigs.clone()));
            sigs.push((format!("c{i}"), cw));
        }
        // comb assigns may read only earlier signals (no loops)
        for (n, cw, vis) in &comb {
            let e = expr(r, vis, *cw, 2);
            let _ = writeln!(body, "  assign {n} = {e};");
        }
        if k > 0 {
            let cw = ow[k - 1];
            let _ = writeln!(body, "  logic [{}:0] cy;", cw - 1);
            let ce = expr(r, &sigs, iws[k - 1], 1);
            let _ = writeln!(
                body,
                "  m{tag}_{} u(.clk(clk), .a({ce}), .b({cw}'({})), .y(cy));",
                k - 1,
                sigs[r.below(sigs.len())].0
            );
            sigs.push(("cy".into(), cw));
        }
        for i in 0..nreg {
            let rw = sigs.iter().find(|(n, _)| *n == format!("r{i}")).unwrap().1;
            let e = expr(r, &sigs, rw, 2);
            if r.below(4) == 0 {
                let c = expr(r, &sigs, 1, 1);
                let _ = writeln!(body, "  always_ff @(posedge clk) if ({c}) r{i} <= {e};");
            } else {
                let _ = writeln!(body, "  always_ff @(posedge clk) r{i} <= {e};");
            }
        }
        let ye = expr(r, &sigs, w, 2);
        let _ = writeln!(body, "  assign y = {ye};");
        let _ = writeln!(
            out,
            "module {name}(input logic clk, input logic [{}:0] a, input logic [{}:0] b, output logic [{}:0] y);\n{body}endmodule",
            iw - 1,
            w - 1,
            w - 1
        );
    }
    (
        format!("m{tag}_{}", depth - 1),
        ow[depth - 1],
        iws[depth - 1],
    )
}

fn random_design(seed: u64, families: usize) -> String {
    let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let mut src = String::new();
    let mut top = String::from("module top;\n  logic clk = 0;\n  logic [63:0] x = 64'h1234;\n");
    let mut shows = String::new();
    for t in 0..families {
        let (m, w, iw) = family(&mut r, t, &mut src);
        let _ = writeln!(top, "  logic [{}:0] y{t};", w - 1);
        let _ = writeln!(
            top,
            "  {m} i{t}(.clk(clk), .a({iw}'(x)), .b({w}'(x >> {})), .y(y{t}));",
            r.below(7)
        );
        let _ = write!(shows, " $display(\"{t}: %h\", y{t});");
    }
    let cycles = 12;
    let _ = write!(
        top,
        "  initial begin\n    repeat ({cycles}) begin\n      #1 clk = 1; #1 clk = 0;\n      x = x * 64'd6364136223846793005 + 64'd1442695040888963407;\n     {shows}\n    end\n    $finish;\n  end\nendmodule\n"
    );
    src.push_str(&top);
    src
}

#[test]
fn random_hierarchical_designs_run_static() {
    let _env = env_lock();
    let n: u64 = std::env::var("CARC_STATIC_RANDOM")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let per = 10usize; // families per design: n * per hierarchies in all
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let mut static_taken = 0;
    for seed in 0..n {
        let src = random_design(seed, per);
        let path = dir.join(format!("rnd{seed}.sv"));
        std::fs::write(&path, &src).unwrap();
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, &format!("rnd{seed}"));
        assert_eq!(
            want,
            got,
            "seed {seed}: native differs from the interpreter ({})",
            path.display()
        );
        assert!(
            last_static_units() > 0,
            "seed {seed}: the static path was not taken ({})",
            path.display()
        );
        static_taken += 1;
    }
    assert_eq!(static_taken, n);
    eprintln!("{} hierarchies on the static path", n as usize * per);
}

/// The printed lines of a run, without the `- file:line: Verilog $finish` trailer.
fn printed(out: &str) -> String {
    out.lines()
        .take_while(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Port connections that look like copies but are not: a truncating connection (8-bit net to a
/// 3-bit port, both `u8` natively), an inverted one, a part-select, and a sign-extending one.
/// None may be aliased; the design must still match the interpreter on the static path.
#[test]
fn non_copy_connections_are_not_aliased() {
    let _env = env_lock();
    let src = r#"
module leaf(input logic clk, input logic [2:0] a, input logic [2:0] b, input logic [2:0] c,
            input logic signed [3:0] d, output logic [7:0] q);
  logic [7:0] r;
  always_ff @(posedge clk) r <= r * 8'd5 + {a, b[1:0], c[0], c[1], c[2]} + {{4{d[3]}}, d};
  assign q = r;
endmodule
module top;
  logic clk = 0;
  logic [7:0] x = 0;
  logic signed [2:0] sd = 0;
  logic [7:0] q;
  leaf u(.clk(clk), .a(x), .b(~x[2:0]), .c(x[5:3]), .d(sd), .q(q));
  integer i;
  always #1 clk = ~clk;
  initial begin
    for (i = 0; i < 300; i++) begin
      @(posedge clk);
      x = x + 8'd37;
      sd = sd + 3'sd1;
      if (i % 50 == 0) $display("%h %h", q, x);
    end
    $display("%h", q);
    $finish;
  end
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("noalias.sv");
    std::fs::write(&path, src).unwrap();
    let d = elaborate_file(&path);
    // Recorded from the reference Verilator (`--binary --timing`). The testbench writes `x` in
    // the time step of the edge the flop samples on, and the flop sees the new value; carc-interp
    // after 74332a8 does not (it prints `02 5f` for the second line), so it is not the oracle here.
    let got = run_generated(&d, "noalias");
    assert_eq!(
        printed(&got.1),
        "00 25\n03 5f\ndf 99\n35 d3\n8e 0d\nfb 47\na3\n",
        "native differs from Verilator"
    );
    assert!(last_static_units() > 0, "static path not taken");
}

/// An initial block at time 0 reads nets driven by continuous assignments and port connections:
/// they are settled first (the interpreter's fixture `tests/interp/time0_settled_nets.sv` minus
/// its hierarchical reads, which the native generator does not take), both on the event kernel
/// and next to a static clocked unit.
#[test]
fn time0_pure_continuous_logic_settles_before_initial_blocks() {
    let _env = env_lock();
    let src = r#"
module sub (input x, output y);
  assign y = x;
endmodule
module t;
  wire [2:0] X = 3'b110;
  wire [2:0] Y;
  assign Y = X;
  wire a, b;
  sub s1 (.x(X[1]), .y(a));
  sub s2 (.x(1'b1), .y(b));
  logic clk = 0; logic [3:0] n = 0;
  always #1 clk = ~clk;
  always_ff @(posedge clk) n <= n + 4'd1;
  initial begin
    $display("%b %b %b %b", X, Y, a, b);
    #5 $finish;
  end
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let plain = src.replace("always_ff @(posedge clk) n <= n + 4'd1;", "");
    for (name, text, must_static) in [("t0plain", plain, false), ("t0ff", src.to_string(), true)] {
        let path = dir.join(format!("{name}.sv"));
        std::fs::write(&path, text).unwrap();
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, name);
        assert_eq!(want, got, "{name}: native differs from the interpreter");
        assert!(got.1.starts_with("110 110 1 1\n"), "{name}: {got:?}");
        if must_static {
            assert!(last_static_units() > 0, "{name}: static path not taken");
        }
    }
}

/// Non-blocking targets stored in place right after their last read: swaps, rotations, a target
/// read after its own write in program order (it must still see the old value), a partial write
/// and a variable written twice. Static path taken and output equal to the interpreter.
#[test]
fn in_place_nba_stores_keep_old_values() {
    let _env = env_lock();
    let src = r#"
module top;
  logic clk = 0;
  logic [7:0] a = 1, b = 2, c = 3, d = 4, e = 5, f = 0, g = 9;
  logic [7:0] h = 0;
  always_ff @(posedge clk) begin
    a <= b;
    b <= a;
    c <= d + a;
    d <= e ^ c;
    e <= c + 8'd1;
    f <= a + b + f;
    f[0] <= ~f[1];
    g <= g + 8'd1;
    g <= g + 8'd2;
    h <= a ^ b ^ c ^ d ^ e ^ f ^ g;
  end
  integer i;
  always #1 clk = ~clk;
  initial begin
    for (i = 0; i < 40; i++) begin
      @(posedge clk);
      #0 $display("%h %h %h %h %h %h %h %h", a, b, c, d, e, f, g, h);
    end
    $finish;
  end
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("inplace.sv");
    std::fs::write(&path, src).unwrap();
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "inplace");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
}

/// A child output that only the testbench reads (no copy is run; the read goes to the child's
/// variable), and one a static unit reads (it keeps its copy).
#[test]
fn port_copies_read_lazily_match_interpreter() {
    let _env = env_lock();
    let src = r#"
module leaf(input logic clk, input logic [7:0] a, output logic [7:0] q, output logic [7:0] w,
            output logic [7:0] z);
  logic [7:0] r;
  always_ff @(posedge clk) r <= r * 8'd3 + a;
  assign q = r;
  assign w = r ^ 8'h5a;
  assign z = r + 8'd1;
endmodule
module top;
  logic clk = 0;
  logic [7:0] x = 0;
  logic [7:0] q, w, z, y;
  leaf u(.clk(clk), .a(x), .q(q), .w(w), .z(z));
  always_ff @(posedge clk) y <= z;
  integer i, edges = 0;
  always #1 clk = ~clk;
  initial begin
    for (i = 0; i < 300; i++) begin
      @(posedge clk);
      x = x + 8'd37;
      if (i % 50 == 0) $display("%h %h %h %0d", q, y, w, edges);
    end
    $display("%h %h %0d", q, y, edges);
    $finish;
  end
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("lazy.sv");
    std::fs::write(&path, src).unwrap();
    let d = elaborate_file(&path);
    // Recorded from the reference Verilator, as in `non_copy_connections_are_not_aliased`.
    let got = run_generated(&d, "lazy");
    assert_eq!(
        printed(&got.1),
        "00 00 5a 0\n51 5e 0b 0\n92 0b c8 0\n43 88 19 0\ne4 55 be 0\nf5 f2 af 0\nde 8e 0\n",
        "native differs from Verilator"
    );
    assert!(last_static_units() > 0, "static path not taken");
}

/// `always @(w) n++` runs once per change of `w`; the read-driven static evaluation cannot tell a
/// change from a re-run, so the unit is gated on the previous value of its event terms (captured
/// at the first evaluation, after the `initial` blocks, as Verilator's `__Vtrigprevexpr`).
#[test]
fn level_sensitive_counter_runs_static_and_matches_interpreter() {
    let _env = env_lock();
    let src = r#"
module leaf(input logic clk, output logic [7:0] w);
  logic [7:0] r;
  always_ff @(posedge clk) r <= r + 8'd1;
  assign w = r;
endmodule
module top;
  logic clk = 0;
  logic [7:0] w;
  logic [7:0] sl, slow;
  integer i, edges = 0;
  leaf u(.clk(clk), .w(w));
  always #1 clk = ~clk;
  always @(w) edges = edges + 1;
  // a pure level unit whose output at the initial value differs from the initial output
  assign sl = w >> 2;
  always @(sl) slow = sl + 8'd100;
  initial begin
    for (i = 0; i < 40; i++) @(posedge clk);
    $display("%0d %0d %0d", edges, slow, w);
    $finish;
  end
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level_ctr.sv");
    std::fs::write(&path, src).unwrap();
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "level_ctr");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "static path not taken");
}

/// `$display`/`$write` and conditional `$finish` in static clocked units (the schedule keeps two
/// instances with output dynamic, so only the top prints): the unit takes the context, output order and the exit status match the interpreter.
#[test]
fn system_tasks_in_static_clocked_units_match_interpreter() {
    let _env = env_lock();
    let src = r#"
module leaf(input logic clk, output logic [7:0] q);
  logic [7:0] r = 0;
  always_ff @(posedge clk) begin
    r <= r + 8'd5;
  end
  assign q = r;
endmodule
module top;
  logic clk = 0;
  logic [7:0] n = 0, q;
  leaf u(.clk(clk), .q(q));
  always_ff @(posedge clk) begin
    n <= n + 8'd1;
    if (n % 8'd7 == 0) $write("n=%0d q=%0d t=%0t\n", n, q, $time);
    if (n == 8'd30) begin
      $display("done");
      $finish;
    end
  end
  always #1 clk = ~clk;
endmodule
"#;
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("systasks.sv");
    std::fs::write(&path, src).unwrap();
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "systasks");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("done"), "{got:?}");
    assert!(last_static_units() > 0, "static path not taken");
}

/// Grouped crates (one per `defs_per_group` Definitions, children first, plus a shared helper
/// crate) must build and behave exactly as the single-crate layout and the interpreter.
#[test]
fn grouped_crates_match_interpreter() {
    let _env = env_lock();
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let mut grouped = 0;
    for seed in 100..104u64 {
        let src = random_design(seed, 4);
        let path = dir.join(format!("grp{seed}.sv"));
        std::fs::write(&path, &src).unwrap();
        let d = elaborate_file(&path);
        let want = interp(&d);
        let (got, ngroups) = run_generated_grouped(&d, &format!("grp{seed}"), 2);
        assert_eq!(
            want,
            got,
            "seed {seed}: grouped native differs ({})",
            path.display()
        );
        assert!(
            last_static_units() > 0,
            "seed {seed}: static path not taken"
        );
        assert!(
            ngroups >= 2,
            "seed {seed}: expected several group crates, got {ngroups}"
        );
        grouped += ngroups;
    }
    eprintln!("{grouped} group crates built");
}

#[test]
fn plusargs_in_initial_generate_static() {
    let _env = env_lock();
    // The test main does not call `commandArgs` (the runtime then refuses `$test$plusargs`), so
    // only the generation and the build are checked; the RTLMeter Servant designs run it.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/plusargs_static.sv");
    let d = elaborate_file(&path);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("plusargs_static");
    std::fs::create_dir_all(&dir).unwrap();
    let opts = carc_codegen_native::GenOptions {
        crate_prefix: "plusargs_static".into(),
        ..Default::default()
    };
    let rep = carc_codegen_native::generate(&d, &opts, &dir).expect("generate");
    assert!(rep.static_units > 0, "static path not taken");
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("plusargs_static_target");
    carc_codegen_native::build(&rep, &target).expect("build");
}

/// A register that an `initial` sets and a clocked unit updates, read by a continuous assignment
/// that the clocked unit also reads: the assignment must see the initial's write (the comb input
/// is dynamic-written although static code writes it too). t_cover_const_compare.
#[test]
fn dynamic_and_static_written_comb_input() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/dyn_static_input.sv");
    let d = elaborate_file(&path);
    let (code, out) = run_generated(&d, "dyn_static_input");
    assert!(!out.contains("FAIL"), "stale comb value: {out}");
    assert!(out.contains("All Finished"), "{out}");
    assert_eq!(code, 0);
    assert_eq!((code, out), interp(&d));
}

/// An undriven `supply1` / `tri1` net reads all ones in the typed state (t_inst_v2k).
#[test]
fn undriven_supply1_reads_ones() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/supply_nets.sv");
    let d = elaborate_file(&path);
    let (code, out) = run_generated(&d, "supply_nets");
    assert!(out.contains("low=00 high=11 h1=1"), "{out}");
    assert_eq!((code, out), interp(&d));
}

/// Three `always_comb` blocks write different elements of one unpacked array and read the
/// previous element: each stays sensitive to the array (t_unopt_array).
#[test]
fn comb_blocks_chain_through_array_elements() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/comb_array_elems.sv");
    let d = elaborate_file(&path);
    let (code, out) = run_generated(&d, "comb_array_elems");
    // The expected values are asserted outright: carc-interp's scheduler has the same
    // self-exclusion and gives the stale `48d3` for every cycle.
    assert_eq!(code, 0);
    assert!(
        out.contains("00001235 000048d7\n00001236 000048db"),
        "{out}"
    );
}

/// `assign #2 y = f(a)`: a new evaluation at t=1 supersedes the update pending for t=2, so only
/// the t=3 value appears (t_timing_intra_assign_func).
#[test]
fn delayed_continuous_assign_is_inertial() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/inertial_assign.sv");
    let d = elaborate_file(&path);
    let (code, out) = run_generated(&d, "inertial_assign");
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("[3] iufunc: 4") && !out.contains("[2]"),
        "{out}"
    );
    assert_eq!((code, out), interp(&d));
}

/// 512 single-bit drivers of one packed array, each read back by a per-bit connection: a change of
/// the array wakes every reader, about 10^6 activations in one time step. The zero-delay-loop guard
/// must not trip on that (t_dfg_break_cycles_deep).
#[test]
fn long_ripple_chain_is_not_a_zero_delay_loop() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/dfg_deep_chain.sv");
    let d = elaborate_file(&path);
    let (code, out) = run_generated(&d, "dfg_deep_chain");
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("*-* All Finished *-*") && !out.contains("zero-delay"),
        "{out}"
    );
}

/// `$writememh/b` of associative and unpacked arrays (sorted entries with `@addr` jumps, x/z
/// digits, partial and descending ranges, an empty array still creates its file): the native
/// files are byte-identical to the interpreter's.
#[test]
fn writemem_files_match_the_interpreter() {
    let _env = env_lock();
    let src = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/writemem_assoc.sv"),
    )
    .unwrap();
    let root = tmp().join("writemem");
    let _ = std::fs::remove_dir_all(&root);
    let (di, dn) = (root.join("interp"), root.join("native"));
    let mut files = Vec::new();
    for dir in [&di, &dn] {
        std::fs::create_dir_all(dir).unwrap();
        let sv = root.join(format!("{}.sv", dir.file_name().unwrap().to_string_lossy()));
        std::fs::write(&sv, src.replace("@OUT@", &dir.display().to_string())).unwrap();
        let d = elaborate_file(&sv);
        let r = if dir == &di {
            interp(&d)
        } else {
            run_generated(&d, "writemem_assoc")
        };
        assert_eq!(r.0, 0, "{}", r.1);
        files.push(r.1);
    }
    let mut names: Vec<_> = std::fs::read_dir(&di)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names.len(), 8, "{names:?}");
    for n in &names {
        let (a, b) = (
            std::fs::read(di.join(n)).unwrap(),
            std::fs::read(dn.join(n)).unwrap(),
        );
        assert_eq!(a, b, "{n:?}");
    }
    assert_eq!(
        std::fs::read_to_string(dn.join("c_h.mem")).unwrap(),
        "@3\n0a\n1b\n@12c\n2c\n"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A logically acyclic ready/valid loop (`order`: `docs/perf-dynamic.md` section 27) stays on the
/// static path, with a concatenation lvalue port connection inside it, and the result equals the
/// interpreter's.
#[test]
fn logically_acyclic_handshake_loop_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/handshake_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "handshake_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        last_static_units() >= 20,
        "the loop went dynamic: {} static units",
        last_static_units()
    );
}

/// Settle-loop functions of the activity-driven evaluation in generated source (`fn dc<N>_loop<M>`).
fn dirty_settle_loops(src: &str) -> usize {
    src.lines()
        .filter(|l| l.starts_with("fn dc") && l.contains("_loop"))
        .count()
}

/// The clocked units of a flattened design run from the set bits of the dirty-unit mask of the
/// fired groups (`crun<w>`), in the order of the merged groups, and commit their non-blocking targets
/// only when they ran (`ccm<w>`): equal to the interpreter on a design with a gated clock, a holding
/// flop, two writers of one register, an array flop and prints in groups that merge.
/// Red first: with `CARC_OLD_RUN=1` the source holds the scan over all groups and no `crun`.
#[test]
fn clocked_units_run_from_the_dirty_mask() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unit_rounds.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "unit_rounds");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        got.1.contains("G cyc="),
        "the gated domain never ran: {}",
        got.1
    );
    let src = last_source();
    assert!(
        src.contains("fn crun0(") && src.contains("fn ccm0("),
        "the unit-driven dispatch is missing"
    );
}

/// The dirty words of the comb clusters test each bit in turn (`if s.dm[0] & 0x1u64 != 0 { .. dc0(s, k) }`)
/// instead of calling through a table on the first set bit: an indirect call whose target is data
/// mispredicted (VeeR-EL2 dhry: 25 M of 28 M branch misses). `CARC_DISPATCH_TABLE=1` keeps the table
/// (red first: that is the old source), `CARC_DW_SEQ_MAX=0` too. The clocked dispatch (`crun0`,
/// `ccm0`) keeps its tables unless `CARC_DISPATCH_SEQ=1` (OpenTitan lost 50 % with the tests), and
/// then every arm is behind its own test. The design equals the interpreter in every form.
#[test]
fn dirty_bit_dispatchers_test_each_bit_in_turn() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unit_rounds.sv");
    let body = |src: &str, head: &str| -> String {
        let t = src.split(head).nth(1).expect("function in the source");
        t.split("\n}\n").next().unwrap_or("").to_string()
    };
    // (env switch, dw tests, crun tests)
    type Form = (Option<(&'static str, &'static str)>, bool, bool);
    let forms: [Form; 4] = [
        (None, true, false),
        (Some(("CARC_DISPATCH_TABLE", "1")), false, false),
        (Some(("CARC_DW_SEQ_MAX", "0")), false, false),
        (Some(("CARC_DISPATCH_SEQ", "1")), true, true),
    ];
    for (i, (env, dw_seq, crun_seq)) in forms.iter().enumerate() {
        unsafe {
            if let Some((k, v)) = env {
                std::env::set_var(k, v);
            }
        }
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, &format!("disp_form{i}"));
        unsafe {
            if let Some((k, _)) = env {
                std::env::remove_var(k);
            }
        }
        assert_eq!(want, got, "native differs from the interpreter (form {i})");
        let src = last_source();
        assert_eq!(
            src.contains("if s.dm[0] & 0x1u64 != 0 {"),
            *dw_seq,
            "form {i}: dw bit tests"
        );
        let crun = body(&src, "fn crun0(");
        let ccm = body(&src, "fn ccm0(");
        assert_eq!(
            crun.contains("match b"),
            !crun_seq,
            "form {i}: crun0 dispatches through a match"
        );
        assert_eq!(
            crun.contains("trailing_zeros") || ccm.contains("trailing_zeros"),
            !crun_seq,
            "form {i}: crun0/ccm0 find the first bit"
        );
        if *crun_seq {
            assert!(crun.contains("if s.cm[0] & fw & 0x"), "{crun}");
        }
    }
}

/// With bit tests in the clocked dispatch (`CARC_DISPATCH_SEQ=1`) the arms run in bit order, not in the
/// order they were stored: two monitors printing at the same time must keep the order the table
/// gave (`tests/sv/arm_order.sv`, a generated testbench shape; red with the arms unsorted).
#[test]
fn bit_tested_clocked_arms_run_in_bit_order() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_DISPATCH_SEQ", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/arm_order.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "arm_order");
    unsafe { std::env::remove_var("CARC_DISPATCH_SEQ") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_source().contains("if s.cm[0] & fw & 0x"),
        "the clocked dispatch did not use bit tests"
    );
}

/// A clocked group whose units all run when it fires is emitted straight-line even when other
/// groups of the design keep the bit dispatch: `unit_rounds.sv` has a gated domain whose only unit
/// prints (always runs) beside a domain with skippable flops. The dispatch stays for the second,
/// the first is an `if g<N> { .. }` block of `static_eval` with its unit called in place and no
/// `cm` bit. Native equals the interpreter. Red first: with `CARC_OLD_GROUPS=1` (the rule per
/// design) both domains dispatch.
#[test]
fn a_group_without_skippable_units_is_straight_beside_dispatched_groups() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unit_rounds.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "unit_rounds_groups");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1.contains("G cyc="),
        "the gated domain never ran: {}",
        got.1
    );
    let src = last_source();
    assert!(
        src.contains("fn crun0(") && src.contains("fn ccm0("),
        "the skippable group lost its dispatch"
    );
    let eval = src
        .split("pub fn static_eval(")
        .nth(1)
        .expect("static_eval in the source");
    assert!(
        eval.contains("let c = &mut k.ctx;"),
        "the printing group is not straight-line in static_eval"
    );
}

/// Consecutive clocked units of one group share a bit of the dispatch word (`CARC_CLCLK=<n>`, 4 by
/// default; 1 keeps a bit per unit): `crun` runs the whole cluster when any member is dirty and
/// `ccm` commits all their targets. Native equals the interpreter and a dispatch arm runs several
/// units. Red first: with `CARC_CLCLK=1` (a child process: the switch is read at generation time)
/// every unit has its arm.
#[test]
fn clocked_units_of_a_group_share_a_dispatch_bit() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clk_cluster.sv");
    let arm_runs_several = |src: &str| {
        let crun = src
            .split("fn crun0(")
            .nth(1)
            .and_then(|t| t.split("fn ccm0(").next())
            .expect("crun0 in the source");
        crun.lines().any(|l| {
            (l.contains("=> {") || l.contains("if s.cm[0] & fw & 0x"))
                && l.matches("u0_").count() >= 2
        })
    };
    if std::env::var("CARC_CLCLK").as_deref() == Ok("1") {
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, "clk_cluster_off");
        assert_eq!(
            want, got,
            "native (switch off) differs from the interpreter"
        );
        assert!(
            !arm_runs_several(&last_source()),
            "CARC_CLCLK=1 still shares dispatch bits"
        );
        return;
    }
    let exe = std::env::current_exe().expect("test binary");
    let out = std::process::Command::new(exe)
        .args([
            "--exact",
            "clocked_units_of_a_group_share_a_dispatch_bit",
            "--nocapture",
        ])
        .env("CARC_CLCLK", "1")
        .output()
        .expect("run the test binary");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "clk_cluster");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        arm_runs_several(&src),
        "no dispatch arm runs more than one unit"
    );
}

/// A round samples only the trigger sources whose value changed (`CARC_TG=1`, off by default:
/// measured a loss on C906): `tg` marks set by every store that changes a source (comb outputs,
/// commits, blocking stores, event-driven writes), and the next-round check looks at the marked
/// ones only. The test runs itself in a child process with the switch on and with the generation
/// time self check (`CARC_TG_CHECK=1`: an unmarked source that disagrees with its recorded sample
/// panics) and compares native with the interpreter. Red first: without `CARC_TG` every trigger
/// is sampled by an inline statement and `trig_sample` is absent.
#[test]
fn triggers_are_sampled_from_the_marks() {
    let _env = env_lock();
    if std::env::var("CARC_TG").as_deref() != Ok("1") {
        let exe = std::env::current_exe().expect("test binary");
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "triggers_are_sampled_from_the_marks",
                "--nocapture",
            ])
            .env("CARC_TG", "1")
            .env("CARC_TG_CHECK", "1")
            .output()
            .expect("run the test binary");
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/trig_marks.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "trig_marks");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("fn trig_sample(") && src.contains("fn trig_moved("),
        "the triggers are still sampled one by one"
    );
}

/// A static unit whose control-flow graph is acyclic is emitted as nested labelled blocks (a jump
/// forward is a `break 'lN`), not as a `loop { match blk }` dispatch. Native equals the interpreter.
/// Red first: with `CARC_OLD_CFG=1` the source has the dispatch and no label.
#[test]
fn acyclic_units_are_labelled_blocks() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/cfg_blocks.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "cfg_blocks");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("'l1: {") && src.contains("break 'l"),
        "no unit is emitted as labelled blocks"
    );
}

/// A static unit with loops is emitted as `loop`s and labelled blocks (a backward jump is a
/// `continue 'L<h>`), not as a `loop { match blk }` dispatch, so the dispatch no longer runs on
/// every block of every iteration. Native equals the interpreter. Red first: with `CARC_OLD_CFG=1`
/// the source has the dispatch and no `continue 'L`.
#[test]
fn units_with_loops_are_structured_loops() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/cfg_loops.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "cfg_loops");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("continue 'L"),
        "no loop is emitted as a structured loop"
    );
    // `for (j) if (idx == j) ra = wide[j]` starts at the match (`fast/scan.rs`)
    assert!(
        // (the `sel_*` block reads scalars only, so its `always @*` is a change-event unit since
        // LRM 9.2.2.2.2 and takes the Level path, which does not start scans: 3 of the former 4)
        src.matches("let xs = (").count() >= 3,
        "the guarded scans still run every iteration: {} start statements",
        src.matches("let xs = (").count()
    );
    // the 992-bit register file is read in place, not copied into a `[u64; 16]` local per read
    assert!(
        !src.lines()
            .any(|l| l.starts_with("let v") && l.contains(": [u64; 16] = s.")),
        "a whole wide variable is copied into a local at every read"
    );
}

/// A Keccak round written as functions over a 1,600-bit packed value (OpenTitan's `box_t`): wide
/// parameters, locals and results in static functions. Native equals the interpreter and the
/// units run in the static evaluation.
#[test]
fn wide_functions_run_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/wide_funcs.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "wide_funcs");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("digest="), "{}", got.1);
    let n = last_static_units();
    eprintln!("static units: {n}");
    assert!(
        n >= 2,
        "{n} static units: the Keccak round stayed event-driven"
    );
}

/// Variable and constant part-selects of 1..=128 bits of a 300-bit register (`w_get`: at most three
/// limbs, no intermediate array). Native equals the interpreter.
#[test]
fn wide_part_selects_match_the_interpreter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/wide_selects.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "wide_selects");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("acc="), "{}", got.1);
    let src = last_source();
    assert!(src.contains("w_get(&"), "the selects do not use w_get");
    assert!(src.contains("w_put(&mut"), "the inserts do not use w_put");
}

/// Whole unpacked arrays of bits (wide and narrow elements) copied as values by a continuous assignment,
/// a port connection and a non-blocking assignment run in the static evaluation (`emit_agg`) and equal
/// the interpreter. Red first: before, every unit that read a whole unpacked array stayed event-driven.
#[test]
fn whole_unpacked_array_copies_run_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/agg_copy.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "agg_copy");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("c="), "{}", got.1);
    let n = last_static_units();
    eprintln!("static units: {n}");
    assert!(
        n >= 4,
        "{n} static units: the array copies stayed event-driven"
    );
}

/// The dirty marks of a comb cluster's outputs and of the clocked commits are branch-free (a
/// changed flag as a mask ORed into the dirty word), not one data-dependent branch per output.
/// Native equals the interpreter. Red first: with `CARC_OLD_MARKS=1` the source branches.
#[test]
fn dirty_marks_are_branch_free() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unit_rounds.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "unit_rounds_marks");
    assert_eq!(want, got, "native differs from the interpreter");
    let src = last_source();
    assert!(
        src.contains(".wrapping_neg(); ") && src.contains("|= ch & "),
        "the commit marks still branch"
    );
}

/// A settle loop the schedule proved stateless with one fixed point (`CombStep::Loop::proven`) runs
/// in the activity-driven evaluation as ordinary dirty-driven steps: once per trigger, no
/// iteration limit and no snapshot comparison, so the source holds no `dc*_loop*` function.
/// Red first: with `CARC_NO_PROVEN_LOOPS=1` the loop is one settle-loop function.
#[test]
fn proven_acyclic_loop_runs_as_dirty_driven_steps() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/handshake_flat.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "handshake_proven");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        dirty_settle_loops(&src) == 0,
        "the proven loop is still a settle-loop function: {:?}",
        src.lines()
            .filter(|l| l.starts_with("fn ") && l.contains("loop"))
            .collect::<Vec<_>>()
    );
}

/// A chain through the elements of one unpacked wire array (the C906 PLIC read-data chains) is a
/// proven loop at bit level, written against the data flow: its members run as dirty-driven steps
/// (no settle-loop function), a store to element k marking the readers of element k whether they
/// sit before or after the writer, and the result equals the interpreter. Red first: the loop was
/// one iterated settle loop (`dc<N>_loop<M>`).
#[test]
fn proven_loop_through_an_array_runs_dirty_driven() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_dyn_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "array_dyn_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        dirty_settle_loops(&last_source()) == 0,
        "the array loop is still one settle step"
    );
}

/// Same loop with `CARC_ARRAY_LOOP_SETTLE=1` (generation time): the old whole-loop settle step is
/// back and the result is unchanged.
#[test]
fn array_loop_settle_switch_restores_the_settle_step() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_dyn_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // SAFETY: tests of this binary run with --test-threads 1 (static_path), as documented
    unsafe { std::env::set_var("CARC_ARRAY_LOOP_SETTLE", "1") };
    let got = run_generated(&d, "settle_switch_arrloop");
    unsafe { std::env::remove_var("CARC_ARRAY_LOOP_SETTLE") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        dirty_settle_loops(&last_source()) >= 1,
        "the switch did not restore the settle step"
    );
}

/// Loops through arrays of every shape the expansion has to mark: a 2-D array chained against the
/// data flow, a dynamic-index store and a dynamic-index read inside one loop, wide elements, and a
/// loop that has to run three passes. Equal to the interpreter.
#[test]
fn array_loops_with_dynamic_indices_and_wide_elements_equal_the_interpreter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_loop_shapes.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "array_loop_shapes");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
}

/// The change snapshot of a loop array (`snN`) is a fixed `[T; N]` like the array (lane v8-dispatch):
/// the entry copy is `s.snN = s.vN` (no `memcpy` call of a `Vec`); `CARC_SN_VEC=1` keeps the `Vec`.
/// Both equal the interpreter.
#[test]
fn loop_array_snapshot_is_an_inline_array() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_dyn_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "sn_inline");
    let src = last_source();
    assert_eq!(want, got, "native (inline snapshot) differs");
    assert!(
        !src.contains(".copy_from_slice(&s.v"),
        "a Vec snapshot is left"
    );
    assert!(src.contains(".sn"), "no loop array snapshot at all");
    unsafe { std::env::set_var("CARC_SN_VEC", "1") };
    let got = run_generated(&d, "sn_vec");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_SN_VEC") };
    assert_eq!(want, got, "native (Vec snapshot) differs");
    assert!(
        src.contains(".copy_from_slice(&s.v"),
        "CARC_SN_VEC keeps the Vec"
    );
}

/// Number of whole-array snapshot copies (`s.snN = s.vN;`) in generated source.
fn whole_array_snapshots(src: &str) -> usize {
    src.split("s.sn")
        .skip(1)
        .filter(|t| {
            let t = t.trim_start_matches(|c: char| c.is_ascii_digit());
            t.starts_with(" = s.v") && {
                let upto = t.find(';').unwrap_or(t.len());
                !t[..upto].contains('[')
            }
        })
        .count()
}

/// A loop array that a cluster writes in a few elements is snapshotted and compared for those
/// elements only (the written set comes from the units' write accesses): no whole-array copy,
/// and the result equals the interpreter. `CARC_SN_WHOLE=1` (generation time) keeps the whole copy.
#[test]
fn loop_array_snapshot_covers_the_written_elements_only() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_snap_few.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "sn_few");
    let src = last_source();
    assert_eq!(want, got, "native (element snapshot) differs");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(src.contains("s.sn"), "no loop array snapshot at all");
    assert_eq!(
        whole_array_snapshots(&src),
        0,
        "a whole-array snapshot is left"
    );
    unsafe { std::env::set_var("CARC_SN_WHOLE", "1") };
    let got = run_generated(&d, "sn_few_whole");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_SN_WHOLE") };
    assert_eq!(want, got, "native (whole snapshot) differs");
    assert!(
        whole_array_snapshots(&src) > 0,
        "CARC_SN_WHOLE keeps the whole copy"
    );
}

/// The same loops with one step per dirty cluster (`CARC_CLUSTER=1`, generation time) and with two:
/// every element mark crosses clusters, in both directions, and the result equals the interpreter.
#[test]
fn array_loop_element_marks_cross_clusters() {
    let _env = env_lock();
    for (file, name) in [
        ("array_dyn_loop", "arrloop_c_dyn"),
        ("array_loop_shapes", "arrloop_c_shapes"),
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{file}.sv"));
        let d = elaborate_file(&path);
        let want = interp(&d);
        for cl in ["1", "2", "3"] {
            // SAFETY: tests of this binary run with --test-threads 1 (static_path)
            unsafe { std::env::set_var("CARC_CLUSTER", cl) };
            let got = run_generated(&d, &format!("{name}{cl}"));
            unsafe { std::env::remove_var("CARC_CLUSTER") };
            assert_eq!(want, got, "{file} with {cl} steps per cluster");
            assert!(got.1.contains("sum="), "{}", got.1);
            if file == "array_dyn_loop" {
                assert!(
                    dirty_settle_loops(&last_source()) == 0,
                    "{file}: a settle loop is left"
                );
            }
        }
    }
}

/// A loop through an array that never settles (`a[0] = ~b[0]`, `b[0] = a[0]`, expanded with
/// `CARC_EXPAND_LOOPS=1`) ends in an error exit (DIDNOTCONVERGE naming the loop), not in a hang.
#[test]
fn oscillating_array_loop_reports_didnotconverge() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_osc_loop.sv");
    let d = elaborate_file(&path);
    // SAFETY: tests of this binary run with --test-threads 1 (static_path)
    unsafe { std::env::set_var("CARC_EXPAND_LOOPS", "1") };
    let got = run_generated(&d, "arrloop_osc");
    unsafe { std::env::remove_var("CARC_EXPAND_LOOPS") };
    assert!(!got.1.contains("not reached"), "{}", got.1);
    assert_ne!(got.0, 0, "no error exit: {}", got.1);
    let src = last_source();
    assert_eq!(dirty_settle_loops(&src), 0);
    assert!(src.contains("fn dirty_fail("), "no bounded pass loop");
}

/// A loop whose members run as separate steps in one cluster has a backward edge there (a reader of
/// the vector before the member that writes the bit it reads) and no reader of the vector outside the
/// cluster to mark: the cluster must still repeat when the vector changed. Red first: without the
/// self-mark for variables with no outside reader `y` kept a stale bit.
#[test]
fn backward_edge_inside_a_cluster_repeats_the_pass() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_vector_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_vector_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        dirty_settle_loops(&last_source()) == 0,
        "the loop should run as dirty-driven steps"
    );
}

/// Clock edges through chains of continuous-assignment copies are one trigger on the source (the
/// copy is an alias of it, as a copy-only port connection is). Red first: with
/// `CARC_NO_CONT_ALIAS=1` each copy samples its own previous value (five triggers, none shared).
#[test]
fn clock_copies_by_continuous_assignment_share_one_trigger() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/cont_alias_clock.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "cont_alias_clock");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    // a trigger on the same source and edge as an earlier one is sampled once: one sampling
    // statement (a marked source's, or the general text `t0 = (.. && !dfr) || xie;` of the inline
    // sample, whose bare-edge twin sits beside it) for the five triggers
    let src = last_source();
    let sampled = src.matches("u64::from(t) <<").count() + src.matches("&& !dfr) || xie;").count();
    assert_eq!(
        sampled, 1,
        "{sampled} sampling statements for the five triggers (expected 1: the other four share it)"
    );
}

/// `initial clk = 0; ... always #5 clk = ~clk;` with flops on the clock: the generator waits before
/// its first write, so the two writers of `clk` are ordered and every flop stays a static unit
/// (it used to drag the `initial` and, through the shared registers, all the flops onto the event
/// kernel: 97x slower than Verilator on 192 flops). Red first: `CARC_NO_CLKGEN_RULE=1`.
#[test]
fn clock_generator_beside_an_initial_keeps_the_flops_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clkgen_initial.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "clkgen_initial");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        last_static_units() >= 5,
        "the flops went dynamic: {} static units",
        last_static_units()
    );
}

/// A loop that holds state (a NOR latch from two assigns, fed by flops so it is not glitch-fed)
/// is not proven: it stays an iterated settle loop in the dirty-driven evaluation too.
#[test]
fn state_holding_loop_stays_a_settle_loop() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/sr_nor_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "sr_nor_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        dirty_settle_loops(&src) >= 1,
        "the NOR latch must keep its settle loop"
    );
    assert!(
        last_static_units() >= 3,
        "the latch went dynamic: {} static units",
        last_static_units()
    );
}

/// A NOR latch and an `always_latch` fed by comb logic are static by the settle rule
/// (`CombStep::Loop::settled`, `docs/spikes/v8-settle.md`): the loop's members run as dirty-driven
/// steps (no settle-loop function), equal to the interpreter. Red first: with `CARC_NO_SETTLE=1`
/// the latch and the two loop members are event-driven (6 static units, 9 with the rule).
#[test]
fn settled_loop_and_latch_run_as_dirty_driven_steps() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/settle_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "settle_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    eprintln!("static units: {}", last_static_units());
    assert!(
        last_static_units() >= 9,
        "the latch or the loop went dynamic: {} static units",
        last_static_units()
    );
    assert!(
        dirty_settle_loops(&last_source()) == 0,
        "the settled loop is still a settle-loop function"
    );
}

/// The two halves of a cross-coupled latch use private temporaries (a packed struct assigned `'0`
/// and set by field; a module-level array written and read back in a counted loop next to a pure
/// function call). Both are temporaries, so both are idempotent and the loop is settled and static.
/// Red first: with `CARC_NO_TEMPS_CALLS=1` (the old analysis; narrowed reads are opt-in) the
/// members look like they read what they write and stay event-driven. Equal to the interpreter.
#[test]
fn loop_members_with_private_temporaries_are_settled_and_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/settle_temps.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "settle_temps");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    eprintln!("static units: {}", last_static_units());
    assert!(
        last_static_units() >= 5,
        "a loop member went dynamic: {} static units",
        last_static_units()
    );
}

/// A latch enabled by comb logic of a clock and a flop (`clk & en_f`) is open at the rising edge
/// while the NBA region has not yet committed `en_f` (IEEE 1800-2023 4.5: the Active region
/// drains first): the static evaluation runs the input-dependent comb logic before the clocked
/// groups, so the settle rule keeps that instant. Equal to the interpreter, static by the rule.
/// A guard, not red first: a schedule that evaluated comb logic only after the commit would fail it.
#[test]
fn settled_latch_sees_the_pre_nba_clock_instant() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/settle_pre_nba.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "settle_pre_nba");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("lat=10"), "{}", got.1);
    assert!(
        last_static_units() >= 3,
        "the latch went dynamic: {} static units",
        last_static_units()
    );
}

/// BlackParrot's half-cycle latch: `always_latch if (en) q <= d;` read by a flop clocked on the edge
/// that opens the latch. The latch's `<=` commits in the NBA region, so the flop samples the value from
/// before the edge (IEEE 1800-2023 4.5, 4.6); Verilator runs the `<=` of a combinational process as a
/// blocking assignment (COMBDLY) and shows the new value (docs/divergences.md). Native equals the
/// interpreter and both show the LRM sequence.
#[test]
fn latch_nonblocking_is_committed_after_the_flop_samples() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/latch_nba_flop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "latch_nba_flop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1.contains("t=21 d=2 lat=2 q=1") && got.1.contains("t=31 d=3 lat=3 q=2"),
        "{}",
        got.1
    );
}

/// The `int` loop variable of a never-suspending dynamic process (an `always_ff` that writes an
/// associative array, as BlackParrot's DRAM model does) is a plain integer local, not a `BitVec`: the
/// `BitVec` form spent 55% of that model's time in clones and masks. Output equals the interpreter.
#[test]
fn loop_variable_of_a_dynamic_process_is_a_plain_integer() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/scalar_local_loop.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "scalar_local_loop");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("cyc=2000 sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("let mut l0: u32 = 0;") && !src.contains("let mut l0: BitVec"),
        "the loop variable is not a plain integer"
    );
}

/// A settled loop has no uniqueness proof, so it can oscillate: the dirty-driven passes stop at the
/// converge limit with DIDNOTCONVERGE (Verilator's wording) instead of spinning.
#[test]
fn oscillating_settled_loop_reports_didnotconverge() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/settle_ring.sv");
    let d = elaborate_file(&path);
    // (the harness keeps stdout only: the message `%Error-CARC-INTERP: DIDNOTCONVERGE: ...
    // (settled loops: 2 units at t.a)` goes to stderr; the run must end with an error status
    // before `$finish` prints)
    let got = run_generated(&d, "settle_ring");
    assert_eq!(got.0, 1, "{got:?}");
    assert!(!got.1.contains("a="), "{got:?}");
}

/// A `case` that names every value of a two-state selector has no path that skips the
/// assignment: the level-sensitive block is not a latch and stays static (`docs/perf-dynamic.md`
/// section 28).
#[test]
fn exhaustive_case_without_default_is_not_a_latch() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/case_exhaustive_level.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "case_exhaustive_level");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        last_static_units() >= 4,
        "the case blocks went dynamic: {} static units (4 expected)",
        last_static_units()
    );
}

/// Clocked blocks on a bit of a comb-driven clock vector (`posedge gclk[i] or negedge rst_b`)
/// that write a flop array non-blockingly stay on the static path (the C906 PLIC claim
/// registers: an event term on a constant select used to be `Incomplete`, and a dynamic
/// non-blocking array write was rejected by the typed emitter), and equal the interpreter.
#[test]
fn clock_vector_bit_events_with_array_flops_run_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clk_select_array.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "clk_select_array");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("t=59"), "{}", got.1);
    assert!(
        last_static_units() >= 19,
        "the claim registers went dynamic: {} static units",
        last_static_units()
    );
}

/// Processes over four-state values (an undriven pad, two drivers that disagree, a partly-Z bus
/// feeding `if`/`case`/`casez`/`===`/`?:`/arithmetic/selects with an unknown index) run as typed
/// code over two-plane `Q` registers instead of the `BitVec` emitter, and equal the interpreter.
/// Red first: with `CARC_NO_QUAD=1` the processes stay on the general emitter and the source
/// holds no `Q` code.
#[test]
fn four_state_processes_run_as_two_plane_registers() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/quad_tap.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "quad_tap");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("t=69"), "{}", got.1);
    let src = last_source();
    // each typed four-state process imports the plane types once; the file header imports them too
    let q_use = "use carcilator_rt::native::qp::{L, Qn};";
    let q_procs = src
        .lines()
        .filter(|l| *l == q_use)
        .count()
        .saturating_sub(1);
    assert!(
        q_procs >= 3,
        "{q_procs} processes on the two-plane path (expected the pad readers)"
    );
    assert!(
        src.contains("Qn<") || src.contains(".truth()"),
        "no typed four-state operations"
    );
}

/// Four-state nets (Z pads, a net two drivers fight over, a partly-Z bus and their continuous-assign
/// copies) that only static units touch are native two-plane fields: the clocked, level-sensitive
/// and continuous units that read them run in the static evaluation and equal the interpreter.
/// Red first: before, every unit reading such a net failed with "four-state value in the static
/// path" and ran as a thread (`CARC_NO_Q4STATIC=1` restores that for an A/B run).
#[test]
fn four_state_nets_read_by_static_units_are_native_two_plane_fields() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/quad_static.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // the constant-X fold (lane v9-xconst) removes the units over undriven (constant z) pads; this test counts
    // the units that read such nets, so it runs with the old rule
    unsafe { std::env::set_var("CARC_NO_XCONST", "1") };
    let got = run_generated(&d, "quad_static");
    unsafe { std::env::remove_var("CARC_NO_XCONST") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("t=89"), "{}", got.1);
    let n = last_static_units();
    assert!(
        n >= Q4_STATIC_MIN_UNITS,
        "{n} static units: the units over four-state nets stayed event-driven"
    );
}

/// Static units of `quad_static.sv` when its four-state nets are native: every process but the
/// clock generator and the stimulus (2 static units without, 14 with), less the one unit nothing
/// reads, which dead-logic pruning removes (14 with `CARC_NO_DEAD=1`).
const Q4_STATIC_MIN_UNITS: usize = 13;

/// A chain of derived clocks (flop outputs clocking the next stage, a gated clock, an XOR clock)
/// takes one more sampling round exactly while a trigger source moved: the evaluation loop ends
/// on the check of those sources (`moved = (..)`), not on the constant "a static unit can move a
/// source". Native equals the interpreter. Red first: with `CARC_OLD_ROUNDS=1` the loop keeps the
/// constant (`moved = true`).
#[test]
fn derived_clock_chain_samples_again_only_when_a_source_moved() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clk_chain.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "clk_chain");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("t=89"), "{}", got.1);
    assert!(last_static_units() > 0, "static path not taken");
    let src = last_source();
    assert!(
        (src.contains("eval_post(s, k);\n        moved = (")
            || src.contains("eval_post(s, k);\n        moved = trig_moved("))
            && !src.contains("moved = true;\n        iter"),
        "the loop does not end on the check of the trigger sources"
    );
}

/// A typed `always @(list)` keeps one persistent waiter only when its body never waits for
/// another event: `always @(posedge a) @(posedge b) ..` would be woken by `a` while it waits for
/// `b` (regress `t_timing_sched_nba`). Native equals the interpreter.
#[test]
fn always_that_waits_inside_its_body_keeps_its_own_arming() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/suspending_always.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "suspending_always");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("a1="), "{}", got.1);
}

/// `always_ff @(clk)` (a change-triggered block) that writes non-blocking and uses a loop counter
/// and a package-free function drawing `$urandom`: a clocked unit with a value-change trigger, not
/// combinational logic (it fires on both edges, `$urandom` draws in program order). Red before:
/// the block was `NbaInComb`/`SideEffectsInComb`, dynamic.
#[test]
fn change_triggered_nba_block_with_random_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/level_nba_temp.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "level_nba_temp");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_static_units() >= 3,
        "static units: {}",
        last_static_units()
    );
    assert!(
        !last_source().contains("fn u0_0") || last_source().contains("random_i"),
        "block not emitted statically"
    );
}

/// Input-change detection of a flat design uses one mechanism, the dirty list: `static_eval` does
/// not compare every watched variable against its `ip` shadow on every evaluation (the
/// registers an `initial` block writes once are stored to by static units afterwards, and only
/// `clk` is written by event-driven code). Native equals the interpreter. Red first: with
/// `CARC_OLD_STATEVAL=1` the entry compares every watched variable.
#[test]
fn input_change_detection_visits_only_the_dirty_variables() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/stateval.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "stateval");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("a="), "{}", got.1);
    assert!(last_static_units() > 0, "static path not taken");
    let src = last_source();
    let body = src
        .split("pub fn static_eval(")
        .nth(1)
        .and_then(|t| t.split("\n}\n").next())
        .expect("static_eval");
    let compares = body.matches("!= s.ip").count();
    assert_eq!(
        compares, 0,
        "static_eval compares {compares} variables:\n{body}"
    );
    assert!(src.contains("fn dirty_scan("), "no dirty-list scan");
}

/// The dispatch of `dirty_scan` over the inputs that event-driven code stores to is a balanced
/// decision tree: the generated crates beyond the size budget are compiled at opt-level 0, where
/// one `match` of thousands of sparse arms is a linear chain of compares (XiangShan mini: 92 % of
/// the run in `dirty_scan`). Native equals the interpreter. Red first: with `CARC_LINEAR_MATCH=1`
/// the arms are one `match` and there is no `if vs <`.
#[test]
fn dirty_scan_dispatch_is_a_decision_tree() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/dirty_many.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "dirty_many");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("acc="), "{}", got.1);
    assert!(last_static_units() > 0, "static path not taken");
    let src = last_source();
    let body = src
        .split("fn dirty_scan_go(")
        .nth(1)
        .and_then(|t| t.split("\n}\n").next())
        .expect("dirty_scan_go");
    assert!(body.contains("if vs <"), "dirty_scan is one match:\n{body}");
}

/// Clocked units that all run whenever their group fires (nothing skippable) are emitted
/// straight-line: no dispatch loop over the `cm` bits and no second loop over the `rn` bits.
/// Native equals the interpreter. Red first: with `CARC_OLD_STRAIGHT=1` the groups keep the
/// dispatch (`crun0`, `ccm0`).
#[test]
fn clocked_groups_without_skippable_units_are_straight_line() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/stateval.sv");
    // (the design initialises its registers in an `initial` block; since v8-xs4 that no longer makes
    // their units unskippable, so the old rule is asked for to get a design without skippable units)
    unsafe { std::env::set_var("CARC_NO_INIT_SKIP", "1") };
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "stateval_straight");
    unsafe { std::env::remove_var("CARC_NO_INIT_SKIP") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("a="), "{}", got.1);
    assert!(last_static_units() > 0, "static path not taken");
    let src = last_source();
    assert!(
        !src.contains("fn crun0(") && !src.contains("fn ccm0("),
        "the clocked group keeps the bit dispatch"
    );
}

/// Flops that read each other's old values: the clocked units run in an order that puts the readers
/// of a register before its writer (the printing unit reads all of them and moves to the front),
/// so the writers whose readers all ran store in place, without an `n` shadow and a commit.
/// Native equals the interpreter. Red first: with `CARC_OLD_DIRECT=1` every register keeps its
/// shadow.
#[test]
fn clocked_units_run_readers_first_so_writers_store_in_place() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/stateval.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "stateval_direct");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("a="), "{}", got.1);
    assert!(last_static_units() > 0, "static path not taken");
    let src = last_source();
    let commits = src.matches(" = s.n").count();
    assert!(commits < 5, "{commits} shadow commits (5 registers)");
}

/// A clocked `always` whose body suspends (`#d`, `@(x)`) on a rare path runs its prefix as a static
/// unit and the rest as a kernel continuation (`docs/static-coverage.md` section 4). Native equals
/// the interpreter on: a delay ending between edges, one ending in the step of an edge (the unit is
/// armed again before the clock generator toggles), an event produced in the step of the edge the
/// unit missed, two bodies with the same delay, an event control on something event-driven code
/// writes. Red before: only the two plain units were static and nothing resumed a thread.
#[test]
fn clocked_bodies_that_suspend_run_as_prefix_plus_continuation() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_units.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_units");
    assert_eq!(want, got, "native differs from the interpreter");
    for needle in ["a: resumed", "b: resumed", "d1 resumed", "e: go seen"] {
        assert!(got.1.contains(needle), "{needle} missing: {}", got.1);
    }
    assert!(
        last_static_units() >= 6,
        "static units: {}",
        last_static_units()
    );
    let src = last_source();
    assert!(
        src.contains("delay_cont") && src.contains("subscribe_cont"),
        "no continuation was started by the static evaluation"
    );
}

/// The simplest form: `if (c) begin ..; #23; ..; end` in an edge-triggered body.
#[test]
fn clocked_body_with_a_rare_delay_runs_its_prefix_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_delay.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_delay");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("resumed slow=5"), "{}", got.1);
    assert_eq!(last_static_units(), 2, "the delaying body is not static");
}

/// `always @(negedge clk or a or b)` with mid-body edge waits (the RTLMeter EL2 testbench's bus-error
/// injector): an edge-plus-level sensitivity is a clocked unit whose triggers include change terms,
/// split into a static prefix and a kernel continuation. Native equals the interpreter, and the unit
/// runs static (red before: the Hybrid class was hard-dynamic, only the plain clocked body was static).
#[test]
fn hybrid_sensitivity_with_mid_body_waits_runs_as_prefix_plus_continuation() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_hybrid.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_hybrid");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("done runs="), "{}", got.1);
    assert_eq!(
        last_static_units(),
        3,
        "the hybrid body, the plain clocked body and the `both` wire are all static"
    );
}

/// An associative-array memory (`bit [7:0] mem[bit [31:0]]`) read and written by clocked bodies runs in the
/// static evaluation: the `Value::Map` stays in its kernel cell (event-driven code sees it unchanged) and
/// the static code reaches it through a pointer set at every evaluation. Red before: "variable `mem` is not a
/// native field" kept every unit that touched the array on the event kernel.
#[test]
fn associative_array_memory_is_read_and_written_by_static_units() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/assoc_static.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "assoc_static");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("mem[10]=5a"), "{}", got.1);
    assert_eq!(last_static_units(), 2, "both memory bodies are static");
    let src = last_source();
    assert!(
        src.contains("assoc_get(") && src.contains("assoc_set("),
        "no typed array access"
    );
}

/// A static task whose locals are all assigned before they are read on every path (a `for` initialiser, a
/// branch, an output argument) is called from static code, `$fopen`/`$fwrite`/`$fclose` included: nothing can
/// observe the value the locals keep between calls (LRM 13.3.1). Red before: "static function keeps a local
/// between calls" (the entry-block rule saw only the locals assigned up front) and `$fopen` was refused.
#[test]
fn static_task_with_flow_initialised_locals_and_file_io_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/static_task_locals.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "static_task_locals");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1.contains("fp_ok=1") && got.1.contains("total="),
        "{}",
        got.1
    );
    assert_eq!(last_static_units(), 1, "the calling body is not static");
}

/// Static tasks that read a local before assigning it keep it between calls, in the state of the static code
/// (LRM 13.3.1). `bump` is only called from clocked bodies and runs static; `shared_task` is also called by an
/// `initial` block, so its callers stay event-driven (one copy of the locals). Native equals the interpreter.
/// Red before: both tasks were refused ("static function keeps a local between calls").
#[test]
fn static_task_locals_kept_between_calls_live_in_the_static_state() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/static_state.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "static_state");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("neg bump="), "{}", got.1);
    let src = last_source();
    assert!(src.contains(".sl"), "no kept local in the static state");
}

/// A combinational process that reads an associative-array element stays event-driven (only clocked bodies
/// reach the `Value` cell from static code), so it must hear of a store a static clocked body makes: native
/// equals the interpreter (an `always_comb`/`assign` that never woke would print stale values).
#[test]
fn event_driven_reader_of_an_associative_array_wakes_on_a_static_store() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/assoc_watch.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "assoc_watch");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("cyc=9 y="), "{}", got.1);
}

/// A `wait (mem[k] == v)` on an associative array hears of no store static code makes through the kernel cell, so
/// the array stays out of static reach (it is opaque to the schedule): native equals the interpreter.
#[test]
fn associative_array_with_a_waiter_is_not_written_by_static_code() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/assoc_wait.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "assoc_wait");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("woke at"), "{}", got.1);
}

/// A net written by a clocked body and by a start-up `initial` block alone (the `output reg` ports of a bus
/// model) stays a native field: the clocked bodies run in the static evaluation. With a further event-driven
/// writer it keeps the kernel's access. Native equals the interpreter in both; `CARC_NO_NET_STIM=1` is red on
/// the static count of the first.
#[test]
fn net_written_by_static_clocked_code_and_a_startup_block_stays_native() {
    let _env = env_lock();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv");
    let d = elaborate_file(&dir.join("net_stim.sv"));
    let want = interp(&d);
    let got = run_generated(&d, "net_stim");
    assert_eq!(want, got, "net_stim: native differs from the interpreter");
    assert!(got.1.contains("cyc=10 req="), "{}", got.1);
    let stim = last_static_units();
    assert!(
        stim >= 3,
        "net_stim: {stim} static units (the slave's clocked body is event-driven)"
    );
    let d = elaborate_file(&dir.join("net_dyn.sv"));
    let want = interp(&d);
    let got = run_generated(&d, "net_dyn");
    assert_eq!(want, got, "net_dyn: native differs from the interpreter");
}

/// The continuation writes a variable the prefix also writes: no exact static form (the NBA of
/// the continuation would land after the static commit), the unit stays event-driven.
#[test]
fn continuation_that_shares_a_written_variable_stays_event_driven() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_overlap.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_overlap");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("resumed slow=5"), "{}", got.1);
    assert_eq!(
        last_static_units(),
        1,
        "only the plain clocked body is static"
    );
}

/// An event-driven `always @(edges)` whose body only suspends on `#d` keeps one waiter for its whole
/// life (the sensitivity is constant): no per-activation re-arm. Edges that arrive while the body
/// is suspended are missed, as with a subscription made at completion.
#[test]
fn delayed_always_keeps_one_persistent_waiter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/persist_delay.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "persist_delay");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("edges="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("subscribe_persistent"),
        "the delayed always blocks still re-arm after every activation"
    );
    // the event-kernel hierarchy emitter (`hier.rs`) has its own copy of the rule
    let got = run_generated_hier(&d, "persist_delay_hier");
    assert_eq!(want, got, "hierarchy emitter differs from the interpreter");
    assert!(
        last_source().contains("subscribe_persistent"),
        "the hierarchy emitter still re-arms the delayed always blocks"
    );
}

/// A split unit whose continuation always ends the run may write what its prefix writes (the
/// RTLMeter testbench watchdog): both bodies run static plus continuation, parity with the
/// interpreter.
#[test]
fn split_unit_whose_continuation_finishes_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_finish.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_finish");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("TEST FAILED"), "{}", got.1);
    assert_eq!(
        last_static_units(),
        2,
        "the watchdog unit stayed event-driven"
    );
}

/// Bodies with timing controls are coroutines of Verilator's active region: on one edge they run in
/// reverse process order; their prefixes are static units run in that order.
#[test]
fn split_units_run_their_prefixes_in_coroutine_order() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_order.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_order");
    assert_eq!(want, got, "native differs from the interpreter");
    let third = got.1.find("third  z=").expect("third printed");
    let second = got.1.find("second y=").expect("second printed");
    let first = got.1.find("first  x=").expect("first printed");
    assert!(third < second && second < first, "{}", got.1);
    assert!(
        last_static_units() >= 5,
        "static units: {}",
        last_static_units()
    );
}

/// The unit is busy while its continuation waits for an event: the clock edge of the step in which
/// the event arrives (made by an NBA after that edge) is not seen when it is armed again. The
/// expected output is Verilator's; `carc-interp` runs the body once more there (it compares against
/// the value at the start of the activation).
#[test]
fn split_unit_is_armed_again_with_the_value_of_that_instant() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_rearm.sv");
    let d = elaborate_file(&path);
    let got = run_generated(&d, "split_rearm");
    let want = std::fs::read_to_string(path.with_extension("expected")).unwrap();
    let body: String = got
        .1
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(want, body, "native differs from Verilator");
    assert!(
        last_static_units() >= 5,
        "static units: {}",
        last_static_units()
    );
}

/// The same inside a hierarchy: the flattened plan and the hierarchical emitter (`hier.rs`) create
/// the continuation thread of the top-level body and leave the child's body event-driven.
#[test]
fn split_units_in_a_hierarchy_run_beside_the_plan() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/split_hier.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "split_hier");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("top: resumed"), "{}", got.1);
    assert!(got.1.contains("child: resumed"), "{}", got.1);
    assert!(
        last_static_units() >= 2,
        "static units: {}",
        last_static_units()
    );
}

/// `always #d c = ~c;` (also a fractional delay, and a clock an `initial` writes too) is a timed
/// kernel event instead of a thread: native equals the interpreter and the source has no thread
/// for the generators.
#[test]
fn free_running_clock_generators_are_kernel_ticks() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/tick_clocks.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "tick_clocks");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("both high"), "{}", got.1);
    assert!(
        last_source().matches("new_tick(").count() >= 3,
        "clock generators still run as threads"
    );
}

/// Cluster fusion (`fuse.rs`): the wires only the comb units of one cluster read are locals of the
/// cluster function (no store into the state, no snapshot, no mark); what a clocked unit reads, or a
/// block that keeps its old value on some path (a latch), stays stored. Native equals the
/// interpreter. Red first: with `CARC_NO_FUSE=1` no unit is inlined and no local exists.
#[test]
fn cluster_internal_wires_are_locals() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "fuse_internal");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    // w1, w2 and t: w3 and r are read by the flop, `lat` is a latch
    assert_eq!(src.matches("let mut fv").count(), 3, "cluster locals");
}

/// Coverage locals (`fuse::part_io`): a wire assembled from constant bit writes before anything reads
/// it is a local of its cluster too (BlackParrot: 9 356 such wires, 9.5 % of its state); a wire with
/// a bit nobody drives, or one a clocked unit reads, keeps its storage. Native equals the interpreter
/// either way; red first: with `CARC_NO_COVER_LOCALS=1` the wire `v` is stored.
#[test]
fn bit_assembled_wires_are_locals_once_covered() {
    let _env = env_lock();
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_cover.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // SAFETY: serialised by ENV.
    unsafe { std::env::remove_var("CARC_NO_COVER_LOCALS") };
    let got = run_generated(&d, "fuse_cover");
    let on = last_source().matches("let mut fv").count();
    unsafe { std::env::set_var("CARC_NO_COVER_LOCALS", "1") };
    let got_off = run_generated(&d, "fuse_cover_off");
    let off = last_source().matches("let mut fv").count();
    unsafe { std::env::remove_var("CARC_NO_COVER_LOCALS") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains("sum="), "{}", got.1);
    assert_eq!(
        on,
        off + 1,
        "one wire (v) becomes a local: {on} with, {off} without"
    );
}

/// The non-blocking queues of the top state have a pending bit in `s.qp`: a push sets it, the commit
/// tests it instead of the queue's header (every arm read 24-byte headers on every cycle). Native
/// equals the interpreter with and without; red first: with `CARC_NO_QPEND=1` there is no bit.
#[test]
fn array_queues_have_pending_bits() {
    let _env = env_lock();
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_inline_commit.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // SAFETY: serialised by ENV.
    unsafe { std::env::remove_var("CARC_NO_QPEND") };
    let got = run_generated(&d, "array_qp");
    let src = last_source();
    let (sets, tests) = (src.matches("s.qp[").count(), src.matches("] & 0x").count());
    unsafe { std::env::set_var("CARC_NO_QPEND", "1") };
    let got_off = run_generated(&d, "array_qp_off");
    let off = last_source().matches("s.qp[").count();
    unsafe { std::env::remove_var("CARC_NO_QPEND") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(
        sets > 0 && tests > 0,
        "no pending bit: {sets} sets, {tests} tests"
    );
    assert_eq!(off, 0, "bits without the switch off");
}

/// `CARC_PGO=<profile>` reorders the comb steps by wake count into clusters of similar activity;
/// the model still equals the interpreter (any profile, here one that gives every other step a
/// different class, and one that names nothing).
#[test]
fn profile_guided_step_order_keeps_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = tmp();
    std::fs::create_dir_all(&dir).expect("tmp");
    let prof = dir.join("pgo.txt");
    let mut text = String::new();
    for u in 0..64 {
        text.push_str(&format!("u0_{u} {}\n", if u % 2 == 0 { 100000 } else { 3 }));
    }
    for (name, body) in [("pgo_alt", text.as_str()), ("pgo_empty", "")] {
        std::fs::write(&prof, body).expect("write");
        unsafe { std::env::set_var("CARC_PGO", &prof) };
        let got = run_generated(&d, name);
        unsafe { std::env::remove_var("CARC_PGO") };
        assert_eq!(want, got, "native with profile {name} differs");
    }
}

/// `CARC_DOMAIN` (clusters by wake domain, variable size): every mode keeps the result, with
/// clusters of one to three steps so the boundaries are not the fixed 32.
#[test]
fn wake_domain_clusters_keep_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    for mode in ["1", "2", "3", "4"] {
        unsafe {
            std::env::set_var("CARC_DOMAIN", mode);
            std::env::set_var("CARC_DOM_MIN", "1");
            std::env::set_var("CARC_DOM_MAX", "3");
        }
        let got = run_generated(&d, &format!("domain_{mode}"));
        let clusters = last_source().matches("fn dc").count();
        unsafe {
            std::env::remove_var("CARC_DOMAIN");
            std::env::remove_var("CARC_DOM_MIN");
            std::env::remove_var("CARC_DOM_MAX");
        }
        assert_eq!(want, got, "native with CARC_DOMAIN={mode} differs");
        assert!(clusters >= 2, "mode {mode}: {clusters} cluster functions");
    }
}

/// The dirty words test each bit in turn (lane v8-bpperf3, the default); `CARC_DISPATCH_TABLE=1` keeps the
/// table of the cluster functions (an indirect call, lane v8-dispatch) and, with `CARC_DW_MATCH=1`
/// besides, the `match`; the result is the interpreter's in all three forms, also with clusters of
/// one or two steps (several words of bits, bit 63 included by the loop form).
#[test]
fn dirty_word_table_dispatch_keeps_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // (domains, form): 0 = bit tests, 1 = table, 2 = match
    for (dom, form) in [
        (false, 0),
        (true, 0),
        (false, 1),
        (true, 1),
        (false, 2),
        (true, 2),
        (false, 3),
        (true, 3),
    ] {
        unsafe {
            // 3 = the table walk that a design of more than `CARC_DW_FFS_MIN` clusters gets (lane v9-dwffs)
            if form == 3 {
                std::env::set_var("CARC_DW_FFS_MIN", "0");
            }
            if form == 1 || form == 2 {
                std::env::set_var("CARC_DISPATCH_TABLE", "1");
            }
            if form == 2 {
                std::env::set_var("CARC_DW_MATCH", "1");
            }
            if dom {
                std::env::set_var("CARC_DOMAIN", "4");
                std::env::set_var("CARC_DOM_MIN", "1");
                std::env::set_var("CARC_DOM_MAX", "2");
            }
        }
        let got = run_generated(&d, &format!("dw_table_{dom}_{form}"));
        let src = last_source();
        unsafe {
            std::env::remove_var("CARC_DISPATCH_TABLE");
            std::env::remove_var("CARC_DW_FFS_MIN");
            std::env::remove_var("CARC_DW_MATCH");
            std::env::remove_var("CARC_DOMAIN");
            std::env::remove_var("CARC_DOM_MIN");
            std::env::remove_var("CARC_DOM_MAX");
        }
        assert_eq!(want, got, "native (domain {dom}, form {form}) differs");
        assert_eq!(
            src.contains("static DT0:"),
            form == 1 || form == 3,
            "the dispatch table is emitted only with CARC_DISPATCH_TABLE=1 and no CARC_DW_MATCH"
        );
        assert_eq!(
            src.contains("if s.dm[0] & 0x1u64 != 0 {"),
            form == 0,
            "the bit tests are the default dispatch below `CARC_DW_FFS_MIN` clusters"
        );
    }
}

/// A dirty word of bit tests puts the tests of 8 clusters behind one test of their 8 bits (lane v8-front,
/// `CARC_DW_GROUP=<n>`, 0 or 1 = off): most groups of a word are empty in a cycle. The result is the
/// interpreter's with groups of 8, of 2 and without, the group test is in the source exactly when groups
/// are on, and the per-bit tests are still there.
#[test]
fn dirty_word_group_tests_keep_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/dw_group.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // (CARC_DW_GROUP, the group test is in the source)
    for (g, grouped) in [("8", true), ("2", true), ("1", false), ("0", false)] {
        unsafe {
            std::env::set_var("CARC_DW_GROUP", g);
            std::env::set_var("CARC_DOMAIN", "4");
            std::env::set_var("CARC_DOM_MIN", "1");
            std::env::set_var("CARC_DOM_MAX", "2");
        }
        let got = run_generated(&d, &format!("dw_group_{g}"));
        let src = last_source();
        unsafe {
            std::env::remove_var("CARC_DW_GROUP");
            std::env::remove_var("CARC_DOMAIN");
            std::env::remove_var("CARC_DOM_MIN");
            std::env::remove_var("CARC_DOM_MAX");
        }
        assert_eq!(want, got, "native with CARC_DW_GROUP={g} differs");
        assert!(
            src.contains("if s.dm[0] & 0x1u64 != 0 {"),
            "group {g}: the per-bit tests are missing"
        );
        // a test of a mask of several bits is a group test
        let group_tests = src
            .lines()
            .filter_map(|l| l.trim().strip_prefix("if s.dm[0] & 0x"))
            .filter_map(|r| u64::from_str_radix(r.split("u64").next()?, 16).ok())
            .filter(|m| m.count_ones() > 1)
            .count();
        assert_eq!(group_tests > 0, grouped, "group {g}: the group tests");
    }
}

/// The sequential constant pass (lane v8-seqconst, on by default, `CARC_NO_SEQCONST=1` off): flops that
/// never leave their initial value and wires tied to constants are folded away; the result equals the
/// interpreter's and the static part is smaller. The reset-1 register `ones` (initial 0, reset 1) is not
/// constant, so `o0` and `o1` still print 1 after the reset.
#[test]
fn sequential_constants_keep_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/seqconst.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // the pass works on a single instance: the planner's per-Definition hierarchy is flattened
    unsafe {
        std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1");
        std::env::set_var("CARC_NO_SEQCONST", "1");
    }
    let off = run_generated(&d, "seqconst_off");
    let units_off = last_static_units();
    unsafe { std::env::remove_var("CARC_NO_SEQCONST") };
    let on = run_generated(&d, "seqconst_on");
    let units_on = last_static_units();
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    assert_eq!(want, off, "native (off) differs from the interpreter");
    assert_eq!(want, on, "native (on) differs from the interpreter");
    assert!(
        on.1.contains("01"),
        "the reset-1 register reaches 1: {}",
        on.1
    );
    assert!(
        units_on < units_off,
        "constant flops removed: {units_on} static units against {units_off}"
    );
}

/// A module variable written only by a method of a class declared in the module is not a sequential
/// constant: the write is in the class's body, which the pass must see (`t_assert_ctl_pass_actions`).
#[test]
fn a_variable_written_by_a_class_method_is_not_constant() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/seqconst_class.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
    let on = run_generated(&d, "seqconst_class");
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    assert!(want.1.contains("fails=2"), "interpreter: {}", want.1);
    assert_eq!(
        want, on,
        "native (seqconst on) differs from the interpreter"
    );
}

/// A wire a clocked process prints (`$display` argument) keeps its storage and its marks: the
/// design of `cluster_internal_wires_are_locals` with `w2` printed has one local fewer.
#[test]
fn a_wire_read_by_display_stays_stored() {
    let _env = env_lock();
    let src_sv = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv"),
    )
    .expect("sv");
    let sv = src_sv.replace(
        "    cyc <= cyc + 1;",
        "    cyc <= cyc + 1;\n    if (cyc % 9 == 0) $display(\"w2=%h\", w2);",
    );
    let dir = tmp();
    std::fs::create_dir_all(&dir).expect("tmp");
    let path = dir.join("fuse_display.sv");
    std::fs::write(&path, sv).expect("write");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "fuse_display");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("w2="), "{}", got.1);
    let src = last_source();
    assert_eq!(src.matches("let mut fv").count(), 2, "cluster locals");
}

/// Contiguous output blocks (`region.rs`, `carcilator_rt::native::track`): the cross-cluster outputs
/// of mixed widths are snapshotted and compared as one block, and the marks they set still reach
/// every reader (native equals the interpreter, the block code is in the source and the state
/// struct is `repr(C)` with the block markers).
#[test]
fn cluster_outputs_are_compared_as_blocks() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/region_blocks.sv");
    // the design must be cut into several clusters: the cost-model segmentation (v9-mincut) keeps it in one
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_MINCUT", "1") };
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "region_blocks");
    unsafe { std::env::remove_var("CARC_NO_MINCUT") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("h="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("track::snap") && src.contains("track::diff"),
        "no block compare in the cluster function: {}",
        src.lines()
            .filter(|l| l.contains("fn dc"))
            .take(3)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        src.contains("#[repr(C)]") && src.contains("pub rs0: [u8; 0],"),
        "state struct layout"
    );
}

/// Triggers on bits that are copies of the root clock (gate cells driving elements of an array of
/// vectors, a replication, a flop taking one bit) are samples of the root: the flops form one
/// clocked group, and the really gated clock stays its own. Red first: `CARC_NO_BIT_COPIES=1`
/// leaves a trigger and a group per copy.
#[test]
fn clock_bit_copies_share_the_root_trigger() {
    let _env = env_lock();
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/bit_copy_clock.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let groups = |src: &str| {
        src.lines()
            .map(str::trim)
            .filter(|l| l.starts_with("let g") && l.contains(" = "))
            .count()
    };
    // SAFETY: serialised by ENV.
    unsafe { std::env::remove_var("CARC_NO_BIT_COPIES") };
    let got = run_generated(&d, "bit_copy_clock");
    let on = groups(&last_source());
    unsafe { std::env::set_var("CARC_NO_BIT_COPIES", "1") };
    let got_off = run_generated(&d, "bit_copy_clock_off");
    let off = groups(&last_source());
    unsafe { std::env::remove_var("CARC_NO_BIT_COPIES") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        on <= 4,
        "{on} clocked groups with bit copies (expected the root's, the gated clock's)"
    );
    assert!(off > on + 4, "{off} groups without, {on} with");
}

/// A clocked unit that is the only writer and the only clocked reader of an array commits its
/// queue at the end of its own dispatch arm: the array leaves the second pass (`ccm`). An array
/// another clocked unit reads, or two units write, keeps it. Red first: with
/// `CARC_NO_INLINE_ARR=1` every queue is drained in `ccm`.
#[test]
fn array_commit_moves_into_the_writers_arm_when_nothing_else_reads_it() {
    let _env = env_lock();
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/array_inline_commit.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // queue commits (`for i in 0..q.len() { let (p, x, m) = q[i]; ..}`, formerly `q.drain(..)`) inside the `ccm`
    // functions of the generated source
    let in_ccm = |src: &str| {
        let mut n = 0;
        let mut inside = false;
        for l in src.lines() {
            if l.starts_with("pub(crate) fn ccm") || l.starts_with("fn ccm") {
                inside = true;
            } else if l.starts_with("}") {
                inside = false;
            }
            if inside && l.contains("let (p, x, m) = ") {
                n += 1;
            }
        }
        n
    };
    let total = |src: &str| src.matches("let (p, x, m) = ").count();
    // SAFETY: serialised by ENV.
    unsafe { std::env::remove_var("CARC_NO_INLINE_ARR") };
    let got = run_generated(&d, "array_inline");
    let (on, on_total) = (in_ccm(&last_source()), total(&last_source()));
    unsafe { std::env::set_var("CARC_NO_INLINE_ARR", "1") };
    let got_off = run_generated(&d, "array_inline_off");
    let (off, off_total) = (in_ccm(&last_source()), total(&last_source()));
    unsafe { std::env::remove_var("CARC_NO_INLINE_ARR") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains("sum="), "{}", got.1);
    assert_eq!(on_total, off_total, "same queues either way");
    assert!(
        off >= 2,
        "{off} drains in ccm without the switch (ram and shared)"
    );
    assert!(
        on < off,
        "{on} drains in ccm with, {off} without: the RAM did not move"
    );
    assert!(
        on >= 1,
        "`shared` must keep the second pass: {on} drains in ccm"
    );
}

/// A chain of 14 whole-array copies that all leave the native fields one replan round at a time
/// (OpenTitan needs a dozen rounds): the replan must converge instead of giving the design up.
#[test]
fn array_replan_chain_converges_and_stays_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/natarr_chain.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.contains("1 4 "), "interpreter output: {}", want.1);
    let got = run_generated(&d, "natarr_chain");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "replan gave up: nothing static");
}

/// Event-driven threads call functions that name no module variable as the static emitter's typed
/// functions (`pf::`), and the output equals the interpreter's. `CARC_NO_PUREFN=1` gives the
/// general `BitVec` call back (the A/B switch), with the same output.
#[test]
fn pure_functions_called_from_event_driven_threads_run_typed() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/pure_fn_call.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.contains("k=5"), "interpreter output: {}", want.1);
    let got = run_generated(&d, "pure_fn_call");
    assert_eq!(want, got, "native differs from the interpreter");
    let src = last_source();
    assert!(
        src.contains("pf::f") && src.contains("pub mod pf"),
        "the threads did not call the typed functions"
    );
    assert!(
        src.contains("const A: ["),
        "unpacked array parameters are not constants of the typed code"
    );
}

/// The replan loop is bounded (`MAX_REPLAN_ROUNDS`); a cascade of arrays longer than it is
/// excluded in one step (`stat::array_cascade`). Stage k is an `assign` of one scalar reading
/// elements of arrays k-1 and k: the timed initial takes array 0 out of the native fields, the
/// `assign` that touches it then runs on the kernel and subscribes to array 1, and so on.
#[test]
fn array_replan_cascade_longer_than_the_round_limit_stays_static() {
    let _env = env_lock();
    let n = 90;
    let mut sv = String::from(
        "module top;\n  logic clk = 0;\n  always #5 clk = ~clk;\n  logic [7:0] cnt = 0;\n  always @(posedge clk) cnt <= cnt + 8'd3;\n  logic [7:0] src [0:3];\n",
    );
    for i in 0..=n {
        let _ = writeln!(sv, "  logic [7:0] x{i} [0:3];");
        let _ = writeln!(sv, "  logic [7:0] s{i};");
    }
    sv.push_str("  initial begin\n    for (int j = 0; j < 4; j++) src[j] = 8'(j + 1);\n    for (int j = 0; j < 4; j++) x1[j] = 8'(j + 2);\n    for (int j = 0; j < 4; j++) x2[j] = 8'(j + 3);\n    #1; x0 = src;\n  end\n");
    for i in 1..=n {
        let _ = writeln!(sv, "  assign s{i} = x{}[1] + x{i}[2];", i - 1);
    }
    let _ = writeln!(
        sv,
        "  initial begin #44; $display(\"%0d %0d %0d\", s1, s{n}, cnt); $finish; end\nendmodule"
    );
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("natarr_chain90.sv");
    std::fs::write(&path, sv).unwrap();
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.contains(" "), "interpreter output: {}", want.1);
    let got = run_generated(&d, "natarr_chain90");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "replan gave up: nothing static");
}

/// One timed `initial` copies 300 whole arrays: each emission names the first array the thread
/// cannot reach, so without the retry inside the emitter the replan needs a plan per array.
#[test]
fn one_thread_reaching_many_arrays_is_replanned_in_one_round() {
    let _env = env_lock();
    let n = 300;
    // a package function sends the design to the hierarchical emitter beside the static plan
    let mut sv = String::from(
        "package pk;\n  function automatic logic [7:0] inc(logic [7:0] a);\n    return a + 8'd1;\n  endfunction\nendpackage\nmodule top;\n  logic clk = 0;\n  always #5 clk = ~clk;\n  logic [7:0] cnt = 0;\n  always @(posedge clk) cnt <= pk::inc(cnt) + 8'd2;\n",
    );
    for i in 0..n {
        let _ = writeln!(sv, "  logic [7:0] a{i} [0:3];");
        let _ = writeln!(sv, "  logic [7:0] b{i} [0:3];");
    }
    sv.push_str("  initial begin\n");
    for i in 0..n {
        let _ = writeln!(sv, "    a{i}[0] = 8'd{}; a{i}[3] = 8'd{};", i + 1, i + 2);
    }
    sv.push_str("    #1;\n");
    for i in 0..n {
        let _ = writeln!(sv, "    b{i} = a{i};");
    }
    let _ = writeln!(
        sv,
        "    #44; $display(\"%0d %0d %0d\", b0[0], b{}[3], cnt); $finish;\n  end\nendmodule",
        n - 1
    );
    let dir = tmp();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("natarr_many.sv");
    std::fs::write(&path, sv).unwrap();
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(
        want.1.starts_with("1 45 "),
        "interpreter output: {}",
        want.1
    );
    let got = run_generated(&d, "natarr_many");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(last_static_units() > 0, "replan gave up: nothing static");
}

/// A static function that keeps a local between calls, called from an event-driven thread, names
/// no module variable but keeps state: it is not one of the state-free typed functions of
/// event-driven callers (`pf`), whose text cannot reach the state fields. Native equals the
/// interpreter (n = 2, 4, 6).
#[test]
fn kept_local_function_called_from_a_thread_is_not_state_free() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/pure_fn_kept_local.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.contains("n=6"), "interpreter output: {}", want.1);
    let got = run_generated(&d, "pure_fn_kept_local");
    assert_eq!(want, got, "native differs from the interpreter");
}

/// `CARC_CONE=1` (lane v8-cone): consecutive busy clusters are emitted as one straight-line cluster
/// function, so a wire that crossed their boundary becomes a local (`fv<N>`) instead of a stored,
/// compared output. Clusters of two steps (`CARC_CLUSTER=2`), every cluster busy (`CARC_CONE_T=0`).
/// Native equals the interpreter, there are fewer cluster functions and more locals.
#[test]
fn cone_groups_emit_one_straight_line_cluster() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fuse_internal.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let mut seen = Vec::new();
    for cone in [false, true] {
        unsafe {
            std::env::set_var("CARC_CLUSTER", "2");
            if cone {
                std::env::set_var("CARC_CONE", "1");
                std::env::set_var("CARC_CONE_T", "0");
                std::env::set_var("CARC_CONE_MAX", "64");
            }
        }
        let got = run_generated(&d, &format!("cone_{cone}"));
        let src = last_source();
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_CONE");
            std::env::remove_var("CARC_CONE_T");
            std::env::remove_var("CARC_CONE_MAX");
        }
        assert_eq!(want, got, "native (cone {cone}) differs");
        seen.push((
            src.matches("fn dc").count(),
            src.matches("let mut fv").count(),
        ));
    }
    assert!(
        seen[1].0 < seen[0].0 && seen[1].1 > seen[0].1,
        "cone mode must merge clusters and localise their wires: (clusters, locals) off {:?} on {:?}",
        seen[0],
        seen[1]
    );
}

/// Cluster runs of a `CARC_PROF_CL` build (the sum of the counts file the model writes at exit).
fn cluster_runs(counts: &std::path::Path) -> u64 {
    std::fs::read_to_string(counts)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        .sum()
}

/// v8-wake: the steps that read a clock (a trigger source nothing in the design writes) are
/// clustered together (`CARC_CLKSEP`), so a clock toggle runs only those clusters and not the
/// cold steps that happened to sit next to them. Native equals the interpreter in both modes and
/// the clustered build runs fewer clusters.
#[test]
fn clock_reading_steps_get_their_own_clusters() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clksep.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("clksep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for sep in [false, true] {
        let prof = dir.join(format!("prof_{sep}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var("CARC_PROF_CL", &prof);
            if !sep {
                std::env::set_var("CARC_NO_CLKSEP", "1");
            }
        }
        let got = run_generated(&d, &format!("clksep_{sep}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_CLKSEP");
        }
        assert_eq!(want, got, "native (clksep {sep}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{sep}.counts"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    assert!(
        runs[1] < runs[0],
        "clock-reading steps must not drag cold neighbours into every clock toggle: cluster runs off {} on {}",
        runs[0],
        runs[1]
    );
}

/// v8-wake2: with `CARC_CLKSEP_MIN` (off by default) fewer clock readers than the minimum are not separated:
/// the reorder would only move the cluster boundaries after them (E902: 5 clock readers of 11348 steps cost
/// +0.4 % instructions, EL2's 7 gain 0.4 %). The map of clusters to steps is the same with and without
/// `CARC_CLKSEP` when the minimum is above the reader count, and differs when it is 0 (so the comparison can fail).
#[test]
fn a_lone_clock_reader_keeps_the_schedule_order() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clksep1.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("clksep1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut maps = Vec::new();
    for mode in ["off", "on", "min0"] {
        let prof = dir.join(format!("prof_{mode}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var("CARC_PROF_CL", &prof);
            match mode {
                "off" => std::env::set_var("CARC_NO_CLKSEP", "1"),
                "min0" => std::env::set_var("CARC_CLKSEP_MIN", "0"),
                _ => std::env::set_var("CARC_CLKSEP_MIN", "2"),
            }
        }
        let got = run_generated(&d, &format!("clksep1_{mode}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_CLKSEP");
            std::env::remove_var("CARC_CLKSEP_MIN");
        }
        assert_eq!(want, got, "native (clksep {mode}) differs");
        maps.push(std::fs::read_to_string(&prof).expect("cluster map"));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(maps[0].lines().count() > 2, "no clusters: {:?}", maps[0]);
    assert_ne!(
        maps[0], maps[2],
        "with the minimum 0 the clock reader must move"
    );
    assert_eq!(
        maps[0], maps[1],
        "a single clock reader must not reorder the steps"
    );
}

/// v8-wake: a wide select vector written and read one bit at a time wakes only the readers of the
/// byte that changed (`CARC_SLICE_MARKS`). Native equals the interpreter in both modes and the
/// sliced build runs fewer clusters.
#[test]
fn wide_variable_wakes_readers_by_byte() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/slicemarks.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("slicemarks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for slice in [false, true] {
        let prof = dir.join(format!("prof_{slice}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "8");
            std::env::set_var("CARC_PROF_CL", &prof);
            if !slice {
                std::env::set_var("CARC_NO_SLICE_MARKS", "1");
            }
        }
        let got = run_generated(&d, &format!("slicemarks_{slice}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_SLICE_MARKS");
        }
        assert_eq!(want, got, "native (slice marks {slice}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{slice}.counts"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    assert!(
        runs[1] < runs[0],
        "readers of an unchanged byte must not run: cluster runs off {} on {}",
        runs[0],
        runs[1]
    );
}

/// v8-vx: several clocked units that write disjoint slices of one register (an unrolled pipeline) are
/// skippable like any single-writer flop, instead of running at every edge (`CARC_NO_SLICE_WRITERS`).
/// `slicewriters.sv` also has two overlapping writers of one register, which must keep running.
/// Native equals the interpreter in both modes. Red first: with the switch the pipeline stages are
/// "always" units (`s.cm[w] |= 0x..` at the top of `crun`); without it only the overlapping pair is.
#[test]
fn disjoint_slice_writers_of_one_register_are_skippable() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/slicewriters.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let mut always = Vec::new();
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_SLICE_WRITERS", "1");
            }
        }
        let got = run_generated(&d, &format!("slicewriters_{off}"));
        unsafe {
            std::env::remove_var("CARC_NO_SLICE_WRITERS");
        }
        assert_eq!(
            want, got,
            "native (switch {off}) differs from the interpreter"
        );
        assert!(
            got.1.contains("cyc=60"),
            "the design did not run: {}",
            got.1
        );
        let src = last_source();
        let top = src.split("fn crun0(").nth(1).expect("crun0 in the source");
        let mask = top
            .lines()
            .find_map(|l| l.trim().strip_prefix("s.cm[0] |= 0x"))
            .map(|m| u64::from_str_radix(m.trim_end_matches("u64;"), 16).expect("mask"))
            .unwrap_or(0);
        always.push(mask.count_ones());
    }
    assert!(
        always[1] < always[0],
        "disjoint slice writers must be skippable: always-run units off {} on {}",
        always[0],
        always[1]
    );
}

/// v8-vx: a clocked unit that reports on some path (a checker `$display`, an immediate assertion's
/// `$error`) is skippable while its inputs are unchanged and its last run printed nothing
/// (the default since v8-bp3; `CARC_NO_SILENT_SKIP=1` refuses). It runs at every edge while it reports, and
/// `$assertoff`/`$asserton` make it run again. `silentskip.sv` checks native == interpreter in both modes (a
/// persistent failure reported at every edge, assertions switched off and on with unchanged inputs). Red first:
/// with the old opt-in default the checker and the assertion are "always" units (`s.cm[w] |= 0x..` at the top
/// of `crun`) in both modes.
#[test]
fn reporting_units_skip_while_silent() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/silentskip.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe {
        std::env::set_var("CARC_CLCLK", "1");
    }
    let mut always = Vec::new();
    for off in [true, false] {
        unsafe {
            // (the sequencer unit reads the free-running `cyc`: the counter rule of v8-compat has its own test)
            std::env::set_var("CARC_NO_COUNTER_RULE", "1");
            if off {
                std::env::set_var("CARC_NO_SILENT_SKIP", "1");
            }
        }
        let got = run_generated(&d, &format!("silentskip_{off}"));
        unsafe {
            std::env::remove_var("CARC_NO_COUNTER_RULE");
            std::env::remove_var("CARC_NO_SILENT_SKIP");
        }
        assert_eq!(
            want, got,
            "native (switch {off}) differs from the interpreter"
        );
        assert!(
            got.1.contains("CHK a=210"),
            "the checker never reported: {}",
            got.1
        );
        assert!(
            got.1.contains("ASRT"),
            "the assertion never reported: {}",
            got.1
        );
        let src = last_source();
        let top = src.split("fn crun0(").nth(1).expect("crun0 in the source");
        let mask = top
            .lines()
            .find_map(|l| l.trim().strip_prefix("s.cm[0] |= 0x"))
            .map(|m| u64::from_str_radix(m.trim_end_matches("u64;"), 16).expect("mask"))
            .unwrap_or(0);
        always.push(mask.count_ones());
    }
    unsafe {
        std::env::remove_var("CARC_CLCLK");
    }
    assert!(
        always[1] < always[0],
        "reporting units must be skippable: always-run units off {} on {}",
        always[0],
        always[1]
    );
}

/// v8-compat: with silent skip (the default since v8-bp3) a reporting unit that reads a free-running counter (`cyc >= limit`) is
/// dirty at every edge and stays an "always" unit; `CARC_NO_COUNTER_RULE=1` skips it like any other. Native ==
/// interpreter in both modes (`silentcounter.sv`). Red first: without the rule both runs have the same
/// number of always-run units.
#[test]
fn reporting_unit_reading_a_counter_stays_always() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/silentcounter.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe {
        std::env::set_var("CARC_CLCLK", "1");
        std::env::remove_var("CARC_NO_SILENT_SKIP");
    }
    let mut always = Vec::new();
    for rule in [true, false] {
        unsafe {
            if !rule {
                std::env::set_var("CARC_NO_COUNTER_RULE", "1");
            }
        }
        let got = run_generated(&d, &format!("silentcounter_{rule}"));
        unsafe {
            std::env::remove_var("CARC_NO_COUNTER_RULE");
        }
        assert_eq!(
            want, got,
            "native (rule {rule}) differs from the interpreter"
        );
        assert!(
            got.1.contains("LIMIT cyc=30") && got.1.contains("CHK a=210"),
            "{}",
            got.1
        );
        let src = last_source();
        // a skippable reporting unit re-arms itself when it reports (`let fx = c.fx;`)
        always.push(src.matches("let fx = c.fx;").count());
    }
    unsafe {
        std::env::remove_var("CARC_CLCLK");
    }
    assert_eq!(
        always[0] + 1,
        always[1],
        "the counter reader must not be skippable with the rule: skippable reporters rule {} no-rule {}",
        always[0],
        always[1]
    );
}

/// v8-wake2: a 65..128-bit select vector (a `u128`, outside the sliced variables of v8-wake) written and
/// read one bit at a time wakes only the readers of the byte that changed (`CARC_SLICE_WIDE`).
#[test]
fn u128_variable_wakes_readers_by_byte() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/slicewide.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("slicewide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for wide in [false, true] {
        let prof = dir.join(format!("prof_{wide}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "8");
            std::env::set_var("CARC_PROF_CL", &prof);
            // v8-op: variables of 17..128 bit are sliced by default; the old bound is the "off" run
            if !wide {
                std::env::set_var("CARC_NO_SLICE_NARROW", "1");
            }
        }
        let got = run_generated(&d, &format!("slicewide_{wide}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_SLICE_NARROW");
        }
        assert_eq!(want, got, "native (wide slice marks {wide}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{wide}.counts"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    println!(
        "u128 slice marks: cluster runs off {} on {}",
        runs[0], runs[1]
    );
    assert!(
        runs[1] < runs[0],
        "readers of an unchanged byte of a u128 must not run: cluster runs off {} on {}",
        runs[0],
        runs[1]
    );
}

/// v8-wake2: a class per dominant read (`CARC_RDSEP`) puts the cones of a slow register in clusters of
/// their own, so they do not run whenever a fast register changes. Native equals the interpreter in
/// every mode and the separated build runs fewer clusters.
#[test]
fn clusters_grouped_by_dominant_read_run_less() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/rdsep.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("rdsep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for mode in ["0", "1", "2"] {
        let prof = dir.join(format!("prof_{mode}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var("CARC_PROF_CL", &prof);
            std::env::set_var("CARC_RDSEP", mode);
            std::env::set_var("CARC_RDSEP_MIN", "1");
        }
        let got = run_generated(&d, &format!("rdsep_{mode}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_RDSEP");
            std::env::remove_var("CARC_RDSEP_MIN");
        }
        assert_eq!(want, got, "native (rdsep {mode}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{mode}.counts"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    println!("rdsep cluster runs: {runs:?}");
    for m in [1, 2] {
        assert!(
            runs[m] < runs[0],
            "cones of a slow register must not run with a fast one: cluster runs off {} mode {m} {}",
            runs[0],
            runs[m]
        );
    }
}

/// v8-mask: a BHT-like write port (three ports of enable, address and data; every entry decodes
/// `en & addr == k`). The address changes every cycle and the enables rarely, so before the fix every
/// entry's step ran on every address change to compute the value it already had. Native equals the
/// interpreter with and without the fix (`CARC_NO_GUARDQ=1`) and the fixed build runs fewer clusters.
#[test]
fn write_port_decoders_run_only_for_the_addressed_entry() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/bhtmask.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("bhtmask-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for off in [true, false] {
        let prof = dir.join(format!("prof_{off}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var("CARC_PROF_CL", &prof);
            // 4 banks of 16 entries: groups of 16 bodies, below the default minimum of 32
            std::env::set_var("CARC_GUARDQ_MIN", "8");
            if off {
                std::env::set_var("CARC_NO_GUARDQ", "1");
            }
        }
        let got = run_generated(&d, &format!("bhtmask_{off}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_GUARDQ_MIN");
            std::env::remove_var("CARC_NO_GUARDQ");
        }
        assert_eq!(want, got, "native (decode off {off}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{off}.counts"))));
    }
    if std::env::var_os("CARC_TEST_KEEP").is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        println!("kept {}", dir.display());
    }
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    println!("bhtmask cluster runs (off, on): {runs:?}");
    assert!(
        runs[1] < runs[0],
        "decoders of entries nothing addresses must not run: cluster runs off {} on {}",
        runs[0],
        runs[1]
    );
}

/// v8-mask: the enable and the address of one write port and the enable of another are four-state
/// nets that are Z or X in some cycles. The rewrite touches only two-state enables and reads (an
/// unknown enable is not exact), so the result equals the interpreter's with and without it.
#[test]
fn write_port_decoders_over_unknown_enables_equal_the_interpreter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/bhtmask_x.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    for off in [true, false] {
        unsafe {
            std::env::set_var("CARC_GUARDQ_MIN", "8");
            if off {
                std::env::set_var("CARC_NO_GUARDQ", "1");
            }
        }
        let got = run_generated(&d, &format!("bhtmask_x_{off}"));
        unsafe {
            std::env::remove_var("CARC_NO_GUARDQ");
            std::env::remove_var("CARC_GUARDQ_MIN");
        }
        assert_eq!(want, got, "native (guardq off {off}) differs");
    }
    assert!(want.1.contains("q="), "{}", want.1);
}

/// v8-mask: a body that reads the vector it writes (a ripple chain) would close a combinational
/// loop through a guarded copy of that vector, so the rewrite refuses it: with the minimum group
/// size forced to 1, native still equals the interpreter and every unit stays static.
#[test]
fn guarded_reads_do_not_close_a_loop_through_the_written_vector() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/guardq_ripple.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe {
        std::env::set_var("CARC_GUARDQ_MIN", "1");
    }
    let got = run_generated(&d, "guardq_ripple");
    let units = last_static_units();
    unsafe {
        std::env::remove_var("CARC_GUARDQ_MIN");
    }
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(want.1.contains("c="), "{}", want.1);
    assert!(units > 0, "no static units");
}

/// v8-xs: a wide concatenation of pieces of at most 128 bits is built by constant limb shifts
/// (`CARC_NO_CATLIMB=1` keeps one `w_ins` loop per piece). Native equals the interpreter in both
/// modes; red first: with the switch the source holds `w_ins(&mut r` and without it none.
#[test]
fn wide_concat_of_narrow_pieces_uses_limb_shifts() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/catlimb.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.lines().count() > 30, "{}", want.1);
    let mut counts = Vec::new();
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_CATLIMB", "1");
            }
        }
        let got = run_generated(&d, if off { "catlimb_off" } else { "catlimb_on" });
        unsafe {
            std::env::remove_var("CARC_NO_CATLIMB");
        }
        assert_eq!(want, got, "native (catlimb off={off}) differs");
        counts.push(last_source().matches("w_ins(&mut r").count());
    }
    assert!(counts[0] > 0, "the switch must keep w_ins: {counts:?}");
    assert_eq!(counts[1], 0, "limb shifts must replace w_ins: {counts:?}");
}

/// v8-xs: a shift by an amount wider than 128 bits (`{248'h0, idx}`) is emitted with `w_shamt`
/// (the amount's low 128 bits, all ones when a higher bit is set); with `CARC_NO_WSHAMT=1` the
/// generator refuses the unit (it stayed on the event kernel: XiangShan chisel6 had 2 such units).
/// Native equals the interpreter whenever the generator accepts the design.
#[test]
fn shift_by_a_wider_than_128_bit_amount_runs_static() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/wshamt.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.lines().count() > 5, "{}", want.1);
    let got = run_generated(&d, "wshamt");
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(last_forced_dynamic(), 0);
    let src = last_source();
    assert!(
        src.contains("w_shamt(&"),
        "the wide amount must use w_shamt"
    );
}

/// v8-compat: the event terms of an event-driven thread on a native field are `u128` terms (no `BitVec` per
/// re-arm); a thread whose body changes what it waits on still takes the start-of-run snapshot and fires again
/// (`selfwake.sv`, t_scheduling_5). Native == interpreter, and the count is 3.
#[test]
fn self_changing_wait_still_refires() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/selfwake.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    assert!(want.1.contains("Final count=3"), "{}", want.1);
    let got = run_generated(&d, "selfwake");
    assert_eq!(want, got, "native differs from the interpreter");
    let src = last_source();
    assert!(
        src.contains("term_nu("),
        "the wait on a native field is not a u128 term"
    );
    assert!(
        src.contains("let snap = t"),
        "the self-changing wait took no snapshot"
    );
}

/// v8-xs2: a chisel6-shaped register file (one clocked block, `if (wen & widx == k) r_k <= d` for
/// k = 0..63) is one test of `wen` and one `match` on the index in the generated source, not 64
/// compare-and-branch groups. Native equals the interpreter in every combination of the switches
/// (`CARC_NO_DECSW=1` keeps the chain of diamonds in the CIR, `CARC_NO_SWMATCH=1` emits the
/// resulting switch as an if-chain, `CARC_NO_INPLACE_NBA=1` keeps the `nbs_` copy-in/copy-out local of each
/// register that the unit writes but never reads). Red first: with `CARC_NO_DECSW` the source has no
/// `match`, with `CARC_NO_INPLACE_NBA` it has 64 locals.
#[test]
fn decoded_register_writes_are_one_indexed_store() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/rfdecode.sv");
    let mut arms = Vec::new();
    let mut shadows = Vec::new();
    let mut want = None;
    // (CARC_NO_DECSW, CARC_NO_SWMATCH, CARC_NO_INPLACE_NBA)
    for (nodecsw, noswmatch, noinplace) in [
        (true, false, true),
        (false, true, true),
        (false, false, true),
        (false, false, false),
    ] {
        unsafe {
            if nodecsw {
                std::env::set_var("CARC_NO_DECSW", "1");
            }
            if noswmatch {
                std::env::set_var("CARC_NO_SWMATCH", "1");
            }
            if noinplace {
                std::env::set_var("CARC_NO_INPLACE_NBA", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("rfdecode_{nodecsw}_{noswmatch}_{noinplace}"));
        unsafe {
            std::env::remove_var("CARC_NO_DECSW");
            std::env::remove_var("CARC_NO_SWMATCH");
            std::env::remove_var("CARC_NO_INPLACE_NBA");
        }
        assert_eq!(
            w, got,
            "native (no_decsw {nodecsw}, no_swmatch {noswmatch}, no_inplace {noinplace}) differs"
        );
        arms.push(last_source().matches("0x3fu16 => break").count());
        shadows.push(last_source().matches("let mut nbs_").count());
    }
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    // the read mux of the design is a `case` in every mode: one match without the pass
    assert_eq!(arms[0], 1, "no write switch without the pass: {arms:?}");
    assert_eq!(arms[1], 0, "no match with CARC_NO_SWMATCH: {arms:?}");
    assert_eq!(
        arms[2], 2,
        "the write index must be one more match: {arms:?}"
    );
    assert_eq!(arms[3], 2, "{arms:?}");
    // the registers are never read by the writing unit: stored in place, no copy-in/copy-out local
    assert!(shadows[2] >= 64, "the locals are the baseline: {shadows:?}");
    assert!(
        shadows[3] + 64 <= shadows[2],
        "no shadow local per register of the file (the testbench registers it reads keep theirs): {shadows:?}"
    );
}

/// v8-xs2: shapes around the decoded write (no enable, two enable conjuncts, `else if` with a
/// repeated constant, independent ifs with a repeated constant, a store that writes the compared
/// variable, a 40-bit index and an array store): native equals the interpreter with the pass on
/// and off.
#[test]
fn decoded_write_shapes_equal_the_interpreter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/rfdecode_shapes.sv");
    let mut matches = Vec::new();
    let mut want = None;
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_DECSW", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("rfshapes_{off}"));
        unsafe {
            std::env::remove_var("CARC_NO_DECSW");
        }
        assert_eq!(w, got, "native (no_decsw {off}) differs");
        matches.push(last_source().matches("match v").count());
    }
    let want = want.unwrap();
    assert!(want.1.contains("farr:"), "{}", want.1);
    assert!(
        matches[1] >= matches[0] + 5,
        "five of the six chains are switches: {matches:?}"
    );
}

/// v8-xs2: an X or Z enable or index makes `wen & widx == k` X; a switch on the index would take
/// a different arm, so the pass refuses four-state conditions: native equals the interpreter and
/// the source has no `match`.
#[test]
fn decoded_writes_over_unknown_index_equal_the_interpreter() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/rfdecode_x.sv");
    let mut matches = Vec::new();
    let mut want = None;
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_DECSW", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("rfdecode_x_{off}"));
        unsafe {
            std::env::remove_var("CARC_NO_DECSW");
        }
        assert_eq!(w, got, "native (no_decsw {off}) differs");
        matches.push(last_source().matches("match v").count());
    }
    let want = want.unwrap();
    assert!(want.1.contains("q="), "{}", want.1);
    assert!(
        want.1.contains('x'),
        "the register file must see X: {}",
        want.1
    );
    assert_eq!(
        matches[0], matches[1],
        "a four-state condition must stay a branch: {matches:?}"
    );
}

/// v8-xs2: the profile builds (`CARC_PROF_CL`, `CARC_PROF_WAKE`) keep the crate split. Their exit
/// hooks used to be top-level `extern "C" fn`s, which are pinned to the binary crate, so every
/// library function that registered the hook made the split refuse and the whole design became one
/// 212 MB crate (XiangShan mini-chisel6 was OOM-killed at 16 GB). With the hooks inside the
/// registering function the design splits into several crates, native equals the interpreter and
/// both profile files are written.
#[test]
fn profile_builds_keep_the_crate_split() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clksep.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("profsplit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    for (var, ext) in [("CARC_PROF_CL", "counts"), ("CARC_PROF_WAKE", "wake")] {
        let prof = dir.join(format!("prof_{ext}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var(var, &prof);
            std::env::set_var("CARCILATOR_SPLIT_MIN", "1");
            std::env::set_var("CARCILATOR_CRATE_BYTES", "4000");
        }
        let got = run_generated(&d, &format!("profsplit_{ext}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var(var);
            std::env::remove_var("CARCILATOR_SPLIT_MIN");
            std::env::remove_var("CARCILATOR_CRATE_BYTES");
        }
        assert_eq!(want, got, "native ({var}) differs");
        assert!(
            last_crates() >= 3,
            "{var} build must stay split: {} crate(s)",
            last_crates()
        );
        let out =
            std::fs::read_to_string(dir.join(format!("prof_{ext}.{ext}"))).unwrap_or_default();
        assert!(!out.is_empty(), "{var} wrote no .{ext} file");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// v8-op: a variable narrower than 128 bit that many clusters read by constant selects wakes only the
/// readers of the bytes that changed (`CARC_NO_SLICE_NARROW`). Native equals the interpreter in both modes
/// and the narrow-sliced build runs fewer clusters.
#[test]
fn narrow_variable_wakes_readers_by_byte() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/narrowslice.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let dir = std::env::temp_dir().join(format!("narrowslice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for off in [true, false] {
        let prof = dir.join(format!("prof_{off}"));
        unsafe {
            std::env::set_var("CARC_CLUSTER", "4");
            std::env::set_var("CARC_PROF_CL", &prof);
            if off {
                std::env::set_var("CARC_NO_SLICE_NARROW", "1");
            }
        }
        let got = run_generated(&d, &format!("narrowslice_{off}"));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_SLICE_NARROW");
        }
        assert_eq!(want, got, "native (narrow slicing off {off}) differs");
        runs.push(cluster_runs(&dir.join(format!("prof_{off}.counts"))));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[0] > 0, "the profile build counted nothing: {runs:?}");
    assert!(
        runs[1] < runs[0],
        "readers of an unchanged byte must not run: cluster runs off {} on {}",
        runs[0],
        runs[1]
    );
}

/// v8-xs3: the wrapper of a unit with several blocking-store outputs keeps one flag per set of equal
/// marks and one "anything changed" test (`CARC_NO_UNIT_ANY=1` keeps one compare and mark per output):
/// native equals the interpreter both ways, and the source has the grouped flags only with the pass.
#[test]
fn unit_wrapper_tests_all_outputs_at_once() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unitany.sv");
    let mut flags = Vec::new();
    let mut blocks = Vec::new();
    let mut want = None;
    // the hierarchy is flattened (the dispatch of clocked units is for flat designs)
    unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
    // (CARC_NO_UNIT_ANY, CARC_NO_UNIT_BLOCKS)
    for (noany, noblocks) in [(true, false), (false, true), (false, false)] {
        unsafe {
            if noany {
                std::env::set_var("CARC_NO_UNIT_ANY", "1");
            }
            if noblocks {
                std::env::set_var("CARC_NO_UNIT_BLOCKS", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("unitany_{noany}_{noblocks}"));
        unsafe {
            std::env::remove_var("CARC_NO_UNIT_ANY");
            std::env::remove_var("CARC_NO_UNIT_BLOCKS");
        }
        assert_eq!(
            w, got,
            "native (no_unit_any {noany}, no_unit_blocks {noblocks}) differs"
        );
        flags.push(last_source().matches("let uf0 = ").count());
        blocks.push(last_source().matches("let ub").count());
    }
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    assert_eq!(flags[0], 0, "no grouped flags with the switch: {flags:?}");
    assert!(
        flags[1] >= 1,
        "the unit wrapper must group its outputs: {flags:?}"
    );
    assert_eq!(blocks[0], 0, "{blocks:?}");
    assert_eq!(
        blocks[1], 0,
        "no block snapshot with CARC_NO_UNIT_BLOCKS: {blocks:?}"
    );
    assert!(
        blocks[2] >= 1,
        "the outputs must be compared as a block: {blocks:?}"
    );
}

/// v8-xs3: an arm of the clocked-unit dispatch (`crun`) with a long body is a function of its own, so
/// the dispatch stays below the size at which its crate is built at opt-level 0
/// (`CARC_NO_CRUN_OUTLINE=1` keeps the arms inline; `CARC_CRUN_OUTLINE_BYTES` sets the length from
/// which an arm is outlined, here 1 so that the small design has one): native equals the interpreter
/// both ways.
#[test]
fn long_dispatch_arms_are_functions() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/unitany.sv");
    let mut arms = Vec::new();
    let mut want = None;
    unsafe {
        std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1");
        std::env::set_var("CARC_CRUN_OUTLINE_BYTES", "1");
    }
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_CRUN_OUTLINE", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("crunarm_{off}"));
        unsafe { std::env::remove_var("CARC_NO_CRUN_OUTLINE") };
        assert_eq!(w, got, "native (no_outline {off}) differs");
        arms.push(last_source().matches("fn cra").count());
    }
    unsafe {
        std::env::remove_var("CARCILATOR_FORCE_FLATTEN");
        std::env::remove_var("CARC_CRUN_OUTLINE_BYTES");
    }
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    assert_eq!(arms[0], 0, "no outlined arm with the switch: {arms:?}");
    assert!(arms[1] >= 1, "the arms must be outlined: {arms:?}");
}

/// v8-xs4: a clocked unit whose outputs a zero-time `initial` block also writes (Chisel's randomised
/// register initialisation) is still a unit that runs only when something it reads changed
/// (`CARC_NO_INIT_SKIP=1` keeps it running at every edge of its clock): native equals the interpreter
/// both ways, and the first group dispatches its unit through `cm` (`fw[0] |= (g0 as u64)..`) only with
/// the pass (otherwise it is a straight-line call).
#[test]
fn initial_written_registers_are_skippable_units() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/initskip.sv");
    let mut forced = Vec::new();
    let mut want = None;
    unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_INIT_SKIP", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("initskip_{off}"));
        unsafe { std::env::remove_var("CARC_NO_INIT_SKIP") };
        assert_eq!(w, got, "native (no_init_skip {off}) differs");
        forced.push(last_source().matches("fw[0] |= (").count());
    }
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    // (the dispatch words are raised by the trigger flags: the other dispatched units of the design
    // keep one `fw[0] |= (tN as u64)..` statement in both builds, the skippable one adds a second)
    assert!(
        forced[1] > forced[0],
        "the unit must be dispatched through cm with the pass only: {forced:?}"
    );
}

/// v8-guard: a register that reads a free-running counter only under an enable is woken by the
/// counter only while the enable holds (`guard.rs`). Native equals the interpreter with and without
/// the pass (`CARC_GUARD_WAKE=1`, and `CARC_NO_GUARD_WAKE=1` wins), and only with the pass does the commit of the counter test
/// the guards (`)) as u64).wrapping_neg() & 0x` in the mark of `cm`).
#[test]
fn guarded_data_reads_wake_only_while_the_guard_holds() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/guardwake.sv");
    let mut tests = Vec::new();
    let mut want = None;
    unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
    // (the reducer has few readers per variable: test them all)
    unsafe { std::env::set_var("CARC_GD_MIN", "1") };
    unsafe { std::env::set_var("CARC_GUARD_WAKE", "1") };
    for off in [true, false] {
        unsafe {
            if off {
                std::env::set_var("CARC_NO_GUARD_WAKE", "1");
            }
        }
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("guardwake_{off}"));
        unsafe { std::env::remove_var("CARC_NO_GUARD_WAKE") };
        assert_eq!(w, got, "native (no_guard_wake {off}) differs");
        tests.push(
            last_source()
                .matches(")) as u64).wrapping_neg() & 0x")
                .count(),
        );
    }
    // off by default: without `CARC_GUARD_WAKE` no guard is tested either
    unsafe { std::env::remove_var("CARC_GUARD_WAKE") };
    {
        let d = elaborate_file(&path);
        let got = run_generated(&d, "guardwake_default");
        assert_eq!(want.as_ref().unwrap(), &got, "native (default) differs");
        let n = last_source()
            .matches(")) as u64).wrapping_neg() & 0x")
            .count();
        assert_eq!(n, 0, "the guard wake must be off by default");
    }
    unsafe { std::env::set_var("CARC_GUARD_WAKE", "1") };
    // the wake-correlated clustering (`CARC_CLJ`) and the units without the test of the comb clusters
    for (k, v) in [
        ("CARC_CLJ", "50"),
        ("CARC_GD_NO_COMB", "1"),
        ("CARC_GDCL", "4"),
    ] {
        unsafe { std::env::set_var(k, v) };
        let d = elaborate_file(&path);
        let got = run_generated(&d, &format!("guardwake_{k}"));
        unsafe { std::env::remove_var(k) };
        assert_eq!(want.as_ref().unwrap(), &got, "native with {k}={v} differs");
    }
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    unsafe { std::env::remove_var("CARC_GD_MIN") };
    unsafe { std::env::remove_var("CARC_GUARD_WAKE") };
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    assert_eq!(tests[0], 0, "with the switch no guard is tested: {tests:?}");
    assert!(
        tests[1] >= 4,
        "the counter's commit must test the guards of its readers: {tests:?}"
    );
}

/// v8-clj: the cluster rule (`CARC_CLJ`, `CARC_CLS`) changes the dispatch bits, never the result.
/// Big units with disjoint reads get a bit each by default; `CARC_CLJ=0` (any unit joins) and
/// `CARC_CLS=1000` (every unit counts as tiny) give the old clusters. Native equals the interpreter
/// in all three and the generated code differs between the default and the old rule.
#[test]
fn cluster_rule_changes_bits_not_results() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/clusterjoin.sv");
    unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
    let mut want = None;
    let mut srcs = Vec::new();
    for (k, v) in [("X", "1"), ("CARC_CLJ", "0"), ("CARC_CLS", "1000")] {
        unsafe { std::env::set_var(k, v) };
        let d = elaborate_file(&path);
        let w = want.get_or_insert_with(|| interp(&d)).clone();
        let got = run_generated(&d, &format!("clusterjoin_{k}"));
        unsafe { std::env::remove_var(k) };
        assert_eq!(w, got, "native with {k}={v} differs");
        srcs.push(last_source());
    }
    unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
    assert!(want.unwrap().1.contains("acc="), "the design must print");
    assert_ne!(
        srcs[0], srcs[1],
        "the default must not cluster unrelated big units"
    );
    assert_eq!(
        srcs[1], srcs[2],
        "CARC_CLJ=0 and CARC_CLS=1000 are the old rule"
    );
}

/// v8-widechg: a wide output written by fused unit bodies sets its flags where it stores (`w_put_c`,
/// `w_ins_c`, a compare before a whole assignment) instead of copying the value at entry and comparing it after
/// the last writer. Native equals the interpreter with the write-time detection on and off, the
/// generated source has the write-time form only when it is on, and a combinational loop through a
/// wide variable (a self-remark output keeps the snapshot compare) settles the same way.
#[test]
fn wide_outputs_detect_changes_where_they_are_written() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/widechg.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let mut tracked = Vec::new();
    for off in [false, true] {
        unsafe {
            std::env::set_var("CARC_CLUSTER", "8");
            std::env::set_var("CARC_WCHG_MAX", "16");
            if !off {
                std::env::set_var("CARC_WRITE_CHG", "1");
            }
        }
        let got = run_generated(&d, &format!("widechg_{off}"));
        let src = last_source();
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_WCHG_MAX");
            std::env::remove_var("CARC_WRITE_CHG");
        }
        assert_eq!(
            want, got,
            "native (write-time detection off: {off}) differs"
        );
        tracked
            .push(src.matches("w_put_c(&mut s.").count() + src.matches("w_ins_c(&mut s.").count());
    }
    assert!(
        tracked[0] > 0,
        "the opt-in build has no write-time change detection: {tracked:?}"
    );
    assert_eq!(
        tracked[1], 0,
        "the default build must keep the snapshot compare"
    );
}

/// v8-widechg: a wide output with several reader sets (the pieces of a sliced variable) is compared by
/// one vector compare that gives a byte mask (`track::diff_t`), a whole wide output by an inline vector
/// compare (`track::ne_all`) instead of libc `bcmp`, and the bytes a cluster cannot write are not compared
/// (`CARC_NO_NARROW_CMP=1` is the old form). Native equals the interpreter in both, the self-remark loop
/// of `widechg.sv` included.
#[test]
fn wide_outputs_are_compared_by_byte_mask() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/widechg.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let mut forms = Vec::new();
    for old in [false, true] {
        unsafe {
            std::env::set_var("CARC_CLUSTER", "1");
            if old {
                std::env::set_var("CARC_NO_NARROW_CMP", "1");
            }
        }
        let got = run_generated(&d, &format!("widemask_{old}"));
        let src = last_source();
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_NO_NARROW_CMP");
        }
        assert_eq!(want, got, "native (old compare {old}) differs");
        forms.push(src.matches("track::diff_t(&s.").count());
    }
    assert!(
        forms[0] > 0,
        "the default build compares without diff_t: {forms:?}"
    );
    assert_eq!(
        forms[1], 0,
        "CARC_NO_NARROW_CMP=1 must keep the old compare"
    );
}

/// Lane v8-bpperf4: comb clusters that run without the test of their dirty bit (`hot.rs`). With the
/// cost model forced to say yes for every cluster (`CARC_HOT_K` and `CARC_HOT_T` huge) the clusters
/// that are pure functions of what they read lose the test (`s.dm[0] &= !bit; dcN(s, k);`), and
/// the ones that are not (`always_comb` that prints, a latch, an array output) keep it. Native
/// equals the interpreter in both forms, so a cluster that runs with no input changed neither
/// changes an output nor repeats a print. Red first: with the pass off (`CARC_UNCOND=off`) no
/// cluster is unconditional.
#[test]
fn clusters_without_a_test_keep_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/hot_clusters.sv");
    let count = |src: &str| -> (usize, usize) {
        let uncond = src
            .lines()
            .filter(|l| l.trim_start().starts_with("s.dm[0] &= !0x") && l.contains("dc"))
            .count();
        let tested = src
            .lines()
            .filter(|l| l.trim_start().starts_with("if s.dm[0] & 0x") && l.contains("dc"))
            .count();
        (uncond, tested)
    };
    let mut seen: Vec<(usize, usize)> = Vec::new();
    for (i, on) in [false, true].into_iter().enumerate() {
        unsafe {
            std::env::set_var("CARC_CLUSTER", "1");
            std::env::set_var("CARC_UNCOND", if on { "static" } else { "off" });
            std::env::set_var("CARC_HOT_K", "1e9");
            std::env::set_var("CARC_HOT_T", "1e9");
        }
        let d = elaborate_file(&path);
        let want = interp(&d);
        let got = run_generated(&d, &format!("hot_form{i}"));
        unsafe {
            for k in ["CARC_CLUSTER", "CARC_UNCOND", "CARC_HOT_K", "CARC_HOT_T"] {
                std::env::remove_var(k);
            }
        }
        assert_eq!(want, got, "native differs from the interpreter (form {i})");
        assert!(
            got.1.contains("cyc=0 "),
            "the design did not run: {}",
            got.1
        );
        seen.push(count(&last_source()));
    }
    assert_eq!(seen[0].0, 0, "pass off: no unconditional cluster");
    assert!(seen[0].1 >= 4, "pass off: clusters are tested: {seen:?}");
    assert!(
        seen[1].0 >= 2,
        "pass on: pure clusters run unconditionally: {seen:?}"
    );
    assert!(
        seen[1].1 >= 1,
        "pass on: the print, latch and array clusters keep their test: {seen:?}"
    );
    assert_eq!(seen[0].0 + seen[0].1, seen[1].0 + seen[1].1);
}
