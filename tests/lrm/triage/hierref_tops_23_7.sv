// LRM 23.7 / 23.5: a hierarchical name can start at another top-level module (no common ancestor), also from a class method
// and as a task call.
module dut;
// verilator lint_off MULTITOP
  bit [15:0] acp;
  task bump(input int by);
    acp = acp + 16'(by);
  endtask
endmodule

module t;
  class Cls;
    static task rw();
      dut.acp++;
    endtask
  endclass
  initial begin
    Cls c = new;
    c.rw();
    dut.bump(10);
    #1;
    if (dut.acp == 11) $display("PASS 23.7-other-top-from-class-and-task"); else $display("FAIL 23.7-other-top-from-class-and-task acp=%0d", dut.acp);
    $finish;
  end
endmodule
