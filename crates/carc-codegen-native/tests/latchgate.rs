// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The latch of a clock gate (`always @(CK, en) if (!CK) en_ff = en;`) is a plain unit, not a
//! memoised `Level` unit (`carc_analyze::units::promote_level_latches`, lane v8-veer). Red with
//! `CARC_NO_LATCH_GATE=1`.
mod common;
use common::*;
use std::path::PathBuf;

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
