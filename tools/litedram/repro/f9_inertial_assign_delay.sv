// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// F9: a continuous assignment with a delay is INERTIAL (IEEE 1800 10.3.3: a pulse shorter than the delay is rejected).
// The generated DDR4 shell (tools/ddr4/gen_shell.py) drives DQ/DQS with `assign #(tDQSCK_PS) DQSL_t = oe ? v : 1'bz;`; with the
// LiteDRAM bench's tDQSCK_PS = 2000 ps and DDR4-1600 beats 625 ps apart, an inertial delay removes the strobe and the data.
// `y_assign` is the shell's form, `y_transport` a transport delay (`always @(*) y <= #d ...`). Expected (LRM): y_assign never
// changes (0 edges), y_transport follows with every edge 2000 ps late (16 edges).
`timescale 1ps/1ps
module tb;
  reg d = 0, oe = 1;
  wire y_assign;
  reg y_transport = 1'bz;
  assign #2000 y_assign = oe ? d : 1'bz;
  always @(*) y_transport <= #2000 (oe ? d : 1'bz);
  integer na = 0, nt = 0;
  always @(y_assign) na = na + 1;
  always @(y_transport) nt = nt + 1;
  initial begin
    #10000;
    repeat (16) begin d = ~d; #625; end   // one DQS burst: 8 cycles of 1250 ps
    #10000;
    $display("inertial assign edges=%0d (LRM: 0 once pulses < 2000 ps), transport edges=%0d", na - 1, nt - 1);
    $finish;
  end
endmodule
