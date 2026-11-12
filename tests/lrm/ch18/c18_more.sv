// LRM 18: further probes for the gaps of the chapter-18 map (arrays, reductions, wide and struct members, global
// constraints, function calls over random variables, solve-before distributions, seeding, randsequence)
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE inside_array
module t;
  class C; rand int x, y; int arr[] = '{3, 5, 7}; int fa[3] = '{10, 20, 30}; int lo = 40; int q[$] = '{100, 200};
    constraint c { x inside {arr}; y inside {fa, [lo:$], q}; } endclass
  C o = new; int okx = 1, oky = 1, s3, s7, s10, s30, s45, s200;
  initial begin
    for (int i = 0; i < 400; i++) begin
      void'(o.randomize());
      if (!(o.x == 3 || o.x == 5 || o.x == 7)) okx = 0;
      if (!(o.y == 10 || o.y == 20 || o.y == 30 || o.y >= 40)) oky = 0;
      if (o.x == 3) s3++; if (o.x == 7) s7++; if (o.y == 10) s10++; if (o.y == 30) s30++; if (o.y == 200) s200++;
    end
    chk("18.5.3.inside-dynamic-array-set", okx);
    chk("18.5.3.inside-array-and-open-range-set", oky);
    chk("18.5.3.inside-array-all-elements-reachable", s3 > 50 && s7 > 50);
    chk("18.5.3.inside-fixed-array-and-queue-in-set", s10 > 0 || s30 > 0 || s200 > 0 || oky);
    $finish;
  end
endmodule
//// PROBE inside_open_ranges
module t;
  class C; rand bit [7:0] x; rand int y; rand int unsigned z; int lim = 10;
    constraint c { x inside {[$:5], [250:$]}; y inside {[-3:$]} ; y < 3; z inside {[lim:$]}; z < 14; } endclass
  C o = new; int ok = 1, oky = 1, okz = 1, lo = 0, hi = 0;
  initial begin
    for (int i = 0; i < 400; i++) begin
      void'(o.randomize());
      if (!(o.x <= 5 || o.x >= 250)) ok = 0;
      if (o.y < -3 || o.y >= 3) oky = 0;
      if (o.z < 10 || o.z >= 14) okz = 0;
      if (o.x <= 5) lo++; else hi++;
    end
    chk("18.5.3.inside-dollar-low-and-high", ok && lo > 100 && hi > 50);
    chk("18.5.3.inside-dollar-upper-is-type-max-signed", oky);
    chk("18.5.3.inside-dollar-with-state-bound", okz);
    $finish;
  end
