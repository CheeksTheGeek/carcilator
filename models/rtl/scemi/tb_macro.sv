// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench of the macro-based example: two controlled clocks, the DUT and its transactor (rtl/scemi/macro_dut.sv), the host service.
// The host program (Rust, crates/scemi-carc/src/mi_hosts.rs) sends operand pairs and checks the products and the controlled-time
// behaviour. Build-time parameters BAD = n instantiate an infrastructure linker error: 1 two clock ports with one ClockNum
// (SCEMI-M-CLK-NUM), 2 Phase >= DutyHi + DutyLo (SCEMI-M-CLK-PHASE), 3 a ratio below 1/1 (SCEMI-M-CLK-RATIO), 4 a clock control
// without a clock port (SCEMI-M-CLK-BINDING). MIDEDGE = 1: the cclock of `fast` is a quarter uclock late (SCEMI-M-CLK-ALIGN).
`timescale 1ps/1ps

module tb;
  parameter int BAD = 0;
  parameter int MIDEDGE = 0;

  logic fast_clk, slow_clk, creset_f, creset_s;
  SceMiClockPort #(.ClockNum(1), .RatioNumerator(1), .RatioDenominator(1), .DutyHi(0), .DutyLo(100), .Phase(0), .ResetCycles(4),
                   .FAULT_MIDEDGE(MIDEDGE)) fast (.Cclock(fast_clk), .Creset(creset_f));
  SceMiClockPort #(.ClockNum((BAD == 1) ? 1 : 2), .RatioNumerator((BAD == 3) ? 1 : 4), .RatioDenominator((BAD == 3) ? 2 : 1),
                   .DutyHi(50), .DutyLo(50), .Phase((BAD == 2) ? 100 : 0), .ResetCycles(2)) slow (.Cclock(slow_clk), .Creset(creset_s));

  logic go, done;
  logic [31:0] a, b, result, cnt_fast, cnt_slow;
  mul_dut dut (.cclk(fast_clk), .creset(creset_f), .go(go), .a(a), .b(b), .done(done), .result(result), .cnt(cnt_fast));
  slow_dut sdut (.cclk(slow_clk), .creset(creset_s), .cnt(cnt_slow));
  macro_xactor #(.SLOWNUM((BAD == 1) ? 1 : 2)) x (.fast_clk(fast_clk), .slow_clk(slow_clk), .creset(creset_f), .go(go), .a(a), .b(b), .done(done),
                  .result(result), .cnt_fast(cnt_fast), .cnt_slow(cnt_slow));

  if (BAD == 4) begin : g_unbound
    SceMiClockControl #(.ClockNum(9)) orphan (.Uclock(), .Ureset(), .ReadyForCclock(1'b1), .CclockEnabled(), .ReadyForCclockNegEdge(1'b1),
                                              .CclockNegEdgeEnabled());
  end

  scemi_mi_host #(.WATCHDOG_CYCLES(400000)) host ();
endmodule
