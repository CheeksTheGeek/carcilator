// EXPECT-ERROR: 14.14: $global_clock with no effective global clocking
module t; bit clk;
 always @($global_clock) ; endmodule
