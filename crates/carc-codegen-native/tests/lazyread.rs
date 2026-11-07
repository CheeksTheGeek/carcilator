// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A whole-variable read whose only use is a constant `Extract` is read in place by the extract
//! (`CARC_NO_LAZY_READ=1` = a clone). The in-place form must not be taken when the extract is
//! emitted as an integer shift of the read's own local (`(v2 >> 1) & 1`): the local was then never
//! assigned and the unit read 0 (Caliptra hello: the core took an exception at 898 us).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-lazyread");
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

#[test]
fn narrow_extract_of_a_forced_variable_uses_the_read() {
    let d = elaborate_src(
        "narrow_net",
        r#"
module top;
  logic clk = 0;
  bit [3:0] f = 4'b0010;
  bit en = 1;
  logic y; assign y = en & f[1];
  logic [1:0] z; assign z = {y, f[3]} & {en, 1'b1};
  always #5 clk = ~clk;
  int cyc = 0;
  initial begin #12 force f = 4'b1110; #30 release f; end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    en <= cyc != 5;
    if (cyc == 8) f <= 4'b0000;
    $display("%0d f=%h y=%b z=%b", cyc, f, y, z);
    if (cyc == 12) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "lazyread");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("y=1"), "{}", got.1);
}

/// An event-driven body that selects a few bits of a wide native field reads the words in place
/// instead of building a `BitVec` of the whole field per select (Caliptra hello: two comb units
/// copied a 5 993-bit struct 150 times per activation). `CARC_NO_LAZY_WIDE=1` = old.
#[test]
fn dynamic_select_of_a_wide_native_field_reads_the_words() {
    let d = elaborate_src(
        "wide_sel",
        r#"
module top;
  logic clk = 0;
  logic [599:0] wide = 600'hdeadbeefcafe0123456789abcdef;
  logic [15:0] st;
  wire [7:0] y = st[7:0];
  logic [3:0] sel = 0;
  int cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    wide <= {wide[598:0], wide[599] ^ wide[7]};
    sel <= sel + 3;
    cyc <= cyc + 1;
  end
  always_comb begin
    for (int i = 0; i < 8; i++) st[i] = wide[sel * 40 + i * 3 + 590 - 8 * sel];
  end
  always_comb begin
    for (int i = 0; i < 4; i++) st[8 + i * 2 +: 2] = wide[i * 7 + 3 +: 2];
  end
  always @(posedge clk) begin
    $display("%0d y=%h st=%h sel=%0d", cyc, y, st, sel);
    if (cyc == 20) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "lazywide");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_source().contains("w_get(&w.sd."),
        "the select copies the whole field"
    );
}

/// The slice stores of that body go into the words in place while nothing waits on the field
/// (`CARC_NO_WIDE_PUT=1` = old).
#[test]
fn dynamic_slice_store_into_a_wide_native_field_puts_the_words() {
    let d = elaborate_src(
        "wide_put",
        r#"
module top;
  logic clk = 0;
  logic [599:0] wide = 600'hdeadbeefcafe0123456789abcdef;
  logic [199:0] st;
  typedef struct packed { logic [399:0] hi; logic [199:0] a; } wt;
  wt w2 = {400'h1234, 200'habcdef};
  bit seen = 0, pe = 0, cb = 0;
  always @(st) seen = 1;
  always @(posedge st[5]) pe = 1;
  always @(st[100 +: 8]) cb = 1;
  logic [3:0] sel = 0;
  int cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    wide <= {wide[598:0], wide[599] ^ wide[7]};
    sel <= sel + 3;
    w2 <= {w2[598:0], w2[599] ^ w2[3]};
    cyc <= cyc + 1;
  end
  always_comb begin
    for (int i = 0; i < 20; i++) st[i * 4 +: 4] = wide[sel * 40 + i * 7 +: 4];
  end
  always_comb begin
    for (int i = 0; i < 20; i++) st[80 + i * 4 +: 4] = wide[i * 7 + 3 +: 4] ^ sel;
  end
  always_comb begin
    for (int i = 0; i < 4; i++) st[160 + i * 8 +: 8] = w2.a[i * 9 + sel +: 8] ^ wide[sel +: 8];
  end
  always @(posedge clk) begin
    $display("%0d st=%h sel=%0d seen=%b%b%b", cyc, st, sel, seen, pe, cb);
    if (cyc == 20) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "widput");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_source().contains("w_put(&mut w.sd."),
        "the slice store builds a BitVec of the field"
    );
}
