// LRM 18.3, 18.4: random variables, rand/randc
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE rand_basic
module t;
  class C; rand bit [7:0] r; bit [7:0] nr = 8'h5A; endclass
  C c = new; int ok = 1, diff = 0, nrok = 1; bit [7:0] prev;
  initial begin
    for (int i = 0; i < 100; i++) begin
      prev = c.r;
      if (!c.randomize()) ok = 0;
      if (c.r != prev) diff++;
      if (c.nr != 8'h5A) nrok = 0;
    end
    chk("18.4.1.randomize-succeeds", ok);
    chk("18.4.1.rand-var-varies", diff > 50);
    chk("18.4.1.non-rand-var-untouched", nrok);
    $finish;
  end
endmodule
//// PROBE randc_cycle
module t;
  class C; randc bit [2:0] v; endclass
  C c = new; int seen[8]; int ok = 1; int cyc;
  initial begin
    for (cyc = 0; cyc < 4; cyc++) begin
      foreach (seen[i]) seen[i] = 0;
      for (int i = 0; i < 8; i++) begin void'(c.randomize()); seen[c.v]++; end
      foreach (seen[i]) if (seen[i] != 1) ok = 0;
    end
    chk("18.4.2.randc-permutation-per-cycle", ok);
    $finish;
  end
endmodule
//// PROBE randc_constrained
module t;
  class C; randc bit [3:0] v; constraint c { v inside {2, 5, 9}; } endclass
  C c = new; int seen[16]; int ok = 1;
  initial begin
    for (int cyc = 0; cyc < 5; cyc++) begin
      foreach (seen[i]) seen[i] = 0;
      for (int i = 0; i < 3; i++) begin void'(c.randomize()); seen[c.v]++; end
      if (!(seen[2] == 1 && seen[5] == 1 && seen[9] == 1)) ok = 0;
    end
    chk("18.4.2.randc-with-constraint-cycles", ok);
    $finish;
  end
endmodule
//// PROBE enum_rand
module t;
  typedef enum {RED = 3, GREEN = 7, BLUE = 11} col_t;
  class C; rand col_t c; endclass
  C o = new; int ok = 1; bit s3, s7, s11;
  initial begin
    for (int i = 0; i < 200; i++) begin
      void'(o.randomize());
      if (!(o.c == RED || o.c == GREEN || o.c == BLUE)) ok = 0;
      if (o.c == RED) s3 = 1; if (o.c == GREEN) s7 = 1; if (o.c == BLUE) s11 = 1;
    end
    chk("18.4.rand-enum-only-valid-values", ok);
    chk("18.4.rand-enum-all-values-reached", s3 && s7 && s11);
    $finish;
  end
endmodule
//// PROBE rand_array
module t;
  class C; rand bit [7:0] a[4]; rand bit [7:0] d[]; rand bit [7:0] q[$];
    constraint c { d.size() == 5; q.size() inside {[2:4]}; } endclass
  C o = new; int ok = 1, ok2 = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin
      void'(o.randomize());
      if (o.d.size() != 5) ok = 0;
      if (!(o.q.size() >= 2 && o.q.size() <= 4)) ok2 = 0;
    end
    chk("18.4.rand-dynamic-array-size-constraint", ok);
    chk("18.4.rand-queue-size-constraint", ok2);
    chk("18.4.rand-fixed-array-elements-vary", o.a[0] != o.a[1] || o.a[1] != o.a[2] || o.a[2] != o.a[3]);
    $finish;
  end
endmodule
//// PROBE rand_struct
module t;
  typedef struct packed { bit [3:0] a; bit [3:0] b; } st_t;
  class C; rand st_t s; constraint c { s.a == 4'h3; s.b > 4'h8; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 50; i++) begin void'(o.randomize()); if (!(o.s.a == 3 && o.s.b > 8)) ok = 0; end
    chk("18.4.rand-packed-struct-members", ok);
    $finish;
  end
endmodule
//// PROBE rand_object
module t;
  class Inner; rand bit [3:0] v; constraint ci { v == 7; } endclass
  class Outer; rand Inner i; Inner nr; rand bit [3:0] w; function new(); i = new; nr = new; endfunction endclass
  Outer o = new; bit [3:0] nrv0;
  initial begin
    o.nr.v = 4'h2;
    void'(o.randomize());
    chk("18.4.rand-object-member-randomized", o.i.v == 7);
    chk("18.4.nonrand-object-handle-not-randomized", o.nr.v == 4'h2);
    $finish;
  end
endmodule
//// PROBE null_handle
module t;
  class Inner; rand bit [3:0] v; endclass
  class Outer; rand Inner i; rand bit [3:0] w; constraint c { w == 5; } endclass
  Outer o = new; int ok;
  initial begin
    ok = o.randomize();
    chk("18.4.null-rand-handle-ignored", ok == 1 && o.w == 5 && o.i == null);
    $finish;
  end
endmodule
//// PROBE signed_ranges
module t;
  class C; rand int x; rand byte b; constraint c { x inside {[-20:-10]}; b < 0; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 100; i++) begin void'(o.randomize()); if (!(o.x >= -20 && o.x <= -10 && o.b < 0)) ok = 0; end
    chk("18.4.signed-constraints", ok);
    $finish;
  end
endmodule
//// PROBE wide
module t;
  class C; rand bit [127:0] w; constraint c { w[127:120] == 8'hAB; w[0] == 1; } endclass
  C o = new; int ok = 1, vary = 0; bit [127:0] prev;
  initial begin
    for (int i = 0; i < 20; i++) begin
      prev = o.w; void'(o.randomize());
      if (!(o.w[127:120] == 8'hAB && o.w[0] == 1)) ok = 0;
      if (o.w != prev) vary++;
    end
    chk("18.4.wide-variable-constraints", ok);
    chk("18.4.wide-variable-varies", vary > 15);
    $finish;
  end
endmodule
//// PROBE rand_real
module t;
  class C; rand real v; constraint c { v >= 0.0; v <= 2.0; } endclass
  C o = new; int ok = 1, lo = 0, hi = 0;
  initial begin
    for (int i = 0; i < 400; i++) begin
      void'(o.randomize());
      if (!(o.v >= 0.0 && o.v <= 2.0)) ok = 0;
      if (o.v < 1.0) lo++; else hi++;
    end
    chk("18.3.rand-real-range", ok);
    chk("18.3.rand-real-uniform", lo > 140 && hi > 140);
    $finish;
  end
endmodule
