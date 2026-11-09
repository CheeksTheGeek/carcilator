interface i; logic a, b; modport m(input a); endinterface
module c(i.m x); initial x.a = 1; endmodule
module t; i ii(); c u(ii); endmodule
