module m(input a); endmodule
module t; m u(.*); initial #1 $finish; endmodule
