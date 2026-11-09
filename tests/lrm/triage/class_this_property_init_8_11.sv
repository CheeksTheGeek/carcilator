// LRM 8.11: `this` in a property initialiser is the object under construction (also when it is passed as an interface-class handle).
module t;
  interface class IC; pure virtual function int get(); endclass
  class Holder; IC ic; function new(IC i); ic = i; endfunction endclass
  class Impl implements IC;
    Holder h = new(this);
    virtual function int get(); return 7; endfunction
  endclass
  initial begin
    Impl o = new;
    if (o.h.ic != null && o.h.ic.get() == 7) $display("PASS 8.11-this-in-initialiser"); else $display("FAIL 8.11-this-in-initialiser");
    $finish;
  end
endmodule
