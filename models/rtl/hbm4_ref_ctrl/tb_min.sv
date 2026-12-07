// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Toolchain smoke test of the HBM4 foreign module: reset, clock, one illegal command; the device must report a violation.
`timescale 1fs/1fs
module tb;
`include "hbm4_params.svh"
  logic ck = 0;
  logic reset_n = 0;
  logic [9:0] r = 10'h00a;
  logic [7:0] c = 8'h07;
  wire [63:0] dq;
  wire [7:0] dbi;
  wire [3:0] ecc, sev;
  wire [1:0] dpar, rdqs_t, rdqs_c, derr;
  wire aerr, cattrip;
  hbm4_ch #(.FAST_RESET_FS(200000000), .FAST_INIT3_FS(2000000)) dut (
    .CK_t(ck), .CK_c(~ck), .RESET_n(reset_n), .R(r), .C(c), .APAR(1'b0), .ARFU(1'b0), .DQ(dq), .DBI(dbi), .ECC(ecc), .DPAR(dpar),
    .WDQS_t(2'b00), .WDQS_c(2'b11), .RDQS_t(rdqs_t), .RDQS_c(rdqs_c), .SEV(sev), .AERR(aerr), .DERR(derr), .CATTRIP(cattrip), .TEMP_C(8'd255));
  initial begin
    #(210000000);
    reset_n = 1;
    #(1000);
    repeat (40) begin #(P_TCK_FS / 2); ck = ~ck; end
    r = 10'h00f;
    repeat (4) begin #(P_TCK_FS / 2); ck = ~ck; end
    $display("MIN: aerr=%b cattrip=%b rdqs=%b", aerr, cattrip, rdqs_t);
    $finish;
  end
endmodule
