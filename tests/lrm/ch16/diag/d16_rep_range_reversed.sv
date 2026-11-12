// EXPECT-ERROR: 16.9.2: the repetition range max shall not be less than min
module t; bit clk, a;
  assert property (@(posedge clk) a[*3:1]);
endmodule
