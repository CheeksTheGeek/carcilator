// EXPECT-ERROR: 16.5.1: a clocking-block input with an explicit zero or non-1step skew is illegal in an assertion
module t; bit clk, a;
  clocking cb @(posedge clk); input #0 a; endclocking
  assert property (@(posedge clk) cb.a);
endmodule
