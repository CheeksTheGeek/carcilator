// EXPECT-ERROR: 14.12: default clocking must name a clocking block
module t; bit clk; int x;
 default clocking x; endmodule
