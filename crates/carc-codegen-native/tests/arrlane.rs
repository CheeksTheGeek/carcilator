// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Writers of different bit lanes of a run-time-indexed unpacked array (lane v8-cal3). NVDLA's RAM
//! models (`RAMDP_*`) write one data bit per process, `array[addr][idx] <= din[idx]`: the run-time
//! `addr` used to widen every write to the whole array, so the W writers of a RAM overlapped and the
//! schedule made all of them dynamic (`Conflict`). Each write touches one lane (bit `idx` of every
//! element); different lanes are disjoint, so the units stay static.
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
        .join("carc-cn-arrlane");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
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

/// Native equals the interpreter; at most `max_dyn` units stay dynamic (the clock generator and the
/// stimulus, never a lane writer).
fn check(name: &str, src: &str, expect: &str, max_dyn: usize) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(want.1.contains(expect), "{name}: interpreter: {}", want.1);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert!(
        last_dynamic_units() <= max_dyn,
        "{name}: {} dynamic units (want <= {max_dyn})",
        last_dynamic_units()
    );
}

const TB: &str = r#"
  logic clk = 0; always #5 clk = ~clk;
  logic [1:0] wa, ra; logic [7:0] wd; wire [7:0] q;
  integer i;
  initial begin
    wa = 0; ra = 0; wd = 8'h5a;
    for (i = 0; i < 9; i = i + 1) begin
      @(negedge clk); wa = i[1:0]; wd = wd + 8'h13; ra = wa - 1;
      @(posedge clk); #1 $display("%0t wa=%0d ra=%0d q=%h", $time, wa, ra, q);
    end
    $finish;
  end
"#;

/// The NVDLA shape: one level-sensitive process per data bit.
#[test]
fn per_bit_writers_of_a_ram_stay_static() {
    let _env = env_lock();
    let src = format!(
        r#"
module ram #(parameter W=8, N=4, A=2)(input w0_clk, input [A-1:0] w0_addr, input [W-1:0] w0_din,
                                       input [A-1:0] r0_addr, output [W-1:0] dout);
  reg [W-1:0] array[0:N-1];
  wire [W-1:0] bitclk = {{W{{w0_clk}}}};
  genvar idx;
  generate for (idx=0; idx<W; idx=idx+1) begin : write
    always @(bitclk[idx] or w0_clk or w0_addr or w0_din[idx])
      if (bitclk[idx] && w0_clk) array[w0_addr][idx] <= w0_din[idx];
  end endgenerate
  assign dout = array[r0_addr];
endmodule
module top;
  {TB}
  ram r(.w0_clk(clk), .w0_addr(wa), .w0_din(wd), .r0_addr(ra), .dout(q));
endmodule
"#
    );
    check("al_ram", &src, "q=", 2);
}

/// The same lanes in one module, clocked writers (blocking and non-blocking), bit and part selects.
#[test]
fn lane_writers_in_one_module() {
    let _env = env_lock();
    let src = format!(
        r#"
module top;
  {TB}
  logic [7:0] array[4];
  always @(posedge clk) array[wa][0] <= wd[0];
  always @(posedge clk) array[wa][2] <= wd[2];
  always @(posedge clk) array[wa][4+:2] <= wd[5:4];
  always @(posedge clk) array[wa][7] <= wd[7] ^ wd[1];
  assign q = array[ra];
endmodule
"#
    );
    check("al_one", &src, "q=", 2);
}

/// Two writers of the SAME lane are still a conflict (still correct: both run, in unit order).
#[test]
fn same_lane_writers_keep_their_order() {
    let _env = env_lock();
    let src = format!(
        r#"
module top;
  {TB}
  logic [7:0] array[4];
  always @(posedge clk) array[wa][1] <= wd[1];
  always @(posedge clk) array[wa][1] <= ~wd[1];
  always @(posedge clk) array[wa][3] <= wd[3];
  assign q = array[ra];
endmodule
"#
    );
    let d = elaborate_src("al_same", &src);
    let want = interp(&d);
    let got = run_generated(&d, "al_same");
    assert_eq!(want, got);
}

