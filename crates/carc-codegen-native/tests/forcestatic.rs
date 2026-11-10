// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Clocked processes that `force`/`release` a forced native variable run as static units (lane
//! v8-cal5). The Caliptra testbench has 600 `always @(negedge clk)` generate-loop copies that force
//! parts of `kv_reg_hwif_in`; they were event-driven (reason `Forces`), 4 us per activation, 55 %
//! of the hello run. `CARC_NO_FORCE_UNITS=1` restores that (the tests are red with it).
//! Older note (lane v8-cal3): `force` of part of a variable that static units drive and read. The Caliptra
//! testbench forces bits of `kv_reg_hwif_in`, which a comb process drives and clocked logic reads;
//! the forced variable used to be a kernel cell, so every reader and driver of it ran on the event
//! kernel. Now only the force/release statements stay dynamic: the variable is a native field with
//! a force mask that every blocking store of the static units honours (`carc-interp` `store_cell`:
//! writes to the forced bits are discarded, a release keeps the value until the next write).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-forcestat");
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

/// Native equals the interpreter, and no more than `max_dyn` units (the force/release process and
/// the clock generator) stay on the event kernel.
fn check(name: &str, src: &str, max_dyn: usize) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{}",
        want.1
    );
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert!(
        last_dynamic_units() <= max_dyn,
        "{name}: {} dynamic units (want <= {max_dyn})",
        last_dynamic_units()
    );
}

/// Many generate copies force different entries of a wide packed struct on a clock edge, all of
/// them clear the same flag by a non-blocking constant store; one releases a field later.
#[test]
fn generate_copies_force_a_wide_struct() {
    check(
        "fs_wide",
        r#"
module top;
  typedef struct packed { logic we; logic [31:0] next; } f_t;
  typedef struct packed { f_t [7:0] ent; } slot_t;
  typedef struct packed { slot_t [5:0] s; } hw_t;   // 1782 bits
  hw_t hw;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] wd = 0; logic mw = 0;
  // never written after its declaration: the forced expression has no operand that can change, so
  // the force needs no follower (carc-opt `follower`)
  logic [7:0][31:0] seed = {32'd22, 32'd19, 32'd16, 32'd13, 32'd10, 32'd7, 32'd4, 32'd1};
  logic [31:0] cnt = 0;
  logic flag = 1, inj = 0;
  always @(posedge clk) begin
    cnt <= cnt + 1; mw <= (cnt == 10 || cnt == 30); wd <= (cnt >= 29) ? 8'h83 : 8'h82;
  end
  always_comb begin hw = '0; end
  logic [31:0] acc = 0;
  always @(posedge clk) acc <= acc + hw.s[2].ent[2].next + hw.s[3].ent[5].next + 32'(hw.s[3].ent[5].we);
  always @(posedge clk) $display("%0t cnt=%0d acc=%h flag=%b inj=%b", $time, cnt, acc, flag, inj);
  genvar si, di;
  for (si = 0; si < 6; si++) begin : sl
    for (di = 0; di < 8; di++) begin : dw
      always @(negedge clk) begin
        if (((wd[7:0] & 8'hf8) == 8'h80) && mw) begin
          flag <= 1'b0;
          inj <= 1'b1;
          if (wd[2:0] == si) begin
            force hw.s[si].ent[di].we = 1'b1;
            force hw.s[si].ent[di].next = seed[di] + si;
          end
        end else if (cnt == 45) begin
          release hw.s[si].ent[di].next;
        end
      end
    end
  end
  initial begin #600 $finish; end
endmodule
"#,
        2,
    );
}

