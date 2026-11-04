// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Event-driven process bodies compute two-state values of at most 128 bits as fixed-width
//! integers (no `BitVec` operators) and queue non-blocking writes to native variables without a
//! boxed closure (`Kernel::nba_t`). Each design runs natively and under the interpreter with equal
//! output; the generated source is checked for the typed shapes, and with `CARC_TYPED=0` for the
//! old ones (so the checks can fail).
mod common;
use common::*;
use std::path::PathBuf;

/// The tests share the process environment (`CARC_TYPED`): one at a time.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-typed");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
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

/// A negedge monitor with 1/4/8/32/39/64/100-bit two-state values: arithmetic, signed compares,
/// shifts, selects with variable and out-of-range indices, replication, concatenation, `?:`,
/// `case`, bit-select and whole non-blocking writes, two processes writing one target.
const MONITOR: &str = r#"
module t;
  logic clk = 0;
  bit [31:0] cnt = 0;
  bit [63:0] data = 64'h0123_4567_89ab_cdef;
  bit [3:0] st = 0;
  bit [7:0] mem_b = 0;
  bit [38:0] wide39 = 0;
  bit [99:0] w100 = 0;
  bit [31:0] acc = 0;
  bit [7:0] flags = 0;
  bit signed [15:0] sgn = -16'sd5;
  bit [3:0] rep4 = 0;
  bit [31:0] same = 0;
  integer idx = 0;
  always #5 clk = ~clk;
  always @(negedge clk) begin
    cnt <= cnt + 1;
    idx = cnt[2:0] * 8;
    if (data[idx +: 8] > 8'd100 && st == 4'd0) st <= 4'd1;
    else if (data[idx +: 8] == 8'd0) st <= 4'd0;
    flags[cnt[2:0]] <= ~flags[cnt[2:0]] & data[cnt[5:0]];
    flags[7] <= cnt[0] ^ data[63];
    rep4 <= {4{cnt[1] | data[cnt[3:0]]}};
    wide39 <= {data[38:0]} ^ {7'h0, cnt};
    w100 <= {cnt, data} + {68'b0, cnt};
    acc <= (cnt > 5 ? acc + data[idx +: 8] : acc - 1) ^ {24'b0, flags};
    sgn <= sgn * 16'sd3 + $signed(cnt[3:0]);
    mem_b <= (sgn < 0) ? 8'hff : 8'h01;
    case (cnt[1:0])
      2'd0: same <= same + 1;
      2'd1: same <= same << 1;
      2'd2: same <= same | 32'h8000_0000;
      default: same <= ~same;
    endcase
    data <= {data[62:0], data[63] ^ data[2]};
    $display("%0t cnt=%0d st=%0d flags=%b rep4=%b w39=%h w100=%h acc=%0d sgn=%0d mem_b=%h same=%h data=%h",
             $time, cnt, st, flags, rep4, wide39, w100, acc, sgn, mem_b, same, data);
  end
  // a second writer of `same`, issued later in the same time step: the last NBA wins
  always @(negedge clk) same <= same + 32'd7;
  initial begin
    #300 $display("done cnt=%0d", cnt);
    $finish;
  end
endmodule
"#;

/// A statically scheduled counter and datapath (native variables) beside a dynamic negedge
/// monitor that reads them and writes its own native variables with whole, bit-select and
/// replicated non-blocking writes.
const NATIVE: &str = r#"
module t;
  bit clk = 0;
  bit [31:0] cnt = 0;
  bit [63:0] data = 64'h0123_4567_89ab_cdef;
  bit [31:0] mon = 0;
  bit [7:0] bits = 0;
  bit [3:0] rep = 0;
  bit [38:0] w39 = 0;
  bit [31:0] last = 0;
  bit signed [15:0] sg = -16'sd9;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    data <= {data[62:0], data[63] ^ data[2]};
  end
  always @(negedge clk) begin
    mon <= mon + cnt;
    bits[cnt[2:0]] <= data[cnt[5:0]];
    rep <= {4{data[cnt[3:0]]}};
    w39 <= data[38:0] ^ {7'h0, cnt};
    sg <= sg * 16'sd3 + $signed(cnt[3:0]);
    if (data[7:0] > 8'd100) last <= {data[15:8], mon[23:0]};
    #1;
    $display("%0t cnt=%0d mon=%0d bits=%b rep=%b w39=%h sg=%0d last=%h", $time, cnt, mon, bits, rep, w39, sg, last);
  end
  initial begin
    #300 $display("done cnt=%0d", cnt);
    $finish;
  end
endmodule
"#;

fn process_fns(src: &str) -> String {
    // The text of the generated process functions (`fn p<N>(w: &mut World ...`).
    let mut out = String::new();
    let mut rest = src;
    while let Some(i) = rest.find("fn p") {
        let tail = &rest[i..];
        let end = tail.find("\n}\n").map_or(tail.len(), |e| e + 3);
        if tail.starts_with("fn p") && tail[4..].starts_with(|c: char| c.is_ascii_digit()) {
            out.push_str(&tail[..end]);
        }
        rest = &tail[4..];
    }
    out
}

#[test]
fn monitor_process_is_typed_and_equals_interpreter() {
    let _g = lock();
    let d = elaborate_src("typed_monitor", MONITOR);
    let want = interp(&d);
    let got = run_generated(&d, "typed_monitor");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("done cnt="), "{}", got.1);
    let procs = process_fns(&last_source());
    assert!(!procs.is_empty(), "no process function in the source");
    assert!(
        !procs.contains("ops::bin(") && !procs.contains("k.nba(Box::new"),
        "process bodies still use BitVec operators or boxed NBAs:\n{procs}"
    );
    assert!(procs.contains("k.nba_t("), "no typed NBA in:\n{procs}");
}

#[test]
fn switch_off_keeps_the_bitvec_shapes() {
    let _g = lock();
    // The A/B switch: the same design with CARC_TYPED=0 generates the old code and the same output.
    let d = elaborate_src("typed_monitor_off", MONITOR);
    let want = interp(&d);
    // SAFETY: tests of this binary share the process; the other tests only read the flag at
    // generation time, and either setting generates correct code.
    unsafe { std::env::set_var("CARC_TYPED", "0") };
    let got = run_generated(&d, "typed_monitor_off");
    unsafe { std::env::remove_var("CARC_TYPED") };
    assert_eq!(want, got, "untyped native differs from the interpreter");
    let procs = process_fns(&last_source());
    assert!(
        procs.contains("ops::bin(") && procs.contains("k.nba(Box::new"),
        "CARC_TYPED=0 did not give the BitVec shapes"
    );
}

#[test]
fn native_variables_typed_reads_and_nba() {
    let _g = lock();
    let d = elaborate_src("typed_native", NATIVE);
    let want = interp(&d);
    // the monitor must stay a thread for this test: with v8-static2's split its prefix (and its
    // non-blocking write) runs statically
    unsafe { std::env::set_var("CARC_NO_SPLIT", "1") };
    let got = run_generated(&d, "typed_native");
    unsafe { std::env::remove_var("CARC_NO_SPLIT") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("done cnt="), "{}", got.1);
    assert!(
        last_static_units() > 0,
        "no static plan: the variables are not native"
    );
    let procs = process_fns(&last_source());
    if let Some(dir) = std::env::var_os("TMPDIR") {
        let _ = std::fs::write(PathBuf::from(dir).join("typed_native_procs.rs"), &procs);
    }
    assert!(
        !procs.contains("ops::bin(") && !procs.contains("k.nba(Box::new"),
        "process bodies still use BitVec operators or boxed NBAs:\n{procs}"
    );
    assert!(procs.contains("k.nba_t("), "no typed NBA in:\n{procs}");
    assert!(
        procs.contains("w.sd.v"),
        "no direct native read in:\n{procs}"
    );
    assert!(
        !procs.contains("bv(1, w.sd"),
        "a native read still builds a BitVec:\n{procs}"
    );
}

#[test]
fn replication_is_a_mask_or_multiply() {
    let _g = lock();
    // `{N{x}}` of one bit and of narrow values, narrow (<= 128 bits) and wide (142 bits), in a
    // static clocked design: equal to the interpreter, and no per-copy shifts or inserts in the
    // source for the 1-bit forms.
    let src = r#"
module t;
  bit clk = 0;
  bit [7:0] cnt = 0;
  bit [141:0] r142 = 0;
  bit [127:0] r128 = 0;
  bit [39:0] r5x8 = 0;
  bit [14:0] r5x3 = 0;
  bit [31:0] r16x2 = 0;
  bit [3:0] r4 = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd37;
    r142 <= {142{cnt[0]}} ^ {134'b0, cnt};
    r128 <= {128{cnt[1]}} ^ {120'b0, cnt};
    r5x8 <= {5{cnt}};
    r5x3 <= {5{cnt[2:0]}};
    r16x2 <= {16{cnt[4:3]}};
    r4 <= {4{cnt[7]}};
    $display("%0t %h %h %h %h %h %h", $time, r142, r128, r5x8, r5x3, r16x2, r4);
  end
  initial begin #200 $finish; end
endmodule
"#;
    let d = elaborate_src("typed_rep", src);
    let want = interp(&d);
    let got = run_generated(&d, "typed_rep");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.lines().count() > 10, "{}", got.1);
    let all = last_source();
    assert!(
        !all.contains("for i in 0..142u32"),
        "a 1-bit wide replicate still loops over w_ins"
    );
}

/// A RAM in a generate block with a clocked reader, and event-driven code that preloads it through
/// a hierarchical name (a task with delays) and calls a function (so the typed process emitter
/// refuses it and the general emitter must reach the array).
const RAM: &str = r#"
module t;
  bit clk = 0;
  bit [3:0] ra = 0;
  bit [31:0] rd;
  generate begin : g
    bit [31:0] mem [0:15];
    bit [31:0] last;
    always @(posedge clk) begin
      rd <= mem[ra];
      last <= mem[ra] + 1;
    end
  end endgenerate
  always #5 clk = ~clk;
  function automatic integer fi(input integer a); return a + 1; endfunction
  task preload(input integer n);
    integer i;
    for (i = 0; i < n; i = i + 1) begin
      g.mem[i] = 32'h1000 + i * 7;
      #1;
    end
  endtask
  always @(negedge clk) begin
    ra <= 4'(ra + fi(0));
    if (ra == 4'd9) g.mem[3] <= 32'hdead_beef;
    $display("%0t ra=%0d rd=%h last=%h", $time, ra, rd, g.last);
  end
  initial begin
    preload(16);
    #220 $finish;
  end
endmodule
"#;

/// Native `u32` array fields of the state: `pub v<N>: Vec<u32>,` or, for a small array, the inline
/// `pub v<N>: [u32; K],`.
fn native_array_fields(src: &str) -> usize {
    src.lines()
        .map(str::trim)
        .filter(|l| {
            l.strip_prefix("pub v").is_some_and(|r| {
                r.split_once(": ").is_some_and(|(n, t)| {
                    n.bytes().all(|b| b.is_ascii_digit())
                        && (t == "Vec<u32>," || (t.starts_with("[u32; ") && t.ends_with("],")))
                })
            })
        })
        .count()
}

#[test]
fn native_array_element_access_from_event_code() {
    let _g = lock();
    let d = elaborate_src("typed_ram", RAM);
    let want = interp(&d);
    let got = run_generated(&d, "typed_ram");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("rd=000010"), "{}", got.1);
    assert!(got.1.contains("rd=dead"), "{}", got.1);
    assert_eq!(
        native_array_fields(&last_source()),
        1,
        "the RAM left the native fields"
    );
    assert!(last_static_units() > 0, "the RAM readers are not static");

    // the switch off: the array is taken out of the native fields and the units go dynamic
    unsafe { std::env::set_var("CARC_TYPED", "0") };
    let off = run_generated(&d, "typed_ram_off");
    unsafe { std::env::remove_var("CARC_TYPED") };
    assert_eq!(want, off, "untyped native differs from the interpreter");
    assert_eq!(
        native_array_fields(&last_source()),
        0,
        "the A/B switch does not discriminate"
    );
}

/// A chain of child instances over an unpacked wire array of the parent (`t_opt_inline_cfuncs`).
/// The children's units are event-driven and their persistent subscriptions are built from the
/// cells they read: the array must leave the native fields (`NATARR` replan) rather than the
/// subscription naming a `w.i0.s<var>` field that does not exist. With a clock input only: the
/// generated crate must compile.
const WIRE_ARRAY_CHAIN: &str = r#"
module t (input clk);
  integer cyc = 0;
  parameter CNT = 8;
  wire [31:0] w[CNT:0];
  reg [31:0] w0;
  assign w[0] = w0;
  generate
    for (genvar g = 0; g < CNT; g++) begin : gen_sub
      sub sub_inst (.clk(clk), .i(w[g]), .z(w[g+1]));
    end
  endgenerate
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 0) w0 <= 32'h10;
    else if (cyc == 10) begin
      if (w[CNT] !== 32'h18) $write("%%Error: w[CNT]=%0x\n", w[CNT]);
      $write("*-* All Finished *-*\n");
      $finish;
    end
  end
endmodule
module sub (input clk, input [31:0] i, output reg [31:0] z);
  reg [7:0] local_a;
  reg [7:0] local_b;
  always @(posedge clk) begin
    local_a <= i[7:0];
    local_b <= 8'd1;
    z <= i + {24'b0, local_b};
  end
endmodule
"#;

#[test]
fn array_wire_read_by_child_instance_runs_natively() {
    let _g = lock();
    let d = elaborate_src("typed_wire_chain", WIRE_ARRAY_CHAIN);
    let want = interp(&d);
    let got = run_generated(&d, "typed_wire_chain");
    assert_eq!(want, got, "native differs from the interpreter");
}

/// A clocked unit that suspends (`#10`) and calls `$finish` resumes at the same time as the next
/// clock edge (period 10): once the run is finishing, the static evaluation of that edge starts no
/// new activation (the banner is printed once; RTLMeter XuanTie-C906 printed it twice).
const FINISH_AT_EDGE: &str = r#"
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [63:0] v0 = 0;
  integer c = 0;
  always @(posedge clk) begin c <= c + 1; v0 <= (c >= 3) ? 64'h444333222 : 0; end
  always @(posedge clk) begin
    if (v0 == 64'h444333222) begin
      $display("***banner***");
      #10;
      $display("TEST PASSED");
      $finish;
    end
  end
  initial #1000 $finish;
endmodule
"#;

#[test]
fn finish_after_delay_at_a_clock_edge_starts_no_new_activation() {
    let _g = lock();
    let d = elaborate_src("typed_finish_edge", FINISH_AT_EDGE);
    let want = interp(&d);
    assert_eq!(want.1.matches("***banner***").count(), 1, "{}", want.1);
    let got = run_generated(&d, "typed_finish_edge");
    assert_eq!(want, got, "native differs from the interpreter");
}
