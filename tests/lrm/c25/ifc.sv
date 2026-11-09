`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
interface bus_if #(parameter int W = 8) (input logic clk);
  logic [W-1:0] data; logic valid, ready;
  int count = 0;
  modport master (output data, valid, input ready, clk);
  modport slave  (input data, valid, clk, output ready);
  modport mon (import task note(), input data);
  clocking cb @(posedge clk); input valid; output ready; endclocking
  task automatic note(); count++; endtask
  function automatic logic [W-1:0] peek(); return data; endfunction
  function automatic int width(); return W; endfunction
endinterface
module prod(bus_if.master m);
  initial begin m.data = 8'hA5; m.valid = 1; end
endmodule
module cons(bus_if.slave s);
  always_comb s.ready = s.valid;
endmodule
module watch(bus_if.mon m);
  initial begin #2 m.note(); m.note(); end
endmodule
interface simple_if; logic a, b; endinterface
module gen_if_user #(parameter int N = 2) (simple_if ports [N]); 
  initial ports[1].a = 1;
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  bus_if #(.W(8)) b(clk);
  bus_if #(.W(16)) b16(clk);
  simple_if sarr [2] ();
  prod p(b); cons c(b); watch w(b);
  gen_if_user #(2) g(.ports(sarr));
  bus_if b_arr [2] (clk);
  initial begin
    #1;
    `CHK("25.3.iface-signal-shared", b.data == 8'hA5 && b.valid == 1)
    `CHK("25.5.modport-slave-drives-ready", b.ready == 1)
    #3;
    `CHK("25.7.iface-task-via-modport", b.count == 2)
    `CHK("25.7.iface-function", b.peek() == 8'hA5)
    `CHK("25.8.parameterized-iface", b16.width() == 16 && b.width() == 8)
    `CHK("25.4.iface-port-array", sarr[1].a == 1)
    `CHK("25.10.hier-access-iface-signal", t.b.valid == 1)
    `CHK("25.3.iface-array", b_arr[1].width() == 8)
    $finish;
  end
endmodule
