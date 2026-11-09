// EXPECT-ERROR: 17.7.1: only nonblocking assignments in checker always_ff
checker c(logic a, event clk); bit z; always_ff @clk z = a; endchecker
module t; endmodule
