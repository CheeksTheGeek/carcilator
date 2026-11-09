// EXPECT-ERROR: 19.6.1: binsof of an unknown bin
module t; bit [3:0] a, b; covergroup cg; ca: coverpoint a { bins x = {1}; } cb: coverpoint b; cr: cross ca, cb { bins z = binsof(ca.nosuch); } endgroup endmodule
