// LRM 14.16: a clockvar may be driven by a synchronous drive "cb.sig <= v" through a hierarchical name or a virtual interface.
module dut;
  logic clk = 0; logic [3:0] sig;
  clocking cb @(posedge clk); output sig; endclocking
endmodule
module t;
  dut u();
  initial begin
    u.cb.sig <= 4'h5;
    #1 u.clk = 1; #1;
    if (u.sig === 4'h5) $display("PASS 14.16-hier-clockvar-drive"); else $display("FAIL 14.16-hier-clockvar-drive sig=%h", u.sig);
    $finish;
  end
endmodule
