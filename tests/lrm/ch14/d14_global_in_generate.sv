// EXPECT-ERROR: 14.14: global clocking in a generate block
module t; bit clk;
 if (1) begin : g global clocking a @(clk); endclocking end endmodule
