// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Descriptor-bypass user logic for the qdma (PG302) AXI-Stream queues (ports: docs/ref/qdma_ports.md; the AXI-Stream-only IP with
// `Descriptor_bypass_and_internal`, e.g. the configuration of Xilinx/open-nic-shell; the bypass ports do not depend on the data width).
//  * H2C (PG302 Tables 71 and 75): every descriptor the DMA fetches and sends on `h2c_byp_out_*` is queued (DEPTH entries) and returned,
//    in order, on `h2c_byp_in_st_*` with the CIDX echoed. GROUP consecutive descriptors form one packet: SOP on the first of a group,
//    EOP and `sdi` on the last (so a packet of GROUP descriptors is one H2C stream packet and one status writeback). The H2C stream
//    descriptor is the 16-byte format of the driver: length [47:32], address [127:64].
//  * C2H (Tables 73 and 76, "cache bypass": the prefetch tag is looped back): every descriptor on `c2h_byp_out_*` (8 bytes: the buffer
//    address) is queued and returned on `c2h_byp_in_st_csh_*` with the prefetch tag echoed.
// FAULT selects a protocol fault for the negative controls (0 = none): 1 = SOP on every descriptor (the second descriptor of a packet has SOP while
// the packet is open: rule BYP-ST-SOP), 2 = `sdi` on every descriptor (on a non-EOP one: BYP-ST-EOP-ONLY), 3 = the C2H buffer is returned
// for qid + 1 (a queue that is not in bypass mode: BYP-Q), 4 = a `no_dma` descriptor with SOP only (BYP-ST-NODMA) after every packet.
module qdma_user_byp_st #(
  parameter int DEPTH = 4,
  parameter int GROUP = 2,
  parameter int FAULT = 0
) (
  input  logic          clk,
  input  logic          rstn,
  // H2C bypass out (from the DMA) and bypass in, stream (to the DMA)
  input  logic [255:0]  h2c_out_dsc,
  input  logic          h2c_out_st_mm,
  input  logic [10:0]   h2c_out_qid,
  input  logic [7:0]    h2c_out_func,
  input  logic [15:0]   h2c_out_cidx,
  input  logic [2:0]    h2c_out_port_id,
  input  logic          h2c_out_vld,
  output logic          h2c_out_rdy,
  output logic [63:0]   h2c_in_addr,
  output logic [15:0]   h2c_in_len,
  output logic          h2c_in_sop,
  output logic          h2c_in_eop,
  output logic          h2c_in_sdi,
  output logic          h2c_in_mrkr_req,
  output logic          h2c_in_no_dma,
  output logic [10:0]   h2c_in_qid,
  output logic [7:0]    h2c_in_func,
  output logic [15:0]   h2c_in_cidx,
  output logic [2:0]    h2c_in_port_id,
  output logic          h2c_in_vld,
  input  logic          h2c_in_rdy,
  // C2H bypass out and bypass in (cache bypass)
  input  logic [255:0]  c2h_out_dsc,
  input  logic [10:0]   c2h_out_qid,
  input  logic [7:0]    c2h_out_func,
  input  logic [2:0]    c2h_out_port_id,
  input  logic [6:0]    c2h_out_pfch_tag,
  input  logic          c2h_out_vld,
  output logic          c2h_out_rdy,
  output logic [63:0]   c2h_in_addr,
  output logic [10:0]   c2h_in_qid,
  output logic [7:0]    c2h_in_func,
  output logic [2:0]    c2h_in_port_id,
  output logic [6:0]    c2h_in_pfch_tag,
  output logic          c2h_in_vld,
  input  logic          c2h_in_rdy
);
  localparam int PW = $clog2(DEPTH);
  localparam int GW = (GROUP > 1) ? $clog2(GROUP) : 1;
  logic [127:0] hd [DEPTH];
  logic [10:0]  hq [DEPTH];
  logic [7:0]   hf [DEPTH];
  logic [15:0]  hc [DEPTH];
  logic [2:0]   hp [DEPTH];
  logic [PW-1:0] hw, hr;
  logic [PW:0]   hn;
  logic [63:0]  ca [DEPTH];
  logic [10:0]  cq [DEPTH];
  logic [7:0]   cf [DEPTH];
  logic [2:0]   cp [DEPTH];
  logic [6:0]   ct [DEPTH];
  logic [PW-1:0] cw, cr;
  logic [PW:0]   cn;
  logic [GW-1:0] gi;            // index of the head descriptor inside its packet
  logic          nodma_next;    // FAULT 4: the no_dma descriptor is due after the packet
  logic [10:0]   lq;            // the queue of the last descriptor returned (the no_dma descriptor of FAULT 4 goes to the same queue)
  logic [7:0]    lf;
  logic [15:0]   lc;
  logic [2:0]    lp;

  logic h_push, h_pop, c_push, c_pop;
  assign h_push = h2c_out_vld && h2c_out_rdy;
  assign h_pop  = h2c_in_vld && h2c_in_rdy;
  assign c_push = c2h_out_vld && c2h_out_rdy;
  assign c_pop  = c2h_in_vld && c2h_in_rdy;

  logic last_in_pkt;
  assign last_in_pkt = (gi == GW'(GROUP - 1));

  always_ff @(posedge clk) begin
    if (!rstn) begin
      hw <= '0; hr <= '0; hn <= '0; gi <= '0; nodma_next <= 1'b0; lq <= '0; lf <= '0; lc <= '0; lp <= '0;
      cw <= '0; cr <= '0; cn <= '0;
    end else begin
      if (h_push) begin
        hd[hw] <= h2c_out_dsc[127:0]; hq[hw] <= h2c_out_qid; hf[hw] <= h2c_out_func; hc[hw] <= h2c_out_cidx; hp[hw] <= h2c_out_port_id;
        hw <= hw + 1'b1;
      end
      if (h_pop) begin
        if (nodma_next) begin
          nodma_next <= 1'b0;           // the extra no_dma descriptor consumed no queue entry
        end else begin
          lq <= hq[hr]; lf <= hf[hr]; lc <= hc[hr]; lp <= hp[hr];
          hr <= hr + 1'b1;
          gi <= last_in_pkt ? '0 : gi + 1'b1;
          if (FAULT == 4 && last_in_pkt) nodma_next <= 1'b1;
        end
      end
      hn <= hn + {{PW{1'b0}}, h_push} - {{PW{1'b0}}, h_pop && !nodma_next};
      if (c_push) begin
        ca[cw] <= c2h_out_dsc[63:0]; cq[cw] <= c2h_out_qid; cf[cw] <= c2h_out_func; cp[cw] <= c2h_out_port_id; ct[cw] <= c2h_out_pfch_tag;
        cw <= cw + 1'b1;
      end
      if (c_pop) cr <= cr + 1'b1;
      cn <= cn + {{PW{1'b0}}, c_push} - {{PW{1'b0}}, c_pop};
    end
  end

  assign h2c_out_rdy     = hn < (PW+1)'(DEPTH);
  assign h2c_in_vld      = (hn != '0) || nodma_next;
  assign h2c_in_addr     = (hn != '0 && !nodma_next) ? hd[hr][127:64] : 64'd0;
  assign h2c_in_len      = (hn != '0 && !nodma_next) ? hd[hr][47:32] : 16'd0;
  assign h2c_in_sop      = nodma_next ? 1'b1 : (FAULT == 1) ? 1'b1 : (gi == '0);
  assign h2c_in_eop      = nodma_next ? 1'b0 : last_in_pkt;
  assign h2c_in_sdi      = nodma_next ? 1'b1 : (FAULT == 2) ? 1'b1 : last_in_pkt;
  assign h2c_in_mrkr_req = 1'b0;
  assign h2c_in_no_dma   = nodma_next;
  assign h2c_in_qid      = nodma_next ? lq : (hn != '0) ? hq[hr] : 11'd0;
  assign h2c_in_func     = nodma_next ? lf : (hn != '0) ? hf[hr] : 8'd0;
  assign h2c_in_cidx     = nodma_next ? lc : (hn != '0) ? hc[hr] : 16'd0;
  assign h2c_in_port_id  = nodma_next ? lp : (hn != '0) ? hp[hr] : 3'd0;

  assign c2h_out_rdy     = cn < (PW+1)'(DEPTH);
  assign c2h_in_vld      = cn != '0;
  assign c2h_in_addr     = c2h_in_vld ? ca[cr] : 64'd0;
  assign c2h_in_qid      = c2h_in_vld ? ((FAULT == 3) ? cq[cr] + 11'd1 : cq[cr]) : 11'd0;
  assign c2h_in_func     = c2h_in_vld ? cf[cr] : 8'd0;
  assign c2h_in_port_id  = c2h_in_vld ? cp[cr] : 3'd0;
  assign c2h_in_pfch_tag = c2h_in_vld ? ct[cr] : 7'd0;
endmodule
