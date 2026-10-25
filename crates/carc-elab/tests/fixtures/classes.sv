// Classes: fields, constructors, inheritance, virtual dispatch, statics, handles.
class A;
  int x;
  static int cnt = 10;
  function new(int v);
    x = v;
    cnt++;
  endfunction
  virtual function int get();
    return x;
  endfunction
  function int base_only();
    return 7;
  endfunction
  static function int total();
    return cnt;
  endfunction
endclass

class B extends A;
  int y = 5;
  function new(int v);
    super.new(v);
    y = y + v * 2;
  endfunction
  virtual function int get();
    return x + 100 + this.y;
  endfunction
  function int viaimp();
    return get() + base_only();
  endfunction
  function int sup();
    return super.get() + y;
  endfunction
endclass

class C extends B;
  function new();
    super.new(1);
  endfunction
  virtual function int get();
    return 1000;
  endfunction
endclass

class Plain;
  int a = 3;
  bit [7:0] b = 8'hAB;
  string s = "hi";
endclass

package pk;
  class P;
    int v;
    function new(int q = 9);
      v = q;
    endfunction
  endclass
endpackage

module t;
  A a;
  B b;
  C c;
  Plain p;
  pk::P pp;
  initial begin
    b = new(3);
    a = b;
    $display("%0d %0d %0d", a.get(), b.sup(), A::cnt);
    $display("%0d %0d", b.viaimp(), A::total());
    c = new;
    a = c;
    $display("%0d %0d %0d", a.get(), c.sup(), c.viaimp());
    if (a == null) $display("null"); else $display("not null");
    a = null;
    if (a == null) $display("null"); else $display("not null");
    if (a != b) $display("differ");
    a = b;
    if (a == b) $display("same");
    p = new;
    $display("%0d %h %s", p.a, p.b, p.s);
    p.a = 42;
    $display("%0d", p.a);
    pp = new;
    $display("%0d", pp.v);
    pp = new(4);
    $display("%0d", pp.v);
    $finish;
  end
endmodule
