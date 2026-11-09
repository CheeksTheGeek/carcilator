package a; int x = 4; endpackage
package b; import a::*; export a::*; int d = x; endpackage
module t; import b::*; initial begin $display("x=%0d", x); #1 $finish; end endmodule
