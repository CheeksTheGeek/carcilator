// LRM 21.7.2.1-21.7.2.2: wide vectors, a one-bit vector declaration, an ascending range and a
// packed multi-dimensional array are each one vector variable; memories are not dumped.
`timescale 1ns/1ns
module top;
  reg [99:0] w;
  reg [0:0] one;
  reg [0:7] up;
  reg [3:0][1:0] pk;
  reg [7:0] mem [0:3];
  initial begin
    $dumpfile("p_vec.vcd");
    w = 100'd1 << 99 | 100'd1;
    one = 1; up = 8'b0000_0101; pk = 8'b1001_0011;
    mem[0] = 8'hff;
    $dumpvars;
    #1 w = 100'd0; one = 0; up = 8'hff;
    #1 $finish;
  end
endmodule
