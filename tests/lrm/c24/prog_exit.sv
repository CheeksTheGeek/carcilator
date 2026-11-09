`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  logic clk = 0; always #5 clk = ~clk;   // free-running clock: only the program's end stops the simulation
  program p;
    initial begin
      #12;
      $display("program-initial-done");
    end
  endprogram
  p pi();
  final $display("PASS 24.7.sim-ends-when-all-program-initials-done");
endmodule
