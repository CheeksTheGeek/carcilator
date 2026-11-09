// EXPECT-ERROR: 17.3: checker instantiation inside fork-join is illegal
checker c(logic a); endchecker
module t; bit a; initial fork c i(a); join endmodule
