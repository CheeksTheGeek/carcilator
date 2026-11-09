// LRM 18.5.11 / 18.8 / 18.9: a `static` constraint block and a `static rand` member belong to the
// class, so constraint_mode / rand_mode of one instance changes it for all instances, and the
// value of a static random member is shared.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  class C;
    static rand bit [3:0] sx;
    rand bit [3:0] dy;
    static constraint sc { dy != 4'd0; }
    constraint c { sx inside {[4'd2:4'd5]}; }
  endclass
  C a = new, b = new; bit ok = 1; int n = 0; bit [3:0] saved;
  initial begin
    chk("18.9.static-constraint-mode-initial", a.sc.constraint_mode() == 1 && b.sc.constraint_mode() == 1);
    a.sc.constraint_mode(0);
    chk("18.9.static-constraint-mode-shared", b.sc.constraint_mode() == 0);
    a.sc.constraint_mode(1);
    for (int i = 0; i < 40; i++) begin void'(a.randomize()); if (C::sx < 2 || C::sx > 5 || a.dy == 0) ok = 0; end
    chk("18.8.static-rand-solved-with-constraints", ok);
    chk("18.8.static-rand-value-shared", a.sx == b.sx);
    chk("18.8.static-rand_mode-initial", a.sx.rand_mode() == 1);
    a.sx.rand_mode(0);
    chk("18.8.static-rand_mode-shared", b.sx.rand_mode() == 0 && b.dy.rand_mode() == 1);
    saved = C::sx; ok = 1;
    for (int i = 0; i < 30; i++) begin void'(b.randomize()); if (C::sx != saved) ok = 0; end
    chk("18.8.static-rand_mode-off-keeps-value", ok);
    b.sx.rand_mode(1);
    chk("18.8.static-rand_mode-reenabled-through-other-instance", a.sx.rand_mode() == 1);
    a.rand_mode(0);
    chk("18.8.object-rand_mode-covers-static", b.sx.rand_mode() == 0 && b.dy.rand_mode() == 1);
    $finish;
  end
endmodule
