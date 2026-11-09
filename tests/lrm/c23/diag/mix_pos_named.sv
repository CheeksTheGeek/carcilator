module m(input a, input b); endmodule
module t; wire w; m u(w, .b(w)); endmodule
