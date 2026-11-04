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
class E extends B;
endclass
module t;
  B b;
  D d;
  E e;
  initial begin
    b = new("b");
    d = new("d");
    e = new("e", 5);
    if (b.n != "b" || b.k != 7) begin $display("FAIL base %s %0d", b.n, b.k); $stop; end
    if (d.n != "d" || d.k != 9 || d.extra != 3) begin $display("FAIL derived"); $stop; end
    if (e.n != "e" || e.k != 5) begin $display("FAIL implicit"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
