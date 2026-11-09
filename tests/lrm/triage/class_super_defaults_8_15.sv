// LRM 8.15 / 8.7: an implicit super.new() passes the base constructor's default arguments; extends Base(5) supplies explicit ones.
module t;
  class Opt; int x; function new(int y = 1); x = y; endfunction endclass
  class NoNew extends Opt; endclass
  class NewNoSuper extends Opt; int z; function new(); z = 4; endfunction endclass
  class Ext5 extends Opt(5); endclass
  class Ext5New extends Opt(6); int m; function new(int d = 42); m = d; endfunction endclass
  NoNew a; NewNoSuper b; Ext5 c; Ext5New d;
  initial begin
    a = new; b = new; c = new; d = new(37);
    if (a.x == 1) $display("PASS 8.15-implicit-no-ctor"); else $display("FAIL 8.15-implicit-no-ctor %0d", a.x);
    if (b.x == 1 && b.z == 4) $display("PASS 8.15-implicit-with-ctor"); else $display("FAIL 8.15-implicit-with-ctor %0d", b.x);
    if (c.x == 5) $display("PASS 8.7-extends-args"); else $display("FAIL 8.7-extends-args %0d", c.x);
    if (d.x == 6 && d.m == 37) $display("PASS 8.7-extends-args-ctor"); else $display("FAIL 8.7-extends-args-ctor %0d %0d", d.x, d.m);
    $finish;
  end
endmodule
