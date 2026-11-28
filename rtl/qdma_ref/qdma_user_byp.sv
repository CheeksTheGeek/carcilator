// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Descriptor-bypass user logic for the qdma (PG302) memory-mapped queues (ports: docs/ref/qdma_ports.md, `qdma_mm_st512_byp`): every
// descriptor the DMA fetches and sends on `h2c_byp_out_*` / `c2h_byp_out_*` is returned unchanged on `*_byp_in_mm_*` with `sdi` set
// (the DMA then writes the queue status back), one descriptor at a time per direction. The data path is the one of qdma_user.
module qdma_user_byp (
  input  logic          clk,
  input  logic          rstn,
  // H2C bypass out (from the DMA) and in (to the DMA)
  input  logic [255:0]  h2c_out_dsc,
  input  logic          h2c_out_st_mm,
  input  logic [10:0]   h2c_out_qid,
  input  logic          h2c_out_error,
  input  logic [7:0]    h2c_out_func,
  input  logic [15:0]   h2c_out_cidx,
  input  logic [2:0]    h2c_out_port_id,
  input  logic          h2c_out_vld,
  output logic          h2c_out_rdy,
  output logic [63:0]   h2c_in_radr,
  output logic [63:0]   h2c_in_wadr,
  output logic [15:0]   h2c_in_len,
  output logic          h2c_in_sdi,
  output logic [10:0]   h2c_in_qid,
  output logic [7:0]    h2c_in_func,
  output logic [15:0]   h2c_in_cidx,
  output logic [2:0]    h2c_in_port_id,
  output logic          h2c_in_vld,
  input  logic          h2c_in_rdy,
  // C2H
  input  logic [255:0]  c2h_out_dsc,
  input  logic          c2h_out_st_mm,
  input  logic [10:0]   c2h_out_qid,
  input  logic          c2h_out_error,
  input  logic [7:0]    c2h_out_func,
  input  logic [15:0]   c2h_out_cidx,
  input  logic [2:0]    c2h_out_port_id,
  input  logic          c2h_out_vld,
  output logic          c2h_out_rdy,
  output logic [63:0]   c2h_in_radr,
  output logic [63:0]   c2h_in_wadr,
  output logic [15:0]   c2h_in_len,
  output logic          c2h_in_sdi,
  output logic [10:0]   c2h_in_qid,
  output logic [7:0]    c2h_in_func,
  output logic [15:0]   c2h_in_cidx,
  output logic [2:0]    c2h_in_port_id,
  output logic          c2h_in_vld,
  input  logic          c2h_in_rdy
);
  // one registered descriptor per direction; MM descriptor layout: src [63:0], length [95:64] (low 16), dst [191:128]
  logic        hv, cv;
  logic [255:0] hd, cd;
  logic [10:0] hq, cq;
  logic [7:0]  hf, cf;
  logic [15:0] hc, cc;
  logic [2:0]  hp, cp;

  always_ff @(posedge clk) begin
    if (!rstn) begin
      hv <= 1'b0;
      cv <= 1'b0;
    end else begin
      if (h2c_out_vld && h2c_out_rdy) begin
        hv <= 1'b1; hd <= h2c_out_dsc; hq <= h2c_out_qid; hf <= h2c_out_func; hc <= h2c_out_cidx; hp <= h2c_out_port_id;
      end else if (hv && h2c_in_rdy) begin
        hv <= 1'b0;
      end
      if (c2h_out_vld && c2h_out_rdy) begin
        cv <= 1'b1; cd <= c2h_out_dsc; cq <= c2h_out_qid; cf <= c2h_out_func; cc <= c2h_out_cidx; cp <= c2h_out_port_id;
      end else if (cv && c2h_in_rdy) begin
        cv <= 1'b0;
      end
    end
  end

  assign h2c_out_rdy    = !hv;
  assign h2c_in_vld     = hv;
  assign h2c_in_radr    = hd[63:0];
  assign h2c_in_len     = hd[79:64];
  assign h2c_in_wadr    = hd[191:128];
  assign h2c_in_sdi     = 1'b1;
  assign h2c_in_qid     = hq;
  assign h2c_in_func    = hf;
  assign h2c_in_cidx    = hc;
  assign h2c_in_port_id = hp;

  assign c2h_out_rdy    = !cv;
  assign c2h_in_vld     = cv;
  assign c2h_in_radr    = cd[63:0];
  assign c2h_in_len     = cd[79:64];
  assign c2h_in_wadr    = cd[191:128];
  assign c2h_in_sdi     = 1'b1;
  assign c2h_in_qid     = cq;
  assign c2h_in_func    = cf;
  assign c2h_in_cidx    = cc;
  assign c2h_in_port_id = cp;
endmodule
