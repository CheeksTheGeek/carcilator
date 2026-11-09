interface i; logic [3:0] v; modport m(input .lo(v[1:0])); endinterface
module c(i.m x); initial begin #1 $display("lo=%b", x.lo); end endmodule
module t; i ii(); c u(ii); initial begin ii.v = 4'b1110; #2 $finish; end endmodule
