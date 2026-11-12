`include "chk.svh"
//@rule 8.26.1-general
module r_8_26_1_general;
  interface class IA; pure virtual function int f(); endclass
  interface class IB; pure virtual function int g(); endclass
  class C implements IA, IB; virtual function int f(); return 1; endfunction virtual function int g(); return 2; endfunction endclass
  C c = new; IA a; IB b;
  initial begin a = c; b = c; `CHK("8.26.1-general", a.f() == 1 && b.g() == 2) end
endmodule
//@rule 8.26.8-general
module r_8_26_8_general;
  interface class IA; pure virtual function int f(int x = 5); endclass
  class C implements IA; virtual function int f(int x = 5); return x * 2; endfunction endclass
  C c = new; IA a;
  initial begin a = c; `CHK("8.26.8-general", a.f() == 10 && a.f(3) == 6) end
endmodule
//@neg 8.26.8-default-mismatch
module n;
  interface class IA; pure virtual function int f(int x = 5); endclass
  class C implements IA; virtual function int f(int x = 6); return x; endfunction endclass
  C c = new;
endmodule
//@neg 8.26.9-constraint
module n; interface class I; constraint c { 1 == 1; } endclass endmodule
//@neg 8.26.9-rand
module n; interface class I; rand int x; endclass endmodule
//@neg 8.26.9-covergroup
module n; interface class I; covergroup cg; endgroup endclass endmodule
//@rule 8.26.9-randomize
module r_8_26_9_randomize;
  interface class I; pure virtual function int f(); endclass
  class C implements I; rand int x; virtual function int f(); return x; endfunction constraint c { x == 7; } endclass
  C c = new; I i; int ok;
  initial begin i = c; ok = i.randomize(); `CHK("8.26.9-randomize", ok == 1 && i.f() == 7) end
endmodule
