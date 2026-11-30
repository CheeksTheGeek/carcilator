// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Descriptor-bypass user logic for the qdma (PG302) memory-mapped queues (ports: docs/ref/qdma_ports.md, `qdma_mm_st{128,256,512}_byp`;
// the bypass ports do not depend on the AXI data width, so one design serves all three): every descriptor the DMA fetches and sends on
// `h2c_byp_out_*` / `c2h_byp_out_*` is queued (DEPTH per direction, so several are held at once) and returned unchanged, in order, on
// `*_byp_in_mm_*` with `sdi` set (the DMA then writes the queue status back). The data path is the one of qdma_user.
module qdma_user_byp #(
  parameter int DEPTH = 4
) (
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
  // queue per direction; MM descriptor layout: src [63:0], length [95:64] (low 16), dst [191:128]
  localparam int PW = $clog2(DEPTH);
  logic [255:0] hd [DEPTH];
  logic [10:0]  hq [DEPTH];
  logic [7:0]   hf [DEPTH];
  logic [15:0]  hc [DEPTH];
  logic [2:0]   hp [DEPTH];
  logic [PW-1:0] hw, hr;
  logic [PW:0]   hn;
  logic [255:0] cd [DEPTH];
  logic [10:0]  cq [DEPTH];
  logic [7:0]   cf [DEPTH];
  logic [15:0]  cc [DEPTH];
  logic [2:0]   cp [DEPTH];
  logic [PW-1:0] cw, cr;
  logic [PW:0]   cn;

  logic h_push, h_pop, c_push, c_pop;
  assign h_push = h2c_out_vld && h2c_out_rdy;
  assign h_pop  = h2c_in_vld && h2c_in_rdy;
  assign c_push = c2h_out_vld && c2h_out_rdy;
  assign c_pop  = c2h_in_vld && c2h_in_rdy;

  always_ff @(posedge clk) begin
    if (!rstn) begin
      hw <= '0; hr <= '0; hn <= '0;
      cw <= '0; cr <= '0; cn <= '0;
    end else begin
      if (h_push) begin
        hd[hw] <= h2c_out_dsc; hq[hw] <= h2c_out_qid; hf[hw] <= h2c_out_func; hc[hw] <= h2c_out_cidx; hp[hw] <= h2c_out_port_id;
        hw <= hw + 1'b1;
      end
      if (h_pop) hr <= hr + 1'b1;
      hn <= hn + {{PW{1'b0}}, h_push} - {{PW{1'b0}}, h_pop};
      if (c_push) begin
        cd[cw] <= c2h_out_dsc; cq[cw] <= c2h_out_qid; cf[cw] <= c2h_out_func; cc[cw] <= c2h_out_cidx; cp[cw] <= c2h_out_port_id;
        cw <= cw + 1'b1;
      end
      if (c_pop) cr <= cr + 1'b1;
      cn <= cn + {{PW{1'b0}}, c_push} - {{PW{1'b0}}, c_pop};
    end
  end

  assign h2c_out_rdy    = hn < (PW+1)'(DEPTH);
  assign h2c_in_vld     = hn != '0;
  assign h2c_in_radr    = h2c_in_vld ? hd[hr][63:0] : 64'd0;
  assign h2c_in_len     = h2c_in_vld ? hd[hr][79:64] : 16'd0;
  assign h2c_in_wadr    = h2c_in_vld ? hd[hr][191:128] : 64'd0;
  assign h2c_in_sdi     = 1'b1;
  assign h2c_in_qid     = h2c_in_vld ? hq[hr] : 11'd0;
  assign h2c_in_func    = h2c_in_vld ? hf[hr] : 8'd0;
  assign h2c_in_cidx    = h2c_in_vld ? hc[hr] : 16'd0;
  assign h2c_in_port_id = h2c_in_vld ? hp[hr] : 3'd0;

  assign c2h_out_rdy    = cn < (PW+1)'(DEPTH);
  assign c2h_in_vld     = cn != '0;
  assign c2h_in_radr    = c2h_in_vld ? cd[cr][63:0] : 64'd0;
  assign c2h_in_len     = c2h_in_vld ? cd[cr][79:64] : 16'd0;
  assign c2h_in_wadr    = c2h_in_vld ? cd[cr][191:128] : 64'd0;
  assign c2h_in_sdi     = 1'b1;
  assign c2h_in_qid     = c2h_in_vld ? cq[cr] : 11'd0;
  assign c2h_in_func    = c2h_in_vld ? cf[cr] : 8'd0;
  assign c2h_in_cidx    = c2h_in_vld ? cc[cr] : 16'd0;
  assign c2h_in_port_id = c2h_in_vld ? cp[cr] : 3'd0;
endmodule
