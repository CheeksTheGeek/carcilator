// EXPECT-ERROR: 17.7.1: a checker variable may not be assigned in an initial procedure
checker c(logic a); bit v; initial v = 1'b0; endchecker
module t; endmodule
