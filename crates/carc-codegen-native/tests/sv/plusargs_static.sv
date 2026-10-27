// $test$plusargs / $value$plusargs in an initial block next to a static clocked unit.
module plusargs_static;
  logic clk = 0;
  always #5 clk = ~clk;
  int iterations = 7;
  bit [7:0] byte_arg = 8'h11;
  bit [3:0] cnt;
  bit seen;
  initial begin
    seen = $test$plusargs("trace");
    if ($value$plusargs("iterations=%d", iterations)) $display("got iterations");
    if (!$value$plusargs("byte=%h", byte_arg)) $display("no byte arg");
  end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    $display("%0d %0d %h %b", cnt, iterations, byte_arg, seen);
    if (cnt == 4) $finish;
  end
endmodule
