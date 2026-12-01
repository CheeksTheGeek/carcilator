// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for the Xilinx Parameterized Macros xpm_cdc_single and xpm_cdc_async_rst, written from the interface and
// behaviour description of the public "UltraScale Architecture Libraries Guide" (UG974, section "XPM_CDC"): ports, parameters and the
// documented function only. No vendor simulation model (xpm_cdc.sv of the Vivado installation) was read or copied.
//
//  xpm_cdc_single: a bit synchroniser. `SRC_INPUT_REG` = 1 registers `src_in` in the source domain first, then DEST_SYNC_FF flops in the
//  destination domain (UG974: DEST_SYNC_FF 2..10, default 4).
//  xpm_cdc_async_rst: asserts `dest_arst` asynchronously with `src_arst` and releases it on DEST_SYNC_FF edges of `dest_clk`
//  (UG974: RST_ACTIVE_HIGH 0 = active-low reset, 1 = active-high).
`timescale 1ns/1ps

module xpm_cdc_single #(
  parameter int DEST_SYNC_FF   = 4,
  parameter int INIT_SYNC_FF   = 0,
  parameter int SIM_ASSERT_CHK = 0,
  parameter int SRC_INPUT_REG  = 1,
  parameter int VERSION        = 0
) (
  input  wire src_clk,
  input  wire src_in,
  input  wire dest_clk,
  output wire dest_out
);
  // deviation: the flops always start at 0 (UG974 lets INIT_SYNC_FF = 0 leave them undefined in simulation; a stand-in that starts
  // defined cannot hide a bug that real hardware has, it only avoids X in the first two cycles)
  reg src_q = 1'b0;
  reg [DEST_SYNC_FF-1:0] sync = {DEST_SYNC_FF{1'b0}};
  always @(posedge src_clk) src_q <= src_in;
  wire d = (SRC_INPUT_REG != 0) ? src_q : src_in;
  always @(posedge dest_clk) sync <= {sync[DEST_SYNC_FF-2:0], d};
  assign dest_out = sync[DEST_SYNC_FF-1];
endmodule

module xpm_cdc_async_rst #(
  parameter int DEST_SYNC_FF    = 4,
  parameter int INIT_SYNC_FF    = 0,
  parameter int RST_ACTIVE_HIGH = 0,
  parameter int VERSION         = 0
) (
  input  wire src_arst,
  input  wire dest_clk,
  output wire dest_arst
);
  reg [DEST_SYNC_FF-1:0] sync;
  generate if (RST_ACTIVE_HIGH != 0) begin : g_high
    initial sync = {DEST_SYNC_FF{1'b1}};
    always @(posedge dest_clk or posedge src_arst) begin
      if (src_arst) sync <= {DEST_SYNC_FF{1'b1}};
      else          sync <= {sync[DEST_SYNC_FF-2:0], 1'b0};
    end
  end else begin : g_low
    initial sync = {DEST_SYNC_FF{1'b0}};
    always @(posedge dest_clk or negedge src_arst) begin
      if (!src_arst) sync <= {DEST_SYNC_FF{1'b0}};
      else           sync <= {sync[DEST_SYNC_FF-2:0], 1'b1};
    end
  end endgenerate
  assign dest_arst = sync[DEST_SYNC_FF-1];
endmodule
