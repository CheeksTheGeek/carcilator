// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// tl_mem_q: tl_mem behind a QDEPTH-beat request FIFO on channel A, so SEVERAL REQUESTS ARE OUTSTANDING at once (tl_mem alone takes one request at a time:
// its a_ready is LOW from the end of a request to the end of its response). The FIFO accepts A beats while it has room (`a_ready` is registered state) and
// feeds tl_mem in order; responses therefore come back in request order (TL permits any order, in-order is the simplest legal one). Everything else
// (UL / UH, atomics, BUG) is tl_mem's.
module tl_mem_q #(
  parameter int DATA_W   = 64,
  parameter int ADDR_W   = 32,
  parameter int MEM_AW   = 10,
  parameter int SRC_W    = 4,
  parameter int SIZE_W   = 3,
  parameter int UH       = 1,
  parameter int WAIT_MAX = 3,
  parameter int BUG      = 0,
  parameter int QDEPTH   = 8
) (
  input  logic                clock,
  input  logic                reset,
  input  logic                a_valid,
  output logic                a_ready,
  input  logic [2:0]          a_opcode,
  input  logic [2:0]          a_param,
  input  logic [SIZE_W-1:0]   a_size,
  input  logic [SRC_W-1:0]    a_source,
  input  logic [ADDR_W-1:0]   a_address,
  input  logic [DATA_W/8-1:0] a_mask,
  input  logic [DATA_W-1:0]   a_data,
  input  logic                a_corrupt,
  output logic                d_valid,
  input  logic                d_ready,
  output logic [2:0]          d_opcode,
  output logic [1:0]          d_param,
  output logic [SIZE_W-1:0]   d_size,
  output logic [SRC_W-1:0]    d_source,
  output logic                d_denied,
  output logic [DATA_W-1:0]   d_data,
  output logic                d_corrupt
);
  localparam int EW = 3 + 3 + SIZE_W + SRC_W + ADDR_W + DATA_W / 8 + DATA_W + 1;
  logic [EW-1:0] q [0:QDEPTH-1];
  int wp, rp, count;

  logic              i_valid, i_ready;
  logic [EW-1:0]     head;
  assign head    = q[rp];
  assign i_valid = (count > 0);
  assign a_ready = (count < QDEPTH);

  wire push = a_valid && a_ready;
  wire pop  = i_valid && i_ready;

  always_ff @(posedge clock) begin
    if (reset) begin
      wp <= 0; rp <= 0; count <= 0;
    end else begin
      if (push) begin
        q[wp] <= {a_opcode, a_param, a_size, a_source, a_address, a_mask, a_data, a_corrupt};
        wp <= (wp + 1) % QDEPTH;
      end
      if (pop) rp <= (rp + 1) % QDEPTH;
      count <= count + (push ? 1 : 0) - (pop ? 1 : 0);
    end
  end

  logic [2:0]          i_opcode, i_param;
  logic [SIZE_W-1:0]   i_size;
  logic [SRC_W-1:0]    i_source;
  logic [ADDR_W-1:0]   i_address;
  logic [DATA_W/8-1:0] i_mask;
  logic [DATA_W-1:0]   i_data;
  logic                i_corrupt;
  assign {i_opcode, i_param, i_size, i_source, i_address, i_mask, i_data, i_corrupt} = head;

  tl_mem #(.DATA_W(DATA_W), .ADDR_W(ADDR_W), .MEM_AW(MEM_AW), .SRC_W(SRC_W), .SIZE_W(SIZE_W), .UH(UH), .WAIT_MAX(WAIT_MAX), .BUG(BUG)) u_mem (
    .clock(clock), .reset(reset),
    .a_valid(i_valid), .a_ready(i_ready), .a_opcode(i_opcode), .a_param(i_param), .a_size(i_size), .a_source(i_source), .a_address(i_address),
    .a_mask(i_mask), .a_data(i_data), .a_corrupt(i_corrupt),
    .d_valid(d_valid), .d_ready(d_ready), .d_opcode(d_opcode), .d_param(d_param), .d_size(d_size), .d_source(d_source), .d_denied(d_denied),
    .d_data(d_data), .d_corrupt(d_corrupt));
endmodule
