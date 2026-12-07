// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// F9: the DDR4 shell's pad drivers `assign #(tDQSCK_PS) PIN = oe ? v : 1'bz;` (inout port, second driver on the net: the FPGA's IOBUF)
// swallow every pulse shorter than the delay: IEEE 1800 10.3.3 makes a continuous-assignment delay INERTIAL, and with the LiteDRAM
// bench's 2000 ps board round trip against DDR4-1600 beats 625 ps apart neither DQS nor most DQ bits ever reach the pad
// (this was THE cause of the X reads of docs/ref/litedram-ddr4.md). `pad_a` is that form, `pad_b` the form gen_shell.py emits now:
// the enable and the value are delayed with non-blocking assignments (transport), then muxed by a delay-free assign.
// Stimulus: oe = 1, d toggles every 625 ps (16 beats). Expected: pad_a changes 0 times after its first value, pad_b 15 times,
// 2000 ps late. Measured: iverilog and Carcilator both give pad_a 0 / pad_b 16 (16 = the 16 toggles; the LRM-conforming result). Verilator
// rejects the tristate form (not pursued).
`timescale 1ps/1ps
module drv_a #(parameter integer D = 2000) (inout p, input oe, input v);
  assign #(D) p = oe ? v : 1'bz;
endmodule
module drv_b #(parameter integer D = 2000) (inout p, input oe, input v);
  reg oe_d = 1'b0, v_d = 1'b0;
  always @(*) begin oe_d <= #(D) oe; v_d <= #(D) v; end
  assign p = oe_d ? v_d : 1'bz;
endmodule
module tb;
  reg d = 0, oe = 1;
  wire pad_a, pad_b;
  assign pad_a = 1'bz;                    // the other driver of the net (the PHY's IOBUF, here released)
  assign pad_b = 1'bz;
  drv_a a (.p(pad_a), .oe(oe), .v(d));
  drv_b b (.p(pad_b), .oe(oe), .v(d));
  integer na = 0, nb = 0; time t_first = 0, t_last = 0;
  always @(pad_a) na = na + 1;
  always @(pad_b) begin nb = nb + 1; if (nb == 1) t_first = $time; t_last = $time; end
  initial begin
    #10000;
    na = 0; nb = 0;
    repeat (16) begin d = ~d; #625; end   // one DQS burst: 8 cycles of 1250 ps
    #10000;
    $display("pad_a (assign #2000) changes=%0d, pad_b (transport) changes=%0d, first at %0t last at %0t (stimulus 10000..19375 + 2000)", na, nb, t_first, t_last);
    $finish;
  end
endmodule
