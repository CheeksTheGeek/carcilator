// EXPECT-ERROR: 14.16: regular intra-assignment delay in a synchronous drive
module t; bit clk; logic d;
 clocking cb @(posedge clk); output d; endclocking
 initial cb.d <= #4 1; endmodule
