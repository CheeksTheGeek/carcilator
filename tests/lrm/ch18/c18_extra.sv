// LRM 18: UVM-style constraint shapes (index arithmetic, reductions, with/locals, global and guarded constraints, dist, seeding)
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE fe_index_arith
module t;
  class C; rand bit [7:0] a[]; rand int n;
    constraint c { n inside {[4:8]}; a.size == n; foreach (a[i]) if (i > 0) a[i] > a[i-1]; foreach (a[i]) a[i] < 100 + i*2; foreach (a[i]) if (i+1 < a.size) a[i+1] - a[i] <= 20; }
  endclass
  C o = new; int ok = 1, oks = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin
      if (!o.randomize()) begin ok = 0; break; end
      if (o.a.size != o.n) oks = 0;
      foreach (o.a[j]) begin if (j > 0 && !(o.a[j] > o.a[j-1] && o.a[j]-o.a[j-1] <= 20)) ok = 0; end
    end
    chk("fe.solved-monotone", ok); chk("fe.size", oks); $finish;
  end
endmodule
//// PROBE reduction_sum
module t;
  class C; rand bit [7:0] a[6]; rand int q[$]; rand bit [3:0] fl[5];
    constraint c { a.sum() with (int'(item)) == 300; foreach (a[i]) a[i] inside {[10:90]}; q.size == 4; q.sum() == 20; foreach (q[i]) q[i] > 0;
      fl.sum() with (int'(item)) inside {[20:25]}; fl.or() with (item) == 15; a.xor() == 8'h5a; }
  endclass
  C o = new; int ok = 1, ok2 = 1, ok3 = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin
      if (!o.randomize()) begin ok = 0; break; end
      begin automatic int s = 0; foreach (o.a[j]) s += o.a[j]; if (s != 300) ok = 0; end
      begin automatic int s = 0; foreach (o.q[j]) s += o.q[j]; if (s != 20) ok2 = 0; end
      begin automatic int s = 0; foreach (o.fl[j]) s += o.fl[j]; if (s < 20 || s > 25) ok3 = 0; end
    end
    chk("red.sum-with", ok); chk("red.queue-sum", ok2); chk("red.sum-range", ok3); $finish;
  end
endmodule
//// PROBE randomize_with_locals
module t;
  class C; rand int x; rand int y; int lim = 99; endclass
  int lim = 7; int v1; bit [3:0] v2;
  C o = new; int ok1 = 1, ok2 = 1, ok3 = 1, ok4 = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin
      if (!o.randomize() with { x < lim; x > 0; y == local::lim; }) ok1 = 0;
      if (o.y != 7 || o.x >= 99) ok1 = 0;
      if (!o.randomize(x) with { x == local::lim + 1; }) ok2 = 0;
      if (o.x != 8) ok2 = 0;
      if (!randomize(v1, v2) with { v1 > 100; v1 < 110; v2 inside {3,5}; }) ok3 = 0;
      if (!(v1 > 100 && v1 < 110 && (v2 == 3 || v2 == 5))) ok3 = 0;

    end
    chk("rw.with-local", ok1); chk("rw.args-with", ok2); chk("rw.std-scope-vars", ok3); chk("rw.nonrand-var-arg", ok4); $finish;
  end
endmodule
//// PROBE global_object_constraint
module t;
  class Inner; rand int a; rand int b; constraint ci { b > a; } endclass
  class Outer; rand Inner i1; rand Inner i2; rand int z;
    constraint co { i1.a + i2.a == z; z inside {[10:20]}; i1.b < 50; i2.a > i1.a; }
    function new; i1 = new; i2 = new; endfunction endclass
  Outer o = new; int ok = 1;
  initial begin
    for (int k = 0; k < 50; k++) begin
      if (!o.randomize()) begin ok = 0; break; end
      if (!(o.i1.a + o.i2.a == o.z && o.i1.b > o.i1.a && o.i2.b > o.i2.a && o.i2.a > o.i1.a && o.i1.b < 50)) ok = 0;
    end
    chk("glob.chained", ok); $finish;
  end
endmodule
//// PROBE guards_null
module t;
  class N; rand int v; endclass
  class C; rand N n; rand int x; rand int ys[];
    constraint c { n != null -> n.v == 5; n == null -> x == 1; x inside {[1:3]}; (ys.size > 0) -> ys[0] == 9; ys.size inside {[0:2]}; }
  endclass
  C o = new; int ok1 = 1, ok2 = 1;
  initial begin
    for (int k = 0; k < 20; k++) begin
      o.n = null;
      if (!o.randomize()) ok1 = 0; else if (o.x != 1) ok1 = 0;
      o.n = new;
      if (!o.randomize()) ok2 = 0; else if (o.n.v != 5) ok2 = 0;
      if (o.ys.size > 0 && o.ys[0] != 9) ok2 = 0;
    end
    chk("guard.null-handle", ok1); chk("guard.nonnull", ok2); $finish;
  end
endmodule
//// PROBE func_in_constraint
module t;
  function automatic int dbl(int v); return v * 2; endfunction
  class C; rand int x, y; int base = 3;
    function int mix(int a, int b); return a + b + base; endfunction
    constraint c { x inside {[0:10]}; y == dbl(x) + 1; mix(x, 1) < 15; }
  endclass
  C o = new; int ok = 1;
  initial begin
    for (int k = 0; k < 50; k++) begin
      if (!o.randomize()) ok = 0; else if (o.y != 2*o.x + 1 || o.x + 1 + 3 >= 15) ok = 0;
    end
    chk("fn.call-rand-arg", ok); $finish;
  end
endmodule
//// PROBE dist_forms
module t;
  class C; rand int x; rand bit [1:0] k; int w = 3; rand int y;
    constraint c { x dist { 1 := 1, [10:19] :/ 10, 100 := w }; k dist {0 := 1, [1:3] :/ 3}; y dist { [0:1] := 2, 5 :/ 1 }; }
  endclass
  C o = new; int n1, nr, n100, tot = 2000, nk0, ny5;
  initial begin
    for (int i = 0; i < tot; i++) begin
      void'(o.randomize());
      if (o.x == 1) n1++; else if (o.x == 100) n100++; else if (o.x >= 10 && o.x <= 19) nr++;
      if (o.k == 0) nk0++; if (o.y == 5) ny5++;
    end
    // weights 1 : 10 : 3 (of 14) ; 1/14=143, 10/14=1428, 3/14=428
    chk("dist.range-div", n1 + nr + n100 == tot && nr > 1200 && nr < 1650);
    chk("dist.var-weight", n100 > 330 && n100 < 530);
    chk("dist.k-eq", nk0 > 350 && nk0 < 650);   // 1:3 -> 25% = 500
    chk("dist.y", ny5 > 250 && ny5 < 450);  // 1/5? := 2 each for 0,1 => 4, :/1 => 1 -> 20%=400
    $finish;
  end
endmodule
//// PROBE solve_before_dist
module t;
  class C; rand bit a; rand bit [3:0] b; constraint c { a -> b == 0; solve a before b; } endclass
  class D; rand bit a; rand bit [3:0] b; constraint c { a -> b == 0; } endclass
  C o = new; D d = new; int na, nad, tot = 2000;
  initial begin
    for (int i = 0; i < tot; i++) begin void'(o.randomize()); na += o.a; void'(d.randomize()); nad += d.a; end
    chk("sb.half", na > 850 && na < 1150);
    chk("sb.joint-uniform", nad < 300);  // 1 of 17 solutions has a=1 -> ~6%
    $finish;
  end
endmodule
//// PROBE static_constraint_mode
module t;
  class C; rand int x; static constraint cs { x > 5; } constraint cn { x < 50; } endclass
  C a = new, b = new; int ok = 1;
  initial begin
    a.cs.constraint_mode(0);
    for (int i = 0; i < 100; i++) begin void'(b.randomize() with { x < 3; }); if (!(b.x < 3)) ok = 0; end
    chk("static-cm.shared", ok);
    a.cs.constraint_mode(1);
    if (b.randomize() with { x < 3; }) ok = 0;
    chk("static-cm.reenabled", ok && b.cs.constraint_mode() == 1);
    $finish;
  end
endmodule
//// PROBE packed_struct_rand
module t;
  typedef struct packed { bit [3:0] a; bit [11:0] b; } ps_t;
  class C; rand ps_t p; rand bit [255:0] w; constraint c { p.a == 4'h9; p.b inside {[100:110]}; w[255:248] == 8'hAB; w[7:0] == 8'hCD; w[127:64] > 64'hFFFF_FFFF_0000_0000; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin
      if (!o.randomize()) ok = 0;
      else if (o.p.a != 9 || o.p.b < 100 || o.p.b > 110 || o.w[255:248] != 8'hAB || o.w[7:0] != 8'hCD || !(o.w[127:64] > 64'hFFFF_FFFF_0000_0000)) ok = 0;
    end
    chk("ps.members-wide", ok); $finish;
  end
endmodule
//// PROBE srandom_stability
module t;
  class C; rand int x; rand bit [31:0] y; endclass
  C a = new, b = new; int ok = 1, ok2 = 1; int u1[4], u2[4];
  initial begin
    a.srandom(42); b.srandom(42);
    for (int i = 0; i < 20; i++) begin void'(a.randomize()); void'(b.randomize()); if (a.x != b.x || a.y != b.y) ok = 0; end
    chk("seed.same-seed-same-seq", ok);
    a.srandom(7); void'(a.randomize()); begin automatic int x7 = a.x; a.srandom(7); void'(a.randomize()); if (a.x != x7) ok2 = 0; end
    chk("seed.reseed-replays", ok2);
    process::self().srandom(5); for (int i=0;i<4;i++) u1[i] = $urandom;
    process::self().srandom(5); for (int i=0;i<4;i++) u2[i] = $urandom;
    chk("seed.urandom-replay", u1 == u2);
    $finish;
  end
endmodule
//// PROBE local_shared_base
module t;
  class Base; int sh = 4; endclass
  class A extends Base; rand int x; endclass
  class B extends Base; function int go(A a); return a.randomize() with { x == local::sh; }; endfunction
    function int go2(A a); return a.randomize() with { x == sh; }; endfunction endclass
  A a = new; B b = new; int ok = 1, ok2 = 1;
  initial begin
    b.sh = 11; a.sh = 7;
    if (!b.go(a) || a.x != 11) ok = 0;
    chk("18.7.1.local-names-caller-member-of-shared-base", ok);
    if (!b.go2(a) || a.x != 7) ok2 = 0;
    chk("18.7.names-resolve-into-object-first", ok2);
    $finish;
  end
endmodule
