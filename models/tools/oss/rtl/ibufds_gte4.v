// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-in for the UltraScale+ IBUFDS_GTE4 reference-clock buffer (written from the primitive's documented
// ports; no vendor simulation model is used). O follows I, ODIV2 is I divided by two. The shell ignores sys_clk / sys_clk_gt,
// so only the connection matters.
`timescale 1ps/1ps
module IBUFDS_GTE4 #(
    parameter [1:0] REFCLK_EN_TX_PATH = 2'b00,
    parameter [1:0] REFCLK_HROW_CK_SEL = 2'b00,
    parameter [1:0] REFCLK_ICNTL_RX = 2'b00
) (
    input  wire I,
    input  wire IB,
    input  wire CEB,
    output wire O,
    output wire ODIV2
);
    reg div2 = 1'b0;
    always @(posedge I) div2 <= ~div2;
    assign O = CEB ? 1'b0 : I;
    assign ODIV2 = CEB ? 1'b0 : div2;
endmodule
