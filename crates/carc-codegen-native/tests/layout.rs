// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code quality of static units (lane v8-layout): the emitted code must keep the interpreter's
//! output (`docs/spikes/v8-layout.md`).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-layout");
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

/// Native equals the interpreter, on the static path with nothing forced dynamic.
fn check(name: &str, src: &str, expect: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains(expect),
        "{name}: interpreter output: {}",
        want.1
    );
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
}

/// Wide shifts by a run-time amount (the `w_shl`/`w_shr` helpers): amounts below, at and above the
/// width, on and off a limb boundary, for widths that fill their limbs and widths that do not.
#[test]
fn wide_shifts_by_a_run_time_amount() {
    check(
        "ly_wshift",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [255:0] a, l1, r1, l3;
  logic [149:0] b, l2, r2;
  logic [191:0] c, l4, r4;
  logic [8:0] sh;
  int n = 0;
  initial #835 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    sh <= 9'(n * 7);
    a <= {8{32'(n * 32'h9e3779b1 + 32'd12345)}} ^ {32'(n), 224'(n)};
    b <= {5{30'(n * 30'h2545f491 + 30'd7)}};
    c <= {6{32'(n * 32'h85ebca6b)}} | 192'(n);
  end
  assign l1 = a << sh;  assign r1 = a >> sh;
  assign l2 = b << sh;  assign r2 = b >> sh;
  assign l3 = 256'd1 << sh;
  assign l4 = c << sh;  assign r4 = c >> sh;
  always @(posedge clk) if (n > 0) $display("%0d %h %h %h %h %h %h %h", sh, l1, r1, l2, r2, l3, l4, r4);
endmodule
"#,
        "1",
    );
}

/// Keccak-style rows: a whole wide element of an unpacked array at a constant position, cut into
/// lanes by a unit that never writes the array, is read in place (no `[u64; K]` copy, which
/// became a `memcpy` call per row), and the lanes still equal the interpreter's.
#[test]
fn constant_rows_of_a_wide_array_are_read_in_place() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [319:0] st [3];
  logic [319:0] th [3];
  logic [63:0] lane [3];
  int n = 0;
  initial #315 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    for (int r = 0; r < 3; r++) st[r] <= {5{64'(n * 64'h9e3779b97f4a7c15 + r)}} ^ {r[7:0], 312'(n)};
  end
  always_comb begin
    for (int r = 0; r < 3; r++) th[r] = {st[r][63:0] ^ st[r][255:192], st[r][319:64]};
  end
  assign lane[0] = th[0][127:64] ^ th[1][63:0];
  assign lane[1] = th[1][319:256] ^ th[2][191:128];
  assign lane[2] = th[2][63:0] + th[0][255:192];
  always @(posedge clk) if (n > 0) $display("%h %h %h", lane[0], lane[1], lane[2]);
endmodule
"#;
    check("ly_rows", src, "");
    // the copy of a 320-bit row to a local (`let vN: [u64; 5] = s.<field>.v<array>[<i>];`)
    let text = last_source();
    let copies = text
        .lines()
        .filter(|l| l.starts_with("let v") && l.contains(": [u64; "))
        .filter_map(|l| l.split_once(" = s."))
        .filter(|(_, rhs)| rhs.ends_with("];") && rhs.matches('[').count() == 1)
        .count();
    assert_eq!(copies, 0, "wide array rows are still copied to locals");
}

/// `in[x][y][z]` of a 1 600-bit packed `[4:0][4:0][63:0]` value, bit by bit in loops (the Keccak
/// state transposition of OpenTitan's `keccak_round`): the chain of selects is one select of the
/// base, and the bits still equal the interpreter's (the loop also reads positions outside).
#[test]
fn a_chain_of_selects_of_a_wide_value_is_one_select() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  typedef logic [4:0][4:0][63:0] st_t;
  function automatic st_t xpose(st_t a);
    st_t r;
    for (int x = 0; x < 5; x++)
      for (int y = 0; y < 5; y++)
        for (int z = 0; z < 64; z++)
          r[y][x][(z + 3 * x + y) % 64] = a[x][y][z];
    return r;
  endfunction
  st_t a, b;
  int n = 0;
  initial #205 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    for (int i = 0; i < 25; i++) a[i / 5][i % 5] <= {64{1'b0}} | (64'(n) * 64'h9e3779b97f4a7c15 + 64'(i));
  end
  assign b = xpose(a);
  always @(posedge clk) if (n > 0) $display("%h", b[3][2] ^ b[0][4] ^ b[4][4]);
endmodule
"#;
    check("ly_chain", src, "");
    let text = last_source();
    if std::env::var_os("CARC_NO_SEL_FUSE").is_none() {
        assert!(
            text.contains("&& matches!("),
            "the chain of selects was not fused"
        );
    }
}

/// A wide function argument that the body only reads is read in place: the loop over its bits
/// does not copy it (`vN = l0;`) on every iteration, and the result is the interpreter's.
#[test]
fn a_wide_argument_that_is_only_read_is_not_copied_per_use() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  function automatic logic [299:0] rev(logic [299:0] a);
    logic [299:0] r;
    for (int i = 0; i < 300; i++) r[i] = a[299 - i];
    return r;
  endfunction
  logic [299:0] a, b;
  int n = 0;
  initial #125 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    a <= {5{60'(n) * 60'h123456789abcdef}} ^ 300'(n);
  end
  assign b = rev(a);
  always @(posedge clk) if (n > 0) $display("%h", b);
endmodule
"#;
    check("ly_arg", src, "");
    let text = last_source();
    let copies = text
        .lines()
        .filter(|l| l.starts_with('v') && l.trim_end().ends_with("= l0;"))
        .count();
    assert_eq!(copies, 0, "the argument is copied to a value");
}

