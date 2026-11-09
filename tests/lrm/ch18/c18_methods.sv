// LRM 18.6-18.11: randomization methods, inline constraints, rand_mode, constraint_mode, dynamic modification
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE return_value
module t;
  class C; rand bit [3:0] x; constraint c { x > 4'd5; } endclass
  C o = new; int ok1, ok2; bit [3:0] prev0;
  initial begin
    ok1 = o.randomize();
    chk("18.6.1.randomize-returns-1-on-success", ok1 == 1);
    prev0 = o.x;
    ok2 = o.randomize() with { x < 4'd3; };
    chk("18.6.1.randomize-returns-0-on-failure", ok2 == 0);
    chk("18.6.1.failure-leaves-values-unchanged", o.x == prev0);
    $finish;
  end
endmodule
//// PROBE pre_post
module t;
  class C; rand bit [3:0] x; int order[$]; int px, qx;
    function void pre_randomize(); order.push_back(1); px = x; endfunction
    function void post_randomize(); order.push_back(2); qx = x; endfunction
  endclass
  C o = new;
  initial begin
    void'(o.randomize());
    chk("18.6.2.pre-then-post-order", o.order.size() == 2 && o.order[0] == 1 && o.order[1] == 2);
    chk("18.6.2.post-sees-new-value", o.qx == o.x);
    $finish;
  end
endmodule
//// PROBE post_not_on_fail
module t;
  class C; rand bit [3:0] x; int posts = 0, pres = 0; constraint c { x > 4'd5; x < 4'd3; }
    function void pre_randomize(); pres++; endfunction
    function void post_randomize(); posts++; endfunction endclass
  C o = new; int r;
  initial begin
    r = o.randomize();
    chk("18.6.2.pre-called-even-if-fail", o.pres == 1);
    chk("18.6.2.post-not-called-on-fail", o.posts == 0 && r == 0);
    $finish;
  end
endmodule
//// PROBE hooks_inherit
module t;
  class B; rand bit [3:0] x; int nb = 0; function void pre_randomize(); nb++; endfunction endclass
  class D extends B; int nd = 0; function void pre_randomize(); super.pre_randomize(); nd++; endfunction endclass
  D o = new;
  initial begin
    void'(o.randomize());
    chk("18.6.2.pre-randomize-super-call", o.nb == 1 && o.nd == 1);
    $finish;
  end
endmodule
//// PROBE hooks_nested
module t;
  class Inner; rand bit [1:0] v; int pre = 0, post = 0;
    function void pre_randomize(); pre++; endfunction
    function void post_randomize(); post++; endfunction endclass
  class Outer; rand Inner i; function new(); i = new; endfunction endclass
  Outer o = new;
  initial begin
    void'(o.randomize());
    chk("18.6.2.nested-object-hooks-called", o.i.pre == 1 && o.i.post == 1);
    $finish;
  end
endmodule
//// PROBE post_modifies
module t;
  class C; rand bit [3:0] x; bit [3:0] twice; function void post_randomize(); twice = x * 2; endfunction endclass
  C o = new;
  initial begin
    void'(o.randomize());
    chk("18.6.2.post-randomize-computes-derived", o.twice == 4'(o.x * 2));
    $finish;
  end
endmodule
//// PROBE check_mode
module t;
  class C; rand bit [3:0] x; constraint c { x < 4'd8; } endclass
  C o = new; int r1, r2;
  initial begin
    o.x = 4'd3; r1 = o.randomize(null);
    o.x = 4'd12; r2 = o.randomize(null);
    chk("18.6.3.randomize-null-checks-satisfied", r1 == 1);
    chk("18.6.3.randomize-null-detects-violation", r2 == 0);
    chk("18.6.3.randomize-null-leaves-values", o.x == 4'd12);
    $finish;
  end
endmodule
//// PROBE inline_with
module t;
  class C; rand bit [7:0] x, y; constraint c { x < 8'd100; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      void'(o.randomize() with { x > 8'd50; y == x + 1; });
      if (!(o.x > 50 && o.x < 100 && o.y == 8'(o.x + 1))) ok = 0;
    end
    chk("18.7.inline-with-adds-to-class-constraints", ok);
    $finish;
  end
endmodule
//// PROBE inline_local
module t;
  class C; rand bit [7:0] x; endclass
  C o = new; bit [7:0] x = 8'd33; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin void'(o.randomize() with { x == local::x; }); if (o.x != 33) ok = 0; end
    chk("18.7.local-scope-in-inline-constraint", ok);
    $finish;
  end
endmodule
//// PROBE inline_scope_default
module t;
  class C; rand bit [7:0] x; endclass
  C o = new; bit [7:0] lim = 8'd10; int ok = 1;
  initial begin
    for (int i = 0; i < 40; i++) begin void'(o.randomize() with { x < local::lim; }); if (o.x >= 10) ok = 0; end
    chk("18.7.local-qualifier-reads-caller-variable", ok);
    $finish;
  end
endmodule
//// PROBE inline_in_method
module t;
  class C; rand bit [7:0] x; bit [7:0] y = 8'd44;
    function int go(); return randomize() with { x == y; }; endfunction endclass
  C o = new;
  initial begin
    void'(o.go());
    chk("18.7.inline-in-class-method-names-resolve-to-class", o.x == 44);
    $finish;
  end
endmodule
//// PROBE rand_mode_off
module t;
  class C; rand bit [3:0] x, y; endclass
  C o = new; int ok = 1; bit [3:0] fx;
  initial begin
    void'(o.randomize()); fx = o.x;
    o.x.rand_mode(0);
    for (int i = 0; i < 50; i++) begin void'(o.randomize()); if (o.x != fx) ok = 0; end
    chk("18.8.rand_mode-off-variable-not-randomized", ok);
    o.x.rand_mode(1);
    ok = 0;
    for (int i = 0; i < 50; i++) begin void'(o.randomize()); if (o.x != fx) ok = 1; end
    chk("18.8.rand_mode-on-again", ok);
    $finish;
  end
endmodule
//// PROBE rand_mode_read
module t;
  class C; rand bit [3:0] x; endclass
  C o = new; int m0, m1;
  initial begin
    m0 = o.x.rand_mode();
    o.x.rand_mode(0);
    m1 = o.x.rand_mode();
    chk("18.8.rand_mode-getter", m0 == 1 && m1 == 0);
    $finish;
  end
endmodule
//// PROBE rand_mode_object
module t;
  class C; rand bit [3:0] x, y; endclass
  C o = new; int ok = 1; bit [3:0] fx, fy;
  initial begin
    void'(o.randomize()); fx = o.x; fy = o.y;
    o.rand_mode(0);
    for (int i = 0; i < 30; i++) begin void'(o.randomize()); if (o.x != fx || o.y != fy) ok = 0; end
    chk("18.8.rand_mode-object-off-all-members", ok);
    o.rand_mode(1);
    chk("18.8.rand_mode-object-on-getter", o.x.rand_mode() == 1 && o.y.rand_mode() == 1);
    $finish;
  end
endmodule
//// PROBE rand_mode_array_elem
module t;
  class C; rand bit [3:0] a[4]; endclass
  C o = new; int ok = 1; bit [3:0] f1;
  initial begin
    void'(o.randomize()); f1 = o.a[1];
    o.a[1].rand_mode(0);
    for (int i = 0; i < 40; i++) begin void'(o.randomize()); if (o.a[1] != f1) ok = 0; end
    chk("18.8.rand_mode-array-element", ok);
    $finish;
  end
endmodule
//// PROBE rand_mode_constraint_inactive
module t;
  class C; rand bit [3:0] x; constraint c { x == 4'd9; } endclass
  C o = new; int ok = 1;
  initial begin
    o.x = 4'd2; o.x.rand_mode(0);
    ok = o.randomize();
    chk("18.8.inactive-var-acts-as-state-in-constraint", ok == 0 && o.x == 4'd2);
    $finish;
  end
endmodule
//// PROBE rand_mode_inactive_ok
module t;
  class C; rand bit [3:0] x; constraint c { x == 4'd9; } endclass
  C o = new; int ok;
  initial begin
    o.x = 4'd9; o.x.rand_mode(0);
    ok = o.randomize();
    chk("18.8.inactive-var-state-satisfies", ok == 1 && o.x == 4'd9);
    $finish;
  end
endmodule
//// PROBE constraint_mode_off
module t;
  class C; rand bit [3:0] x; constraint c { x == 4'd9; } endclass
  C o = new; int n9 = 0;
  initial begin
    o.c.constraint_mode(0);
    for (int i = 0; i < 200; i++) begin void'(o.randomize()); if (o.x == 9) n9++; end
    chk("18.9.constraint_mode-off", n9 < 40);
    o.c.constraint_mode(1);
    void'(o.randomize());
    chk("18.9.constraint_mode-on-again", o.x == 9);
    chk("18.9.constraint_mode-getter", o.c.constraint_mode() == 1);
    $finish;
  end
endmodule
//// PROBE constraint_mode_all
module t;
  class C; rand bit [3:0] x, y; constraint c1 { x == 4'd1; } constraint c2 { y == 4'd2; } endclass
  C o = new; int nx = 0, ny = 0;
  initial begin
    o.constraint_mode(0);
    for (int i = 0; i < 200; i++) begin void'(o.randomize()); if (o.x == 1) nx++; if (o.y == 2) ny++; end
    chk("18.9.constraint_mode-object-all-off", nx < 40 && ny < 40);
    o.constraint_mode(1);
    void'(o.randomize());
    chk("18.9.constraint_mode-object-all-on", o.x == 1 && o.y == 2);
    $finish;
  end
endmodule
//// PROBE constraint_mode_one_of_two
module t;
  class C; rand bit [3:0] x; constraint c1 { x > 4'd8; } constraint c2 { x < 4'd5; } endclass
  C o = new; int ok = 1;
  initial begin
    o.c2.constraint_mode(0);
    for (int i = 0; i < 50; i++) begin void'(o.randomize()); if (o.x <= 8) ok = 0; end
    chk("18.9.constraint_mode-one-block-off", ok);
    $finish;
  end
endmodule
//// PROBE dynamic_if
module t;
  class C; rand bit [3:0] x; bit [1:0] mode = 0;
    constraint c { if (mode == 0) x < 4; else if (mode == 1) x > 12; else x == 8; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 40; i++) begin void'(o.randomize()); if (o.x >= 4) ok = 0; end
    o.mode = 1;
    for (int i = 0; i < 40; i++) begin void'(o.randomize()); if (o.x <= 12) ok = 0; end
    o.mode = 2;
    void'(o.randomize()); if (o.x != 8) ok = 0;
    chk("18.10.constraint-follows-state-variable", ok);
    $finish;
  end
endmodule
//// PROBE inline_var_list
module t;
  class C; rand bit [3:0] x, y; endclass
  C o = new; int ok = 1; bit [3:0] fy;
  initial begin
    o.y = 4'd7;
    for (int i = 0; i < 50; i++) begin void'(o.randomize(x)); if (o.y != 7) ok = 0; end
    chk("18.11.randomize-arg-list-only-listed-random", ok);
    $finish;
  end
endmodule
//// PROBE inline_var_nonrand
module t;
  class C; bit [3:0] s; endclass
  C o = new; int vary = 0, r; bit [3:0] prev;
  initial begin
    for (int i = 0; i < 50; i++) begin prev = o.s; r = o.randomize(s); if (o.s != prev) vary++; end
    chk("18.11.randomize-arg-makes-nonrand-var-random", r == 1 && vary > 25);
    $finish;
  end
endmodule
//// PROBE inline_var_with
module t;
  class C; rand bit [3:0] x; bit [3:0] s; endclass
  C o = new; int ok = 1; bit [3:0] fx;
  initial begin
    void'(o.randomize()); fx = o.x;
    for (int i = 0; i < 30; i++) begin void'(o.randomize(s) with { s > 4'd9; }); if (o.s <= 9 || o.x != fx) ok = 0; end
    chk("18.11.randomize-arg-with-constraint", ok);
    $finish;
  end
endmodule
//// PROBE inline_ignores_mode
module t;
  class C; rand bit [3:0] x; endclass
  C o = new; int vary = 0; bit [3:0] prev;
  initial begin
    o.x.rand_mode(0);
    for (int i = 0; i < 50; i++) begin prev = o.x; void'(o.randomize(x)); if (o.x != prev) vary++; end
    chk("18.11.randomize-arg-overrides-rand_mode-off", vary > 25);
    $finish;
  end
endmodule
//// PROBE std_randomize
module t;
  int a, b; bit [7:0] c; int ok = 1, r;
  initial begin
    for (int i = 0; i < 50; i++) begin
      r = std::randomize(a, c);
      if (r != 1) ok = 0;
    end
    chk("18.12.std-randomize-succeeds", ok);
    r = std::randomize(a) with { a inside {[5:7]}; };
    chk("18.12.std-randomize-with", r == 1 && a >= 5 && a <= 7);
    $finish;
  end
endmodule
//// PROBE std_randomize_constrained
module t;
  bit [7:0] x, y; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      void'(std::randomize(x, y) with { x < y; x > 8'd100; });
      if (!(x < y && x > 100)) ok = 0;
    end
    chk("18.12.std-randomize-multi-var-constraint", ok);
    $finish;
  end
endmodule
//// PROBE std_randomize_scope_local
module t;
  int lim = 10; bit [7:0] v; int ok = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin void'(std::randomize(v) with { v < lim; }); if (v >= 10) ok = 0; end
    chk("18.12.1.scope-variables-in-with-constraint", ok);
    $finish;
  end
endmodule
//// PROBE std_randomize_check
module t;
  bit [7:0] v; int r1, r2;
  initial begin
    v = 5; r1 = std::randomize(v) with { v < 10; };
    chk("18.12.std-randomize-ok-range", r1 == 1 && v < 10);
    r2 = std::randomize(v) with { v < 3; v > 5; };
    chk("18.12.std-randomize-infeasible-returns-0", r2 == 0);
    $finish;
  end
endmodule
//// PROBE std_randomize_nonrand_struct_fail
module t;
  int r;
  initial begin r = std::randomize(); chk("18.12.std-randomize-empty-list-is-check", r == 1); $finish; end
endmodule
