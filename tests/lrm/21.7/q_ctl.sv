// LRM 21.7.3.2-21.7.3.5, 21.7.3.7: $dumpportsoff checkpoints every port as unknown (N for an
// input, X for an output) and stops the dump, $dumpportson checkpoints the current values and
// resumes, $dumpportsall checkpoints, $dumpportsflush writes nothing new, and a control task that
// names a file no $dumpports opened is ignored.
`timescale 1ns/1ns
module dut(input a, output o);
  assign o = ~a;
endmodule
module top;
  reg a;
  wire o;
  dut u(a, o);
  initial begin
    $dumpports(u, "q_ctl.vcd");
    a = 0;
    #2 a = 1;
    #2 $dumpportsoff;
    #2 a = 0;
    #2 $dumpportson;
    #2 a = 1;
    #2 $dumpportsall("q_ctl.vcd");
    #2 $dumpportsflush;
    #2 $dumpportsoff("nosuch.vcd");
    #2 a = 0;
    #2 $finish;
  end
endmodule
