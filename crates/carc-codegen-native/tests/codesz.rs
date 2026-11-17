// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code size of the bit-select helpers (lane v8-codesz): `setb` of a vector of 65..128 bits with a
//! variable offset was a loop of `w` single-bit steps that LLVM unrolled (a 31-bit window: about 460
//! instructions at every site, in the hot path). A window inside the vector is now one masked insert,
//! the bit-by-bit loops of `selb`/`setb`/`selb64`/`setb64` are out-of-line `#[cold]` functions.
//! The result equals the interpreter's for windows inside, across either end and entirely outside.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-codesz");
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

const SRC: &str = r#"
module top;
  reg clk = 0;
  reg [123:0] a = 124'h0123_4567_89ab_cdef_0123_4567_89ab_cde;
  reg [99:0]  b = 100'hf_0123_4567_89ab_cdef_0123_4567;
  reg [127:0] c = 128'h0f1e_2d3c_4b5a_6978_8796_a5b4_c3d2_e1f0;
  reg [127:0] e = 0;
  reg signed [7:0] si = -40;
  reg [7:0] i = 0;
  reg [123:0] ra, rb;
  reg [127:0] sum = 0;
  integer k;
  // variable-offset reads (the window starts below 0, inside, across the top, outside)
  always_comb begin
    ra = {93'b0, a[si +: 31]} ^ {116'b0, a[i +: 8]} ^ {123'b0, a[i]};
    rb = {69'b0, b[si +: 31]} ^ {92'b0, b[i +: 8]} ^ {99'b0, b[i]};
  end
  // variable-offset writes: 31, 1, 128 and 40 bits
  always @(posedge clk) begin
    a[si +: 31] <= {i[6:0], ra[23:0]};
    a[i] <= ~b[i[6:0] % 100];
    b[i +: 40] <= c[63:24] ^ {32'b0, i};
    c[i[1:0] +: 128] <= {c[6:0], c[127:7]} ^ {120'b0, i};
    e[si +: 31] <= e[127:97] ^ 31'h5555_5555 ^ {23'b0, i};
    si <= si + 7;
    i <= i + 13;
    sum <= {sum[124:0], sum[127:125]} ^ {4'b0, ra} ^ {28'b0, rb} ^ c ^ e;
  end
  initial begin
    for (k = 0; k < 600; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h a=%h b=%h c=%h e=%h", sum, a, b, c, e);
    $finish;
  end
endmodule
"#;

#[test]
fn wide_variable_offset_writes_are_word_operations() {
    let d = elaborate_src("codesz", SRC);
    let want = interp(&d);
    assert!(want.1.contains("sum="), "interpreter output: {}", want.1);
    let got = run_generated(&d, "codesz");
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "a unit stayed on the event kernel"
    );
    let src = last_source();
    let calls = src
        .lines()
        .filter(|l| !l.trim_start().contains("fn "))
        .map(|l| l.matches("setb(").count() + l.matches("selb(").count())
        .sum::<usize>();
    assert!(
        calls >= 4,
        "the 128-bit helpers are not exercised: {calls} calls"
    );
    assert!(
        src.contains("pub fn setb_slow(") && src.contains("#[cold]"),
        "the slow path of setb is not out of line"
    );
    assert!(
        src.contains("if w != 0 && l >= 0 && l + i64::from(w) <= i64::from(wv) {"),
        "setb has no in-range fast path"
    );
}

/// The scheduler loop is one `#[inline(never)]` function (`run_kernel`) that `real_main` calls: a split design puts
/// `real_main` in an opt-level-0 crate, and the generic `Kernel<World>` functions are instantiated where they are named
/// (lane v9-eh2b: EH2 `dhry_mt` -5 % cycles from moving them to the optimised crates). The model still runs.
#[test]
fn the_scheduler_loop_is_named_by_one_hot_function() {
    let d = elaborate_src("codesz_rk", SRC);
    let want = interp(&d);
    let got = run_generated(&d, "codesz_rk");
    assert_eq!(want, got, "native differs from the interpreter");
    let src = last_source();
    assert!(
        src.contains(
            "#[inline(never)]\nfn run_kernel(k: &mut Kernel<World>, w: &mut World) -> Exit {"
        ) || src.contains(
            "#[inline(never)]\npub fn run_kernel(k: &mut Kernel<World>, w: &mut World) -> Exit {"
        ),
        "no out-of-line run_kernel"
    );
    assert!(
        src.contains("run_kernel(&mut k, &mut w)"),
        "real_main does not call it"
    );
    assert!(
        !src.contains("= k.run(&mut w);"),
        "real_main still names Kernel::run"
    );
}
