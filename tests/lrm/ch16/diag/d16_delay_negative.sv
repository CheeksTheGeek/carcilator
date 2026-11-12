// EXPECT-ERROR: 16.7: a cycle delay shall not be negative
module t; bit clk, a, b; localparam int N = -1;
  assert property (@(posedge clk) a |-> ##N b);
endmodule
