module m(input a); endmodule
module t; wire w; m u(.nosuch(w)); endmodule
