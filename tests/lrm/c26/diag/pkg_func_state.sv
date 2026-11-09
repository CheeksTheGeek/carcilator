package a; int n = 0; function automatic int inc(); n++; return n; endfunction endpackage
module t; initial begin void'(a::inc()); $display("n=%0d", a::inc()); #1 $finish; end endmodule
