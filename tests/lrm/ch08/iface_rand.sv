// LRM 8.26.9: randomize() on a handle of an interface class randomizes the object it refers to.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE iface_randomize
module t;
  interface class I; pure virtual function int f(); endclass
  class C implements I; rand int x; virtual function int f(); return x; endfunction constraint c { x == 7; } endclass
  class D implements I; rand int y; virtual function int f(); return y; endfunction constraint c { y inside {[20:22]}; } endclass
  class E extends D; rand int z; constraint ce { z == 3; y == 21; } endclass
  C c = new; D d = new; E e = new; I i; int ok;
  initial begin
    i = c; ok = i.randomize();
    chk("8.26.9-randomize-implementing-class", ok == 1 && i.f() == 7);
    i = d; ok = i.randomize();
    chk("8.26.9-randomize-other-implementing-class", ok == 1 && i.f() >= 20 && i.f() <= 22);
    i = e; ok = i.randomize();
    chk("8.26.9-randomize-derived-implementing-class", ok == 1 && i.f() == 21 && e.z == 3);
    i = null; ok = i.randomize();
    chk("8.26.9-randomize-null-handle-fails", ok == 0);
    $finish;
  end
endmodule
