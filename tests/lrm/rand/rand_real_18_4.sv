// LRM 18.4: the solver can randomize singular variables of any integral or real type (real
// variables shall not be declared randc). Real constraints are ranges, `inside` and sums of
// real values; a real is uniform over its feasible range.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class C;
  rand real v;
  rand real w;
  rand real arr[3];
  rand real free;
  rand bit [2:0] k;
  rand real kv;
  real lim = 3.5;
  constraint c {
    v >= 0.0;
    v <= 2.0;
    w > lim;
    w < lim + 1.0;
    foreach (arr[i]) arr[i] inside {[10.0:11.0]};
    kv == k + 0.5;
  }
endclass
module t;
  C o = new;
  int ok = 1, lo = 0, hi = 0, wok = 1, aok = 1, kok = 1, ivok = 1, varies = 0;
  real prev;
  initial begin
    for (int i = 0; i < 400; i++) begin
      if (!o.randomize()) ok = 0;
      if (!(o.v >= 0.0 && o.v <= 2.0)) ok = 0;
      if (o.v < 1.0) lo++; else hi++;
      if (!(o.w > 3.5 && o.w < 4.5)) wok = 0;
      foreach (o.arr[j]) if (!(o.arr[j] >= 10.0 && o.arr[j] <= 11.0)) aok = 0;
      if (o.kv != o.k + 0.5) kok = 0;
      if (i > 0 && o.free != prev) varies = 1;
      prev = o.free;
    end
    chk("18.3.rand-real-range", ok != 0 && wok != 0 && aok != 0 && kok != 0);
    chk("18.3.rand-real-uniform", lo > 140 && hi > 140);
    chk("18.4.rand-real-unconstrained-varies", varies != 0);
    for (int i = 0; i < 50; i++) begin
      if (!o.randomize() with { v > 1.5; }) ivok = 0;
      if (!(o.v > 1.5 && o.v <= 2.0)) ivok = 0;
    end
    chk("18.4.rand-real-inline-constraint", ivok != 0);
    $finish;
  end
endmodule
