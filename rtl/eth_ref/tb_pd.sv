// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH IEEE 1588-2019 peer delay (11.4) at the XGMII: station A (eth_mac.sv, PDK = 1) sends Pdelay_Req, station B answers with the Pdelay_Resp (one-step, +PDM=1) or the Pdelay_Resp and
// the Pdelay_Resp_Follow_Up (two-step: +PDM=2 turnaround in the correctionField of the Follow_Up, +PDM=3 the timestamps t2 and t3 in whole nanoseconds with the fractions in the
// correctionFields); A computes the meanLinkDelay ((t4 - t1) - (t3 - t2)) / 2 from the messages and reports it. The two stations are joined by a link of two clocks (12.8 ns) in each direction: the
// monitor sees each frame at the transmitting station's plane and, two clocks later, at the receiving station's plane (the timestamp points t1 .. t4), and judges the XGMII and MAC rules, the PTP
// header rules T1 .. T8 and the peer delay rules T9 .. T12 (eth_pd_mon, crates/eth-carc).
//
//   +PDM=n  responder mode   +PD_GAP=n  idle octets beyond 12 before every Pdelay_Req (the interval: 25 000 octets = 20 us is the minimum of the monitor)   +SEED=n
//   +FAULT=n  200 ETH-T9 Pdelay_Resp sequenceId + 1   201 ETH-T10 the turnaround 5 ns too long (one-step Pdelay_Resp, two-step Follow_Up)   202 ETH-T11 the requester does not divide by two
//             203 ETH-T9 requestingPortIdentity wrong   207 ETH-T1 Pdelay_Resp to the PTP multicast address   208 ETH-T3 messageLength 55
`timescale 1ps/1ps

module tb;
  parameter int DIC = 0;
  parameter longint WATCH_US = 3000;

  logic clk = 1'b0;
  always #3200 clk = ~clk;               // 156.25 MHz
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
  wire [31:0] a_sent, a_rcvd, a_bad, a_held, b_sent, b_rcvd, b_bad, b_held, mld_n, b_mld_n;
  wire [63:0] mld, b_mld;

  // the link: two clocks in each direction
  reg [63:0] ab0_d = 64'h0707070707070707, ab1_d = 64'h0707070707070707, ba0_d = 64'h0707070707070707, ba1_d = 64'h0707070707070707;
  reg [7:0] ab0_c = 8'hFF, ab1_c = 8'hFF, ba0_c = 8'hFF, ba1_c = 8'hFF;
  always @(posedge clk) begin
    ab0_d <= a_d; ab0_c <= a_c; ab1_d <= ab0_d; ab1_c <= ab0_c;
    ba0_d <= b_d; ba0_c <= b_c; ba1_d <= ba0_d; ba1_c <= ba0_c;
  end

  eth_mac #(.STA(0), .DIC(DIC), .PDK(1)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(a_d), .tx_c(a_c), .rx_d(ba1_d), .rx_c(ba1_c), .done(a_done), .sent(a_sent), .rcvd(a_rcvd),
                                               .rx_bad(a_bad), .held(a_held), .mld(mld), .mld_n(mld_n));
  eth_mac #(.STA(1), .DIC(DIC), .PDK(1)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(b_d), .tx_c(b_c), .rx_d(ab1_d), .rx_c(ab1_c), .done(b_done), .sent(b_sent), .rcvd(b_rcvd),
                                               .rx_bad(b_bad), .held(b_held), .mld(b_mld), .mld_n(b_mld_n));

  wire [31:0] viol;
  wire done;
  eth_pd_mon #(.LINK_PS(12800), .MININT_PS(20000000)) mon (.clk(clk), .a_tx_d(a_d), .a_tx_c(a_c), .b_rx_d(ab1_d), .b_rx_c(ab1_c), .b_tx_d(b_d), .b_tx_c(b_c), .a_rx_d(ba1_d), .a_rx_c(ba1_c),
                                                          .mld(mld), .mld_n(mld_n), .ext_done(a_done & b_done), .viol(viol), .done(done));

  always @(posedge a_done) $display("ETH TB: A sent=%0d rcvd=%0d  B sent=%0d rcvd=%0d", a_sent, a_rcvd, b_sent, b_rcvd);

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d b_sent=%0d viol=%0d", WATCH_US, a_sent, b_sent, viol);
    $finish;
  end
endmodule
