// EXPECT-ERROR: 14.12: a default clocking does not extend into instantiated modules
module sub; initial ##2; endmodule
module t; bit clk; default clocking cb @(posedge clk); endclocking sub s(); endmodule
