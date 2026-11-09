// EXPECT-ERROR: 17.7.1: hierarchical reference to a checker variable in an assignment is illegal
checker c(logic a); bit v; endchecker
module t; bit x; c u(x); always @(x) u.v = 1; endmodule