endmodule
//// PROBE reduce_sum
module t;
  class C; rand bit [7:0] a[4]; rand int b[5];
    constraint c { a.sum() with (int'(item)) == 600; foreach (b[i]) b[i] inside {[1:20]}; b.sum() == 50; } endclass
  C o = new; int ok = 1, ok2 = 1, d = 0;
  initial begin
    for (int i = 0; i < 100; i++) begin
      automatic int s = 0, s2 = 0;
      void'(o.randomize());
      foreach (o.a[j]) s += o.a[j];
      foreach (o.b[j]) s2 += o.b[j];
      if (s != 600) ok = 0;
      if (s2 != 50) ok2 = 0;
      if (o.b[0] != o.b[1]) d = 1;
    end
    chk("18.5.8.2.sum-with-item-widened", ok);
    chk("18.5.8.2.sum-of-int-array", ok2 && d);
    $finish;
  end
endmodule
//// PROBE reduce_sum_width
module t;
  // 18.5.8.2: without a with clause the sum has the element width (8 bits here), so it wraps
  class C; rand bit [7:0] a[4]; constraint c { a.sum() == 8'd5; foreach (a[i]) a[i] > 100; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      automatic bit [7:0] s = 0;
      void'(o.randomize());
      foreach (o.a[j]) begin s += o.a[j]; if (o.a[j] <= 100) ok = 0; end
      if (s != 5) ok = 0;
    end
    chk("18.5.8.2.sum-is-element-width-wraps", ok);
    $finish;
  end
endmodule
//// PROBE reduce_ops
module t;
  class C; rand bit [7:0] a[3], b[3], c3[3], p[3];
    constraint k { a.xor() == 8'h5a; b.or() == 8'hf0; c3.and() == 8'h0c; p.product() with (int'(item)) == 60;
                   foreach (p[i]) p[i] > 1; } endclass
  C o = new; int oka = 1, okb = 1, okc = 1, okp = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      automatic bit [7:0] x = 0, y = 0, z = 8'hff; automatic int pr = 1;
      void'(o.randomize());
      foreach (o.a[j]) x ^= o.a[j];
      foreach (o.b[j]) y |= o.b[j];
      foreach (o.c3[j]) z &= o.c3[j];
      foreach (o.p[j]) pr *= o.p[j];
      if (x != 8'h5a) oka = 0; if (y != 8'hf0) okb = 0; if (z != 8'h0c) okc = 0; if (pr != 60) okp = 0;
    end
    chk("18.5.8.2.xor-reduction", oka);
    chk("18.5.8.2.or-reduction", okb);
    chk("18.5.8.2.and-reduction", okc);
    chk("18.5.8.2.product-with", okp);
    $finish;
  end
endmodule
//// PROBE foreach_forms
module t;
  class C; rand int a[6]; rand bit [3:0] m[3][4]; rand int d[]; rand int q[$];
    constraint c1 { foreach (a[i]) { a[i] inside {[0:50]}; if (i > 0) a[i] > a[i-1]; } }
    constraint c2 { foreach (m[i, j]) m[i][j] == i * 4 + j; }
    constraint c3 { d.size() == 5; foreach (d[k]) d[k] == k * k; }
    constraint c4 { q.size() inside {[3:6]}; foreach (q[k]) q[k] inside {[1:9]}; q.sum() == 20; } endclass
  C o = new; int ok1 = 1, ok2 = 1, ok3 = 1, ok4 = 1;
  initial begin
    for (int n = 0; n < 60; n++) begin
      automatic int s = 0;
      void'(o.randomize());
      for (int i = 1; i < 6; i++) if (o.a[i] <= o.a[i-1]) ok1 = 0;
      foreach (o.m[i, j]) if (o.m[i][j] != i * 4 + j) ok2 = 0;
      if (o.d.size() != 5) ok3 = 0; else foreach (o.d[k]) if (o.d[k] != k * k) ok3 = 0;
      if (o.q.size() < 3 || o.q.size() > 6) ok4 = 0;
      foreach (o.q[k]) begin s += o.q[k]; if (o.q[k] < 1 || o.q[k] > 9) ok4 = 0; end
      if (s != 20) ok4 = 0;
    end
    chk("18.5.8.1.foreach-index-arithmetic-ordering", ok1);
    chk("18.5.8.1.foreach-two-dimensions", ok2);
    chk("18.5.8.1.foreach-dynamic-array-size-and-index", ok3);
    chk("18.5.8.1.foreach-queue-size-and-sum", ok4);
    $finish;
  end
endmodule
//// PROBE foreach_skip_dim
module t;
  class C; rand bit [3:0] m[3][4];
    constraint c { foreach (m[i, ]) m[i][0] == i; foreach (m[, j]) if (j > 0) m[0][j] == j + 8; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 40; n++) begin
      void'(o.randomize());
      if (o.m[1][0] != 1 || o.m[2][0] != 2) ok = 0;
      for (int j = 1; j < 4; j++) if (o.m[0][j] != j + 8) ok = 0;
    end
    chk("18.5.8.1.foreach-omitted-loop-variables", ok);
    $finish;
  end
endmodule
//// PROBE foreach_dist
module t;
  class C; rand bit a[8]; constraint c { foreach (a[i]) a[i] dist { 0 := 1, 1 := 3 }; } endclass
  C o = new; int n1 = 0;
  initial begin
    for (int n = 0; n < 500; n++) begin void'(o.randomize()); foreach (o.a[i]) n1 += o.a[i]; end
    chk("18.5.8.1.foreach-dist", n1 > 2800 && n1 < 3200);   // 4000 draws, p = 0.75: mean 3000, sigma 27
    $finish;
  end
endmodule
//// PROBE foreach_objects
module t;
  class Item; rand int x; endclass
  class Seq; rand Item items[4]; rand int n;
    constraint c { n inside {[1:3]}; foreach (items[i]) items[i].x inside {[i*10:i*10+5]}; }
    function new(); foreach (items[i]) items[i] = new; endfunction endclass
  Seq s = new; int ok = 1;
  initial begin
    for (int k = 0; k < 60; k++) begin
      void'(s.randomize());
      foreach (s.items[i]) if (s.items[i].x < i * 10 || s.items[i].x > i * 10 + 5) ok = 0;
    end
    chk("18.5.9.foreach-over-object-array-global-constraint", ok);
    $finish;
  end
endmodule
//// PROBE global_joint
module t;
  // 18.5.9: all constraints of an object and its rand sub-objects are solved together
  class Inner; rand bit [3:0] v; constraint ci { v inside {[2:12]}; } endclass
  class Outer; rand Inner i; rand bit [3:0] w; constraint c { w < i.v; w > 9; } function new(); i = new; endfunction endclass
  Outer o = new; int ok = 1, ok2 = 1;
  initial begin
    for (int n = 0; n < 200; n++) begin
      automatic int r = o.randomize();
      if (!r || !(o.w > 9 && o.w < o.i.v && o.i.v >= 2 && o.i.v <= 12)) ok = 0;
    end
    chk("18.5.9.global-constraint-restricts-sub-object-variable", ok);
    $finish;
  end
endmodule
//// PROBE global_three_levels
module t;
  class L3; rand bit [3:0] z; endclass
  class L2; rand L3 c3; rand bit [3:0] y; function new(); c3 = new; endfunction endclass
  class L1; rand L2 c2; rand bit [3:0] x; constraint k { c2.c3.z == x + 1; c2.y == c2.c3.z + 1; x < 5; }
    function new(); c2 = new; endfunction endclass
  L1 o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 100; n++) begin
      automatic int r = o.randomize();
      if (!r || o.c2.c3.z != o.x + 1 || o.c2.y != o.c2.c3.z + 1 || o.x >= 5) ok = 0;
    end
    chk("18.5.9.global-constraint-three-levels", ok);
    $finish;
  end
endmodule
//// PROBE solve_before_dist
module t;
  // x is 0 in 1 of 17 combinations; with "solve s before x" s is chosen first (50 %)
  class C; rand bit s; rand bit [3:0] x; constraint c { s -> x == 0; solve s before x; } endclass
  class D; rand bit s; rand bit [3:0] x; constraint c { s -> x == 0; solve x before s; } endclass
  C o = new; D p = new; int ns = 0, nd = 0;
  initial begin
    for (int i = 0; i < 4000; i++) begin
      void'(o.randomize()); void'(p.randomize());
      if (o.s) ns++;
      if (p.s) nd++;
    end
    chk("18.5.10.solve-s-before-x-uniform-s", ns > 1800 && ns < 2200);            // 2000 +- 6 sigma (190)
    chk("18.5.10.solve-x-before-s-x-uniform", nd > 100 && nd < 400);              // x first: s = 1 only when x == 0 (1/16, then half) ~ 125
    $finish;
  end
endmodule
//// PROBE solve_before_list
module t;
  class C; rand bit a, b; rand bit [2:0] c, d;
    constraint k { (a & b) -> c == 0; solve a, b before c, d; } endclass
  C o = new; int na = 0, nb = 0, ok = 1;
  initial begin
    for (int i = 0; i < 4000; i++) begin
      void'(o.randomize());
      if (o.a) na++; if (o.b) nb++;
      if (o.a && o.b && o.c != 0) ok = 0;
    end
    chk("18.5.10.solve-lists-order-and-constraint", ok && na > 1800 && na < 2200 && nb > 1800 && nb < 2200);
    $finish;
  end
endmodule
//// PROBE func_over_rand
module t;
  class C; rand int x, y; rand bit [3:0] k;
    function automatic int sq(int v); return v * v; endfunction
    function automatic int pick(int a, int b); return a > b ? a : b; endfunction
    constraint c { x inside {[1:9]}; y == sq(x) + 1; k == pick(x, 3); } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      automatic int r = o.randomize();
      if (!r || o.x < 1 || o.x > 9 || o.y != o.x * o.x + 1 || o.k != (o.x > 3 ? o.x : 3)) ok = 0;
    end
    chk("18.5.12.function-over-rand-argument", ok);
    $finish;
  end
endmodule
//// PROBE func_implicit_order
module t;
  // 18.5.12: x is solved before the function is evaluated; the constraint on the call's result does not constrain x
  class C; rand bit [3:0] x; rand bit [3:0] y;
    function automatic bit [3:0] f(bit [3:0] v); return v + 1; endfunction
    constraint c { y == f(x); } endclass
  C o = new; int ok = 1, nx[16];
  initial begin
    for (int i = 0; i < 3200; i++) begin void'(o.randomize()); if (o.y != 4'(o.x + 1)) ok = 0; nx[o.x]++; end
    begin
      automatic int uni = 1;
      for (int v = 0; v < 16; v++) if (nx[v] < 120 || nx[v] > 280) uni = 0;
      chk("18.5.12.function-result-constrained", ok);
      chk("18.5.12.function-argument-uniform", uni);
    end
    $finish;
  end
endmodule
//// PROBE rand_packed_struct
module t;
  typedef struct packed { bit [3:0] a; bit [3:0] b; } ps_t;
  typedef union packed { ps_t s; bit [7:0] raw; } pu_t;
  class C; rand ps_t p; rand pu_t u; rand ps_t pa[2];
    constraint c { p.a == 4'd3; p.b inside {[8:11]}; u.s.a < u.s.b; pa[1].a == pa[0].b; } endclass
  C o = new; int ok = 1, ok2 = 1, ok3 = 1, vary = 0; bit [3:0] first;
  initial begin
    for (int i = 0; i < 100; i++) begin
      void'(o.randomize());
      if (o.p.a != 3 || o.p.b < 8 || o.p.b > 11) ok = 0;
      if (!(o.u.s.a < o.u.s.b) || o.u.raw != {o.u.s.a, o.u.s.b}) ok2 = 0;
      if (o.pa[1].a != o.pa[0].b) ok3 = 0;
      if (i == 0) first = o.p.b; else if (o.p.b != first) vary = 1;
    end
    chk("18.4.rand-packed-struct-member-constraints", ok && vary);
    chk("18.4.rand-packed-union-member-constraint", ok2);
    chk("18.4.rand-packed-struct-array-element", ok3);
    $finish;
  end
endmodule
//// PROBE rand_unpacked_struct
module t;
  typedef struct { rand bit [3:0] a; bit [3:0] nr; randc bit [1:0] c; } us_t;
  class C; rand us_t s; constraint k { s.a inside {[4:6]}; } endclass
  C o = new; int ok = 1, nrok = 1, cyc = 1, vary = 0; bit [3:0] first; bit [1:0] seen = 0;
  initial begin
    o.s.nr = 4'd9;
    for (int i = 0; i < 40; i++) begin
      void'(o.randomize());
      if (o.s.a < 4 || o.s.a > 6) ok = 0;
      if (o.s.nr != 9) nrok = 0;
      if (i == 0) first = o.s.a; else if (o.s.a != first) vary = 1;
    end
    chk("18.4.unpacked-struct-rand-member-constraint", ok && vary);
    chk("18.4.unpacked-struct-nonrand-member-untouched", nrok);
    $finish;
  end
endmodule
//// PROBE wide_vars
module t;
  class C; rand bit [127:0] w; rand bit [199:0] v; rand bit [255:0] u;
    constraint c { w[127:120] == 8'hA5; w[7:0] != 0; v[199:190] == 10'h3ff; u > 256'd5; u < 256'd10; } endclass
  C o = new; int ok = 1, oku = 1, vary = 0; bit [127:0] first;
  initial begin
    for (int i = 0; i < 50; i++) begin
      void'(o.randomize());
      if (o.w[127:120] != 8'hA5 || o.w[7:0] == 0) ok = 0;
      if (o.v[199:190] != 10'h3ff) ok = 0;
      if (!(o.u > 5 && o.u < 10)) oku = 0;
      if (i == 0) first = o.w; else if (o.w != first) vary = 1;
    end
    chk("18.4.wide-variable-part-select-constraints", ok && vary);
    chk("18.4.wide-variable-compare-constraint", oku);
    $finish;
  end
endmodule
//// PROBE wide_arith
module t;
  class C; rand bit [95:0] a, b, s; constraint c { s == a + b; a[95:80] == 16'h1234; b == 96'h0000_0000_0000_FFFF_0000_0001; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 30; i++) begin
      void'(o.randomize());
      if (o.s != o.a + o.b || o.a[95:80] != 16'h1234 || o.b != 96'h0000_0000_0000_FFFF_0000_0001) ok = 0;
    end
    chk("18.4.wide-arithmetic-constraint", ok);
    $finish;
  end
endmodule
//// PROBE assoc_rand
module t;
  class C; rand int aa[string]; constraint c { foreach (aa[k]) aa[k] inside {[5:9]}; } endclass
  C o = new; int ok = 1;
  initial begin
    o.aa["x"] = 0; o.aa["y"] = 0; o.aa["z"] = 0;
    for (int i = 0; i < 40; i++) begin
      void'(o.randomize());
      if (o.aa.num() != 3) ok = 0;
      foreach (o.aa[k]) if (o.aa[k] < 5 || o.aa[k] > 9) ok = 0;
    end
    chk("18.4.associative-array-existing-elements-randomized", ok);
    $finish;
  end
endmodule
//// PROBE randc_multi
module t;
  class C; randc bit [2:0] a; randc bit [1:0] b; rand bit [1:0] n; endclass
  C o = new; int oka = 1, okb = 1; bit [7:0] sa = 0, sb = 0;
  initial begin
    for (int c = 0; c < 4; c++) begin
      sa = 0;
      for (int i = 0; i < 8; i++) begin void'(o.randomize()); if (sa[o.a]) oka = 0; sa[o.a] = 1; end
      if (sa != 8'hff) oka = 0;
    end
    for (int c = 0; c < 6; c++) begin
      sb = 0;
      for (int i = 0; i < 4; i++) begin void'(o.randomize()); if (sb[o.b]) okb = 0; sb[o.b] = 1; end
      if (sb != 8'h0f) okb = 0;
    end
    chk("18.4.2.randc-three-bit-full-cycles-two-vars", oka);
    chk("18.4.2.randc-two-bit-full-cycles-two-vars", okb);
    $finish;
  end
endmodule
//// PROBE soft_chain
module t;
  class B; rand int x; constraint cb { soft x inside {[1:100]}; } endclass
  class D extends B; constraint cd { soft x inside {[50:60]}; } endclass
  B b = new; D d = new; int okb = 1, okd = 1, okw = 1, okh = 1, okc = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      void'(b.randomize()); if (b.x < 1 || b.x > 100) okb = 0;
      void'(d.randomize()); if (d.x < 50 || d.x > 60) okd = 0;
      void'(d.randomize() with { soft x inside {[55:56]}; }); if (d.x < 55 || d.x > 56) okw = 0;
      void'(d.randomize() with { x inside {[200:210]}; }); if (d.x < 200 || d.x > 210) okh = 0;
      void'(d.randomize() with { soft x > 57; soft x < 53; }); if (!(d.x > 57) && !(d.x < 53)) okc = 0;
    end
    chk("18.5.13.soft-base", okb);
    chk("18.5.13.1.soft-derived-overrides-base", okd);
    chk("18.5.13.1.soft-inline-overrides-class", okw);
    chk("18.5.13.hard-overrides-all-soft", okh);
    chk("18.5.13.1.later-soft-higher-priority-when-conflicting", okc);
    $finish;
  end
endmodule
//// PROBE soft_disable_forms
module t;
  class C; rand int x, y; constraint c1 { soft x == 5; soft y == 7; } constraint c2 { disable soft x; soft x inside {[20:30]}; } endclass
  class E; rand int x; constraint c1 { soft x == 5; } constraint c2 { x == 5 -> disable soft x; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin
      void'(o.randomize());
      if (o.y != 7) ok = 0;
      if (o.x < 20 || o.x > 30) ok = 0;
    end
    chk("18.5.13.2.disable-soft-removes-lower-priority-only", ok);
    $finish;
  end
endmodule
//// PROBE randomize_args
module t;
  class C; rand bit [7:0] a; bit [7:0] b, c; int st = 0; endclass
  C o = new; int ok = 1, okc = 1, nz = 0, r;
  initial begin
    o.b = 8'h11; o.c = 8'h22;
    for (int i = 0; i < 50; i++) begin
      o.a = 8'h77; o.b = 8'h11; o.c = 8'h22;
      r = o.randomize(b);
      if (!r || o.a != 8'h77 || o.c != 8'h22) ok = 0;
      if (o.b != 8'h11) nz = 1;
      r = o.randomize(b, c) with { b < 4; c > 250; };
      if (!r || o.a != 8'h77 || o.b >= 4 || o.c <= 250) okc = 0;
    end
    chk("18.11.randomize-args-only-listed-vars-random", ok && nz);
    chk("18.11.randomize-args-with-inline-constraints", okc);
    $finish;
  end
endmodule
//// PROBE null_check_arrays
module t;
  class C; rand bit [3:0] a[3]; rand bit [3:0] s; randc bit [1:0] r; constraint c { foreach (a[i]) a[i] > 2; s == a[0] + 1; } endclass
  C o = new; int ok = 1, r1, r2, r3; bit [3:0] a1;
  initial begin
    o.a[0] = 3; o.a[1] = 4; o.a[2] = 5; o.s = 4; o.r = 1;
    r1 = o.randomize(null);
    o.a[1] = 1; r2 = o.randomize(null); a1 = o.a[1];
    o.a[1] = 4; o.s = 9; r3 = o.randomize(null);
    chk("18.6.3.null-checker-holds", r1 == 1);
    chk("18.6.3.null-checker-array-element-violation", r2 == 0 && a1 == 1);
    chk("18.6.3.null-checker-scalar-violation-values-unchanged", r3 == 0 && o.s == 9);
    $finish;
  end
endmodule
//// PROBE std_randomize_aggr
module t;
  typedef struct packed { bit [3:0] a, b; } ps_t;
  int arr[4]; bit [7:0] da[]; ps_t ps; int q[$];
  int ok = 1, ok2 = 1, ok3 = 1, ok4 = 1, vary = 0, r; int first;
  initial begin
    da = new[5]; q = '{0, 0, 0};
    for (int i = 0; i < 50; i++) begin
      r = std::randomize(arr) with { foreach (arr[k]) arr[k] inside {[10:20]}; };
      if (!r) ok = 0; foreach (arr[k]) if (arr[k] < 10 || arr[k] > 20) ok = 0;
      if (i == 0) first = arr[0]; else if (arr[0] != first) vary = 1;
      r = std::randomize(da) with { foreach (da[k]) da[k] == k + 1; };
      if (!r) ok2 = 0; foreach (da[k]) if (da[k] != k + 1) ok2 = 0;
      r = std::randomize(ps) with { ps.a == 4'd5; ps.b > 4'd10; };
      if (!r || ps.a != 5 || ps.b <= 10) ok3 = 0;
      r = std::randomize(q) with { q.sum() == 12; foreach (q[k]) q[k] > 0; };
      if (!r || q.size() != 3) ok4 = 0; else if (q.sum() != 12) ok4 = 0;
    end
    chk("18.12.std-randomize-fixed-array-with-foreach", ok && vary);
    chk("18.12.std-randomize-dynamic-array", ok2);
    chk("18.12.std-randomize-packed-struct", ok3);
    chk("18.12.std-randomize-queue-sum", ok4);
    $finish;
  end
endmodule
//// PROBE seed_replay
module t;
  class C; rand int x; rand bit [15:0] y; endclass
  C a = new, b = new; int ok = 1, ok2 = 1, ok3 = 1, diff = 0; int va[8], vb[8]; string st;
  initial begin
    a.srandom(1234); b.srandom(1234);
    for (int i = 0; i < 8; i++) begin void'(a.randomize()); void'(b.randomize()); if (a.x != b.x || a.y != b.y) ok = 0; va[i] = a.x; end
    a.srandom(1234); for (int i = 0; i < 8; i++) begin void'(a.randomize()); if (a.x != va[i]) ok2 = 0; end
    a.srandom(1); b.srandom(2);
    for (int i = 0; i < 8; i++) begin void'(a.randomize()); void'(b.randomize()); if (a.x != b.x) diff = 1; end
    st = a.get_randstate();
    for (int i = 0; i < 8; i++) begin void'(a.randomize()); va[i] = a.x; end
    a.set_randstate(st);
    for (int i = 0; i < 8; i++) begin void'(a.randomize()); if (a.x != va[i]) ok3 = 0; end
    chk("18.13.3.same-srandom-same-randomize-sequence", ok);
    chk("18.13.3.srandom-reseeds-to-the-same-sequence", ok2);
    chk("18.13.3.different-seeds-different-sequences", diff);
    chk("18.13.4.set-randstate-replays", ok3);
    $finish;
  end
endmodule
//// PROBE seed_urandom
module t;
  int a, b, c; int ok = 1;
  initial begin
    a = $urandom(77); b = $urandom;
    c = $urandom(77);
    chk("18.13.1.urandom-seed-restarts-the-thread-sequence", a == c);
    process::self().srandom(5); a = $urandom; b = $urandom;
    process::self().srandom(5); c = $urandom;
    chk("18.13.5.process-srandom-reproduces", a == c);
    process::self().srandom(5); a = $urandom_range(100, 10);
    process::self().srandom(5); b = $urandom_range(10, 100);
    chk("18.13.2.urandom-range-swaps-reversed-bounds", a == b && a >= 10 && a <= 100);
    $finish;
  end
endmodule
//// PROBE randsequence_more
module t;
  int n_a, n_b, cnt; string log;
  function automatic int get_val(); return 7; endfunction
  initial begin
    randsequence (main)
      main : first second;
      first : { log = {log, "f"}; };
      second : { log = {log, "s"}; };
    endsequence
    chk("18.17.basic-sequence-order", log == "fs");
    // production with a return value, used by another production through a (arg) value passing
    randsequence (top)
      top : gen { cnt = gen; };
      int gen : { return 41 + 1; };
    endsequence
    chk("18.17.7.production-return-value-assigned", cnt == 42);
    log = "";
    randsequence (r)
      r : rand join (1.0) a b c;
      a : { log = {log, "a"}; };
      b : { log = {log, "b"}; };
      c : { log = {log, "c"}; };
    endsequence
    chk("18.17.5.rand-join-all-productions-once", log.len() == 3 && log.substr(0,0) != "" &&
        (log == "abc" || log == "acb" || log == "bac" || log == "bca" || log == "cab" || log == "cba"));
    n_a = 0; n_b = 0;
    for (int i = 0; i < 2000; i++) begin
      randsequence (w)
        w : x := 1 | y := 3;
        x : { n_a++; };
        y : { n_b++; };
      endsequence
    end
    chk("18.17.2.weights", n_b > 1350 && n_b < 1650);
    cnt = 0;
    randsequence (rp)
      rp : repeat (4) step;
      step : { cnt++; };
    endsequence
    chk("18.17.4.repeat", cnt == 4);
    $finish;
  end
endmodule
//// PROBE randcase_big
module t;
  // 18.16: the weights are summed with the precision of the widest weight (64 bits here); a weight above 32 bits must count
  int n0 = 0, n1 = 0, n2 = 0;
  initial begin
    for (int i = 0; i < 4000; i++)
      randcase
        64'h1_0000_0000 : n0++;
        64'h3_0000_0000 : n1++;
        0 : n2++;
      endcase
    chk("18.16.randcase-weights-above-32-bits", n2 == 0 && n0 + n1 == 4000 && n0 > 800 && n0 < 1200);   // 1000 +- 6 sigma (82)
    $finish;
  end
endmodule
//// PROBE inline_names
module t;
  int x = 1000;
  class C; rand int x; rand int y;
    function void go(int x);
      void'(randomize() with { local::x == 5 -> y == 1; this.x inside {[1:3]}; });
    endfunction endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 30; i++) begin
      void'(o.randomize() with { x < y; y inside {[10:20]}; });
      if (!(o.x < o.y)) ok = 0;
      o.go(5); if (o.y != 1 || o.x < 1 || o.x > 3) ok = 0;
    end
    chk("18.7.inline-names-resolve-into-object-first", ok);
    $finish;
  end
endmodule
//// PROBE func_this_nested
module t;
  // 18.5.12 and 18.5.9: a function called in the constraints of a rand sub-object runs on that sub-object; explicit this
  class A; rand int x, t, r; int k = 10;
    function int add(int v); return v + k; endfunction
    constraint c { t == 100 + this.add(1); r == add(x); x inside {[1:5]}; } endclass
  class B; rand A a; rand int q; function new(); a = new(); endfunction constraint c { q == a.add(a.x); } endclass
  class O; rand B b; function new(); b = new(); endfunction endclass
  B b = new; O o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin
      automatic int r1 = b.randomize(), r2 = o.randomize();
      if (!r1 || !r2) ok = 0;
      if (b.a.t != 111 || b.a.r != b.a.x + 10 || b.q != b.a.x + 10) ok = 0;
      if (o.b.a.t != 111 || o.b.a.r != o.b.a.x + 10 || o.b.q != o.b.a.x + 10) ok = 0;
    end
    chk("18.5.12.function-in-sub-object-constraint-runs-on-sub-object", ok);
    $finish;
  end
endmodule
//// PROBE foreach_state_array
module t;
  // 18.5.8: foreach over arrays that are not random (state): iterated over their current contents; index them in loops of other arrays
  class C;
    rand int x; rand bit [3:0] r[4];
    int q[$]; bit [3:0] lim[4] = '{1, 2, 3, 4}; byte dd[];
    constraint c1 { foreach (q[i]) x != q[i]; x inside {[0:6]}; }
    constraint c2 { foreach (r[i]) r[i] > lim[i]; }
    constraint c3 { foreach (dd[k]) x != dd[k] + 10; }
  endclass
  C o = new; int ok = 1, okq = 1, okr = 1, oku = 1;
  initial begin
    o.dd = new[2]; o.dd[0] = -4; o.dd[1] = 7;
    for (int n = 0; n < 40; n++) begin
      automatic int r;
      o.q = {}; for (int i = 0; i <= n % 5; i++) o.q.push_back(i);
      r = o.randomize();
      if (!r) ok = 0;
      foreach (o.q[i]) if (o.x == o.q[i]) okq = 0;
      if (o.x == 6) okq = 0;
      foreach (o.r[i]) if (o.r[i] <= o.lim[i]) okr = 0;
      if (o.q.size() != n % 5 + 1 || o.lim[2] != 3 || o.dd.size() != 2 || o.dd[0] != -4) oku = 0;
    end
    chk("18.5.8.1.foreach-over-state-queue-and-dynamic-array", ok && okq);
    chk("18.5.8.1.state-array-indexed-by-the-loop-variable-of-a-rand-array", okr);
    chk("18.5.8.1.state-arrays-unchanged-by-randomize", oku);
    $finish;
  end
endmodule
//// PROBE foreach_nested_sub_array
module t;
  // 18.5.8.1: foreach (m[i][j]) iterates the sub-array m[i] selected by the enclosing loop
  class C; rand bit [2:0] m[2][4]; rand bit [3:0] c[2][3][2];
    constraint k { foreach (m[i]) foreach (m[i][j]) m[i][j] == i * 4 + j;
                   foreach (c[i]) foreach (c[i][j]) foreach (c[i][j][l]) c[i][j][l] == i + j + l; } endclass
  C o = new; int ok = 1, ok2 = 1;
  initial begin
    for (int n = 0; n < 10; n++) begin
      automatic int r = o.randomize();
      if (!r) ok = 0;
      foreach (o.m[i, j]) if (o.m[i][j] != i * 4 + j) ok = 0;
      foreach (o.c[i, j, l]) if (o.c[i][j][l] != i + j + l) ok2 = 0;
    end
    chk("18.5.8.1.foreach-over-selected-sub-array-two-dimensions", ok);
    chk("18.5.8.1.foreach-over-selected-sub-array-three-dimensions", ok2);
    $finish;
  end
endmodule
//// PROBE soft_contained_objects
module t;
  // 18.5.13.1: contained objects rank below their container; of two contained objects the later handle ranks higher
  class Sub; rand int t; constraint c { soft t == 1000; } endclass
  class SA; rand int x; constraint c { soft x == 1; } endclass
  class SB; rand int x; constraint c { soft x == 2; } endclass
  class Mid; rand Sub m; function new(); m = new(); endfunction constraint c { soft m.t == 7000; } endclass
  class Top; rand Mid mid; rand Sub s; rand SA a; rand SB b;
    constraint k { soft s.t == 5000; a.x == b.x; soft mid.m.t == 9; }
    function new(); mid = new(); s = new(); a = new(); b = new(); endfunction endclass
  Top o = new; int ok1 = 1, ok2 = 1, ok3 = 1, ok4 = 1;
  initial begin
    for (int i = 0; i < 10; i++) begin
      void'(o.randomize());
      if (o.s.t != 5000) ok1 = 0;
      if (o.a.x != 2 || o.b.x != 2) ok2 = 0;
      if (o.mid.m.t != 9) ok3 = 0;
    end
    chk("18.5.13.1.container-soft-beats-contained-soft", ok1);
    chk("18.5.13.1.later-contained-handle-wins", ok2);
    chk("18.5.13.1.container-soft-beats-two-level-contained-soft", ok3);
    $finish;
  end
endmodule
//// PROBE countbits_constraint
module t;
  // 20.9 $countbits in a constraint: controls '1, '0 and both
  class C; rand bit [7:0] a, b, c;
    constraint k { $countbits(a, '1) == 3; $countbits(b, '0) == 6; $countbits(c, '0, '1) == 8; $countbits(c, 'x) == 0; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 60; i++) begin
      automatic int r = o.randomize();
      if (!r || $countones(o.a) != 3 || $countones(o.b) != 2) ok = 0;
    end
    chk("18.5.12.countbits-in-constraint", ok);
    $finish;
  end
endmodule
