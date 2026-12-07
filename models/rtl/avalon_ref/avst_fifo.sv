// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// avst_fifo: an Avalon-ST FIFO (docs/ref/avalon). Sink side: readyLatency RL, readyAllowance RA (RA >= RL when RL > 0); source side:
// readyLatency 0, readyAllowance 0. Carries data, startofpacket, endofpacket, empty, channel, error.
//   * `ready` (sink side) is registered and drops while fewer than max(RL, RA) + 2 slots are free, so the transfers a source may still
//     make after `ready` fell (readyAllowance, and the readyLatency window) always fit.
//   * Sink-side transfer: RL = 0: `valid` with `ready`, or with `ready` LOW within RA transfers of its falling; RL > 0: every `valid` cycle
//     (the source only asserts it in ready cycles).
//   * BUG: 1 every 7th beat loses its endofpacket (PK-1 / PK-2 at the next packet), 2 data bit 0 of every 13th beat is flipped (scoreboard).
module avst_fifo #(
  parameter int SYMBOLS = 4,
  parameter int RL      = 0,
  parameter int RA      = 0,
  parameter int CH_W    = 1,
  parameter int ERR_W   = 1,
  parameter int EMPTY_W = 2,
  parameter int DEPTH   = 32,
  parameter int BUG     = 0
) (
  input  logic                   clk,
  input  logic                   reset_n,
  // sink
  input  logic                   in_valid,
  input  logic [8*SYMBOLS-1:0]   in_data,
  input  logic                   in_sop,
  input  logic                   in_eop,
  input  logic [EMPTY_W-1:0]     in_empty,
  input  logic [CH_W-1:0]        in_channel,
  input  logic [ERR_W-1:0]       in_error,
  output logic                   in_ready,
  // source
  output logic                   out_valid,
  output logic [8*SYMBOLS-1:0]   out_data,
  output logic                   out_sop,
  output logic                   out_eop,
  output logic [EMPTY_W-1:0]     out_empty,
  output logic [CH_W-1:0]        out_channel,
  output logic [ERR_W-1:0]       out_error,
  input  logic                   out_ready
);
  localparam int W = 8*SYMBOLS + 2 + EMPTY_W + CH_W + ERR_W;
  localparam int SPARE = ((RL > RA) ? RL : RA) + 2;

  logic [W-1:0] mem [0:DEPTH-1];
  logic [$clog2(DEPTH)-1:0] wp, rp;
  logic [$clog2(DEPTH+1)-1:0] n;

  // what counts as a sink-side transfer
  logic       armed;
  logic [3:0] tail;
  wire        xfer_in = in_valid && ((RL > 0) ? 1'b1 : (in_ready || (armed && tail < RA)));
  wire        pop     = out_valid && out_ready;
  logic [7:0] beat_no;
  logic [W-1:0] wd;

  wire [W-1:0] din = {in_data, in_sop, in_eop, in_empty, in_channel, in_error};

  always_ff @(posedge clk) begin
    if (!reset_n) begin
      wp <= '0; rp <= '0; n <= '0; armed <= 1'b0; tail <= '0; in_ready <= 1'b0; beat_no <= '0;
    end else begin
      if (in_ready) begin armed <= 1'b1; tail <= '0; end
      else if (xfer_in && in_valid) tail <= tail + 4'd1;
      if (xfer_in) begin
        beat_no <= beat_no + 8'd1;
        wd = din;
        if (BUG == 1 && beat_no % 7 == 6) wd[ERR_W+CH_W+EMPTY_W] = 1'b0;     // clear the eop bit
        if (BUG == 2 && beat_no % 13 == 12) wd[W-1] = ~in_data[8*SYMBOLS-1];  // flip a data bit
        mem[wp] <= wd;
        wp <= (wp == DEPTH-1) ? '0 : wp + 1'b1;
      end
      if (pop) rp <= (rp == DEPTH-1) ? '0 : rp + 1'b1;
      n <= n + {{($bits(n)-1){1'b0}}, xfer_in} - {{($bits(n)-1){1'b0}}, pop};
      in_ready <= (n + SPARE + 2 <= DEPTH);
    end
  end

  wire [W-1:0] head = mem[rp];
  assign out_valid   = (n != 0);
  assign {out_data, out_sop, out_eop, out_empty, out_channel, out_error} = head;
endmodule
