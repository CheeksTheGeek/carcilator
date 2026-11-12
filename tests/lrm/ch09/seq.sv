`include "chk.svh"
//@rule 9.2.2.2.2-general
module r_9_2_2_2_2_general;
  logic a = 1, y, y2; int g = 10, z; int n = 0;
  function automatic int f(int x); return x + g; endfunction
  always_comb begin y = a; n++; end
  always @* y2 = a;
  always_comb z = f(a);
  initial begin
    #1; `CHK("9.2.2.2.2-general/a", n == 1 && y === 1'b1 && y2 === 1'bx && z == 11)
    g = 20; #1; `CHK("9.2.2.2.2-general/b", z == 21)
  end
endmodule
//@rule 9.4.4-general
module r_9_4_4_general;
  logic clk = 0, a = 0, b = 0; bit seen = 0;
  sequence s; @(posedge clk) a ##1 b; endsequence
  initial forever #1 clk = ~clk;
  initial begin wait (s.triggered); seen = 1; end
  initial begin #1 a = 1; #2 a = 0; b = 1; #8 `CHK("9.4.4-general", seen); $finish; end
endmodule
