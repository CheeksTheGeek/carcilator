// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH PCS receive testbench: the Carcilator foreign block source eth_pcs_src (crates/eth-carc: the schedule's frames through the Rust PCS transmitter, scrambled, as a
// serial bit stream cut into 66-bit blocks at an offset of MISALIGN bits that follows the receiver's bitslip requests like a PMA gearbox; injected invalid sync headers or payload
// bit errors) -> the SystemVerilog reference receive PCS (eth_pcs_rx.sv: block lock, BER monitor, descrambler, decoder, test pattern checker). The source holds a cycle exact model
// of the lock and BER state diagrams (Figures 49-14 and 49-15) and compares the receiver's block_lock, bitslip and hi_ber (rules ETH-P8, P9), the decoded columns and, in test
// pattern mode, the test-pattern error counter (ETH-P10) with it; it ends the run.
//
//   +FAULT=n  injected defect of the receive PCS (eth_pcs_rx.sv): 50 ETH-P8   51 ETH-P9   52 ETH-P10
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the source, which ends the run), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int MISALIGN = 0;            // bits of the block boundary offset at the start
  parameter int BLOCKS = 4000;           // blocks to run
  parameter int INJECT_AT = 0;           // first block that is disturbed (0: none)
  parameter int INJECT_N = 0;            // how many blocks are disturbed
  parameter int INJECT_STEP = 1;         // distance between disturbed blocks
  parameter int INJECT_ALIGN = 0;        // 1: start at the first block that opens a lock window (all disturbed headers in one window)
  parameter int INJECT_KIND = 0;         // 0: invalid sync header, 1: one payload bit flipped
  parameter int WINDOW = 19531;          // BER monitor window in blocks (125 us nominal)
  parameter int TP = 0;                  // pseudo-random test pattern instead of frames
  parameter int TPZ = 1;
  parameter longint WATCH_US = 4000;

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

  wire [1:0] hdr;
  wire [63:0] data;
  wire bitslip, block_lock, hi_ber;
  wire [63:0] rx_d;
  wire [7:0] rx_c;
  wire [15:0] tp_err;
  wire [31:0] viol;
  wire done;

  eth_pcs_src #(.MISALIGN(MISALIGN), .BLOCKS(BLOCKS), .INJECT_AT(INJECT_AT), .INJECT_N(INJECT_N), .INJECT_STEP(INJECT_STEP), .INJECT_KIND(INJECT_KIND), .INJECT_ALIGN(INJECT_ALIGN), .WINDOW(WINDOW),
                .TP(TP), .TPZ(TPZ), .SLIP_WAIT(4)) src (
    .clk(clk), .rst_n(rst_n), .bitslip(bitslip), .block_lock(block_lock), .hi_ber(hi_ber), .rx_d(rx_d), .rx_c(rx_c), .tp_err(tp_err), .hdr(hdr), .data(data), .viol(viol), .done(done));

  eth_pcs_rx #(.SLIP_WAIT(4), .WINDOW(WINDOW), .TP(TP), .TPZ(TPZ)) rx (
    .clk(clk), .rst_n(rst_n), .fault(fault), .hdr(hdr), .data(data), .bitslip(bitslip), .block_lock(block_lock), .hi_ber(hi_ber), .rx_d(rx_d), .rx_c(rx_c), .tp_err(tp_err));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
