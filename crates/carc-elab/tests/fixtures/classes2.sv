virtual class Shape;
  pure virtual function int area(int k);
  virtual function string name(); return "shape"; endfunction
endclass
class Sq extends Shape;
  int s;
  function new(int s_); s = s_; endfunction
  virtual function int area(int k); return s*s*k; endfunction
endclass
class Ptr#(type T = int);
  T v;
  function T get(); return v; endfunction
endclass
module t;
  Shape sh; Sq q;
  Ptr#(int) pi;
  initial begin
    q = new(3);
    sh = q;
    if (sh) $display("%0d %s", sh.area(2), sh.name());
    q = null; if (!$cast(q, sh)) $display("bad"); else $display("cast %0d", q.s);
    pi = new; pi.v = 4; $display("%0d", pi.get());
    $finish;
  end
endmodule
