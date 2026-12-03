// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH link fault testbench (IEEE 802.3-2022 46.3.4, Figure 46-11): two reference stations (eth_mac.sv) exchange their frames; when both are done a fault injector takes over the
// B to A direction and sends fault ordered sets (Local Fault, Remote Fault, Link Interruption: four back to back, then K single ones GAPT 32-bit transfers apart); station A's
// reconciliation sublayer (eth_rs_lf.sv) answers; the Carcilator foreign module eth_lf_mon (crates/eth-carc) judges A's transmit stream with ETH-X9 / ETH-X10 and ends the run.
//
//   +FAULT=n  70 ETH-X9 (Local Fault ignored)   71 ETH-X10 (Local Fault sent while link_fault is Remote Fault)   72 ETH-X10 (Remote Fault sent while link_fault is Link Interruption)
//   GAPT (transfers between ordered sets of a window; 127 is the largest gap that keeps link_fault, 128 lets it clear), K single ordered sets per window, IDLEW idle clocks between windows.
`timescale 1ps/1ps

module tb;
  parameter int GAPT = 60;
  parameter int K = 3;
  parameter int IDLEW = 200;
  parameter longint WATCH_US = 400;

  logic clk = 1'b0;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] a_d, b_d;
  wire [7:0] a_c, b_c;
  wire a_done, b_done;
  wire [31:0] a_sent, a_rcvd, a_bad, a_held, b_sent, b_rcvd, b_bad, b_held;
  wire [63:0] ma_d;
  wire [7:0] ma_c;
  reg [63:0] inj_d = 64'h0707070707070707;
  reg [7:0] inj_c = 8'hFF;
  reg inj_on = 1'b0;
  reg inj_done = 1'b0;
  wire [63:0] ab_d = inj_on ? inj_d : b_d;       // what station A receives
  wire [7:0] ab_c = inj_on ? inj_c : b_c;

  eth_mac #(.STA(0), .DIC(0)) sta_a (.clk(clk), .rst_n(rst_n), .fault(8'd0), .tx_d(ma_d), .tx_c(ma_c), .rx_d(b_d), .rx_c(b_c), .done(a_done), .sent(a_sent), .rcvd(a_rcvd),
                                    .rx_bad(a_bad), .held(a_held));
  eth_mac #(.STA(1), .DIC(0)) sta_b (.clk(clk), .rst_n(rst_n), .fault(8'd0), .tx_d(b_d), .tx_c(b_c), .rx_d(a_d), .rx_c(a_c), .done(b_done), .sent(b_sent), .rcvd(b_rcvd),
                                    .rx_bad(b_bad), .held(b_held));
  eth_rs_lf rs_a (.clk(clk), .rst_n(rst_n), .fault(fault), .rx_d(ab_d), .rx_c(ab_c), .mac_d(ma_d), .mac_c(ma_c), .tx_d(a_d), .tx_c(a_c));

  wire [31:0] viol;
  wire done;
  eth_lf_mon mon (.clk(clk), .rx_d(ab_d), .rx_c(ab_c), .tx_d(a_d), .tx_c(a_c), .ext_done(inj_done), .viol(viol), .done(done));

  // the injector: the ordered set is at transfer n of a window when n < 4 or (n - 4 - GAPT) is a multiple of GAPT + 1 (K of those)
  integer win, n, h, nn, ty, started;
  reg [31:0] w;
  reg [3:0] wc;
  initial begin win = 0; n = 0; started = 0; end
  always @(posedge clk) begin
    if (!started && a_done && b_done) begin started = 1; inj_on <= 1'b1; end
    if (started && !inj_done) begin
      inj_d <= 64'h0707070707070707; inj_c <= 8'hFF;
      if (win < 3) begin
        ty = win + 1;
        for (h = 0; h < 2; h = h + 1) begin
          nn = 2 * n + h;
          if (nn < 4 || (nn >= 4 + GAPT && ((nn - 4 - GAPT) % (GAPT + 1)) == 0 && ((nn - 4 - GAPT) / (GAPT + 1)) < K)) begin
            if (h == 0) begin inj_d[31:0] <= {ty[7:0], 8'h00, 8'h00, 8'h9C}; inj_c[3:0] <= 4'b0001; end
            else begin inj_d[63:32] <= {ty[7:0], 8'h00, 8'h00, 8'h9C}; inj_c[7:4] <= 4'b0001; end
          end
        end
        n = n + 1;
        if (2 * n > 4 + GAPT + K * (GAPT + 1) + 2 * IDLEW) begin win = win + 1; n = 0; end
      end else inj_done <= 1'b1;
    end
  end

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d viol=%0d", WATCH_US, a_sent, viol);
    $finish;
  end
endmodule
