// EXPECT-ERROR: 16.9.3: number_of_ticks of $past shall be 1 or greater
module t; bit clk, a;
  assert property (@(posedge clk) $past(a, 0) |-> a);
endmodule
