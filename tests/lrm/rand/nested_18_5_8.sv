// LRM 18.5.8: constraints of an object and of the rand objects it holds form one system.
module t;
  class Inner;
    rand int unsigned v;
    int unsigned lim = 100;            // state of the inner object: read through its own `this`
    constraint ci { v < lim; }
  endclass
  class Mid;
    rand Inner a, b;                   // two objects of one class
    rand bit [7:0] m;
    function new; a = new; b = new; endfunction
    constraint cm { a.v < b.v; m == a.v + 1; }
  endclass
  class Top;
    rand Mid mid;
    rand Inner none;                   // null: not part of the system
    rand int unsigned y;
    int pre, post;
    function new; mid = new; endfunction
    constraint ct { mid.b.v == 50; y == mid.a.v + mid.b.v; }
  endclass
  class Base; rand int unsigned q; endclass
  class Derived extends Base; constraint cd { q == 9; } endclass
  class Holder; rand Base h; function new; h = Derived'(new); endfunction constraint c { h.q != 1; } endclass
  Top o = new; Holder hd = new;
  initial begin
    int bad = 0;
    repeat (30) begin
      if (!o.randomize()) bad++;
      else if (o.mid.b.v != 50 || o.mid.a.v >= 50 || o.y != o.mid.a.v + 50 || o.mid.m != 8'(o.mid.a.v + 1)
               || o.mid.a.v >= 100) bad++;
    end
    o.mid.b.lim = 20;                  // contradicts mid.b.v == 50: the whole system fails
    if (o.randomize()) bad++;
    o.mid.b.lim = 100;
    o.mid.a.v.rand_mode(0);
    o.mid.a.v = 7;
    repeat (10) if (!o.randomize() || o.mid.a.v != 7 || o.y != 57) bad++;
    repeat (3) if (!hd.randomize() || hd.h.q != 9) bad++;   // a derived object keeps its own constraints
    if (bad == 0) $display("PASS 18.5.8-nested"); else $display("FAIL 18.5.8-nested bad=%0d", bad);
    $finish;
  end
endmodule
