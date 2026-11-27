// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// amba_slice: a one-entry VALID/READY register stage for any AXI or AXI-Stream channel. READY depends only on the stage's own state
// (never combinationally on the downstream READY or the upstream VALID), VALID and the payload are registers, so the stage has no
// combinational path from inputs to outputs (IHI0022 H.c A3.1.1, A3.2.1). It holds its payload and VALID until the downstream
// handshake (A3.2.1) and accepts a new item only when empty, so it runs at half rate. Reset empties it.

module amba_slice #(
  parameter int W = 8
) (
  input  logic         aclk,
  input  logic         aresetn,
  input  logic         i_valid,
  output logic         i_ready,
  input  logic [W-1:0] i_data,
  output logic         o_valid,
  input  logic         o_ready,
  output logic [W-1:0] o_data
);
  logic v;
  logic [W-1:0] d;
  assign o_valid = v;
  assign o_data  = d;
  assign i_ready = !v;

  always_ff @(posedge aclk) begin
    if (!aresetn) begin
      v <= 1'b0;
    end else if (i_valid && !v) begin
      v <= 1'b1;
      d <= i_data;
    end else if (v && o_ready) begin
      v <= 1'b0;
    end
  end
endmodule
