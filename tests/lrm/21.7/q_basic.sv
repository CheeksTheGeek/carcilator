// LRM 21.7.3.1, 21.7.4.2, 21.7.4.3: $dumpports names the instance whose ports are dumped; the
// extended VCD declares them as `$var port` with `<n` identifier codes in declaration order and
// writes `p<state> <strength0> <strength1> <id>` (input D/U/N/Z, output L/H/X/T, inout 0/1/?/F),
// and $vcdclose records the final time.
`timescale 1ns/1ns
module dut(input a, input [3:0] v, output o, output [1:0] q, inout io);
  assign o = a;
  assign q = v[1:0];
  assign io = a ? 1'bz : 1'b0;
endmodule
module top;
  reg a;
  reg [3:0] v;
  wire o;
  wire [1:0] q;
  wire io;
  dut u(a, v, o, q, io);
  initial begin
    $dumpports(top.u, "q_basic.vcd");
    a = 0; v = 4'b0101;
    #5 a = 1;
    #5 v = 4'b1x10;
    #5 $finish;
  end
endmodule
