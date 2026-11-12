// EXPECT-ERROR: 16.6: an assertion expression shall not have side effects
module t; bit clk; int i;
  assert property (@(posedge clk) (i++) > 0);
endmodule
