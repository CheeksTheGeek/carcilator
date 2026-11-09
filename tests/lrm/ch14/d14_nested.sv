// EXPECT-ERROR: 14.7: nested clocking blocks
module t; bit clk;
 clocking a @(posedge clk); clocking b @(posedge clk); endclocking endclocking endmodule
