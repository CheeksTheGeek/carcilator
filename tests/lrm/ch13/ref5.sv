`include "chk.svh"
// 13.5.2: ref formals of class methods are references to the caller's variable.
//@rule 13.5.2-ref-class-method-local
module r_13_5_2_ref_class_method_local;
  class C; task automatic t(ref int r); r = 1; #2 r += 4; endtask endclass
  C c = new; int mid = -1, fin = -1;
  initial begin
    automatic int x = 0;
    fork c.t(x); begin #1 mid = x; end join
    fin = x;
    `CHK("13.5.2-ref-class-method-local", mid == 1 && fin == 5)
  end
endmodule
//@rule 13.5.2-ref-class-method-property
module r_13_5_2_ref_class_method_property;
  class D; int val = 0; endclass
  class C; task automatic t(ref int r); r = 3; #2 r = 9; endtask endclass
  C c = new; D d = new; int mid = -1;
  initial begin
    fork c.t(d.val); begin #1 mid = d.val; end join
    `CHK("13.5.2-ref-class-method-property", mid == 3 && d.val == 9)
  end
endmodule
//@rule 13.5.2-ref-class-method-static
module r_13_5_2_ref_class_method_static;
  class C; static task automatic t(ref int r); r = 2; #2 r = 6; endtask endclass
  int v = 0; int mid = -1;
  initial begin
    fork C::t(v); begin #1 mid = v; end join
    `CHK("13.5.2-ref-class-method-static", mid == 2 && v == 6)
  end
endmodule
//@rule 13.5.2-ref-class-method-return
module r_13_5_2_ref_class_method_return;
  class C;
    int calls = 0;
    function int bump(ref int r); calls++; r += 10; return r; endfunction
  endclass
  C c = new; int v = 1, got = -1;
  initial begin
    got = c.bump(v);
    got += c.bump(v);
    `CHK("13.5.2-ref-class-method-return", v == 21 && got == 11 + 21 && c.calls == 2)
  end
endmodule
//@rule 13.5.2-ref-class-method-nested
module r_13_5_2_ref_class_method_nested;
  function automatic void inc(ref int x); x++; endfunction
  class C; task automatic t(ref int r); inc(r); #2 inc(r); endtask endclass
  C c = new; int v = 0; int mid = -1;
  initial begin
    fork c.t(v); begin #1 mid = v; end join
    `CHK("13.5.2-ref-class-method-nested", mid == 1 && v == 2)
  end
endmodule
//@rule 13.5.2-ref-class-method-queue-element
module r_13_5_2_ref_class_method_queue_element;
  class C; task automatic t(ref int r); r = 5; #2 r = 6; endtask endclass
  C c = new; int q[$] = '{1, 2, 3}; int mid = -1;
  initial begin
    fork c.t(q[1]); begin #1 mid = q[1]; q.push_front(0); end join
    `CHK("13.5.2-ref-class-method-queue-element", mid == 5 && q.size() == 4 && q[2] == 6 && q[1] == 1)
  end
endmodule
//@rule 13.5.2-ref-class-method-virtual
module r_13_5_2_ref_class_method_virtual;
  class B; virtual task t(ref int r); r = 1; #2 r = 2; endtask endclass
  class D extends B; virtual task t(ref int r); r = 10; #2 r = 20; endtask endclass
  B b = new; D d = new; B bd; int v = 0, w = 0, mv = -1, mw = -1;
  initial begin
    bd = d;
    fork b.t(v); bd.t(w); begin #1 mv = v; mw = w; end join
    `CHK("13.5.2-ref-class-method-virtual", mv == 1 && mw == 10 && v == 2 && w == 20)
  end
endmodule
//@rule 13.5.2-ref-class-method-virtual-inherited
module r_13_5_2_ref_class_method_virtual_inherited;
  class B; virtual function void inc(ref int r); r += 1; endfunction endclass
  class M extends B; endclass
  class D extends M; virtual function void inc(ref int r); r += 100; endfunction endclass
  B b0 = new; M m = new; D d = new; B h; int v = 0;
  initial begin
    h = b0; h.inc(v); h = m; h.inc(v); h = d; h.inc(v);
    `CHK("13.5.2-ref-class-method-virtual-inherited", v == 102)
  end
endmodule
