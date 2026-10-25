// One module body instantiated at different depths and under different parents: each instance
// reaches `t.g`, `t.x0.v` and its enclosing `wrap.v` by its own route.
module sub;
  initial begin
    #1;
    $display("%m t.g=%0d t.x0.v=%0d", t.g, t.x0.v);
  end
endmodule
module mid;
  sub s();
endmodule
module wrap;
  int v = 5;
  mid m();
  initial begin
    #2;
    $display("%m wrap.v=%0d", wrap.v);
  end
endmodule
module x;
  int v = 7;
endmodule
module t;
  int g = 99;
  wrap w();
  sub direct();
  x x0();
endmodule
