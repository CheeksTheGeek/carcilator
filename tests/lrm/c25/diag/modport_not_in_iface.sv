interface i; logic a; modport m(input a); endinterface
module c(i.nosuch x); endmodule
module t; i ii(); c u(ii); endmodule
