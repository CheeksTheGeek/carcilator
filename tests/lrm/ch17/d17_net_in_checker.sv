// EXPECT-ERROR: 17.7: nets shall not be declared in a checker body
checker c(logic a); wire w = a; endchecker
module t; endmodule
