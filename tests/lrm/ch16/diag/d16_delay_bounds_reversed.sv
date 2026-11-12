// EXPECT-ERROR: 16.7: the second bound of a cycle delay range shall not be less than the first
module t; bit clk, a, b;
  assert property (@(posedge clk) a |-> ##[3:1] b);
endmodule
