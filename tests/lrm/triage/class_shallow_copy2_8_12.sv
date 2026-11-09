// LRM 8.12: new obj copies the properties (nested objects are shared, not copied), keeps the run-time class of obj, runs no constructor.
module t;
  class Inner; int v = 1; endclass
  class Base;
    int x; Inner in; int ctors;
    function new(); ctors++; endfunction
    virtual function int who(); return 1; endfunction
  endclass
  class Der extends Base;
    int y;
    virtual function int who(); return 2; endfunction
  endclass
  Base b, c; Der d;
  initial begin
    d = new; d.x = 7; d.y = 9; d.in = new;
    b = d;
    c = new b;
    if (c.who() == 2) $display("PASS 8.12-runtime-class"); else $display("FAIL 8.12-runtime-class");
    if (c.x == 7 && c.ctors == 1) $display("PASS 8.12-props-no-ctor"); else $display("FAIL 8.12-props-no-ctor x=%0d ctors=%0d", c.x, c.ctors);
    c.in.v = 5;
    if (d.in.v == 5 && c.in == d.in && c != b) $display("PASS 8.12-shallow"); else $display("FAIL 8.12-shallow");
    begin Der e; $cast(e, c); if (e.y == 9) $display("PASS 8.12-derived-prop"); else $display("FAIL 8.12-derived-prop"); end
    $finish;
  end
endmodule
