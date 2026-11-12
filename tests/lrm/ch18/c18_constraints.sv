// LRM 18.5: constraint blocks
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE inside_set
module t;
  class C; rand bit [7:0] x, y, z; int lo = 10, hi = 20;
    constraint c { x inside {3, 5, [10:12], [200:255]}; !(y inside {[0:250]}); z inside {[lo:hi]}; } endclass
  C o = new; int ok = 1, oky = 1, okz = 1; bit s3, s5, s11, shi;
  initial begin
    for (int i = 0; i < 600; i++) begin
      void'(o.randomize());
      if (!(o.x == 3 || o.x == 5 || (o.x >= 10 && o.x <= 12) || o.x >= 200)) ok = 0;
      if (o.y < 251) oky = 0;
      if (o.z < 10 || o.z > 20) okz = 0;
      if (o.x == 3) s3 = 1; if (o.x == 5) s5 = 1; if (o.x == 11) s11 = 1; if (o.x >= 200) shi = 1;
    end
    chk("18.5.3.inside-set-and-ranges", ok);
    chk("18.5.3.not-inside", oky);
    chk("18.5.3.inside-with-state-variable-bounds", okz);
    chk("18.5.3.inside-all-items-reachable", s3 && s5 && s11 && shi);
    $finish;
  end
