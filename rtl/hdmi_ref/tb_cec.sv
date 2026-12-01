// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CEC testbench: one or two RTL CEC devices (cec_src.sv, logical addresses 4 and 8, the same script: polling message, <Give Physical Address>, <Give OSD Name>,
// <Get CEC Version>, <Give Device Vendor ID>) and the Carcilator TV model (hdmi_cec_node, logical address 0: acknowledges and answers) on the wired-AND CEC line, watched by the CEC line
// checker (hdmi_cec_mon), which ends the run once the RTL devices are done (and checks the frame and message counts).
//   NINIT = 2: both devices start at the same microsecond, so arbitration (CEC 9.2) decides who sends first.
//   +CECSRC_FAULT=n  fault of device A (cec_src.sv: n and the rule it breaks), +CEC_FAULT=acklow (the TV holds its acknowledge 1.2 ms: CEC-T6), +HDMI_QUIET
// Output: "CEC E2E PASS [...]" / "CEC E2E FAIL [...]" and "HDMI RULES [...] ids" (printed by the monitor), "CEC TB scoreboard" lines for a missing or wrong answer, or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int NINIT = 1;
  parameter int EXPECT_RX = 5;
  parameter int EXPECT_FRAMES = 9;
  parameter longint WATCH_US = 6000000;

  logic clk = 1'b0;
  always #500000 clk = ~clk;          // 1 MHz
  logic rst_n = 1'b0;
  initial #20000000 rst_n = 1'b1;

  logic [4:0] fault;
  integer fv;
  initial begin
    fault = 5'd0;
    if ($value$plusargs("CECSRC_FAULT=%d", fv)) fault = fv[4:0];
  end

  wire a_lo, b_lo, n_lo;
  logic glitch_lo = 1'b0;
  wire cec = ~(a_lo | b_lo | n_lo | glitch_lo);

  // +CEC_GLITCH=1: a 100 us low spike 1.9 ms after the falling edge of data bit 3 of the first frame the TV initiates (the next bit of the TV's header is a 1, so the TV's
  // sample of it sees the error notification low and the initiator retransmits, CEC 7.4) (a falling edge less than the minimum bit period 2.05 ms
  // after the previous one: the RTL followers answer with an error notification, CEC 7.4; the spike itself is a bit period violation, CEC-T3)
  integer gv;
  logic glitch_en;
  initial begin
    glitch_en = 1'b0;
    if ($value$plusargs("CEC_GLITCH=%d", gv)) glitch_en = (gv != 0);
  end
  int unsigned cyc = 0, tv_fall_c = 0, g_start = 0;
  logic n_q = 1'b0, g_armed = 1'b0, g_done = 1'b0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    n_q <= n_lo;
    if (n_lo && !n_q) tv_fall_c <= cyc;
    if (!n_lo && n_q && (cyc - tv_fall_c) > 3000 && glitch_en && !g_armed && !g_done) begin
      g_armed <= 1'b1;
      g_start <= tv_fall_c + 4500 + 3 * 2400 + 1900;
    end
    if (g_armed && cyc == g_start) glitch_lo <= 1'b1;
    if (g_armed && cyc == g_start + 100) begin
      glitch_lo <= 1'b0;
      g_armed <= 1'b0;
      g_done <= 1'b1;
    end
  end
  wire a_done, a_fail, b_done, b_fail;
  wire [7:0] a_sent, b_sent, a_lost, b_lost;

  cec_src #(.ADDR(4'd4), .START_US(3000), .FAULT_ON(1)) devA (.clk(clk), .rst_n(rst_n), .cec_i(cec), .cec_lo(a_lo), .fault(fault), .done(a_done), .fail(a_fail), .sent_frames(a_sent), .arb_lost(a_lost));
  if (NINIT > 1) begin : g_b
    cec_src #(.ADDR(4'd8), .START_US(3000), .FAULT_ON(0)) devB (.clk(clk), .rst_n(rst_n), .cec_i(cec), .cec_lo(b_lo), .fault(5'd0), .done(b_done), .fail(b_fail), .sent_frames(b_sent), .arb_lost(b_lost));
  end else begin : g_nb
    assign b_lo = 1'b0;
    assign b_done = 1'b1;
    assign b_fail = 1'b0;
    assign b_sent = 8'd0;
    assign b_lost = 8'd0;
  end

  hdmi_cec_node #(.ADDR(0), .PHYS(0), .DEVTYPE(0), .WAKE_PS(1000000)) tv (.wake(clk), .cec(cec), .cec_lo(n_lo));

  logic script_done = 1'b0;
  int unsigned settle = 0;
  always @(posedge clk) begin
    if (((a_done === 1'b1) && (b_done === 1'b1)) || a_fail === 1'b1 || b_fail === 1'b1) begin
      settle <= settle + 1;
      if (settle == 30000) begin
        script_done <= 1'b1;
        $display("CEC TB: frames sent A=%0d B=%0d, arbitration lost A=%0d B=%0d", a_sent, b_sent, a_lost, b_lost);
      end
    end
  end
  always @(posedge clk) begin
    if (a_fail === 1'b1 && settle == 1) $display("CEC TB scoreboard: device A (address 4) did not get the answers it waits for");
    if (b_fail === 1'b1 && settle == 1) $display("CEC TB scoreboard: device B (address 8) did not get the answers it waits for");
  end

  wire [31:0] viol;
  hdmi_cec_mon #(.EXPECT_RX(EXPECT_RX), .EXPECT_FRAMES(EXPECT_FRAMES), .WAKE_PS(1000000)) mon (.wake(clk), .cec(cec), .script_done(script_done), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("CEC E2E FAIL: watchdog (%0d us) a_done=%b b_done=%b viol=%0d", WATCH_US, a_done, b_done, viol);
    $finish;
  end
endmodule
