// LRM 21.7.2.3 scope types: a generate block is a `begin` scope; a variable in it can be selected by its path.
`timescale 1ns/1ns
module top;
  reg [1:0] in;
  generate for (genvar k = 0; k < 2; k = k + 1) begin : gen
    reg [1:0] loc;
    initial loc = k + 1;
  end endgenerate
  initial begin
    $dumpfile("p_gen.vcd");
    in = 3;
    $dumpvars(0, top.gen[1].loc);
    #1 $finish;
  end
endmodule
