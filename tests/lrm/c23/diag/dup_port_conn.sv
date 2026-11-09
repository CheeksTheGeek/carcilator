module m(input a); endmodule
module t; wire w; m u(.a(w), .a(w)); endmodule
