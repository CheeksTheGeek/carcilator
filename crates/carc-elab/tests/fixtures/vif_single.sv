// A virtual interface of an interface with one instance: handle compare, member read/write,
// event on a member, output-argument through the handle, task call through the handle.
interface Bus;
  logic [7:0] data;
  bit flag;
  task bump(input int n);
    data = data + n[7:0];
  endtask
endinterface

module t;
  Bus intf ();
  virtual Bus vif = intf;
  virtual Bus none;

  function void put(output logic [7:0] o, input logic [7:0] v);
    o = v;
  endfunction

  initial begin
    @(posedge vif.flag) $display("flag seen data=%0d", vif.data);
  end

  initial begin
    $display("vif %s null, none %s null", vif == null ? "is" : "is not", none == null ? "is" : "is not");
    #1 vif.data = 8'd5;
    vif.bump(3);
    put(vif.data, vif.data + 8'd1);
    $display("data=%0d intf.data=%0d", vif.data, intf.data);
    none = vif;
    none.flag = 1;
    #1 $display("via none: %0d", none.data);
  end
endmodule
