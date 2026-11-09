interface i; logic x = 1; endinterface
module c(interface p); initial begin #1 $display("g=%b", p.x); end endmodule
module t; i ii(); c u(ii); initial #2 $finish; endmodule
