// EXPECT-ERROR: 16.14: an action block shall not contain a concurrent assertion
module t; bit clk, a, b;
  assert property (@(posedge clk) a) else assert property (@(posedge clk) b);
endmodule
