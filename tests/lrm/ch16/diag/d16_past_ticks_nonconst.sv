// EXPECT-ERROR: 16.9.3: number_of_ticks of $past shall be an elaboration-time constant
module t; bit clk, a; int n = 2;
  assert property (@(posedge clk) $past(a, n) |-> a);
endmodule
