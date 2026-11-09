// LRM 21.7.1.5: $dumplimit(n): when the file reaches n bytes the dump stops and a comment says so.
`timescale 1ns/1ns
module top;
  reg c = 0;
  reg [7:0] n = 0;
  always #1 begin c = ~c; n = n + 1; end
  initial begin
    $dumpfile("p_limit.vcd");
    $dumpvars;
    $dumplimit(400);
    #200 $finish;
  end
endmodule
