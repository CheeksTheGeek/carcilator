// EXPECT-ERROR: 17.7.1: blocking assignment to a free checker variable is illegal
checker c(logic a, b); rand bit y; always_comb y = a & b; endchecker
module t; endmodule
