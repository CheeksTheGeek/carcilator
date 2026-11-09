// EXPECT-ERROR: 17.2: an input checker formal shall not be modified
checker c(logic a, event clk); always_ff @clk a <= 1; endchecker
module t; endmodule
