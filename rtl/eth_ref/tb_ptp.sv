// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH PTP testbench at the XGMII: station A is the PTP master, B the slave (the PTP schedules [PA] / [PB] of tools/eth/sched.txt, eth_mac.sv with PTPK = 1). The master sends a
// one-step Sync (originTimestamp and correctionField patched with the time of its timestamp point, the first symbol after the SFD, and the FCS redone), a two-step Sync and its
// Follow_Up (preciseOriginTimestamp = the time of that Sync's timestamp point), and answers the slave's Delay_Req with a Delay_Resp whose receiveTimestamp is the time the request
// passed the timestamp point at the master's receive side. The Carcilator link monitor (eth_xgmii_link with PTP = 1) judges every message with the PTP checker (rules ETH-T1..T8)
// against the time the frame passed the XGMII sampling plane; the timestamps are exact to the picosecond (tolerance 1 ps, the rounding of the correctionField).
//
//   +FAULT=n  (the rule it breaks): 60 ETH-T6 one-step origin timestamp 5 ns late   61 ETH-T7 Follow_Up 5 ns late   62 ETH-T7 no Follow_Up   63 ETH-T8 Delay_Resp receive timestamp 7 ns late
//        64 ETH-T5 nanosecondsField 10^9 in a Delay_Req   65 ETH-T3 messageLength 45   66 ETH-T2 versionPTP 3   67 ETH-T1 Sync to the peer delay multicast   68 ETH-T4 controlField 1
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the monitor), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int DIC = 0;
  parameter longint WATCH_US = 400;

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
  wire [31:0] a_sent, a_rcvd, a_bad, a_held, b_sent, b_rcvd, b_bad, b_held;

  eth_mac #(.STA(0), .DIC(DIC), .PTPK(1)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(a_d), .tx_c(a_c), .rx_d(b_d), .rx_c(b_c), .done(a_done), .sent(a_sent), .rcvd(a_rcvd),
                                                .rx_bad(a_bad), .held(a_held));
  eth_mac #(.STA(1), .DIC(DIC), .PTPK(1)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(b_d), .tx_c(b_c), .rx_d(a_d), .rx_c(a_c), .done(b_done), .sent(b_sent), .rcvd(b_rcvd),
                                                .rx_bad(b_bad), .held(b_held));

  wire [31:0] viol;
  wire done;
  eth_xgmii_link #(.FRAMES_A(7), .FRAMES_B(2), .MAXSZ(2), .PTP(1)) lnk (.clk(clk), .ext_done(a_done & b_done), .a_d(a_d), .a_c(a_c), .b_d(b_d), .b_c(b_c), .viol(viol), .done(done));

  always @(posedge a_done) $display("ETH TB: A sent=%0d rcvd=%0d bad=%0d  B sent=%0d rcvd=%0d bad=%0d", a_sent, a_rcvd, a_bad, b_sent, b_rcvd, b_bad);

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d b_sent=%0d viol=%0d", WATCH_US, a_sent, b_sent, viol);
    $finish;
  end
endmodule
