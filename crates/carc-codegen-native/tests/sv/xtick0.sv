// Lane v9-tick: a #0 process in the step of some toggles (Inactive region work beside the generator), the other
// steps are the generator alone.
module xtick0;
  reg clk = 0;
  integer a = 0, b = 0, c = 0;
  always #5 clk = !clk;
  always @(posedge clk) a <= a + 1;
  initial forever begin
    #10;
    #0 b = a;
    #0 c = c + b;
    $display("t=%0t clk=%b a=%0d b=%0d c=%0d", $time, clk, a, b, c);
  end
  initial begin
    #95;
    $display("t=%0t a=%0d b=%0d c=%0d", $time, a, b, c);
    $finish;
  end
endmodule
