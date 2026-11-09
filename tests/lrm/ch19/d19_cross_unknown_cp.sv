// EXPECT-ERROR: 19.6: cross of an undeclared coverpoint
module t; bit [3:0] v; covergroup cg; coverpoint v; x: cross v, nosuch; endgroup endmodule
