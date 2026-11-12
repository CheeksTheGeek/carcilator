// LRM 14.9: clocking blocks over interface signals in a program
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE iface_program
interface bus_A (input clk);
  logic [15:0] data;
  logic write;
  modport test (input data, output write, input clk);
endinterface
program test(bus_A.test a);
  clocking cd1 @(posedge a.clk);
    input data = a.data;
    output write = a.write;
  endclocking
  initial begin
    @(cd1);
    chk("14.9.iface-input-sample", cd1.data == 16'h0000);
    cd1.write <= 1;
    @(cd1);
    chk("14.9.iface-output-drive", a.write == 1);
    @(cd1);
    chk("14.9.iface-input-sample2", cd1.data == 16'h00AB);
    $finish;
  end
endprogram
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_A ba(clk);
  test main(ba);
  initial begin ba.data = 0; #12 ba.data = 16'h00AB; end
endmodule
//// PROBE iface_clocking_inside
interface bus_B (input clk);
  logic [7:0] cmd = 0; logic enable = 0;
  clocking cb @(posedge clk); input enable; output cmd; endclocking
  modport tb (clocking cb);
endinterface
module t;
  logic clk = 0; always #5 clk = ~clk;
  bus_B b(clk);
  initial begin
    @(b.cb);
    b.cb.cmd <= 8'h3C;
    @(b.cb); #1;
    chk("14.9.clocking-in-interface", b.cmd == 8'h3C);
    $finish;
  end
endmodule
//// PROBE vif_clocking_drive
interface bus_C (input clk);
  bit w = 0; bit [7:0] r = 5;
  clocking cb @(posedge clk); output w; input r; endclocking
  modport tb (clocking cb);
endinterface
class Driver;
  virtual bus_C vif;
  virtual bus_C.tb mvif;
  task pulse();
    @(vif.cb);
    vif.cb.w <= 1;                                               // drive through a virtual interface handle
    @(mvif.cb);
    mvif.cb.w <= 0;
  endtask
endclass
module t;
  bit clk = 0; always #5 clk = ~clk;                             // posedges 5, 15, 25, ...
  bus_C c1(clk), c2(clk);
  Driver d1 = new, d2 = new;
  initial begin
    d1.vif = c1; d1.mvif = c1; d2.vif = c2; d2.mvif = c2;
    fork d1.pulse(); join_none
    #6 chk("14.9.vif-clocking-drive", c1.w == 1 && c2.w == 0);
    #10 chk("14.9.vif-modport-clocking-drive", c1.w == 0);
    fork d2.pulse(); join_none                                   // drives c2 at 25, not c1
    #10 chk("14.9.vif-clocking-drive-selects-instance", c2.w == 1 && c1.w == 0);
    $finish;
  end
endmodule