endmodule
//// PROBE inside_dollar
module t;
  class C; rand bit [7:0] x, y; constraint c { x inside {[200:$]}; y inside {[$:3]}; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (o.x < 200 || o.y > 3) ok = 0; end
    chk("18.5.3.inside-dollar-open-range", ok);
    $finish;
  end
endmodule
//// PROBE dist_weights
module t;
  class C; rand int x; constraint c { x dist { 0 := 1, 1 := 3 }; } endclass
  C o = new; int n0 = 0, n1 = 0;
  initial begin
    for (int i = 0; i < 4000; i++) begin void'(o.randomize()); if (o.x == 0) n0++; else if (o.x == 1) n1++; end
    chk("18.5.4.dist-only-listed-values", n0 + n1 == 4000);
    chk("18.5.4.dist-eq-weights", n1 > 2800 && n1 < 3200);
    $finish;
  end
endmodule
//// PROBE dist_range_weights
module t;
  class C; rand int x; constraint c { x dist { [0:3] :/ 40, 100 := 60 }; } endclass
  C o = new; int low = 0, hund = 0, other = 0, cnt[4];
  initial begin
    for (int i = 0; i < 4000; i++) begin
      void'(o.randomize());
      if (o.x >= 0 && o.x <= 3) begin low++; cnt[o.x]++; end else if (o.x == 100) hund++; else other++;
    end
    chk("18.5.4.dist-range-total-weight", other == 0 && low > 1400 && low < 1800);       // :/ spreads 40 over the range
    chk("18.5.4.dist-eq-vs-slash", hund > 2200 && hund < 2600);
    chk("18.5.4.dist-range-uniform-within", cnt[0] > 300 && cnt[1] > 300 && cnt[2] > 300 && cnt[3] > 300);
    $finish;
  end
endmodule
//// PROBE dist_range_eq
module t;
  class C; rand int x; constraint c { x dist { [0:1] := 1, 5 := 1 }; } endclass     // := gives each value in the range the weight
  C o = new; int n5 = 0;
  initial begin
    for (int i = 0; i < 3000; i++) begin void'(o.randomize()); if (o.x == 5) n5++; end
    chk("18.5.4.dist-range-eq-per-value", n5 > 850 && n5 < 1150);                        // 5 has 1 of 3 shares
    $finish;
  end
endmodule
//// PROBE dist_with_constraint
module t;
  class C; rand int x; constraint c { x dist { 0 := 1, 1 := 1, 2 := 8 }; x != 2; } endclass
  C o = new; int n0 = 0, n1 = 0, nb = 0;
  initial begin
    for (int i = 0; i < 2000; i++) begin void'(o.randomize()); if (o.x == 0) n0++; else if (o.x == 1) n1++; else nb++; end
    chk("18.5.4.dist-with-other-constraint", nb == 0 && n0 > 800 && n1 > 800);
    $finish;
  end
endmodule
//// PROBE uniqueness
module t;
  class C; rand bit [3:0] a[6]; constraint c { unique { a }; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      void'(o.randomize());
      for (int j = 0; j < 6; j++) for (int k = j + 1; k < 6; k++) if (o.a[j] == o.a[k]) ok = 0;
    end
    chk("18.5.5.unique-array", ok);
    $finish;
  end
endmodule
//// PROBE unique_list
module t;
  class C; rand bit [1:0] x, y, z; constraint c { unique { x, y, z }; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (o.x == o.y || o.x == o.z || o.y == o.z) ok = 0; end
    chk("18.5.5.unique-scalar-list", ok);
    $finish;
  end
endmodule
//// PROBE implication
module t;
  class C; rand bit s; rand bit [3:0] x; constraint c { s -> x == 4'd9; } endclass
  C o = new; int ok = 1, nz = 0, n1 = 0, n0 = 0;
  int cnt[16];
  // LRM 18.5.9: "all combinations of legal values have the same probability". {s,x} has 17 legal combinations
  // ({1,9} and {0,0..15}), so with 3400 draws each is expected 200 times (sigma = sqrt(3400 * 1/17 * 16/17) = 13.7).
  // The antecedent false leaves x free (18.5.5, "unconstrained"): every x shows up with s == 0, each about 200 times
  // (bounds: expectation +-6 sigma, a false failure has probability below 1e-8); {1,9} is drawn 200 +- 82 times.
  initial begin
    for (int i = 0; i < 3400; i++) begin
      void'(o.randomize());
      if (o.s && o.x != 9) ok = 0;
      if (o.s) n1++; else begin n0++; cnt[o.x]++; end
      if (!o.s && o.x != 9) nz++;
    end
    chk("18.5.6.implication-holds", ok);
    begin
      automatic int free_ok = (n1 >= 118 && n1 <= 282) && (nz >= 2918 && nz <= 3082);   // automatic: a static initializer would run before time 0 (LRM 6.21)
      for (int v = 0; v < 16; v++) if (cnt[v] < 118 || cnt[v] > 282) free_ok = 0;
      chk("18.5.6.implication-antecedent-false-free", free_ok);
    end
    $finish;
  end
endmodule
//// PROBE implication_bidirectional
module t;
  class C; rand bit s; rand bit [3:0] x; constraint c { (x == 4'd5) -> s; s == 0; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 200; i++) begin void'(o.randomize()); if (o.x == 5) ok = 0; end
    chk("18.5.6.implication-is-bidirectional-for-solver", ok);        // s == 0 forces x != 5
    $finish;
  end
endmodule
//// PROBE if_else
module t;
  class C; rand bit [3:0] x; rand bit m; constraint c { if (m) x < 4; else x > 11; } endclass
  C o = new; int ok = 1, nm = 0;
  initial begin
    for (int i = 0; i < 300; i++) begin void'(o.randomize()); if (o.m) begin nm++; if (o.x >= 4) ok = 0; end else if (o.x <= 11) ok = 0; end
    chk("18.5.7.if-else-constraint", ok);
    chk("18.5.7.if-else-both-branches-taken", nm > 80 && nm < 220);
    $finish;
  end
endmodule
//// PROBE if_else_chain
module t;
  class C; rand bit [1:0] k; rand bit [7:0] x;
    constraint c { if (k == 0) x == 1; else if (k == 1) x == 2; else if (k == 2) x == 3; else x == 4; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 200; i++) begin void'(o.randomize()); if (o.x != o.k + 1) ok = 0; end
    chk("18.5.7.if-else-if-chain", ok);
    $finish;
  end
endmodule
//// PROBE foreach
module t;
  class C; rand bit [7:0] a[5]; constraint c { foreach (a[i]) a[i] == i * 10; } endclass
  C o = new; int ok = 1;
  initial begin
    void'(o.randomize());
    for (int i = 0; i < 5; i++) if (o.a[i] != i * 10) ok = 0;
    chk("18.5.8.1.foreach-constraint", ok);
    $finish;
  end
endmodule
//// PROBE foreach_adjacent
module t;
  class C; rand bit [3:0] a[8]; constraint c { foreach (a[i]) if (i > 0) a[i] > a[i-1]; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 50; n++) begin void'(o.randomize()); for (int i = 1; i < 8; i++) if (o.a[i] <= o.a[i-1]) ok = 0; end
    chk("18.5.8.1.foreach-index-arithmetic", ok);
    $finish;
  end
endmodule
//// PROBE foreach_dynamic
module t;
  class C; rand bit [7:0] d[]; constraint c { d.size() == 4; foreach (d[i]) d[i] == 8'(i + 1); } endclass
  C o = new;
  initial begin
    void'(o.randomize());
    chk("18.5.8.1.foreach-dynamic-array", o.d.size() == 4 && o.d[0] == 1 && o.d[3] == 4);
    $finish;
  end
endmodule
//// PROBE foreach_2d
module t;
  class C; rand bit [3:0] m[3][3]; constraint c { foreach (m[i, j]) m[i][j] == (i == j ? 4'd1 : 4'd0); } endclass
  C o = new; int ok = 1;
  initial begin
    void'(o.randomize());
    for (int i = 0; i < 3; i++) for (int j = 0; j < 3; j++) if (o.m[i][j] != (i == j)) ok = 0;
    chk("18.5.8.1.foreach-multidimensional", ok);
    $finish;
  end
endmodule
//// PROBE reduction
module t;
  class C; rand bit [3:0] a[4]; constraint c { a.sum() with (int'(item)) == 20; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 50; n++) begin void'(o.randomize()); if (int'(o.a[0]) + o.a[1] + o.a[2] + o.a[3] != 20) ok = 0; end
    chk("18.5.8.2.array-reduction-sum", ok);
    $finish;
  end
endmodule
//// PROBE global_constraint
module t;
  class Inner; rand bit [3:0] v; endclass
  class Outer; rand Inner i; rand bit [3:0] w; constraint c { w == i.v + 1; i.v < 5; } function new(); i = new; endfunction endclass
  Outer o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 100; n++) begin void'(o.randomize()); if (o.w != o.i.v + 1 || o.i.v >= 5) ok = 0; end
    chk("18.5.9.global-constraint-across-objects", ok);
    $finish;
  end
endmodule
//// PROBE solve_before
module t;
  class C; rand bit s; rand bit [1:0] d; constraint c { s -> d == 0; solve s before d; } endclass
  C o = new; int ns = 0;
  initial begin
    for (int i = 0; i < 4000; i++) begin void'(o.randomize()); if (o.s) ns++; end
    chk("18.5.10.solve-before-distribution", ns > 1800 && ns < 2200);          // s is uniform: ~50% (without solve-before ~20%)
    $finish;
  end
endmodule
//// PROBE no_solve_before
module t;
  class C; rand bit s; rand bit [1:0] d; constraint c { s -> d == 0; } endclass
  C o = new; int ns = 0;
  initial begin
    for (int i = 0; i < 4000; i++) begin void'(o.randomize()); if (o.s) ns++; end
    chk("18.5.10.no-solve-before-joint-uniform", ns > 600 && ns < 1000);       // 1 of 5 solutions has s == 1 => 20%
    $finish;
  end
endmodule
//// PROBE static_constraint
module t;
  class C; rand bit [3:0] x; static constraint c { x == 4'd3; } endclass
  C a = new, b = new; int ok = 1; int n = 0;
  initial begin
    void'(a.randomize()); if (a.x != 3) ok = 0;
    a.c.constraint_mode(0);                                   // static: turns the block off for all instances
    for (int i = 0; i < 100; i++) begin void'(b.randomize()); if (b.x != 3) n++; end
    chk("18.5.11.static-constraint-mode-shared", n > 50);
    $finish;
  end
endmodule
//// PROBE function_in_constraint
module t;
  class C; rand bit [7:0] x, y;
    function automatic bit [7:0] dbl(bit [7:0] v); return v * 2; endfunction
    constraint c { y == dbl(x); x < 100; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (o.y != 8'(o.x * 2) || o.x >= 100) ok = 0; end
    chk("18.5.12.function-call-in-constraint", ok);
    $finish;
  end
endmodule
//// PROBE function_state_var
module t;
  class C; rand bit [7:0] x; bit [7:0] lim = 8'd50;
    function automatic bit [7:0] limit(); return lim; endfunction
    constraint c { x < limit(); } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (o.x >= 50) ok = 0; end
    chk("18.5.12.function-no-args-in-constraint", ok);
    $finish;
  end
endmodule
//// PROBE guards
module t;
  class Node; rand bit [3:0] v; Node next; endclass
  class C; rand Node n; rand bit [3:0] x;
    constraint c { n != null -> n.v > 5; n != null && n.next != null -> x == 4'd2; } endclass
  C o = new; int ok;
  initial begin
    o.n = null;
    ok = o.randomize();
    chk("18.5.13.guard-prevents-null-dereference", ok == 1);
    $finish;
  end
endmodule
//// PROBE guard_value
module t;
  class Node; rand bit [3:0] v; endclass
  class C; rand Node n; constraint c { n != null -> n.v > 5; } function new(); n = new; endfunction endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (o.n.v <= 5) ok = 0; end
    chk("18.5.13.guard-true-applies-constraint", ok);
    $finish;
  end
endmodule
//// PROBE soft_basic
module t;
  class C; rand bit [3:0] x; constraint c1 { soft x == 4'd3; } endclass
  C o = new; int n3 = 0;
  initial begin
    for (int i = 0; i < 50; i++) begin void'(o.randomize()); if (o.x == 3) n3++; end
    chk("18.5.14.soft-satisfied-when-feasible", n3 == 50);
    $finish;
  end
endmodule
//// PROBE soft_discarded
module t;
  class C; rand bit [3:0] x; constraint c1 { soft x == 4'd3; x > 7; } endclass
  C o = new; int ok = 1, r = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin r &= o.randomize(); if (o.x <= 7) ok = 0; end
    chk("18.5.14.soft-discarded-on-conflict", ok && r);
    $finish;
  end
endmodule
//// PROBE soft_priority
module t;
  class B; rand bit [3:0] x; constraint cb { soft x == 4'd2; } endclass
  class D extends B; constraint cd { soft x == 4'd5; } endclass
  D o = new; int n5 = 0;
  initial begin
    for (int i = 0; i < 30; i++) begin void'(o.randomize()); if (o.x == 5) n5++; end
    chk("18.5.14.1.soft-derived-class-higher-priority", n5 == 30);
    $finish;
  end
endmodule
//// PROBE soft_priority_order
module t;
  class C; rand bit [3:0] x; constraint c1 { soft x == 4'd2; } constraint c2 { soft x == 4'd9; } endclass
  C o = new; int n9 = 0;
  initial begin
    for (int i = 0; i < 30; i++) begin void'(o.randomize()); if (o.x == 9) n9++; end
    chk("18.5.14.1.soft-later-constraint-higher-priority", n9 == 30);
    $finish;
  end
endmodule
//// PROBE soft_inline
module t;
  class C; rand bit [3:0] x; constraint c1 { soft x == 4'd3; } endclass
  C o = new; int n7 = 0;
  initial begin
    for (int i = 0; i < 30; i++) begin void'(o.randomize() with { x == 4'd7; }); if (o.x == 7) n7++; end
    chk("18.5.14.1.soft-vs-inline-hard", n7 == 30);
    $finish;
  end
endmodule
//// PROBE soft_disable
module t;
  class C; rand bit [3:0] x, y; constraint c1 { soft x > 4'd10; } constraint c2 { x < 4'd5 || y == 0; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 30; i++) begin void'(o.randomize() with { y != 0; }); if (o.x >= 5) ok = 0; end
    chk("18.5.14.2.soft-conflict-with-disjunction", ok);
    $finish;
  end
endmodule
//// PROBE disable_soft
module t;
  class C; rand bit [3:0] x; constraint c1 { soft x == 4'd3; } endclass
  C o = new; int n3 = 0;
  initial begin
    for (int i = 0; i < 400; i++) begin void'(o.randomize() with { disable soft x; }); if (o.x == 3) n3++; end
    chk("18.5.14.2.disable-soft", n3 < 100);
    $finish;
  end
endmodule
//// PROBE inheritance
module t;
  class B; rand bit [3:0] x; constraint c { x < 4'd4; } endclass
  class D extends B; constraint d { x > 4'd1; } endclass
  D o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (!(o.x > 1 && o.x < 4)) ok = 0; end
    chk("18.5.2.constraint-inheritance-both-apply", ok);
    $finish;
  end
endmodule
//// PROBE override
module t;
  class B; rand bit [3:0] x; constraint c { x < 4'd4; } endclass
  class D extends B; constraint c { x > 4'd10; } endclass
  D o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (!(o.x > 10)) ok = 0; end
    chk("18.5.2.same-name-constraint-overrides", ok);
    $finish;
  end
endmodule
//// PROBE extern_constraint
module t;
  class C; rand bit [3:0] x; extern constraint c; endclass
  constraint C::c { x == 4'd6; }
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin void'(o.randomize()); if (o.x != 6) ok = 0; end
    chk("18.5.1.explicit-external-constraint", ok);
    $finish;
  end
endmodule
//// PROBE implicit_extern
module t;
  class C; rand bit [3:0] x; constraint c; endclass
  constraint C::c { x == 4'd7; }
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin void'(o.randomize()); if (o.x != 7) ok = 0; end
    chk("18.5.1.implicit-external-constraint", ok);
    $finish;
  end
endmodule
//// PROBE pure_constraint
module t;
  virtual class B; rand bit [3:0] x; pure constraint c; endclass
  class D extends B; constraint c { x == 4'd9; } endclass
  D o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin void'(o.randomize()); if (o.x != 9) ok = 0; end
    chk("18.5.2.pure-constraint-implemented", ok);
    $finish;
  end
endmodule
//// PROBE expr_ops
module t;
  class C; rand bit [7:0] a, b, c; rand bit [3:0] s;
    constraint k { a + b == 8'd100; c == (a ^ b); s == a[3:0] + 4'd1; a > 8'd10; b > 8'd10; (a & 8'h0F) != 0; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 200; i++) begin
      void'(o.randomize());
      if (8'(o.a + o.b) != 100 || o.c != (o.a ^ o.b) || o.s != 4'(o.a[3:0] + 1) || o.a <= 10 || o.b <= 10 || (o.a & 15) == 0) ok = 0;
    end
    chk("18.5.expression-operators-in-constraints", ok);
    $finish;
  end
endmodule
//// PROBE mult_and_shifts
module t;
  class C; rand bit [15:0] x; constraint c { x * 3 == 16'd300; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 10; i++) begin void'(o.randomize()); if (o.x * 3 != 16'd300) ok = 0; end
    chk("18.5.arithmetic-multiplication", ok);
    $finish;
  end
endmodule
//// PROBE modulo_div
module t;
  class C; rand bit [7:0] x; constraint c { x % 7 == 3; x / 5 == 4; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 10; i++) begin void'(o.randomize()); if (o.x % 7 != 3 || o.x / 5 != 4) ok = 0; end
    chk("18.5.arithmetic-div-mod", ok);
    $finish;
  end
endmodule
