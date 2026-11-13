// LRM 18.5: constraint shapes common in class-based testbenches
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE obj_array_foreach
module t;
  class Item; rand int x; endclass
  class H; rand Item items[4]; function new(); foreach (items[i]) items[i] = new; endfunction
    constraint c { foreach (items[i]) { items[i].x inside {[0:100]}; if (i < 3) items[i].x < items[i+1].x; } } endclass
  H h = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!h.randomize()) ok = 0;
      for (int i = 0; i < 3; i++) if (!(h.items[i].x < h.items[i+1].x)) ok = 0;
    end
    chk("objarr.foreach-adjacent", ok); $finish;
  end
endmodule
//// PROBE inline_foreach
module t;
  class C; rand bit [7:0] a[5]; endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize() with { foreach (a[i]) a[i] < 10 + i; }) ok = 0;
      foreach (o.a[i]) if (o.a[i] >= 10 + i) ok = 0;
    end
    chk("inline.foreach", ok); $finish;
  end
endmodule
//// PROBE unique_dyn
module t;
  class C; rand bit [3:0] a[]; constraint c { a.size == 8; unique {a}; foreach (a[i]) a[i] < 10; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      for (int i = 0; i < 8; i++) for (int j = i + 1; j < 8; j++) if (o.a[i] == o.a[j]) ok = 0;
    end
    chk("unique.dyn-array", ok); $finish;
  end
endmodule
//// PROBE impl_foreach_arrays
module t;
  class C; rand bit [7:0] a[6]; rand bit b[6];
    constraint c { foreach (a[i]) { (a[i] > 128) -> b[i] == 1; (a[i] <= 128) -> b[i] == 0; } } endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.a[i]) if ((o.a[i] > 128) != o.b[i]) ok = 0;
    end
    chk("impl.foreach-parallel-arrays", ok); $finish;
  end
endmodule
//// PROBE dist_in_foreach
module t;
  class C; rand bit [3:0] a[8]; constraint c { foreach (a[i]) a[i] dist { 0 := 1, [1:3] := 3 }; } endclass
  C o = new; int ok = 1, z = 0, tot = 0;
  initial begin
    for (int n = 0; n < 200; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.a[i]) begin if (o.a[i] > 3) ok = 0; if (o.a[i] == 0) z++; tot++; end
    end
    chk("dist.foreach-range", ok);
    chk("dist.foreach-weights", z > tot * 8 / 100 && z < tot * 25 / 100);  // 1 of 10 -> 10%
    $finish;
  end
endmodule
//// PROBE param_class
module t;
  class Pkt #(int W = 8, int N = 3); rand bit [W-1:0] d[N]; rand bit [W-1:0] s;
    constraint c { s == d.sum() with (W'(item)); foreach (d[i]) d[i] inside {[1:5]}; } endclass
  Pkt #(8, 3) p = new; Pkt #(16, 4) q = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!p.randomize() || !q.randomize()) ok = 0;
      if (p.s != p.d[0] + p.d[1] + p.d[2]) ok = 0;
      if (q.s != q.d[0] + q.d[1] + q.d[2] + q.d[3]) ok = 0;
    end
    chk("param-class.constraints", ok); $finish;
  end
endmodule
//// PROBE func_clog2_bits
module t;
  class C; rand bit [15:0] x; rand int n; constraint c { n == $clog2(x + 1); x inside {[1:200]}; $countones(x) == 3; } endclass
  C o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin
      if (!o.randomize()) ok = 0; else if (o.n != $clog2(o.x + 1) || $countones(o.x) != 3) ok = 0;
    end
    chk("func.clog2-countones", ok); $finish;
  end
endmodule
//// PROBE solve_arrays
module t;
  class C; rand bit [3:0] n; rand bit [7:0] a[]; constraint c { solve n before a; a.size == n; foreach (a[i]) a[i] == i; n inside {[1:6]}; } endclass
  C o = new; int ok = 1; int cnt[7];
  initial begin
    for (int i = 0; i < 300; i++) begin
      if (!o.randomize()) ok = 0; else begin if (o.a.size != o.n) ok = 0; cnt[o.n]++; end
    end
    chk("solve.size-before-array", ok);
    chk("solve.size-uniform", cnt[1] > 20 && cnt[6] > 20);
    $finish;
  end
endmodule
//// PROBE iface_virtual_class
module t;
  virtual class VB; rand int v; pure virtual function int get(); endclass
  class D extends VB; constraint c { v inside {[1:3]}; } virtual function int get(); return v; endfunction endclass
  D d = new; VB b; int ok = 1;
  initial begin
    b = d;
    for (int i = 0; i < 20; i++) begin if (!b.randomize() || b.get() < 1 || b.get() > 3) ok = 0; end
    chk("virtual-class.randomize-through-base", ok); $finish;
  end
endmodule
//// PROBE nested_with_arrays
module t;
  class P; rand bit [7:0] hdr[4]; rand bit [7:0] len; endclass
  class W; rand P p; rand bit [7:0] total;
    function new(); p = new; endfunction
    constraint c { total == p.hdr[0] + p.hdr[1] && total < 100; foreach (p.hdr[i]) p.hdr[i] < 50; p.len == p.hdr.sum() with (8'(item)); } endclass
  W w = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!w.randomize()) ok = 0;
      else begin
        automatic bit [7:0] s = 0; foreach (w.p.hdr[i]) s += w.p.hdr[i];
        if (w.total != 8'(w.p.hdr[0] + w.p.hdr[1]) || w.p.len != s) ok = 0;
      end
    end
    chk("nested.with-array-sum", ok); $finish;
  end
endmodule
