// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// F9b (Carcilator finding): a continuous assignment with a delay on a plain single-driver wire is INERTIAL (IEEE 1800 10.3.3: a
// pending propagation is descheduled when the right-hand side changes). `assign #2000 y_assign = oe ? d : 1'bz;` with `d`
// toggling every 625 ps must therefore never change y_assign after its first value. Measured: iverilog 0 changes (LRM);
// Carcilator 16 changes, i.e. a transport delay. (The same delay on an INOUT port with a second driver IS inertial in Carcilator:
// f9_inertial_assign_delay.sv, the form the DDR4 shell used.) `y_transport` (non-blocking delay) is 16 in both.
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
    na = 0; nt = 0;
    repeat (16) begin d = ~d; #625; end   // one DQS burst: 8 cycles of 1250 ps
    #10000;
    $display("assign #2000 changes=%0d (LRM: 0), transport changes=%0d", na, nt);
    $finish;
  end
endmodule