/// The original `fs_wide` of lane v8-cal5: the forced expression `seed[di] + si` reads an array that an
/// `initial` block writes at time 0 (`seed[i] = i * 3 + 1`), where `generate_copies_force_a_wide_struct`
/// gives `seed` a declaration initialiser nothing writes afterwards.
///
/// IEEE 1800-2023 10.6.2: a forced variable follows its expression ("the force ... continues to
/// be evaluated" whenever an operand changes). `seed` changes (from x, in the interpreter and native
/// four-state default) when the `initial` writes it, so every force site needs its follower, a
/// process that waits on `seed` and re-applies the force: the carc-opt shortcut for a force whose
/// operands are never written after their declaration (`follower`) does not apply. The followers wait
/// on an array element (`Suspends`), so they stay on the event kernel: one per
/// `force ... next = seed[di] + si` site (the constant `force ... we = 1'b1` needs none), 6 x 8 = 48.
/// `max_dyn` 50 is 48 followers, the clock generator and `initial #600 $finish` (measured; the `seed`
/// initialiser and the display run static). A rise means a unit left the static schedule.
#[test]
fn generate_copies_force_a_wide_struct_from_a_seed_written_at_time_0() {
    check(
        "fs_wide_seed_init",
        r#"
module top;
  typedef struct packed { logic we; logic [31:0] next; } f_t;
  typedef struct packed { f_t [7:0] ent; } slot_t;
  typedef struct packed { slot_t [5:0] s; } hw_t;   // 1782 bits
  hw_t hw;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] wd = 0; logic mw = 0;
  logic [31:0] seed [7:0];
  logic [31:0] cnt = 0;
  logic flag = 1, inj = 0;
  always @(posedge clk) begin
    cnt <= cnt + 1; mw <= (cnt == 10 || cnt == 30); wd <= (cnt >= 29) ? 8'h83 : 8'h82;
  end
  always_comb begin hw = '0; end
  logic [31:0] acc = 0;
  always @(posedge clk) acc <= acc + hw.s[2].ent[2].next + hw.s[3].ent[5].next + 32'(hw.s[3].ent[5].we);
  always @(posedge clk) $display("%0t cnt=%0d acc=%h flag=%b inj=%b", $time, cnt, acc, flag, inj);
  genvar si, di;
  for (si = 0; si < 6; si++) begin : sl
    for (di = 0; di < 8; di++) begin : dw
      always @(negedge clk) begin
        if (((wd[7:0] & 8'hf8) == 8'h80) && mw) begin
          flag <= 1'b0;
          inj <= 1'b1;
          if (wd[2:0] == si) begin
            force hw.s[si].ent[di].we = 1'b1;
            force hw.s[si].ent[di].next = seed[di] + si;
          end
        end else if (cnt == 45) begin
          release hw.s[si].ent[di].next;
        end
      end
    end
  end
  initial begin for (int i = 0; i < 8; i++) seed[i] = i * 3 + 1; end
  initial begin #600 $finish; end
endmodule
"#,
        50,
    );
}

