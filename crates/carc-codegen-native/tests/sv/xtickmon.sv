// Lane v9-tick: a clock generator with a $monitor and a $strobe (Postponed region work in the toggle's step).
module xtickmon;
  reg clk = 0;
  integer n = 0;
  always #5 clk <= !clk;
  always @(posedge clk) n <= n + 1;
  initial $monitor("t=%0t clk=%b n=%0d", $time, clk, n);
  always @(negedge clk) $strobe("strobe t=%0t n=%0d", $time, n);
  initial begin
    #52;
    $finish;
  end
endmodule
