// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// LPDDR6 SDRAM die with the JEDEC pins of JESD209-6 Table 1: two sub-channels, per-sub-channel pins as `[1:0]` vectors (bit s = sub-channel s),
// CA[7:0] = {SC1 CA[3:0], SC0 CA[3:0]}, DQ[23:0] = {SC1 DQ[11:0], SC0 DQ[11:0]}. RESET_n, ALERT per die (ZQ is analogue and omitted).
// The foreign core (crate lpddr6-carc) is combinational: evaluated on every input change. The inout pins are split here (the core reads the
// resolved net, drives value + output enable): DQ, RDQS_t, RDQS_c, ALERT (an active-high driver that releases to Z).
`timescale 1ps/1ps

(* carc_foreign = "lpddr6_carc::Lpddr6Device" *)
module lpddr6_core #(
  parameter int DENSITY_GB = 16, parameter int TCK_PS = 2500, parameter int TIME_UNIT_FS = 1000,
  parameter int FAST_RESET_PS = 0, parameter int FAST_CS_PS = 0, parameter int STATIC_EFF = 0, parameter int CLOCK_STOP = 0
) (
  input [1:0] ck_t, input [1:0] ck_c, input [1:0] cs, input [7:0] ca, input [1:0] wck_t, input [1:0] wck_c,
  input [23:0] dq, input reset_n,
  // po_d = {dq_unk[23:0], dq_val[23:0]}; po_e = {alert, rdqs_c_oe[1:0], rdqs_c_val[1:0], rdqs_t_oe[1:0], rdqs_t_val[1:0], dq_oe[23:0]} (bit positions 32, 30, 28, 26, 24, 0)
  output [63:0] po_d, output [63:0] po_e
);
endmodule

module lpddr6_comp #(
  parameter int DENSITY_GB = 16, parameter int TCK_PS = 2500, parameter int TIME_UNIT_FS = 1000,
  parameter int FAST_RESET_PS = 0, parameter int FAST_CS_PS = 0, parameter int STATIC_EFF = 0, parameter int CLOCK_STOP = 0
) (
  input [1:0] CK_t, input [1:0] CK_c, input [1:0] CS, input [7:0] CA, input [1:0] WCK_t, input [1:0] WCK_c,
  inout [23:0] DQ, inout [1:0] RDQS_t, inout [1:0] RDQS_c, input RESET_n, inout ALERT
);
  wire [63:0] po_d, po_e;
  lpddr6_core #(.DENSITY_GB(DENSITY_GB), .TCK_PS(TCK_PS), .TIME_UNIT_FS(TIME_UNIT_FS), .FAST_RESET_PS(FAST_RESET_PS),
                .FAST_CS_PS(FAST_CS_PS), .STATIC_EFF(STATIC_EFF), .CLOCK_STOP(CLOCK_STOP)) core (
    .ck_t(CK_t), .ck_c(CK_c), .cs(CS), .ca(CA), .wck_t(WCK_t), .wck_c(WCK_c), .dq(DQ), .reset_n(RESET_n), .po_d(po_d), .po_e(po_e));

  genvar i;
  generate
    for (i = 0; i < 24; i++) begin : g_dq
      // the unknown plane makes the driven value X; an enabled bit with unknown value drives X
      assign DQ[i] = po_e[i] ? (po_d[24 + i] ? 1'bx : po_d[i]) : 1'bz;
    end
    for (i = 0; i < 2; i++) begin : g_rdqs
      assign RDQS_t[i] = po_e[26 + i] ? po_e[24 + i] : 1'bz;
      assign RDQS_c[i] = po_e[30 + i] ? po_e[28 + i] : 1'bz;
    end
  endgenerate
  assign ALERT = po_e[32] ? 1'b1 : 1'bz;
endmodule
