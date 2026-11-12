// EXPECT-ERROR: 16.6: a chandle shall not appear in an assertion expression
module t; bit clk; chandle h;
  assert property (@(posedge clk) h == null);
endmodule
