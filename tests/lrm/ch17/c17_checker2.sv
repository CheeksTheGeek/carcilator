// LRM 17 (second probe file of lane v8-fchk): context inheritance, formal directions, scheduling,
// sampled always_ff, free variables, checkers in packages/generate/$unit, covergroups, 17.9.
// clk posedges at 5, 15, 25, ...
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE inherit_defaults
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, rst = 0; int f = 0;
  default clocking @(posedge clk); endclocking
  default disable iff rst;
  checker c1(logic x);
    a1: assert property (x) else f++;
  endchecker
  c1 u(a);
  // ticks 5 and 15 fail; rst is 1 over 20..40 so ticks 25 and 35 are disabled; 45 and 55 fail
  initial begin #20 rst = 1; #20 rst = 0; #20 chk("17.2.checker-default-clocking-disable-inherited", f == 4); $finish; end
endmodule
//// PROBE redefine_defaults
module t;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk; always #10 clk2 = ~clk2;
  bit a = 0; int f = 0, g = 0;
  default clocking @(posedge clk); endclocking
  checker c1(logic x);
    assert property (x) else f++;
  endchecker
  checker c2(logic x);
    default clocking @(posedge clk2); endclocking
    assert property (x) else g++;
  endchecker
  c1 u1(a);
  c2 u2(a);
  // clk rises at 5..55 (6 times), clk2 at 10, 30, 50 (3 times)
  initial begin #60 chk("17.2.checker-redefines-default-clocking", f == 6 && g == 3); $finish; end
endmodule
//// PROBE direction_inference
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, b = 0; bit fl, un;
  checker my_check3 (logic a, b, event clock, output bit failure, undef);
    default clocking @clock; endclocking
    a1: assert property ($onehot0({a, b})) failure = 1'b0; else failure = 1'b1;
    a2: assert property (!$isunknown({a, b})) undef = 1'b0; else undef = 1'b1;
  endchecker
  my_check3 c(a, b, posedge clk, fl, un);
  initial begin
    #7 chk("17.2.checker-formal-direction-inference-pass", fl == 0 && un == 0);
    a = 1; b = 1;
    #10 chk("17.2.checker-formal-direction-inference", fl == 1 && un == 0);
    $finish;
  end
endmodule
//// PROBE output_reactive
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] bus = 4'b0011; bit res = 0, scan = 0;
  checker mutex (logic [3:0] sig, event clock, output bit failure);
    assert property (@clock $onehot0(sig)) failure = 1'b0; else failure = 1'b1;
  endchecker
  mutex check_bus(bus, posedge clk, res);
  always @(posedge clk) scan <= res;
  // tick 5: res becomes 1 in the Reactive region, after the always block captured the old 0
  // tick 15: scan captures the res of the previous edge
  initial begin
    #7 chk("17.3.checker-output-reactive-assign-res", res == 1);
    chk("17.3.checker-output-reactive-assign-scan-old", scan == 0);
    #10 chk("17.3.checker-output-reactive-assign-scan-next", scan == 1);
    $finish;
  end
endmodule
//// PROBE always_ff_sampled
module t;
  bit clk = 0; bit b = 0; bit z0;
  checker cs(logic b, event clk, output bit z);
    always_ff @clk z <= b;
  endchecker
  cs c(b, posedge clk, z0);
  initial begin
    #5 clk = 1; b = 1;
    #1 chk("17.5.always_ff-uses-sampled-values", z0 == 0);
    #4 clk = 0;
    #5 clk = 1;
    #1 chk("17.5.always_ff-uses-sampled-values-next", z0 == 1);
    $finish;
  end
endmodule
//// PROBE always_comb_current
module t;
  bit b = 0, v0;
  checker cc(logic b, output bit v);
    always_comb v = b;
  endchecker
  cc c(b, v0);
  initial begin
    #1 b = 1;
    #1 chk("17.5.checker-always-comb-latch-current-values", v0 == 1);
    #1 b = 0;
    #1 chk("17.5.checker-always-comb-latch-current-values-fall", v0 == 0);
    $finish;
  end
