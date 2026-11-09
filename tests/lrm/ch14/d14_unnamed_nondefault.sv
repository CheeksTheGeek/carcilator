// EXPECT-ERROR: 14.3: only default clocking blocks may be unnamed
module t; bit clk;
 clocking @(posedge clk); endclocking endmodule
