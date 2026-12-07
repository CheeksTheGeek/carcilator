// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SSIC RRAP testbench (README 7.53): an RRAP Master and an RRAP Target (rrap.sv) over the defined-here serial interface, watched by the RRAP checker of crates/usb3 (SSIC-1 .. SSIC-6) in the
// foreign module ssic_mon. +SSICFAULT=n: see rrap.sv. Prints "USB3 E2E PASS / FAIL" and "USB3 RULES" like the usb3 testbench.
`timescale 1ps/1ps

module tb;
  logic clk = 1'b0;
  always #500000 clk = ~clk;   // 1 MHz: one bit per microsecond (a PWM-G1 class bit rate, defined here)
  wire m2t_v, m2t_d, t2m_v, t2m_d, mdone, mbad;

  rrap_master master (.clk(clk), .m2t_v(m2t_v), .m2t_d(m2t_d), .t2m_v(t2m_v), .t2m_d(t2m_d), .done(mdone), .bad(mbad));
  rrap_target target (.clk(clk), .m2t_v(m2t_v), .m2t_d(m2t_d), .t2m_v(t2m_v), .t2m_d(t2m_d));
  ssic_mon mon (.clk(clk), .m2t_v(m2t_v), .m2t_d(m2t_d), .t2m_v(t2m_v), .t2m_d(t2m_d), .mdone(mdone), .mbad(mbad));
endmodule