endmodule
//// PROBE final_per_instance
// LOG 17.5.checker-final-per-instance-1 FIN 1
// LOG 17.5.checker-final-per-instance-2 FIN 2
module t;
  checker cf(int id, logic a);
    final $display("FIN %0d", id);
  endchecker
  cf c1(1, 1'b1);
  cf c2(2, 1'b0);
  initial #10 $finish;
endmodule
//// PROBE free_toggle
module t;
  bit clk = 0; always #5 clk = ~clk; bit o;
  checker ct(event clk, output bit q);
    rand bit a = 1'b0;
    always_ff @clk a <= !a;
    assign q = a;
  endchecker
  ct c(posedge clk, o);
  // initialised to 0, flipped at every edge: 1 after 5, 0 after 15, 1 after 25
  initial begin
    #1 chk("17.7.free-variable-initial", o == 0);
    #5 chk("17.7.free-variable-nonblocking-assign-1", o == 1);
    #10 chk("17.7.free-variable-nonblocking-assign-2", o == 0);
    #10 chk("17.7.free-variable-nonblocking-assign-3", o == 1);
    $finish;
  end
endmodule
//// PROBE const_free
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] i1, i2, i3;
  checker cc(event clk, output logic [3:0] o1, o2);
    rand const bit [3:0] k = 4'd5;
    rand const bit [3:0] u;
    always_ff @clk begin o1 <= k; o2 <= u; end
  endchecker
  cc c(posedge clk, i1, i2);
  initial begin
    #6 i3 = i2;
    #50 chk("17.7.const-free-initialized-keeps-value", i1 == 5);
    chk("17.7.const-free-uninitialized-keeps-value", i2 == i3);
    $finish;
  end
endmodule
//// PROBE free_random
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit s0, s1;
  checker cf(event clk, output bit saw0, saw1);
    rand bit r;
    always_ff @clk begin if (r) saw1 <= 1; else saw0 <= 1; end
  endchecker
  cf c(posedge clk, s0, s1);
  initial begin #400 chk("17.7.2.free-variable-randomized-each-step", s0 && s1); $finish; end
endmodule
//// PROBE package_checker
package p;
  checker pc(logic x, event clk, output bit bad);
    assert property (@clk x) bad = 1'b0; else bad = 1'b1;
  endchecker
endpackage
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, bad;
  p::pc u(a, posedge clk, bad);
  initial begin #12 chk("17.2.checker-in-package", bad == 1); $finish; end
endmodule
//// PROBE unit_checker
checker uc(logic x, event clk, output bit bad);
  assert property (@clk x) bad = 1'b0; else bad = 1'b1;
endchecker
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, bad;
  uc u(a, posedge clk, bad);
  initial begin #12 chk("17.2.checker-in-compilation-unit", bad == 1); $finish; end
endmodule
//// PROBE generate_checker
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, bad;
  if (1) begin : g
    checker gc(logic x, event clk, output bit bad);
      assert property (@clk x) bad = 1'b0; else bad = 1'b1;
    endchecker
    gc u(a, posedge clk, bad);
  end
  initial begin #12 chk("17.2.checker-in-generate-block", bad == 1); $finish; end
endmodule
//// PROBE inferred_default_context
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, rst = 0; int f = 0;
  default clocking @(posedge clk); endclocking
  default disable iff rst;
  checker cdis(logic sig, event clock = $inferred_clock, logic reset = $inferred_disable);
    a1: assert property (@clock disable iff (reset) sig) else f++;
  endchecker
  cdis u(a);
  // inferred clock = posedge clk (default clocking), inferred disable = rst; same trace as inherit_defaults
  initial begin #20 rst = 1; #20 rst = 0; #20 chk("17.4.inferred-clock-and-disable-from-scope", f == 4); $finish; end
endmodule
//// PROBE inferred_always_proc
module t;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk; always #7 clk2 = ~clk2;
  bit a = 0; int f = 0;
  default clocking @(posedge clk2); endclocking
  checker cic(logic sig, event clock = $inferred_clock);
    a1: assert property (@clock sig) else f++;
  endchecker
  always @(posedge clk) begin
    if (1) cic u(a);
  end
  // the always procedure's clock (posedge clk), not the default clocking, is inferred
  initial begin #32 chk("17.4.inferred-clock-from-always-procedure", f == 3); $finish; end
endmodule
//// PROBE covergroup_in_checker
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit active = 0;
  checker my_check(logic clk, active);
    bit active_d1 = 1'b0;
    always_ff @(posedge clk) begin
      active_d1 <= active;
    end
    covergroup cg_active @(posedge clk);
      cp_active : coverpoint active { bins idle = { 1'b0 }; bins active = { 1'b1 }; }
      cp_active_d1 : coverpoint active_d1 { bins idle = { 1'b0 }; bins active = { 1'b1 }; }
      option.per_instance = 1;
    endgroup
    cg_active cg_active_1 = new();
    // 23.6: hierarchical references into a checker are not permitted: the check is made inside it
    final chk("17.6.covergroup-in-checker", cg_active_1.get_inst_coverage() == 100.0);
  endchecker
  my_check u(clk, active);
  always @(negedge clk) active = !active;
  initial begin #100 $finish; end
endmodule
//// PROBE covergroup_sample_from_sequence
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit vld_1 = 1, vld_2 = 1; bit [3:0] opcode = 4'd5;
  checker op_test (logic clk, vld_1, vld_2, logic [3:0] opcode);
    bit [3:0] opcode_d1;
    always_ff @(posedge clk) opcode_d1 <= opcode;
    covergroup cg_op;
      cp_op : coverpoint opcode_d1;
    endgroup: cg_op
    cg_op cg_op_1 = new();
    sequence op_accept;
      @(posedge clk) vld_1 ##1 (vld_2, cg_op_1.sample());
    endsequence
    cover property (op_accept);
    final chk("17.6.covergroup-sample-from-sequence", cg_op_1.get_inst_coverage() > 0.0);
  endchecker
  op_test u(clk, vld_1, vld_2, opcode);
  initial begin #100 $finish; end
endmodule
//// PROBE complex_example1
// LOG 17.9.example1-window-open-covered window_open covered
// LOG 17.9.example1-window-covered ^window covered
// LOG 17.9.example1-violation-reported ERRMSG1
module t;
  typedef enum { cover_none, cover_all } coverage_level;
  checker assert_window1 (
    logic test_expr, untyped start_event, untyped end_event,
    event clock = $inferred_clock, logic reset = $inferred_disable,
    string error_msg = "violation", coverage_level clevel = cover_all);
    default clocking @clock; endclocking
    default disable iff reset;
    bit window = 1'b0, next_window = 1'b1;
    always_comb begin
      if (reset || window && end_event) next_window = 1'b0;
      else if (!window && start_event) next_window = 1'b1;
      else next_window = window;
    end
    always_ff @clock window <= next_window;
    property p_window;
      start_event && !window |=> test_expr[+] ##0 end_event;
    endproperty
    a_window: assert property (p_window) else $error(error_msg);
    generate if (clevel != cover_none) begin : cover_b
      cover_window_open: cover property (start_event && !window) $display("window_open covered");
      cover_window: cover property (start_event && !window ##1 (!end_event && window) [*] ##1 end_event && window)
        $display("window covered");
    end : cover_b
    endgenerate
  endchecker : assert_window1
  bit clk = 0; always #5 clk = ~clk;
  default clocking @(posedge clk); endclocking
  bit x = 1, s = 0, e = 0;
  assert_window1 w(x, s, e, , , "ERRMSG1");
  // tick k at 5+10k: k1 start (x=1), k2 x=1, k3 end (x=1): the window closes without violation;
  // k5 start, k6 x=0 before the end: the assertion fails once
  initial begin
    #10 s = 1; #10 s = 0;
    #10 e = 1; #10 e = 0;
    #10 s = 1; #10 s = 0; x = 0;
    #10 x = 1; e = 1;
    #20 $finish;
  end
endmodule
//// PROBE instance_array
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int f = 0;
  checker c(logic x, event ck);
    assert property (@ck x) else f++;
  endchecker
  c arr[2](a, posedge clk);
  // ticks 5 and 15 fail in both elements of the array
  initial begin #22 chk("17.3.checker-instance-array", f == 4); $finish; end
endmodule
//// PROBE nested_output
module t;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] x = 3; bit y = 0;
  checker inner(logic [3:0] v, event ck, output bit hit);
    assert property (@ck v == 4'd4) hit = 1; else hit = 0;
  endchecker
  checker outer(logic [3:0] w, event ck, output bit h2);
    bit hh;
    inner i1(w + 4'd1, ck, hh);
    always_comb h2 = hh;
  endchecker
  outer o(x, posedge clk, y);
  // the actual of inner is the expression w + 1; its output reaches the module through two levels
  initial begin
    #12 chk("17.3.checker-nested-output-pass", y == 1);
    x = 4; #10 chk("17.3.checker-nested-output-fail", y == 0);
    $finish;
  end
endmodule
//// PROBE scheduling_triggered
module t;
  bit clk = 0; always #5 clk = ~clk; bit x = 1; bit a0;
  checker sc(event ck, logic x, output bit a);
    sequence s; @(posedge clk) x ##1 !x; endsequence
    always_ff @ck a <= s.triggered;
  endchecker
  sc c(posedge clk, x, a0);
  // x is 1 at tick 5 and 0 at tick 15: s ends at tick 15; the Re-NBA update of a lands in that time step
  initial begin
    #10 x = 0;
    #1 chk("17.7.3.checker-scheduling-before", a0 == 0);
    #5 chk("17.7.3.checker-scheduling-triggered", a0 == 1);
    $finish;
  end
endmodule
//// PROBE assume_free
module t;
  bit clk = 0; always #5 clk = ~clk; bit seen0, seen1;
  checker cr(event clk, output bit s0, s1);
    rand bit r;
    m1: assume property (@clk r == 1'b1);
    always_ff @clk begin if (r) s1 <= 1; else s0 <= 1; end
  endchecker
  cr c(posedge clk, seen0, seen1);
  // the assume set {m1} constrains the free variable r: it is 1 whenever the assumption is solved
  initial begin #400 chk("17.7.2.assume-based-randomization", seen1 && !seen0); $finish; end
endmodule
