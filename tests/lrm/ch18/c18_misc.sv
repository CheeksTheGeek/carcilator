// LRM 18.6-18.11: randomize() corner rules (no random variables, checker form, argument lists, randc mode)
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE no_rand_vars
module t;
  class C; int x = 3; endclass
  class D; int y = 5; constraint c { y == 5; } endclass
  class E; int y = 5; constraint c { y == 6; } endclass
  C c = new; D d = new; E e = new;
  initial begin
    chk("18.6.1.no-rand-variables-returns-1", c.randomize() == 1 && c.x == 3);
    chk("18.6.1.state-variable-constraint-satisfied-returns-1", d.randomize() == 1);
    chk("18.6.1.state-variable-constraint-violated-returns-0", e.randomize() == 0 && e.y == 5);
    $finish;
  end
endmodule
//// PROBE null_checker
module t;
  class C; rand int x; int lim = 10; constraint c { x < 100; } endclass
  C o = new; int r; int lim = 10;
  initial begin
    o.x = 50;
    chk("18.11.1.null-argument-checks-without-changing", o.randomize(null) == 1 && o.x == 50);
    o.x = 150;
    chk("18.11.1.null-argument-violated-returns-0", o.randomize(null) == 0 && o.x == 150);
    o.x = 5;
    r = o.randomize(null) with { x < local::lim; };
    chk("18.11.1.null-with-inline-satisfied", r == 1 && o.x == 5);
    r = o.randomize(null) with { x > 7; };
    chk("18.11.1.null-with-inline-violated", r == 0 && o.x == 5);
    $finish;
  end
endmodule
//// PROBE randc_mode
module t;
  class C; randc bit [1:0] v; endclass
  C o = new; int seen[4]; int ok = 1;
  initial begin
    o.v.rand_mode(0);
    o.v = 2;
    for (int i = 0; i < 6; i++) begin void'(o.randomize()); if (o.v != 2) ok = 0; end
    chk("18.8.randc-rand-mode-off-holds-value", ok);
    o.v.rand_mode(1);
    for (int i = 0; i < 4; i++) begin void'(o.randomize()); seen[o.v]++; end
    chk("18.4.randc-covers-all-values-per-cycle", seen[0] == 1 && seen[1] == 1 && seen[2] == 1 && seen[3] == 1);
    $finish;
  end
endmodule
//// PROBE global_randc
module t;
  class In; randc bit [1:0] r; rand bit [1:0] n; endclass
  class Out; rand In i; function new(); i = new; endfunction constraint c { i.n != i.r; } endclass
  Out o = new; int ok = 1;
  initial begin
    for (int k = 0; k < 20; k++) begin if (!o.randomize()) ok = 0; else if (o.i.n == o.i.r) ok = 0; end
    chk("18.5.9.randc-in-contained-object-with-global-constraint", ok);
    $finish;
  end
endmodule
