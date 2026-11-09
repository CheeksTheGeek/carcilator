// EXPECT-ERROR: 19.5: illegal_bins on a covergroup must name a bin that is not also in ignore list (duplicate bin names)
module t; bit [3:0] v; covergroup cg; coverpoint v { bins a = {1}; bins a = {2}; } endgroup endmodule
