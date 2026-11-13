`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// LRM 23.8 upward name resolution: a program (or module) nested in a module names the enclosing module's variables.
module t;
  bit clk = 0; always #5 clk = ~clk; bit x = 1; int f = 0, g = 0;
  program p;
    a1: assert property (@(posedge clk) x) else f++;
    initial begin
      #12 x = 0;
      #20 `CHK("24.3.program-upward-assert", f == 2)
      `CHK("23.8.program-upward-write", x == 0)
      $finish;
    end
  endprogram
  module m;
    always @(posedge clk) if (!x) g++;
    initial #32 `CHK("23.8.module-upward-always", g == 2)
  endmodule
  p pp();
  m mm();
endmodule
