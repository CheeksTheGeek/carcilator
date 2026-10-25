// Two instances of one interface, each reached through its own virtual interface variable that is
// only ever assigned one instance: members resolve statically; a handle compare still works.
interface Bus;
  logic [7:0] data;
endinterface

module t;
  Bus a ();
  Bus b ();
  virtual Bus va = a;
  virtual Bus vb;
  initial begin
    vb = b;
    #1 va.data = 8'h11;
    vb.data = 8'h22;
    $display("%h %h %h %h", a.data, b.data, va.data, vb.data);
  end
  initial begin
    @(vb.data) $display("vb changed to %h at %0t", vb.data, $time);
  end
  initial begin
    #3 $display("%s", va == vb ? "same" : "different");
    $finish;
  end
endmodule
