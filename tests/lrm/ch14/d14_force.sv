// EXPECT-ERROR: 14.16: force of a clockvar
module t; bit clk; logic d;
 clocking cb @(posedge clk); output d; endclocking
 initial force cb.d = 1; endmodule
