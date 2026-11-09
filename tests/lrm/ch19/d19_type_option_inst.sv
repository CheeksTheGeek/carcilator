// EXPECT-ERROR: 19.7: type_option members are constants: assigning from a non-constant is illegal
module t; int n; bit [3:0] v; covergroup cg; type_option.weight = n; coverpoint v; endgroup endmodule
