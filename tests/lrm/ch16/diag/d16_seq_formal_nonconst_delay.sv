// EXPECT-ERROR: 16.8: an untyped formal used as a cycle delay needs an elaboration-time constant actual
module t; bit clk, a, b; int n;
  sequence s(x); a ##x b; endsequence
  assert property (@(posedge clk) s(n));
endmodule
