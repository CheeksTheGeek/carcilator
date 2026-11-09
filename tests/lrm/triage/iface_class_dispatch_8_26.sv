// LRM 8.26: calls through an interface-class handle reach the implementing class's method, whatever its vtable layout:
// two interfaces, a diamond, an implementation inherited from a base class, and an override in a derived class.
module t;
  interface class IA; pure virtual function int a(); endclass
  interface class IB; pure virtual function int b(); endclass
  interface class IAB extends IA, IB; pure virtual function int ab(); endclass
  class Base;
    virtual function int pad1(); return 100; endfunction
    virtual function int pad2(); return 200; endfunction
    function int b(); return 20; endfunction   // implements IB.b inherited by Impl
  endclass
  class Impl extends Base implements IAB;
    virtual function int a(); return 10; endfunction
    virtual function int ab(); return 30; endfunction
  endclass
  class Der extends Impl;
    virtual function int a(); return 11; endfunction
  endclass
  class Other implements IA;
    virtual function int x(); return 0; endfunction
    virtual function int a(); return 77; endfunction
  endclass
  IA ia; IB ib; IAB iab; Impl m; Der d; Other o;
  initial begin
    m = new; d = new; o = new;
    ia = m; ib = m; iab = m;
    if (ia.a() == 10 && ib.b() == 20 && iab.ab() == 30 && iab.a() == 10 && iab.b() == 20) $display("PASS 8.26-iface-dispatch"); else $display("FAIL 8.26-iface-dispatch");
    ia = d; iab = d;
    if (ia.a() == 11 && iab.a() == 11 && iab.ab() == 30) $display("PASS 8.26-iface-derived-override"); else $display("FAIL 8.26-iface-derived-override");
    ia = o;
    if (ia.a() == 77 && m.pad1() == 100 && d.pad2() == 200) $display("PASS 8.26-iface-other-layout"); else $display("FAIL 8.26-iface-other-layout");
    $finish;
  end
endmodule
