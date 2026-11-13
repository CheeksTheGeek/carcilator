// LRM 18.4, 18.5.8: random objects held in associative arrays: the objects are randomized with
// their owner and the owner's constraints reach their members
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE assoc_objects
module t;
  class Item; rand int val; rand bit [3:0] k; endclass
  class Own; rand Item m[string]; rand Item n[int];
    constraint c { foreach (m[s]) m[s].val inside {[10:20]}; foreach (n[i]) { n[i].val > 100; n[i].k < 3; } }
    function new(); m["a"] = new; m["b"] = new; n[5] = new; n[9] = new; n[2] = new; endfunction endclass
  Own o = new; int ok = 1; int keys = 1;
  initial begin
    for (int r = 0; r < 20; r++) begin
      if (!o.randomize()) ok = 0;
      else begin
        foreach (o.m[s]) if (!(o.m[s].val inside {[10:20]})) ok = 0;
        foreach (o.n[i]) if (!(o.n[i].val > 100 && o.n[i].k < 3)) ok = 0;
      end
      if (o.m.size() != 2 || o.n.size() != 3) keys = 0;
    end
    chk("assoc-objects.element-constraints", ok); chk("assoc-objects.keys-kept", keys); $finish;
  end
endmodule
//// PROBE assoc_objects_nested
module t;
  class A; rand bit a; rand bit [1:0] rc; endclass
  class B; rand A mb; function new(); mb = new; endfunction endclass
  class C; bit en; rand B mc[int];
    constraint c { foreach (mc[i]) { en == 0 -> mc[i].mb.a == 1'b1; mc[i].mb.rc < 3; } }
    function new(); for (int k = 0; k < 3; k++) mc[k] = new; endfunction endclass
  C o = new; int ok = 1;
  initial begin
    for (int r = 0; r < 20; r++) begin
      if (!o.randomize()) ok = 0;
      else foreach (o.mc[i]) if (o.mc[i].mb.a != 1 || o.mc[i].mb.rc >= 3) ok = 0;
    end
    chk("assoc-objects.nested-handle-members", ok); $finish;
  end
endmodule
