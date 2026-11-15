// Lane v9-tick: a dynamic process on the clock's negedge (a delay in its body keeps it event-driven), $display in
// the toggle's step, and a second generator that lands on the same time as the first.
module xtickdyn;
  reg clk = 0, c2 = 0;
  integer pe = 0, ne = 0, t2 = 0;
  always #5 clk = !clk;
  always #10 c2 = !c2;
  always @(posedge clk) pe = pe + 1;
  always @(negedge clk) begin
    #1 ne = ne + 1;
    $display("t=%0t ne=%0d pe=%0d", $time, ne, pe);
  end
  always @(c2) t2 = t2 + 1;
  initial begin
    #77;
    $display("t=%0t pe=%0d ne=%0d t2=%0d", $time, pe, ne, t2);
    $finish;
  end
endmodule
