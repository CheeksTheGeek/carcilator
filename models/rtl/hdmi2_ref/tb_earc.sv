// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-EARC testbench (Common Mode Data Channel): the reference eARC RX (earc_rx.sv) against the Rust eARC TX model (hdmi2_earc_tx: discovery, heartbeat, Capabilities Data
// Structure read, latency request) with the Rust CMDC checker (hdmi2_earc_mon) on the wires. Clock 10 MHz (one bit time = 10 clocks).
//   +SEED=n          jitter of the testbench-side choices inside their legal ranges: HPD time, the TX's first heartbeat delay (1 .. 7 ms after COMMA OFF), heartbeat period
//                    (45 .. 55 ms) and the latency request (0 .. 250)
//   +EARC_FAULT=n    the defect of earc_rx.sv (table at the end of that file)
//   +MIN_COMMAS=n, +READ_CDS=0|1  the TX model's behaviour (read by the Rust modules)
// The run ends RUN_MS after the start; the monitor then prints "EARC E2E PASS [...] counters" / "EARC E2E FAIL [...]" and "HDMI RULES [...] ids".
`timescale 1ps/1ps

module tb;
  parameter int RUN_MS = 700;
  parameter longint WATCH_US = 4000000000;

  logic clk = 1'b0;
  always #50000 clk = ~clk;           // 10 MHz
  logic rst_n = 1'b0;
  initial #1000000 rst_n = 1'b1;

  integer sv, fv;
  logic [31:0] seed;
  logic [7:0] fault;
  initial begin
    seed = 32'd0; fault = 8'd0;
    if ($value$plusargs("SEED=%d", sv)) seed = sv[31:0];
    if ($value$plusargs("EARC_FAULT=%d", fv)) fault = fv[7:0];
  end

  wire hpd, m_en, m_lvl, s_en, s_lvl;
  wire [31:0] hb_cnt;
  wire line = m_en ? m_lvl : (s_en ? s_lvl : 1'b1);

  earc_rx rx (.clk(clk), .rst_n(rst_n), .hpd(hpd), .line(line), .fault(fault), .seed(seed), .s_en(s_en), .s_lvl(s_lvl), .hb_cnt(hb_cnt));

  hdmi2_earc_tx #(.WAKE_PS(100000)) tx (.wake(clk), .line(line), .hpd(hpd), .m_en(m_en), .m_lvl(m_lvl));

  logic script_done = 1'b0;
  integer cyc = 0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == RUN_MS * 10000) script_done <= 1'b1;
  end

  wire [31:0] viol;
  hdmi2_earc_mon #(.WAKE_PS(100000)) mon (.wake(clk), .hpd(hpd), .m_en(m_en), .m_lvl(m_lvl), .s_en(s_en), .s_lvl(s_lvl), .done(script_done), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("EARC E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
