// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-in for the UltraScale+ FDPE primitive (D flip-flop, clock enable, asynchronous preset to 1), written from the
// primitive's documented ports (C, CE, D, PRE, Q; INIT, IS_C_INVERTED, IS_D_INVERTED, IS_PRE_INVERTED); no vendor model is used.
// LiteX emits it for its reset synchronisers (AsyncResetSynchronizer).
`timescale 1ps/1ps
module FDPE #(
    parameter [0:0] INIT = 1'b1,
    parameter [0:0] IS_C_INVERTED = 1'b0,
    parameter [0:0] IS_D_INVERTED = 1'b0,
    parameter [0:0] IS_PRE_INVERTED = 1'b0
) (
    input  wire C,
    input  wire CE,
    input  wire D,
    input  wire PRE,
    output wire Q
);
    reg q = INIT;
    wire c   = C ^ IS_C_INVERTED;
    wire pre = PRE ^ IS_PRE_INVERTED;
    always @(posedge c or posedge pre) begin
        if (pre) q <= 1'b1;
        else if (CE) q <= D ^ IS_D_INVERTED;
    end
    assign Q = q;
endmodule
