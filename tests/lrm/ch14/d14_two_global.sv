// EXPECT-ERROR: 14.14: two global clocking in one module
module t; bit clk;
 global clocking a @(clk); endclocking
 global clocking b @(clk); endclocking endmodule