/// Caliptra's `kv_reg_hwif_in`: several `always_comb` blocks write different fields of one struct,
/// the big one in counted loops (`hwif.ctrl[e].we = ..`, `hwif.ent[e][d].we = ..`). The run-time loop
/// counters used to widen each store to the whole struct, so the blocks overlapped and every one of
/// them (and everything reading the struct) was dynamic (`Conflict(SingleWriterViolation)`).
#[test]
fn counted_loops_write_their_own_fields_of_a_struct() {
    let _env = env_lock();
    // opt-in (`CARC_LOOP_WRITES=1`): see docs/spikes/v8-cal3.md section 4 (the tests of this binary
    // run one at a time, `--test-threads 1`)
    unsafe { std::env::set_var("CARC_LOOP_WRITES", "1") };
    let src = format!(
        r#"
typedef struct packed {{ logic we; logic [7:0] next; logic hclr; }} fld_t;
typedef struct packed {{ logic rst; fld_t [3:0] ctrl; fld_t [1:0][2:0] ent; }} hwif_t;
module top;
  {TB}
  hwif_t hwif; logic [3:0] n = 0; logic [9:0] sum; logic [7:0] qr; assign q = qr;
  always @(posedge clk) n <= n + 1;
  always_comb begin
    for (int e = 0; e < 4; e++) begin
      hwif.ctrl[e].we = n[e];
      hwif.ctrl[e].next = 8'(e) + {{4'h0, n}};
    end
    for (int e = 0; e < 2; e++)
      for (int d = 0; d < 3; d++) begin
        hwif.ent[e][d].we = n[0] ^ d[0];
        hwif.ent[e][d].next = 8'(e * 3 + d) + {{4'h0, n}};
        hwif.ent[e][d].hclr = n[3];
      end
  end
  always_comb hwif.rst = ~n[2];
  always_comb for (int e = 0; e < 4; e++) hwif.ctrl[e].hclr = 1'b0;
  always @(posedge clk) begin
    sum <= '0;
    for (int e = 0; e < 4; e++) if (hwif.ctrl[e].we) sum <= sum + 10'(hwif.ctrl[e].next);
    qr <= 8'(sum) ^ {{7'h0, hwif.rst}};
  end
endmodule
"#
    );
    check("al_loops", &src, "q=", 2);
    unsafe { std::env::remove_var("CARC_LOOP_WRITES") };
}

