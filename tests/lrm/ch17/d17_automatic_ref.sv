// EXPECT-ERROR: 17.2: checkers shall not reference automatic variables of the enclosing scope
module t; bit clk; function void f(); automatic bit v; endfunction
 checker c(logic a); endchecker endmodule
