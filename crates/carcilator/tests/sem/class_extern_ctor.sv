// An `extern` constructor's out-of-block body is the class constructor, also for `super.new` and
// a derived class that overrides it.
class B;
  string n;
  int k;
  extern function new(string name = "", int k = 7);
endclass
function B::new(string name = "", int k = 7);
  n = name;
  this.k = k;
endfunction
class D extends B;
  int extra;
  function new(string name = "");
    super.new(name, 9);
    extra = 3;
  endfunction
endclass
class F extends B;
  function new();
    super.new("f");       // k takes its default
  endfunction
endclass
class E extends B;       // no constructor: the base one runs with its default arguments
endclass
module t;
  B b;
  D d;
  E e;
  F f;
  initial begin
    b = new("b");
    d = new("d");
    e = new;
    f = new;
    if (b.n != "b" || b.k != 7) begin $display("FAIL base %s %0d", b.n, b.k); $stop; end
    if (d.n != "d" || d.k != 9 || d.extra != 3) begin $display("FAIL derived"); $stop; end
    if (e.n != "" || e.k != 7) begin $display("FAIL implicit %s %0d", e.n, e.k); $stop; end
    if (f.n != "f" || f.k != 7) begin $display("FAIL partial %s %0d", f.n, f.k); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
