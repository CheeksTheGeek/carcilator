// EXPECT-ERROR: 16.5.1: a clocking input sampled with other than #1step is illegal in an assertion
module t; bit clk, a;
  clocking cb @(posedge clk); input #2 a; endclocking
  assert property (@(posedge clk) cb.a);
endmodule
