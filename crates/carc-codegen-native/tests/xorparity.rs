// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Parity folding (`parity.rs`, lane v8-veer): a chain of single-bit selects of one vector xor-ed
//! together becomes `^(x & MASK)`. Red with `CARC_NO_PARITY=1` (no chain is rewritten).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-xorparity");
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
/// reductions made.
fn check(name: &str, src: &str) -> usize {
    let mut d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains("sum="),
        "{name}: interpreter output: {}",
        want.1
    );
    let n = carc_codegen_native::fold_parity(&mut d);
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

fn design(decl: &str, body: &str, init: &str) -> String {
    format!(
        r#"
module top;
  reg clk = 0;
  {decl}
  integer i;
  reg [63:0] sum = 0;
  reg [63:0] lfsr = 64'h1234_5678_9abc_def1;
  {body}
  always @(posedge clk) begin
    lfsr <= {{lfsr[62:0], lfsr[63] ^ lfsr[62] ^ lfsr[60]}};
    sum <= {{sum[62:0], sum[63]}} ^ {{31'b0, r0}} ^ {{r1, 8'b0}} ^ {{r2, 16'b0}};
  end
  initial begin
    {init}
    for (i = 0; i < 300; i = i + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h", sum);
    $finish;
  end
endmodule
"#
    )
}

#[test]
fn a_parity_chain_of_one_vector_is_a_masked_reduction() {
    let src = design(
        "wire [39:0] a; wire r0; wire [4:0] r1; wire r2;",
        "assign a = {lfsr[7:0], lfsr[63:32]};
         assign r0 = a[0]^a[3]^a[5]^a[8]^a[13]^a[21]^a[34]^a[39];
         assign r1 = {a[1]^a[2]^a[4]^a[7], a[9]^a[10]^a[11]^a[12]^a[30], a[0]^a[1]^a[2]^a[3], a[5]^a[6]^a[7]^a[8], 1'b1};
         assign r2 = a[3]^a[4]^a[5]^a[6]^a[7];",
        "",
    );
    let n = check("chain", &src);
    assert!(n >= 5, "reductions made: {n}");
}

#[test]
fn a_chain_with_a_repeated_bit_or_too_few_bits_stays() {
    let src = design(
        "wire [39:0] a; wire r0; wire [4:0] r1; wire r2;",
        "assign a = {lfsr[7:0], lfsr[63:32]};
         assign r0 = a[0]^a[3]^a[3]^a[8]^a[13];
         assign r1 = {a[1]^a[2], a[9]^a[10]^a[11], 3'b0};
         assign r2 = a[4]^a[4]^a[4]^a[5];",
        "",
    );
    assert_eq!(check("short", &src), 0);
}

#[test]
fn chains_over_two_vectors_and_a_loose_operand_fold_per_vector() {
    let src = design(
        "wire [31:0] a; wire [31:0] b; wire c; wire r0; wire [4:0] r1; wire r2;",
        "assign a = lfsr[31:0]; assign b = lfsr[63:32]; assign c = lfsr[17] & lfsr[3];
         assign r0 = a[0]^b[1]^a[2]^b[3]^a[4]^b[5]^a[6]^b[7]^a[8]^b[9]^c^(a[10]&b[11]);
         assign r1 = {a[3]^a[4]^a[5]^a[6]^b[1]^b[2]^b[3]^b[4], 4'b0};
         assign r2 = c;",
        "",
    );
    let n = check("mixed", &src);
    assert!(n >= 3, "reductions made: {n}");
}

#[test]
fn an_unknown_bit_in_a_selected_position_is_unknown_and_elsewhere_is_ignored() {
    // four-state: an X among the selected bits gives X, an X outside the mask changes nothing
    let src = design(
        "logic [15:0] a; logic r0; logic [4:0] r1; logic r2;",
        "always_comb begin a = lfsr[15:0]; if (lfsr[0]) a[12] = 1'bx; if (lfsr[1]) a[2] = 1'bz; end
         assign r0 = a[0]^a[3]^a[5]^a[8]^a[13];
         assign r1 = {a[2]^a[4]^a[6]^a[7]^a[9], 4'b0};
         assign r2 = a[1]^a[10]^a[11]^a[12]^a[14];
         always @(posedge clk) if (r2 === 1'bx) sum <= sum + 64'h1000;",
        "",
    );
    let n = check("fourstate", &src);
    assert!(n >= 1, "reductions made: {n}");
}
