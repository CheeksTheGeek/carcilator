// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Behavioural DDR3 PHY for the DLL-off DFI interface of ultraembedded/core_ddr3_controller (its ddr3_dfi_phy.v is the Xilinx 7-series PHY built from
// OSERDESE2 / ISERDESE2 / IDELAYE2 / IOBUF; this is the same function written from the design's own PHY source and its README, with no vendor primitive).
// The contract it implements is read off that PHY (the controller assumes it):
//   * every command / address / CKE / RESET_n / ODT pin is the DFI input registered at clk_i; CK is clk_i inverted, so a command changes half a clock
//     before the CK edge that samples it; reset (rst_i) drives RESET_n, CKE low and the command pins low (as the Xilinx PHY's reset values do);
//   * write: the data cycle seen with dfi_wrdata_en at clk_i edge E leaves as two beats (dfi_wrdata[15:0] then [31:16], DM likewise from
//     dfi_wrdata_mask[1:0] / [3:2]) at E + 2.25 tCK and E + 2.75 tCK, with DQS rising at E + 2.5 tCK (centred in the first beat) after a one clock
//     preamble: that is CWL = 6 after the CK edge that samples the WRITE command (the controller's DDR_WRITE_LATENCY 4 pipeline puts dfi_wrdata_en 4 clocks
//     behind the command pins);
//   * read: DQ is captured a quarter clock after each DQS edge, two beats per DFI cycle, queued, and presented with dfi_rddata_valid exactly
//     TPHY_RDLAT + 1 clocks after dfi_rddata_en (the Xilinx PHY's rd_en shift register), the data in the same clock.
// DQS differential is driven complementary; DQ / DQS tri-state (z) when the PHY does not drive.
`timescale 1ps/1ps

module oss_ddr3_phy #(
  parameter int TCK_PS = 10000,
  parameter int TPHY_RDLAT = 4
) (
  input  logic        clk_i,
  input  logic        rst_i,
  input  logic [14:0] dfi_address_i,
  input  logic [2:0]  dfi_bank_i,
  input  logic        dfi_cas_n_i, dfi_cke_i, dfi_cs_n_i, dfi_odt_i, dfi_ras_n_i, dfi_reset_n_i, dfi_we_n_i,
  input  logic [31:0] dfi_wrdata_i,
  input  logic        dfi_wrdata_en_i,
  input  logic [3:0]  dfi_wrdata_mask_i,
  input  logic        dfi_rddata_en_i,
  output logic [31:0] dfi_rddata_o,
  output logic        dfi_rddata_valid_o,
  output logic [1:0]  dfi_rddata_dnv_o,
  output logic        ddr3_ck_p_o, ddr3_ck_n_o, ddr3_cke_o, ddr3_reset_n_o, ddr3_ras_n_o, ddr3_cas_n_o, ddr3_we_n_o, ddr3_cs_n_o,
  output logic [2:0]  ddr3_ba_o,
  output logic [13:0] ddr3_addr_o,
  output logic        ddr3_odt_o,
  output logic [1:0]  ddr3_dm_o,
  inout  wire  [1:0]  ddr3_dqs_p_io,
  inout  wire  [1:0]  ddr3_dqs_n_io,
  inout  wire  [15:0] ddr3_dq_io
);
  localparam int Q = TCK_PS / 4;

  // ---- command and address: registered at clk_i, CK is the inverted clock
  assign ddr3_ck_p_o = ~clk_i;
  assign ddr3_ck_n_o = clk_i;
  always_ff @(posedge clk_i) begin
    if (rst_i) begin
      ddr3_cke_o <= 1'b0; ddr3_reset_n_o <= 1'b0; ddr3_ras_n_o <= 1'b0; ddr3_cas_n_o <= 1'b0; ddr3_we_n_o <= 1'b0; ddr3_cs_n_o <= 1'b0;
      ddr3_ba_o <= 3'b0; ddr3_addr_o <= 14'b0; ddr3_odt_o <= 1'b0;
    end else begin
      ddr3_cke_o <= dfi_cke_i; ddr3_reset_n_o <= dfi_reset_n_i; ddr3_ras_n_o <= dfi_ras_n_i; ddr3_cas_n_o <= dfi_cas_n_i; ddr3_we_n_o <= dfi_we_n_i;
      ddr3_cs_n_o <= dfi_cs_n_i; ddr3_ba_o <= dfi_bank_i; ddr3_addr_o <= dfi_address_i[13:0]; ddr3_odt_o <= dfi_odt_i;
    end
  end

  // ---- write path
  logic clk_q;                                // clk_i delayed a quarter clock
  always @(clk_i) clk_q <= #(Q) clk_i;
  logic [31:0] w0, w1, w2;
  logic [3:0] m0, m1, m2;
  logic wv0, wv1, wv2, wv3;
  always_ff @(posedge clk_i) begin
    if (rst_i) begin wv0 <= 1'b0; wv1 <= 1'b0; wv2 <= 1'b0; wv3 <= 1'b0; end
    else begin
      wv0 <= dfi_wrdata_en_i; wv1 <= wv0; wv2 <= wv1; wv3 <= wv2;
    end
    w0 <= dfi_wrdata_i; w1 <= w0; w2 <= w1;
    m0 <= dfi_wrdata_mask_i; m1 <= m0; m2 <= m1;
  end
  // wv0 / w0 hold the cycle sampled at E (visible after E); w2 / wv2 are the same cycle two clocks later (visible after E + 2)
  logic [15:0] dq_o = 16'bz;
  logic dq_oe = 1'b0;
  logic [1:0] dqs_o = 2'b00;
  logic dqs_oe = 1'b0;
  initial ddr3_dm_o = 2'b00;
  // fault injection for the bench's own sanity check (+PHY_FLIP_WR=<n>: bit 3 of the first beat of the n-th write flips): the bench's data compare must catch it
  integer flip_at = -1, nwr = 0;
  initial if (!$value$plusargs("PHY_FLIP_WR=%d", flip_at)) flip_at = -1;
  always @(posedge clk_q) begin           // E + 2.25 tCK + k: first beat
    dq_o <= w2[15:0] ^ ((wv2 && !wv3 && flip_at >= 0 && nwr == flip_at) ? 16'h0008 : 16'h0000);
    if (wv2 && !wv3) nwr <= nwr + 1;
    dq_oe <= wv2;
    ddr3_dm_o <= wv2 ? {m2[1], m2[0]} : 2'b00;
  end
  always @(negedge clk_q) begin           // second beat
    dq_o <= w2[31:16];
    ddr3_dm_o <= wv2 ? {m2[3], m2[2]} : 2'b00;
  end
  always @(negedge clk_i) begin           // DQS: preamble from E + 1.5, first rise E + 2.5, last fall E + 6, postamble to E + 6.5
    dqs_oe <= wv1 | wv2 | wv3;
    dqs_o <= {2{wv2}};
  end
  always @(posedge clk_i) dqs_o <= 2'b00;
  assign ddr3_dq_io = dq_oe ? dq_o : 16'bz;
  assign ddr3_dqs_p_io = dqs_oe ? dqs_o : 2'bz;
  assign ddr3_dqs_n_io = dqs_oe ? ~dqs_o : 2'bz;

  // ---- read path: capture on both DQS edges (a quarter clock late), two beats per word
  logic [7:0] bq [0:1][0:63];
  integer bwr [0:1];
  integer brd = 0;
  initial begin bwr[0] = 0; bwr[1] = 0; end
  logic prev0 = 1'bx, prev1 = 1'bx;
  logic [7:0] lane_v [0:1];
  genvar L;
  generate for (L = 0; L < 2; L++) begin : g_cap
    logic prev = 1'bx;
    always @(ddr3_dqs_p_io[L]) begin
      if (!dqs_oe && (prev === 1'b0 || prev === 1'b1) && (ddr3_dqs_p_io[L] === 1'b0 || ddr3_dqs_p_io[L] === 1'b1) && prev !== ddr3_dqs_p_io[L]) begin
        // a data edge of a strobe the DRAM drives (not this PHY's own write strobe; the Hi-Z -> low preamble edge and the end of the postamble are not)
        #(Q);
        bq[L][bwr[L] % 64] = ddr3_dq_io[8*L +: 8];
        if (trace) $display("OSS-PHY-TRACE t=%0t lane %0d beat %0d = %h (dqs %b)", $time, L, bwr[L], ddr3_dq_io[8*L +: 8], ddr3_dqs_p_io[L]);
        bwr[L] = bwr[L] + 1;
      end
      prev = ddr3_dqs_p_io[L];
    end
  end endgenerate

  // ---- read valid: dfi_rddata_en delayed TPHY_RDLAT + 1 clocks (the Xilinx PHY's shift register), data from the beat queues
  logic [7:0] rd_en_q = 8'd0, rd_en_r;
  always_comb begin
    rd_en_r = {1'b0, rd_en_q[7:1]};
    rd_en_r[TPHY_RDLAT] = dfi_rddata_en_i;
  end
  integer misses = 0;
  logic trace = 1'b0;
  initial trace = $test$plusargs("OSS_PHY_TRACE");
  always_ff @(posedge clk_i) begin
    if (rst_i) begin rd_en_q <= 8'd0; dfi_rddata_valid_o <= 1'b0; dfi_rddata_o <= 32'd0; brd <= 0; end
    else begin
      rd_en_q <= rd_en_r;
      dfi_rddata_valid_o <= rd_en_r[0];
      if (rd_en_r[0]) begin
        if (bwr[0] < brd * 2 + 2 || bwr[1] < brd * 2 + 2) begin
          misses = misses + 1;
          dfi_rddata_o <= 32'hxxxxxxxx;
          if (misses <= 3) $display("OSS-PHY: read data not yet captured at the valid time (word %0d, beats %0d / %0d)", brd, bwr[0], bwr[1]);
        end else begin
          dfi_rddata_o <= {bq[1][(2*brd+1) % 64], bq[0][(2*brd+1) % 64], bq[1][(2*brd) % 64], bq[0][(2*brd) % 64]};
        end
        if (trace) $display("OSS-PHY-TRACE t=%0t pop word %0d (beats %0d / %0d captured) -> %h", $time, brd, bwr[0], bwr[1], {bq[1][(2*brd+1) % 64], bq[0][(2*brd+1) % 64], bq[1][(2*brd) % 64], bq[0][(2*brd) % 64]});
        brd <= brd + 1;
      end
    end
  end
  assign dfi_rddata_dnv_o = 2'b00;
endmodule