/// The same on a variable of at most 128 bits.
#[test]
fn clocked_copies_force_a_narrow_vector() {
    check(
        "fs_narrow",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [63:0] v;
  logic [3:0] n = 0; logic [63:0] q;
  always_comb v = {60'h0, n};
  always @(posedge clk) begin n <= n + 1; q <= v; end
  always @(posedge clk) $display("%0t n=%0d q=%h", $time, n, q);
  genvar g;
  for (g = 0; g < 4; g++) begin : u
    always @(negedge clk) begin
      if (n == 3) force v[g*8 + 8 +: 8] = 8'(16 + g);
      else if (n == 9 && g[0]) release v[g*8 + 8 +: 8];
    end
  end
  initial #300 $finish;
endmodule
"#,
        2,
    );
}

/// Same-edge copies store different constants to one variable (the last queued write wins, in
/// process order) and use a shared blocking temporary with `$urandom`-free arithmetic.
///
/// The forced expression reads `tmp`, which the four same-edge copies write blockingly. IEEE
/// 1800-2023 10.6.2 makes a forced variable follow its expression, so `tmp` is observable through
/// the four site followers and its writers genuinely race: the four copies stay event-driven
/// (before the follower lowering of v8-fhier the force was a one-shot and `tmp` was unobservable).
/// `max_dyn` 10 = clock generator, display, 4 copies, 4 followers.
#[test]
fn copies_with_different_constant_nba_and_shared_temporaries() {
    check(
        "fs_consts",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [15:0] v;
  logic [7:0] tmp;
  logic f = 0; logic [3:0] last = 0;
  always_comb v = {12'h0, n};
  always @(posedge clk) n <= n + 1;
  always @(posedge clk) $display("%0t n=%0d v=%h f=%b last=%0d", $time, n, v, f, last);
  genvar g;
  for (g = 0; g < 4; g++) begin : u
    always @(negedge clk) begin
      if (n == 3) begin
        tmp = n * 8'd7 + g;
        last <= 4'(g);
        f <= g[0];
        force v[g*4 +: 4] = tmp[3:0] ^ tmp[7:4];
      end else if (n == 8) release v[g*4 +: 4];
    end
  end
  initial #200 $finish;
endmodule
"#,
        10,
    );
}

/// A variable that 4 same-edge copies assign blockingly (different values) and only the forced
/// expression of one copy reads. Under 10.6.2 that read is observable (the force follows `junk`),
/// so the writers race and the copies stay event-driven: `max_dyn` 10 = clock generator, display,
/// 4 copies, 4 followers (the lowering makes a follower per site, also in the dead `g == 2` arms).
#[test]
fn racy_shared_temporary_read_by_a_follower_stays_dynamic() {
    check(
        "fs_unread",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [15:0] v;
  logic [3:0] junk;
  always_comb v = {12'h0, n};
  always @(posedge clk) n <= n + 1;
  always @(posedge clk) $display("%0t n=%0d v=%h", $time, n, v);
  genvar g;
  for (g = 0; g < 4; g++) begin : u
    always @(negedge clk) begin
      if (n == 3) begin
        junk = n + 4'(g);
        if (g == 2) force v[7:4] = junk;
      end else if (n == 8) release v[7:4];
    end
  end
  initial #200 $finish;
endmodule
"#,
        10,
    );
}

/// A register a clocked process drives non-blockingly and a clocked testbench process forces
/// (blocking store of the force beside the register's non-blocking one): not "mixed".
#[test]
fn forced_register_with_nonblocking_driver_and_static_force() {
    check(
        "fs_nbareg",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [31:0] r;
  logic [31:0] seen = 0;
  always @(posedge clk) begin n <= n + 1; r <= r + 32'd3; seen <= seen ^ r; end
  always @(posedge clk) $display("%0t n=%0d r=%h seen=%h", $time, n, r, seen);
  always @(negedge clk) begin
    if (n == 3) force r[11:4] = 8'hA5;
    else if (n == 8) release r[11:4];
  end
  initial begin r = 0; #200 $finish; end
endmodule
"#,
        3,
    );
}

/// Static force copies and an event-driven writer of other bits of the same variable (a dynamic
/// process with a delay): the two sides share the native field, the force is not a competing writer.
#[test]
fn static_force_copies_beside_a_dynamic_writer_of_other_bits() {
    check(
        "fs_dynw",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [31:0] v;
  logic [31:0] q = 0;
  always_comb v[7:0] = {4'h0, n};
  always @(posedge clk) n <= n + 1;
  always @(negedge clk) q <= v;
  always @(posedge clk) begin #2 v[23:16] = {4'h3, n}; end
  always @(negedge clk) $display("%0t n=%0d v=%h q=%h", $time, n, v, q);
  genvar g;
  for (g = 0; g < 3; g++) begin : u
    always @(posedge clk) begin
      if (n == 3) force v[g*2 + 8 +: 2] = 2'(g + 1);
      else if (n == 9) release v[g*2 + 8 +: 2];
    end
  end
  initial #200 $finish;
endmodule
"#,
        4,
    );
}
