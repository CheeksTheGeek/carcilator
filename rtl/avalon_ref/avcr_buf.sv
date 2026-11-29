// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// avcr_buf: an Avalon Streaming CREDIT sink that forwards its data on a plain Avalon-ST source with `ready` (readyLatency 0), written from AV 22.3 chapter 6.
//   * Upstream (credit sink): `in_valid` / `in_data` / `in_sop` / `in_eop` / `in_empty` are accepted unconditionally (the credits guarantee room: the FIFO has MAX_CREDIT
//     entries); the credit freed when an entry leaves the FIFO (and every `in_return_credit`) is handed back with `out_update` / `out_credit`. After reset
//     the whole MAX_CREDIT is handed out. `out_update` / `out_credit` are registered.
//   * Downstream (ST source): the head of the FIFO is moved into an output register, `out_valid` is held until `out_ready` (readyLatency 0), and the credit of
//     an entry is released when it enters the output register.
// BUG: 1 MAX_CREDIT + 1 credits are handed out after reset (CR-2: more credit outstanding than maxCredit), 2 the credit of an end-of-packet beat is never handed
// back (it leaks: after MAX_CREDIT packets the Source holds none and starves: CSYS-1), 3 `out_credit` is X in every update (CR-6), 4 an empty update (credit 0)
// is sent every cycle until the first beat has arrived, so the first data cycle carries an update while all MAX_CREDIT credits are outstanding (CR-3).
module avcr_buf #(
  parameter int SYMBOLS    = 4,
  parameter int MAX_CREDIT = 8,
  parameter int CB         = 4,
  parameter int EMPTY_W    = 2,
  parameter int BUG        = 0
) (
  input  logic                   clk,
  input  logic                   reset_n,
  input  logic                   in_valid,
  input  logic [8*SYMBOLS-1:0]   in_data,
  input  logic                   in_sop,
  input  logic                   in_eop,
  input  logic [EMPTY_W-1:0]     in_empty,
  input  logic                   in_return_credit,
  output logic                   out_update,
  output logic [CB-1:0]          out_credit,
  output logic                   out_valid,
  output logic [8*SYMBOLS-1:0]   out_data,
  output logic                   out_sop,
  output logic                   out_eop,
  output logic [EMPTY_W-1:0]     out_empty,
  input  logic                   out_ready
);
  localparam int W = 8 * SYMBOLS + 2 + EMPTY_W;
  logic [W-1:0] fifo [0:MAX_CREDIT-1];
  int wp, rp, count;
  int pending;   // credit freed and not yet handed out
  logic seen;    // a beat has arrived (BUG 4)

  wire head_v   = (count > 0);
  wire load_out = head_v && (!out_valid || out_ready);       // FIFO head moves into the output register
  wire [W-1:0] head = fifo[rp];
  wire        head_eop = head[8*SYMBOLS + 1];
  wire [31:0] freed = ((load_out && !(BUG == 2 && head_eop)) ? 1 : 0) + (in_return_credit ? 1 : 0);
  wire [31:0] pend_n = pending + freed;

  always_ff @(posedge clk) begin
    if (!reset_n) begin
      wp <= 0; rp <= 0; count <= 0; seen <= 1'b0;
      pending <= (BUG == 1) ? MAX_CREDIT + 1 : MAX_CREDIT;
      out_update <= 1'b0; out_credit <= '0; out_valid <= 1'b0;
      out_data <= '0; out_sop <= 1'b0; out_eop <= 1'b0; out_empty <= '0;
    end else begin
      if (in_valid) seen <= 1'b1;
      if (in_valid) begin
        fifo[wp] <= {in_empty, in_eop, in_sop, in_data};
        wp <= (wp + 1) % MAX_CREDIT;
      end
      count <= count + (in_valid ? 1 : 0) - (load_out ? 1 : 0);
      if (load_out) begin
        rp <= (rp + 1) % MAX_CREDIT;
        {out_empty, out_eop, out_sop, out_data} <= head;
        out_valid <= 1'b1;
      end else if (out_valid && out_ready) begin
        out_valid <= 1'b0;
      end
      // hand the freed credit back
      if (pend_n > 0) begin
        out_update <= 1'b1;
        out_credit <= (BUG == 3) ? 'x : CB'(pend_n);
        pending    <= 0;
      end else begin
        out_update <= (BUG == 4 && !seen && !in_valid);
        out_credit <= '0;
        pending    <= int'(pend_n);
      end
    end
  end
endmodule
