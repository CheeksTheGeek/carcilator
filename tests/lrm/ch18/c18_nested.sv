// LRM 18.5.8: arrays and objects solved together with their owner
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE dyn_arr_of_struct
module t;
  class E; typedef struct { rand bit [31:0] a; rand bit [3:0] k; } cfg_t; rand cfg_t cfg[];
    function new(); cfg = new[6]; endfunction
    constraint e { foreach (cfg[i]) { cfg[(i/2)*2+1].a != cfg[(i/2)*2].a; cfg[i].k < 5; } } endclass
  E e = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!e.randomize()) ok = 0;
      foreach (e.cfg[i]) if (e.cfg[(i/2)*2+1].a == e.cfg[(i/2)*2].a || e.cfg[i].k >= 5) ok = 0;
    end
    chk("arr-of-struct.foreach", ok); $finish;
  end
endmodule
//// PROBE state_arr_in_subobj
module t;
  class Sub; int lim[3] = '{1, 2, 3}; endclass
  class Top; rand Sub s; rand int x; function new(); s = new; endfunction
    constraint c { foreach (s.lim[i]) x > s.lim[i]; x < 10; } endclass
  Top o = new; int ok = 1;
  initial begin
    for (int i = 0; i < 20; i++) begin
      if (!o.randomize()) ok = 0; else if (!(o.x > 3 && o.x < 10)) ok = 0;
    end
    chk("state-array-in-rand-subobject", ok); $finish;
  end
endmodule
//// PROBE with_module_path
module t;
  class It; rand int val; endclass
  class Ct; It items[2]; function new(); items[0] = new; items[1] = new; endfunction endclass
  Ct od_arr[2];
  int ok = 1;
  initial begin
    od_arr[0] = new; od_arr[1] = new;
    for (int i = 0; i < 2; i++) begin
      if (!od_arr[i].items[0].randomize() with { val > 5; val < 9; }) ok = 0;
      if (!(od_arr[i].items[0].val > 5 && od_arr[i].items[0].val < 9)) ok = 0;
    end
    chk("with.module-path-object", ok); $finish;
  end
endmodule
//// PROBE with_empty_restricted
module t;
  class C; rand int x; int lim = 3; endclass
  C o = new; int lim = 50; int ok = 1;
  initial begin
    for (int i = 0; i < 10; i++) begin
      if (!o.randomize() with () { x > 0; x < 5; }) ok = 0;
      if (!(o.x > 0 && o.x < 5)) ok = 0;
    end
    chk("with.restricted-empty-list", ok); $finish;
  end
endmodule
//// PROBE nested_rand_queue_own_constraints
module t;
  class P; rand bit [7:0] pl[$]; rand int len; constraint c { pl.size() == len; len inside {[2:4]}; foreach (pl[i]) pl[i] > 5; } endclass
  class T; rand P p; rand int z; function new(); p = new; endfunction
    constraint c { z inside {[1:3]}; } endclass
  T o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      else begin
        if (o.p.pl.size() != o.p.len || o.p.len < 2 || o.p.len > 4) ok = 0;
        foreach (o.p.pl[i]) if (o.p.pl[i] <= 5) ok = 0;
      end
    end
    chk("18.5.8.nested-object-dynamic-array-own-constraints", ok); $finish;
  end
endmodule
//// PROBE nested_rand_queue_outer_constraint
module t;
  class P; rand bit [7:0] pl[$]; rand int len; constraint c { pl.size() == len; foreach (pl[i]) pl[i] > 5; } endclass
  class T; rand P p; rand int z; function new(); p = new; endfunction
    constraint c { p.len inside {[2:4]}; z == p.pl.size() + 1; p.pl.size() > 1; } endclass
  T o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      else if (o.z != o.p.pl.size() + 1 || o.p.pl.size() != o.p.len || o.p.len < 2 || o.p.len > 4) ok = 0;
    end
    chk("18.5.8.container-constrains-nested-array-size", ok); $finish;
  end
endmodule
//// PROBE nested_null_handle_array
module t;
  class P; rand int q[$]; constraint c { q.size() == 3; } endclass
  class T; rand P p; rand int z; constraint c { z inside {[1:3]}; } endclass
  T o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 10; n++) if (!o.randomize() || o.z < 1 || o.z > 3) ok = 0;
    chk("18.5.8.null-handle-with-array-skipped", ok);
    o.p = new;
    for (int n = 0; n < 10; n++) if (!o.randomize() || o.p.q.size() != 3) ok = 0;
    chk("18.5.8.handle-set-later-array-solved", ok);
    $finish;
  end
endmodule
