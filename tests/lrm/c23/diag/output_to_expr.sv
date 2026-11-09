module m(output o); assign o = 1; endmodule
module t; wire a, b; m u(a & b); endmodule
