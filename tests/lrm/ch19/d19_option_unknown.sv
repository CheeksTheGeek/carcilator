// EXPECT-ERROR: 19.7: unknown covergroup option name
module t; bit [3:0] v; covergroup cg; option.nosuch = 1; coverpoint v; endgroup endmodule
