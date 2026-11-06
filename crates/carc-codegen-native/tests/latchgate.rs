// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The latch of a clock gate (`always @(CK, en) if (!CK) en_ff = en;`) is a plain unit, not a
//! memoised `Level` unit (`carc_analyze::units::promote_level_latches`, lane v8-veer). Red with
//! `CARC_NO_LATCH_GATE=1`.
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::Mutex;

/// The switches are process-wide: the tests that flip them take turns.
static ENV: Mutex<()> = Mutex::new(());

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-latchgate");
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

/// Native equals the interpreter (when `compare`); returns whether a Level unit is left.
fn run(name: &str, icg: &str, compare: bool) -> bool {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let src = format!(
        r#"
module icg(input logic SE, EN, CK, output Q);
  {icg}
endmodule
module top;
  reg clk = 0;
  reg [15:0] cnt = 0;
  reg [3:0] sel = 0;
  reg [31:0] a = 0, b = 0, c = 0;
  wire [15:0] en = cnt;
  wire g0, g1, g2;
  icg i0(.SE(1'b0), .EN(cnt[0] | cnt[3]), .CK(clk), .Q(g0));
  icg i1(.SE(1'b0), .EN(cnt[1] & ~cnt[2]), .CK(clk), .Q(g1));
  icg i2(.SE(cnt[7]), .EN(1'b0), .CK(clk), .Q(g2));
  always @(posedge clk) cnt <= cnt + 16'd1 + {{15'b0, cnt[5] ^ cnt[9]}};
  always @(posedge g0) a <= a + 32'd3 + cnt;
  always @(posedge g1) b <= b ^ {{cnt, cnt}};
  always @(posedge g2) c <= c + 32'd1;
  initial begin
    repeat (400) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h %h %h %h", cnt, a, b, c);
    $finish;
  end
endmodule
"#
    );
    let d = elaborate_src(name, &src);
    // the analysis' view: Level units left in the design
    let an = carc_analyze::analyze_design(&d, Default::default());
    let levels: usize = an
        .defs
        .iter()
        .map(|da| {
            da.units
                .iter()
                .filter(|u| u.class == carc_analyze::UnitClass::Level)
                .count()
        })
        .sum();
    let got = run_generated(&d, name);
    if compare {
        let want = interp(&d);
        assert!(want.1.contains("sum="), "{name}: {}", want.1);
        assert_eq!(want, got, "{name}: native differs from the interpreter");
    }
    assert_eq!(last_forced_dynamic(), 0, "{name}: a unit stayed dynamic");
    if compare {
        assert_eq!(levels > 0, last_source().contains("lvi"), "{name}");
    }
    levels > 0
}

const GATE: &str = "logic en_ff; wire enable = EN | SE;
  always @(CK, enable) begin if (!CK) en_ff = enable; end
  assign Q = CK & en_ff;";

#[test]
fn the_latch_of_a_clock_gate_is_not_a_level_wrapper() {
    assert!(
        !run("gate", GATE, true),
        "a memoised Level unit is still emitted"
    );
}

#[test]
fn a_latch_with_a_second_writer_stays_a_level_unit() {
    // another process writes `en_ff` too: re-running the latch could undo it (a racy design, so
    // only the classification is checked)
    let icg = "logic en_ff; wire enable = EN | SE;
  always @(CK, enable) begin if (!CK) en_ff = enable; end
  always @(posedge CK) if (EN ^ SE) en_ff = 1'b0;
  assign Q = CK & en_ff;";
    assert!(run("gate2w", icg, false));
}

#[test]
fn a_latch_that_reads_outside_its_terms_stays_a_level_unit() {
    // `EN` is read but is not in the event list
    let icg = "logic en_ff;
  always @(CK, SE) begin if (!CK) en_ff = EN | SE; end
  assign Q = CK & en_ff;";
    assert!(run("gate3r", icg, false));
}

/// Call sites of the static unit functions in the generated source.
fn calls(src: &str) -> usize {
    let mut n = 0;
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(i) = src[from..].find("u0_") {
        let s = from + i + 3;
        let mut e = s;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > s && src[e..].starts_with("(s)") && !src[..from + i].ends_with("fn ") {
            n += 1;
        }
        from = s;
    }
    n
}

#[test]
fn a_clock_copy_read_by_a_gate_latch_is_forwarded() {
    // the port copies `i.CK = clk`, `i.EN = ..` are read by the latch: forwarded, they leave the
    // schedule (`CARC_NO_LATCH_FWD=1` keeps them)
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  logic clka = 0;
  logic [7:0] a = 0, g = 0;
  logic [15:0] cnt = 0;
  logic en = 1, en_l;
  wire ck_c, ck_d, en_c, gclk;
  assign ck_c = clka;
  assign ck_d = ck_c;
  assign en_c = en_l;
  always @(ck_d, en) begin if (!ck_d) en_l = en; end
  assign gclk = ck_d & en_c;
  always #5 clka = ~clka;
  always @(posedge clka) begin a <= a + 8'd3; cnt <= cnt + 16'd1; en <= cnt[2] | cnt[3]; end
  always @(posedge gclk) g <= g + 8'd1;
  always @(posedge clka) begin
    $display("t=%0t a=%0d g=%0d", $time, a, g);
    if ($time > 300) $finish;
  end
endmodule
"#;
    let d = elaborate_src("latchfwd", src);
    let want = interp(&d);
    unsafe { std::env::remove_var("CARC_NO_LATCH_FWD") };
    let got = run_generated(&d, "latchfwd_on");
    let on = calls(&last_source());
    unsafe { std::env::set_var("CARC_NO_LATCH_FWD", "1") };
    let got_off = run_generated(&d, "latchfwd_off");
    let off = calls(&last_source());
    unsafe { std::env::remove_var("CARC_NO_LATCH_FWD") };
    assert_eq!(want, got, "forwarded: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "switch off: native differs from the interpreter"
    );
    assert!(on > 0 && off > 0, "static path: {on} {off}");
    assert!(
        on < off,
        "no copy left the schedule: {on} calls with forwarding, {off} without"
    );
}

fn level_units(src: &str, name: &str) -> usize {
    let d = elaborate_src(name, src);
    let an = carc_analyze::analyze_design(&d, Default::default());
    an.defs
        .iter()
        .map(|da| {
            da.units
                .iter()
                .filter(|u| u.class == carc_analyze::UnitClass::Level)
                .count()
        })
        .sum()
}

#[test]
fn a_big_latch_body_stays_a_level_unit() {
    // A latch whose body is long (an FSM next-state block read 6 terms in XuanTie-E902) is cheaper
    // behind the memo of its terms than run on every pass of its cluster: 40% more instructions
    // when promoted. Red before the size cap (`CARC_LATCH_MAX`, default 24 IR values).
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module top;
  reg clk = 0;
  reg [7:0] a = 1, b = 2, s = 3;
  reg [7:0] q;
  always @(a or b or s) begin
    if (a[0]) begin
      q = (s ^ b) + (s & b) + (s | b) + (s ^ a) + (a & b) + (a | b) + ((s + a) ^ (b - s))
        + ((s & a) | (b ^ s)) + ((a + b) & (s - a)) + ((a ^ b) | (s & b)) + (s + 8'd9);
    end
  end
  always @(posedge clk) begin a <= a + 1; b <= b + 3; s <= s ^ b; end
  initial begin
    repeat (20) begin #1 clk = 1; #1 clk = 0; end
    $display("q=%h", q);
    $finish;
  end
endmodule
"#;
    let big = level_units(src, "bigbody");
    // SAFETY: every test of this file that reads the switches holds `ENV`.
    unsafe { std::env::set_var("CARC_LATCH_MAX", "100000") };
    let promoted = level_units(src, "bigbody_all");
    unsafe { std::env::remove_var("CARC_LATCH_MAX") };
    assert_eq!(promoted, 0, "the uncapped rule promotes this latch");
    assert_eq!(big, 1, "the size cap keeps the big body a Level unit");
}
