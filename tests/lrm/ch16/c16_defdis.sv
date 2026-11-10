// LRM 16.15: default disable iff with general conditions, its scope, and an explicit disable iff.
// clk posedges at 5, 15, 25, ...; `a` is 0 so the assertion `a` fails at every enabled tick.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE negated_and_compare
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0, rst_n = 1; int cyc = 0; int f1 = 0, f2 = 0, f3 = 0;
  always @(posedge clk) cyc <= cyc + 1;
  default clocking @(posedge clk); endclocking
  default disable iff (!rst_n);
  assert property (a) else f1++;
  // rst_n low during 20..40: ticks 25 and 35 are disabled; the failures are ticks 5, 15, 45, 55
  initial begin #20 rst_n = 0; #20 rst_n = 1; #20 chk("16.15.default-disable-iff-negated", f1 == 4); $finish; end
endmodule
//// PROBE compare_const
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0; int cyc = 0; int f = 0;
  always @(posedge clk) cyc <= cyc + 1;
  default clocking @(posedge clk); endclocking
  default disable iff (cyc < 3);
  assert property (a) else f++;
  // the condition reads current values (16.12), i.e. cyc after the nonblocking update of the tick: 1, 2 at
  // ticks 5, 15 (disabled), 3 at tick 25 (enabled): ticks 25, 35, 45, 55 fail
  initial begin #60 chk("16.15.default-disable-iff-compare", f == 4); $finish; end
endmodule
//// PROBE scope_is_the_module
module with_default;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, rst = 1; int f = 0;
  default clocking @(posedge clk); endclocking
  default disable iff rst;
  assert property (a) else f++;
endmodule
module without_default;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, rst = 1; int f = 0;
  default clocking @(posedge clk); endclocking
  assert property (a) else f++;
endmodule
module t;
  with_default w(); without_default wo();
  // the declaration of the first module does not apply to the second
  initial begin #60 chk("16.15.default-disable-iff-scope-is-the-module", w.f == 0 && wo.f == 6); $finish; end
endmodule
//// PROBE explicit_overrides
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0, rst = 1; int f = 0, g = 0;
  default clocking @(posedge clk); endclocking
  default disable iff rst;
  assert property (disable iff (1'b0) a) else f++;
  assert property (a) else g++;
  initial begin #60 chk("16.15.explicit-disable-iff-overrides-default", f == 6 && g == 0); $finish; end
endmodule