/// Whole-limb inserts into a wide vector (struct fields of a wide bundle, constant tie-offs): the
/// aligned fast path of `w_ins` / `w_ins_c` must store exactly the bits of the general loop, the
/// limbs around the field stay untouched, a field that ends inside a limb keeps the limb's upper
/// bits, and an insert that reaches past the vector is still clipped (lane v8-bpperf).
#[test]
fn aligned_wide_inserts_equal_the_interpreter() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int n = 0;
  logic [4095:0] z;            // 64 whole limbs of a constant
  logic [512:0]  t;            // 512 constant zero bits, then a constant one bit
  logic [519:0]  a;            // 256-bit and 264-bit fields on limb boundaries (the second ends in a limb)
  logic [300:0]  b;            // a field that starts on a limb boundary and ends mid-limb
  logic [255:0] x;
  logic [263:0] y;
  logic [100:0] u;
  logic [63:0] m1, m2;
  logic [41:0] m3;
  always @(posedge clk) begin
    n <= n + 1;
    m1 <= 64'(n) * 64'h9e3779b97f4a7c15;
    m2 <= 64'(n) * 64'h2545f4914f6cdd1d;
    m3 <= 42'(n) * 42'h3a5b7c9d1;
  end
  always @(posedge clk) begin
    x <= {m1, ~m1, m2, m1 ^ m2} ^ 256'(n);
    y <= {n[1:0], m2, m1, ~m2, m2 ^ m1} ^ 264'({n, n[3:0]});
    u <= {n[7:0], m3, n[16:0], m3[16:0]} ^ 101'(n);
  end
  assign z[4095:64] = '0;
  assign z[63:0] = 64'd0;
  assign t[511:0] = '0;
  assign t[512] = 1'b1;
  assign a[255:0] = x;
  assign a[519:256] = y;
  assign b[100:0] = u;
  assign b[300:101] = {200{n[0]}};
  initial #285 $finish;
  always @(posedge clk) if (n > 0) $display("%0d %h %h %h %h %h", n, |z, t, a, b, a[519:256] ^ b[300:37]);
endmodule
"#;
    check("ly_alins", src, "");
    let text = last_source();
    assert!(
        text.contains("w_ins(&mut s.") || text.contains("w_ins_c(&mut s."),
        "the design no longer reaches the wide insert helper"
    );
}

/// The name of the generated function that contains line `i` of `text`.
fn enclosing_fn(text: &str, i: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    for l in lines[..=i].iter().rev() {
        let t = l.trim_start();
        let t = t.strip_prefix("pub(crate) ").unwrap_or(t);
        let t = t.strip_prefix("pub ").unwrap_or(t);
        if let Some(r) = t.strip_prefix("fn ") {
            return r.split(['(', '<']).next().unwrap_or("").to_string();
        }
    }
    String::new()
}

/// Constant steps (continuous assignments that read nothing) leave the steady-state clusters when
/// every writer of their variable is such a step; a variable another process also writes keeps its
/// step. Native equals the interpreter either way (lane v8-bpperf2).
#[test]
fn constant_steps_leave_the_clusters() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int n = 0;
  logic [4096:0] k;            // two constant partial assigns and nothing else
  logic [7:0] sh;
  logic [4096:0] r;
  logic [15:0] q;              // a constant low byte and a clocked high byte
  logic [511:0] c512;          // a whole constant read by the clocked logic
  logic [7:0] c8;              // a scalar constant stays in its readers' cluster
  logic [7:0] sh2;
  always @(posedge clk) n <= n + 1;
  always @(posedge clk) q[15:8] <= n[7:0];
  assign k[4095:0] = '0;
  assign k[4096] = 1'b1;
  assign q[7:0] = 8'h5a;
  assign c512 = {8{64'hdeadbeef_01234567}};
  assign sh = 8'(n) ^ k[4096:4089];
  assign c8 = 8'h3c;
  assign sh2 = c8 ^ n[7:0];
  assign r = k >> n[3:0];
  initial #165 $finish;
  always @(posedge clk) if (n > 0) $display("%0d %h %h %h %h %h", n, sh, r[4096:4090], q, c512[255:192] ^ 64'(n), sh2);
endmodule
"#;
    check("ly_hoistc", src, "");
    let text = last_source();
    let lines: Vec<&str> = text.lines().collect();
    // the 4097-bit constant is written only by the settle and the first evaluation
    let mut sites = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.contains("4097, 4096, 1,") && l.contains("w_put(") {
            sites += 1;
            let f = enclosing_fn(&text, i);
            assert!(
                !f.starts_with("dc"),
                "the constant bit of `k` is still written by cluster {f}"
            );
        }
    }
    assert!(sites > 0, "no write of the constant bit of `k` at all");
    // `q` has a clocked writer: its constant byte keeps its step in a cluster
    let q_const = lines.iter().enumerate().any(|(i, l)| {
        l.contains("0x5a") && l.contains("= ") && enclosing_fn(&text, i).starts_with("dc")
    });
    assert!(q_const, "the constant byte of `q` left its cluster");
    // a scalar constant keeps its step (LLVM folds it into the readers of the cluster)
    let c8_const = lines
        .iter()
        .enumerate()
        .any(|(i, l)| l.contains("0x3cu8") && enclosing_fn(&text, i).starts_with("dc"));
    assert!(c8_const, "the scalar constant `c8` left its cluster");
}