/// Counted loops and `foreach` over descending and ascending packed ranges, a flop block that
/// feeds values back into the struct the loops write (the soc_ifc_reg / soc_ifc_top shape).
#[test]
fn loops_over_ranges_with_a_register_block_feedback() {
    let _env = env_lock();
    let src = format!(
        r#"
typedef struct packed {{ logic swwel; logic we; logic [3:0] next; }} f_in_t;
typedef struct packed {{ logic [3:0] value; logic done; }} f_out_t;
typedef struct packed {{ f_in_t [11:0] dsc; f_in_t [0:5] asc; f_in_t one; logic rst; }} in_t;
typedef struct packed {{ f_out_t [11:0] dsc; f_out_t [0:5] asc; f_out_t one; }} out_t;
module blk(input logic clk, input in_t hwif_in, output out_t hwif_out);
  logic [3:0] st_dsc [12]; logic [3:0] st_asc [6]; logic [3:0] st_one;
  always_ff @(posedge clk) begin
    for (int i = 0; i < 12; i++) if (hwif_in.dsc[i].we && !hwif_in.dsc[i].swwel) st_dsc[i] <= hwif_in.dsc[i].next;
    for (int i = 0; i < 6; i++) if (hwif_in.asc[i].we && !hwif_in.asc[i].swwel) st_asc[i] <= hwif_in.asc[i].next;
    if (hwif_in.one.we) st_one <= hwif_in.one.next;
  end
  always_comb begin
    for (int i = 0; i < 12; i++) begin hwif_out.dsc[i].value = st_dsc[i]; hwif_out.dsc[i].done = hwif_in.dsc[i].we; end
    for (int i = 0; i < 6; i++) begin hwif_out.asc[i].value = st_asc[i]; hwif_out.asc[i].done = 1'b0; end
    hwif_out.one.value = st_one; hwif_out.one.done = hwif_in.one.we;
  end
endmodule
module top;
  {TB}
  in_t hwif_in; out_t hwif_out; logic [3:0] n = 0; logic [7:0] cnt;
  always @(posedge clk) n <= n + 1;
  blk b(.clk(clk), .hwif_in(hwif_in), .hwif_out(hwif_out));
  always_comb begin
    for (int i = 0; i < 12; i++) begin
      hwif_in.dsc[i].swwel = hwif_out.dsc[(i + 1) % 12].value[0];
      hwif_in.dsc[i].we = n[0] ^ i[0];
      hwif_in.dsc[i].next = n + 4'(i);
    end
    foreach (hwif_in.asc[i]) begin
      hwif_in.asc[i].swwel = hwif_out.asc[i].value[3];
      hwif_in.asc[i].we = n[1] | i[2];
      hwif_in.asc[i].next = hwif_out.asc[(i + 1) % 6].value + 4'd3;
    end
  end
  always_comb begin hwif_in.one.swwel = 1'b0; hwif_in.one.we = n[2]; hwif_in.one.next = hwif_out.dsc[3].value ^ n; end
  always_comb hwif_in.rst = ~n[3];
  always_comb begin
    cnt = '0;
    for (int i = 0; i < 12; i++) cnt += 8'(hwif_out.dsc[i].value);
    for (int i = 0; i < 6; i++) cnt += 8'(hwif_out.asc[i].value);
  end
  assign q = cnt;
endmodule
"#
    );
    // the testbench's `q` is a wire: it is assigned above
    check("al_blk", &src, "q=", 2);
}

/// Hundreds of derived clocks (one trigger source each, written by static comb logic): the round
/// check and the "any clocked unit ready" flag are chunked into functions instead of one expression
/// of hundreds of `||` terms (NVDLA's RAM models have one trigger per data bit; rustc spent two hours
/// on the single 1.4 MB expression).
#[test]
fn many_derived_clocks_are_chunked() {
    let _env = env_lock();
    let n = 130;
    let mut s = String::from(
        "module top;\n  logic clk = 0; always #5 clk = ~clk;\n  logic [7:0] cnt = 0;\n",
    );
    s.push_str("  always @(posedge clk) cnt <= cnt + 1;\n");
    s.push_str(&format!(
        "  logic [{}:0] gclk; logic [{}:0][3:0] q;\n",
        n - 1,
        n - 1
    ));
    for i in 0..n {
        s.push_str(&format!(
            "  assign gclk[{i}] = clk & cnt[{}];\n  always @(posedge gclk[{i}]) q[{i}] <= q[{i}] + 4'd{};\n",
            i % 4,
            1 + i % 7
        ));
    }
    s.push_str("  logic [31:0] sum; always_comb begin sum = 0; for (int i = 0; i < ");
    s.push_str(&format!("{n}; i++) sum += 32'(q[i]); end\n"));
    s.push_str("  initial begin #2000 $display(\"sum=%0d\", sum); $finish; end\nendmodule\n");
    let d = elaborate_src("al_many_clk", &s);
    let want = interp(&d);
    let got = run_generated(&d, "al_many_clk");
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n{}",
        want.1, got.1
    );
    assert!(last_static_units() > 0);
    assert!(
        last_source().contains("fn round_moved") || last_source().contains("a |= "),
        "the long trigger chains were not chunked"
    );
}
