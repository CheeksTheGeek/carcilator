// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Index-select loops (`idxsel.rs`, lane v8-snap): a loop whose effects all sit behind
//! `inv == f(iv)` runs only the iterations that can match.
mod common;
use common::*;
use std::path::PathBuf;

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-idxsel");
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

/// The design of `src` equals the interpreter before and after the rewrite; returns the number of
/// loops rewritten.
fn check(name: &str, src: &str) -> usize {
    let mut d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains("sum="),
        "{name}: interpreter output: {}",
        want.1
    );
    let n =
        carc_codegen_native::fold_bit_loops(&mut d, &carc_codegen_native::BitFoldConfig::default());
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
    n
}

/// A testbench around `body`, an `always_comb` that reads `a0`, `a1`, `mem` and writes `r0 r1 r2`.
fn design(extra_decl: &str, body: &str) -> String {
    format!(
        r#"
module top;
  reg clk = 0;
  reg [7:0] a0 = 8'd3;
  reg [7:0] a1 = 8'd250;
  reg [7:0] a2 = 8'd17;
  reg [255:0][1:0] mem;
  reg [1:0] r0, r1, r2;
  reg [31:0] cnt;
  {extra_decl}
  reg [63:0] sum = 0;
  integer cyc = 0;
  always_comb begin
{body}
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a0 <= a0 + 8'd37;
    a1 <= a1 + 8'd11;
    a2 <= a0 ^ a1;
    cyc <= cyc + 1;
    mem[cyc[7:0]] <= cyc[1:0] ^ cyc[3:2];
    mem[cyc[7:0] + 8'd5] <= cyc[2:1] + 2'd1;
    sum <= sum * 31 + {{26'b0, cnt}} + {{58'b0, r0, r1, r2}};
    if (cyc == 700) begin
      $display("sum=%h r=%h%h%h", sum, r0, r1, r2);
      $finish;
    end
  end
endmodule
"#
    )
}

#[test]
fn register_file_read_loop_runs_only_the_matching_iteration() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/idx_select_loop.sv");
    let mut d = elaborate_src("idxsel_file", &std::fs::read_to_string(&path).unwrap());
    let want = interp(&d);
    let n =
        carc_codegen_native::fold_bit_loops(&mut d, &carc_codegen_native::BitFoldConfig::default());
    assert_eq!(n, 1, "the loop is rewritten");
    carc_ir::verify(&d).expect("verifies");
    let got = run_generated(&d, "idxsel_file");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    // the switch keeps the loops as written
    unsafe { std::env::set_var("CARC_NO_IDXSEL", "1") };
    let mut d2 = elaborate_src("idxsel_file", &std::fs::read_to_string(&path).unwrap());
    let n2 = carc_codegen_native::fold_bit_loops(
        &mut d2,
        &carc_codegen_native::BitFoldConfig::default(),
    );
    unsafe { std::env::remove_var("CARC_NO_IDXSEL") };
    assert_eq!(n2, 0);
    assert_eq!(want, run_generated(&d2, "idxsel_file_off"));
}

#[test]
fn guard_shapes_that_qualify() {
    let _env = env_lock();
    // operands swapped, a start above zero, `<=`, three guards, a nested if in a region, two guards
    // writing one variable (the iteration order decides which write is last)
    let body = r#"
    r0 = '0; r1 = '0; r2 = '0; cnt = 0;
    for (int j = 1; j <= 255; j++) begin
      if (8'(j) == a0) begin
        r0 = mem[j];
        if (a1[0]) r1 = mem[j] + 2'd1;
      end
      if (a1 == 8'(j)) r2 = mem[j];
      if (a2 == 8'(j)) begin
        r0 = mem[j] ^ 2'd3;
        cnt = j;
      end
    end"#;
    let n = check("idxsel_shapes", &design("", body));
    assert_eq!(n, 1, "the loop is rewritten");
}

#[test]
fn unsigned_bound_compare_qualifies() {
    let _env = env_lock();
    // `j < D` with an unsigned parameter compares a cast of the induction variable (EL2)
    let body = r#"
    r0 = '0; r1 = '0; r2 = '0; cnt = 0;
    for (int j = 0; j < D; j++) begin
      if (a0 == 8'(j)) begin r0 = mem[j]; r1 = mem[j] ^ 2'd1; end
      if (a1 == 8'(j)) r2 = mem[j];
    end"#;
    let n = check(
        "idxsel_unsigned",
        &design("localparam int unsigned D = 256;", body),
    );
    assert_eq!(n, 1, "the loop is rewritten");
}

#[test]
fn loops_that_must_stay_loops() {
    let _env = env_lock();
    // (name, body): the loop is not an index select, so nothing is rewritten and the result is
    // still the interpreter's
    let cases = [
        // the guard operand is written inside the region
        (
            "idxsel_inv_written",
            "r0='0;r1='0;r2='0;cnt=0; for (int j=0;j<256;j++) begin if (r1 == 2'(j)) begin r1 = r1 + 2'd1; cnt = cnt + 1; end end",
        ),
        // an effect outside every guard
        (
            "idxsel_effect_outside",
            "r0='0;r1='0;r2='0;cnt=0; for (int j=0;j<256;j++) begin cnt = cnt + 1; if (a0 == 8'(j)) r0 = mem[j]; end",
        ),
        // more iterations than the compare has values: j and j + 256 both match
        (
            "idxsel_wraps",
            "r0='0;r1='0;r2='0;cnt=0; for (int j=0;j<300;j++) if (a0 == 8'(j)) begin r0 = mem[j % 256]; cnt = cnt + 1; end",
        ),
        // a non-equality guard
        (
            "idxsel_not_eq",
            "r0='0;r1='0;r2='0;cnt=0; for (int j=0;j<256;j++) if (a0 > 8'(j)) begin cnt = cnt + 1; end",
        ),
        // a break leaves the loop
        (
            "idxsel_break",
            "r0='0;r1='0;r2='0;cnt=0; for (int j=0;j<256;j++) begin if (a0 == 8'(j)) begin r0 = mem[j]; break; end if (a1 == 8'(j)) r2 = mem[j]; end",
        ),
    ];
    for (name, body) in cases {
        let n = check(name, &design("", body));
        assert_eq!(n, 0, "{name}: rewritten");
    }
}
