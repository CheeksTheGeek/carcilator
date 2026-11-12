// EXPECT-ERROR: 16.8: cyclic instantiation of named sequences is an error
module t; bit clk, a, b;
  sequence s1; a ##1 s2; endsequence
  sequence s2; b ##1 s1; endsequence
  assert property (@(posedge clk) s1);
endmodule
