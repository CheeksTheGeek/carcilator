// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference user logic for the qdma (PG302) AXI-MM + AXI-ST variants (ports: docs/ref/qdma_ports.md; 128 / 256 / 512 bit):
//  * an AXI4 memory (64 KB) behind the DMA's `m_axi_*` master (H2C MM writes it, C2H MM reads it) that serves several bursts at once:
//    up to 4 write addresses are accepted ahead of their data, the write responses of finished bursts are handed out in a pseudo-random
//    order (across ids), up to 4 read bursts are open and their data beats are interleaved across ids in a rotating order, so the
//    bursts finish in an order other than the one they were requested in (AXI4 allows read data interleaving; every id is on one burst),
//  * an AXI4-Stream loopback that holds several packets: every H2C packet is stored in a 64 KB beat buffer, a queue of up to 8 packets is
//    sent back on the C2H stream of the packet's own queue back to back (the next packet starts the cycle after the last beat of the
//    previous one), the completion entries ({length, 4'b1000}: bit 3 = desc_used, bits 19:4 = length; the DMA stamps color and error)
//    go out on their own channel through a queue of 8,
//  * a BAR2 AXI4-Lite register block (HAS_AXIL, `m_axil_*`): identification, configuration, 8 scratch words with byte strobes, and
//    counters of what the two blocks above did (packets, the most packets held at once, write / read bursts, the most bursts open at
//    once, out-of-order responses, interleaved read beats); unmapped addresses and writes to read-only registers answer SLVERR.
// Parameters: W = AXI data width in bits (128, 256, 512), HAS_MM / HAS_ST = which interface the instance has (the other one's ports are
// not on the IP: the testbench leaves them open and ties their inputs to 0, this module then drives its outputs 0 and ignores its inputs).
// The interface names are the IP's; connect them to the instance of `qdma_0` (or to the Carcilator shell).
module qdma_user #(
  parameter int AW = 16,                     // memory address bits (64 KB)
  parameter int W = 512,                     // AXI data width in bits
  parameter bit HAS_MM = 1'b1,
  parameter bit HAS_ST = 1'b1,
  parameter bit HAS_AXIL = 1'b1,
  parameter bit SERIAL = 1'b0                // 1: one burst / one packet at a time (negative control: the concurrency counters and gates must fail)
) (
  input  logic          axi_aclk,
  input  logic          axi_aresetn,
  // m_axi: the DMA's AXI4 master (we are the slave)
  input  logic [3:0]    m_axi_awid,
  input  logic [63:0]   m_axi_awaddr,
  input  logic [7:0]    m_axi_awlen,
  input  logic [2:0]    m_axi_awsize,
  input  logic [1:0]    m_axi_awburst,
  input  logic          m_axi_awvalid,
  output logic          m_axi_awready,
  input  logic [W-1:0]    m_axi_wdata,
  input  logic [W/8-1:0] m_axi_wstrb,
  input  logic          m_axi_wlast,
  input  logic          m_axi_wvalid,
  output logic          m_axi_wready,
  output logic [3:0]    m_axi_bid,
  output logic [1:0]    m_axi_bresp,
  output logic          m_axi_bvalid,
  input  logic          m_axi_bready,
  input  logic [3:0]    m_axi_arid,
  input  logic [63:0]   m_axi_araddr,
  input  logic [7:0]    m_axi_arlen,
  input  logic [2:0]    m_axi_arsize,
  input  logic [1:0]    m_axi_arburst,
  input  logic          m_axi_arvalid,
  output logic          m_axi_arready,
  output logic [3:0]    m_axi_rid,
  output logic [W-1:0]    m_axi_rdata,
  output logic [1:0]    m_axi_rresp,
  output logic          m_axi_rlast,
  output logic          m_axi_rvalid,
  input  logic          m_axi_rready,
  // m_axil: BAR2, the DMA's AXI4-Lite master (we are the slave)
  input  logic [31:0]   m_axil_awaddr,
  input  logic [2:0]    m_axil_awprot,
  input  logic          m_axil_awvalid,
  output logic          m_axil_awready,
  input  logic [31:0]   m_axil_wdata,
  input  logic [3:0]    m_axil_wstrb,
  input  logic          m_axil_wvalid,
  output logic          m_axil_wready,
  output logic          m_axil_bvalid,
  output logic [1:0]    m_axil_bresp,
  input  logic          m_axil_bready,
  input  logic [31:0]   m_axil_araddr,
  input  logic [2:0]    m_axil_arprot,
  input  logic          m_axil_arvalid,
  output logic          m_axil_arready,
  output logic [31:0]   m_axil_rdata,
  output logic [1:0]    m_axil_rresp,
  output logic          m_axil_rvalid,
  input  logic          m_axil_rready,
  // H2C stream from the DMA
  input  logic [W-1:0]    m_axis_h2c_tdata,
  input  logic [10:0]   m_axis_h2c_tuser_qid,
  input  logic          m_axis_h2c_tuser_err,
  input  logic [5:0]    m_axis_h2c_tuser_mty,
  input  logic          m_axis_h2c_tuser_zero_byte,
  input  logic          m_axis_h2c_tvalid,
  input  logic          m_axis_h2c_tlast,
  output logic          m_axis_h2c_tready,
  // C2H stream to the DMA
  output logic [W-1:0]    s_axis_c2h_tdata,
  output logic [15:0]   s_axis_c2h_ctrl_len,
  output logic [10:0]   s_axis_c2h_ctrl_qid,
  output logic          s_axis_c2h_ctrl_has_cmpt,
  output logic          s_axis_c2h_ctrl_marker,
  output logic [2:0]    s_axis_c2h_ctrl_port_id,
  output logic [5:0]    s_axis_c2h_mty,
  output logic          s_axis_c2h_tvalid,
  output logic          s_axis_c2h_tlast,
  input  logic          s_axis_c2h_tready,
  // C2H completion
  output logic [511:0]  s_axis_c2h_cmpt_tdata,
  output logic [1:0]    s_axis_c2h_cmpt_size,
  output logic [10:0]   s_axis_c2h_cmpt_ctrl_qid,
  output logic [1:0]    s_axis_c2h_cmpt_ctrl_cmpt_type,
  output logic [15:0]   s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id,
  output logic [2:0]    s_axis_c2h_cmpt_ctrl_port_id,
  output logic          s_axis_c2h_cmpt_ctrl_marker,
  output logic          s_axis_c2h_cmpt_ctrl_user_trig,
  output logic [2:0]    s_axis_c2h_cmpt_ctrl_col_idx,
  output logic [2:0]    s_axis_c2h_cmpt_ctrl_err_idx,
  output logic          s_axis_c2h_cmpt_ctrl_no_wrb_marker,
  output logic          s_axis_c2h_cmpt_tvalid,
  input  logic          s_axis_c2h_cmpt_tready,
  // the tm_dsc_sts / qsts / status outputs and the credit input are not used by this design: tie them off at the instance
  output logic          tm_dsc_sts_rdy,
  output logic          qsts_out_rdy
);
  assign tm_dsc_sts_rdy = 1'b1;
  assign qsts_out_rdy   = 1'b1;

  localparam int BB = W / 8;                 // bytes per beat
  localparam int B  = $clog2(BB);            // byte-lane address bits

  // pseudo-random source of the response order (16-bit Fibonacci LFSR, taps 16 14 13 11)
  logic [15:0] lfsr;
  always_ff @(posedge axi_aclk) begin
    if (!axi_aresetn) lfsr <= 16'hace1;
    else lfsr <= {lfsr[14:0], lfsr[15] ^ lfsr[13] ^ lfsr[12] ^ lfsr[10]};
  end

  // statistics read through the AXI4-Lite block (cleared by a write to its CLEAR register)
  logic        stat_clr;
  logic [31:0] st_pkts, st_qmax, wr_bursts, wr_max, wr_ooo, rd_bursts, rd_max, rd_ooo, rd_ilv;

  // ---------------------------------------------------------------- AXI4 memory
  if (HAS_MM) begin : g_mm
    localparam int LINES = 1 << (AW - B);
    logic [W-1:0] mem [LINES];

    // ---- write channel: an address queue (4), the data of the head burst, a pool of 4 finished bursts answered in a random order
    logic [3:0]      awq_id   [4];
    logic [AW-B-1:0] awq_addr [4];
    logic [2:0]      awq_n;
    logic [1:0]      awq_rd, awq_wr;
    logic [7:0]      wcnt;                   // beats of the head burst already written
    logic [3:0]      bp_id [4];
    logic [7:0]      bp_seq [4];             // arrival order of the finished bursts
    logic [3:0]      bp_v;
    logic [7:0]      wseq;
    logic [3:0]      b_id;
    logic            b_v;
    logic [9:0]      bwait;
    logic [3:0]      bp_free;

    logic            aw_push, w_fire, w_last_fire;
    assign m_axi_awready = SERIAL ? (awq_n == 3'd0 && !(|bp_v) && !b_v) : (awq_n < 3'd4);
    assign aw_push = m_axi_awvalid && m_axi_awready;
    assign m_axi_wready = (awq_n != 3'd0) && !(&bp_v);
    assign w_fire = m_axi_wvalid && m_axi_wready;
    assign w_last_fire = w_fire && m_axi_wlast;
    assign m_axi_bvalid = b_v;
    assign m_axi_bid    = b_id;
    assign m_axi_bresp  = 2'b00;

    // which pool slot is answered next: the first valid one from a random start, once 2 bursts are waiting (or one has waited a while)
    logic [1:0] bp_pick;
    logic       bp_have, bp_go;
    logic [2:0] bp_cnt;
    logic       bp_older;
    logic [3:0] bp_el;                       // answerable: valid, and no older burst of the same id is still waiting (same-id responses stay in order)
    always_comb begin
      bp_have = 1'b0;
      bp_pick = 2'd0;
      bp_cnt  = 3'd0;
      for (int i = 0; i < 4; i++) bp_cnt = bp_cnt + {2'b00, bp_v[i]};
      for (int i = 0; i < 4; i++) begin
        bp_el[i] = bp_v[i];
        for (int j = 0; j < 4; j++) if (j != i && bp_v[j] && bp_id[j] == bp_id[i] && ((bp_seq[j] - bp_seq[i]) & 8'h80) != 8'd0) bp_el[i] = 1'b0;
      end
      // the answer goes to the NEWEST answerable burst, and a lone finished burst is held back for up to 400 cycles for a second one to
      // finish, so two bursts with different ids that finish that close together are answered in the opposite order of their addresses
      for (int i = 0; i < 4; i++) begin
        logic newest;
        newest = bp_el[i];
        for (int j = 0; j < 4; j++) if (j != i && bp_el[j] && ((bp_seq[i] - bp_seq[j]) & 8'h80) != 8'd0) newest = 1'b0;
        if (newest) begin
          bp_have = 1'b1;
          bp_pick = 2'(i);
        end
      end
      bp_go = bp_have && !b_v && (SERIAL || bp_cnt >= 3'd2 || bwait >= 10'd400);
      bp_older = 1'b0;
      for (int j = 0; j < 4; j++) if (bp_v[j] && j != int'(bp_pick) && ((bp_seq[j] - bp_seq[bp_pick]) & 8'h80) != 8'd0) bp_older = 1'b1;
      bp_free = ~bp_v;
    end

    logic [1:0] bp_slot;
    always_comb begin
      bp_slot = 2'd0;
      for (int i = 3; i >= 0; i--) if (bp_free[i]) bp_slot = 2'(i);
    end

    logic [AW-B-1:0] wline;
    assign wline = awq_addr[awq_rd] + {{(AW-B-8){1'b0}}, wcnt};

    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        awq_n <= 3'd0; awq_rd <= 2'd0; awq_wr <= 2'd0; wcnt <= 8'd0; bp_v <= 4'd0; wseq <= 8'd0; b_v <= 1'b0; bwait <= 10'd0;
        wr_bursts <= 32'd0; wr_max <= 32'd0; wr_ooo <= 32'd0;
      end else begin
        if (stat_clr) begin wr_bursts <= 32'd0; wr_max <= 32'd0; wr_ooo <= 32'd0; end
        if (aw_push) begin
          awq_id[awq_wr]   <= m_axi_awid;
          awq_addr[awq_wr] <= m_axi_awaddr[AW-1:B];
          awq_wr <= awq_wr + 2'd1;
        end
        awq_n <= awq_n + {2'b00, aw_push} - {2'b00, w_last_fire};
        if (w_fire) begin
          for (int b = 0; b < BB; b++) if (m_axi_wstrb[b]) mem[wline][8*b +: 8] <= m_axi_wdata[8*b +: 8];
          wcnt <= m_axi_wlast ? 8'd0 : wcnt + 8'd1;
        end
        if (w_last_fire) begin
          awq_rd <= awq_rd + 2'd1;
          bp_v[bp_slot]   <= 1'b1;
          bp_id[bp_slot]  <= awq_id[awq_rd];
          bp_seq[bp_slot] <= wseq;
          wseq <= wseq + 8'd1;
          if (!stat_clr) wr_bursts <= wr_bursts + 32'd1;
        end
        // answers
        if (b_v && m_axi_bready) b_v <= 1'b0;
        bwait <= (bp_have && !bp_go) ? bwait + 10'd1 : 10'd0;
        if (bp_go) begin
          b_v <= 1'b1;
          b_id <= bp_id[bp_pick];
          bp_v[bp_pick] <= 1'b0;
          if (bp_older && !stat_clr) wr_ooo <= wr_ooo + 32'd1;
        end
        // bursts open: queued addresses + data done awaiting an answer + the one on the bus
        if (!stat_clr && (32'(awq_n) + 32'(bp_cnt) + 32'(b_v)) > wr_max) wr_max <= 32'(awq_n) + 32'(bp_cnt) + 32'(b_v);
      end
    end

    // ---- read channel: a pool of 4 open bursts, one data beat per cycle from the burst a rotating pointer selects
    logic [3:0]      rp_v;
    logic [3:0]      rp_id   [4];
    logic [AW-B-1:0] rp_addr [4];
    logic [7:0]      rp_left [4];
    logic [7:0]      rp_seq  [4];
    logic [7:0]      rseq;
    logic [1:0]      rr;
    logic            r_v, r_last_q;
    logic [W-1:0]    r_data;
    logic [3:0]      r_id;
    logic            r_mid;                  // the beat on the bus is not the last of its burst
    logic [2:0]      rp_cnt;
    logic [3:0]      rp_free;
    logic [1:0]      rp_slot, rp_sel;
    logic            rp_have, rp_take, rp_older;
    logic [3:0]      rp_el;                  // servable: valid, and no older burst of the same id is still open (same-id data stays in order)

    assign m_axi_arready = SERIAL ? (!(|rp_v) && !r_v) : !(&rp_v);
    assign m_axi_rvalid  = r_v;
    assign m_axi_rdata   = r_data;
    assign m_axi_rid     = r_id;
    assign m_axi_rresp   = 2'b00;
    assign m_axi_rlast   = r_last_q;

    always_comb begin
      rp_cnt = 3'd0;
      for (int i = 0; i < 4; i++) rp_cnt = rp_cnt + {2'b00, rp_v[i]};
      rp_free = ~rp_v;
      rp_slot = 2'd0;
      for (int i = 3; i >= 0; i--) if (rp_free[i]) rp_slot = 2'(i);
      rp_have = 1'b0;
      rp_sel  = 2'd0;
      for (int i = 0; i < 4; i++) begin
        rp_el[i] = rp_v[i];
        for (int j = 0; j < 4; j++) if (j != i && rp_v[j] && rp_id[j] == rp_id[i] && ((rp_seq[j] - rp_seq[i]) & 8'h80) != 8'd0) rp_el[i] = 1'b0;
      end
      for (int i = 3; i >= 0; i--) begin
        if (rp_el[(int'(rr) + i) % 4]) begin
          rp_have = 1'b1;
          rp_sel  = 2'((int'(rr) + i) % 4);
        end
      end
      rp_take = rp_have && (!r_v || m_axi_rready);
      rp_older = 1'b0;
      for (int j = 0; j < 4; j++) if (rp_v[j] && j != int'(rp_sel) && ((rp_seq[j] - rp_seq[rp_sel]) & 8'h80) != 8'd0) rp_older = 1'b1;
    end

    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        rp_v <= 4'd0; rseq <= 8'd0; rr <= 2'd0; r_v <= 1'b0; r_mid <= 1'b0; r_last_q <= 1'b0;
        rd_bursts <= 32'd0; rd_max <= 32'd0; rd_ooo <= 32'd0; rd_ilv <= 32'd0;
      end else begin
        if (stat_clr) begin rd_bursts <= 32'd0; rd_max <= 32'd0; rd_ooo <= 32'd0; rd_ilv <= 32'd0; end
        if (m_axi_arvalid && m_axi_arready) begin
          rp_v[rp_slot]    <= 1'b1;
          rp_id[rp_slot]   <= m_axi_arid;
          rp_addr[rp_slot] <= m_axi_araddr[AW-1:B];
          rp_left[rp_slot] <= m_axi_arlen;
          rp_seq[rp_slot]  <= rseq;
          rseq <= rseq + 8'd1;
          if (!stat_clr) rd_bursts <= rd_bursts + 32'd1;
        end
        if (r_v && m_axi_rready) r_v <= 1'b0;
        if (rp_take) begin
          r_v      <= 1'b1;
          r_data   <= mem[rp_addr[rp_sel]];
          r_id     <= rp_id[rp_sel];
          r_last_q <= (rp_left[rp_sel] == 8'd0);
          // interleaving: a beat of another id while the burst before it is not finished
          if (!stat_clr && r_mid && rp_id[rp_sel] != r_id) rd_ilv <= rd_ilv + 32'd1;
          r_mid    <= (rp_left[rp_sel] != 8'd0);
          rp_addr[rp_sel] <= rp_addr[rp_sel] + 1'b1;
          rp_left[rp_sel] <= rp_left[rp_sel] - 8'd1;
          if (rp_left[rp_sel] == 8'd0) begin
            rp_v[rp_sel] <= 1'b0;
            if (rp_older && !stat_clr) rd_ooo <= rd_ooo + 32'd1;
          end
          rr <= rp_sel + 2'd1 + {1'b0, lfsr[5] & lfsr[9]};
        end
        if (!stat_clr && 32'(rp_cnt) > rd_max) rd_max <= 32'(rp_cnt);
      end
    end
  end else begin : g_nomm
    assign m_axi_awready = 1'b0;
    assign m_axi_wready  = 1'b0;
    assign m_axi_bid     = 4'd0;
    assign m_axi_bresp   = 2'b00;
    assign m_axi_bvalid  = 1'b0;
    assign m_axi_arready = 1'b0;
    assign m_axi_rid     = 4'd0;
    assign m_axi_rdata   = '0;
    assign m_axi_rresp   = 2'b00;
    assign m_axi_rlast   = 1'b0;
    assign m_axi_rvalid  = 1'b0;
    assign wr_bursts = 32'd0;
    assign wr_max    = 32'd0;
    assign wr_ooo    = 32'd0;
    assign rd_bursts = 32'd0;
    assign rd_max    = 32'd0;
    assign rd_ooo    = 32'd0;
    assign rd_ilv    = 32'd0;
  end

  // ---------------------------------------------------------------- AXI4-Stream loopback with completions
  if (HAS_ST) begin : g_st
    localparam int PKT_BEATS = 65536 / BB;              // 64 KB beat buffer: any packet (<= 64 KB - 1) fits
    localparam int IDXW = $clog2(PKT_BEATS);
    localparam int PQ = 8;                              // packets held
    logic [W-1:0] pbuf [PKT_BEATS];
    logic [IDXW:0] wr_ptr, rd_ptr;                      // beats stored / sent (one extra bit: full vs empty)
    logic [IDXW:0] rx_start;                            // where the packet being received begins
    // packet queue: one entry per complete packet
    logic [10:0]  pq_qid  [PQ];
    logic [5:0]   pq_mty  [PQ];
    logic         pq_zero [PQ];
    logic [15:0]  pq_len  [PQ];
    logic [IDXW:0] pq_n   [PQ];                         // beats
    logic [3:0]   pq_cnt;
    logic [2:0]   pq_wr, pq_rd;
    // completion queue
    logic [10:0]  cq_qid [PQ];
    logic [15:0]  cq_len [PQ];
    logic [15:0]  cq_id  [PQ];
    logic [3:0]   cq_cnt;
    logic [2:0]   cq_wr, cq_rd;

    logic [IDXW:0] tx_i;                                // beat of the head packet being sent
    logic          tx_on;
    logic [15:0]   pkt_id;
    logic [31:0]   total_bytes;

    logic [IDXW:0] used;
    assign used = wr_ptr - rd_ptr;
    // accept a beat while the buffer has room for it and the packet queue has a free entry for the packet's end
    assign m_axis_h2c_tready = (used < (IDXW+1)'(PKT_BEATS)) && (pq_cnt < 4'(PQ)) && (!SERIAL || (pq_cnt == 4'd0 && cq_cnt == 4'd0));
    logic rx_fire, rx_last;
    assign rx_fire = m_axis_h2c_tvalid && m_axis_h2c_tready;
    assign rx_last = rx_fire && m_axis_h2c_tlast;
    assign total_bytes = (32'(wr_ptr - rx_start) + 32'd1) * 32'(BB);

    // the head packet
    logic          h_zero;
    logic [IDXW:0] h_n;
    assign h_zero = pq_zero[pq_rd];
    assign h_n    = pq_n[pq_rd];
    logic tx_valid, tx_last, tx_fire, tx_start_ok;
    assign tx_valid = (pq_cnt != 4'd0) && (cq_cnt < 4'(PQ));
    assign tx_last  = (tx_i == h_n - 1'b1);
    assign tx_fire  = tx_valid && s_axis_c2h_tready;

    logic cm_fire;
    assign cm_fire = (cq_cnt != 4'd0) && s_axis_c2h_cmpt_tready;

    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        wr_ptr <= '0; rd_ptr <= '0; rx_start <= '0; pq_cnt <= 4'd0; pq_wr <= 3'd0; pq_rd <= 3'd0;
        cq_cnt <= 4'd0; cq_wr <= 3'd0; cq_rd <= 3'd0; tx_i <= '0; pkt_id <= 16'd0;
        st_pkts <= 32'd0; st_qmax <= 32'd0;
      end else begin
        if (stat_clr) begin st_pkts <= 32'd0; st_qmax <= 32'd0; end
        if (rx_fire) begin
          pbuf[wr_ptr[IDXW-1:0]] <= m_axis_h2c_tdata;
          wr_ptr <= wr_ptr + 1'b1;
        end
        if (rx_last) begin
          pq_qid[pq_wr]  <= m_axis_h2c_tuser_qid;
          pq_mty[pq_wr]  <= m_axis_h2c_tuser_mty;
          pq_zero[pq_wr] <= m_axis_h2c_tuser_zero_byte;
          pq_len[pq_wr]  <= m_axis_h2c_tuser_zero_byte ? 16'd0 : 16'(total_bytes - {26'd0, m_axis_h2c_tuser_mty});
          pq_n[pq_wr]    <= wr_ptr - rx_start + 1'b1;
          pq_wr <= pq_wr + 3'd1;
          rx_start <= wr_ptr + 1'b1;
        end
        // send the head packet beat by beat; its last beat queues the completion entry
        if (tx_fire) begin
          if (tx_last) begin
            tx_i   <= '0;
            rd_ptr <= rd_ptr + 1'b1;
            pq_rd  <= pq_rd + 3'd1;
            pkt_id <= pkt_id + 16'd1;
            cq_qid[cq_wr] <= pq_qid[pq_rd];
            cq_len[cq_wr] <= pq_len[pq_rd];
            cq_id[cq_wr]  <= pkt_id + 16'd1;
            cq_wr <= cq_wr + 3'd1;
            if (!stat_clr) st_pkts <= st_pkts + 32'd1;
          end else begin
            tx_i   <= tx_i + 1'b1;
            rd_ptr <= rd_ptr + 1'b1;
          end
        end
        pq_cnt <= pq_cnt + {3'b000, rx_last} - {3'b000, tx_fire && tx_last};
        cq_cnt <= cq_cnt + {3'b000, tx_fire && tx_last} - {3'b000, cm_fire};
        if (cm_fire) cq_rd <= cq_rd + 3'd1;
        if (!stat_clr && 32'(pq_cnt) > st_qmax) st_qmax <= 32'(pq_cnt);
      end
    end

    assign s_axis_c2h_tvalid        = tx_valid;
    assign s_axis_c2h_tdata         = (!tx_valid || h_zero) ? '0 : pbuf[rd_ptr[IDXW-1:0]];
    assign s_axis_c2h_tlast         = tx_valid && tx_last;
    assign s_axis_c2h_mty           = (tx_valid && tx_last) ? pq_mty[pq_rd] : 6'd0;
    assign s_axis_c2h_ctrl_len      = tx_valid ? pq_len[pq_rd] : 16'd0;
    assign s_axis_c2h_ctrl_qid      = tx_valid ? pq_qid[pq_rd] : 11'd0;
    assign s_axis_c2h_ctrl_has_cmpt = 1'b1;
    assign s_axis_c2h_ctrl_marker   = 1'b0;
    assign s_axis_c2h_ctrl_port_id  = 3'd0;

    assign s_axis_c2h_cmpt_tvalid                = (cq_cnt != 4'd0);
    // 8-byte completion entry in the format the Linux driver parses: [0] format 0, [1] color and [2] error stamped by the DMA, [3] desc_used, [19:4] length
    assign s_axis_c2h_cmpt_tdata                 = (cq_cnt != 4'd0) ? {448'd0, 44'd0, cq_len[cq_rd], 4'b1000} : 512'd0;
    assign s_axis_c2h_cmpt_size                  = 2'd0;
    assign s_axis_c2h_cmpt_ctrl_qid              = (cq_cnt != 4'd0) ? cq_qid[cq_rd] : 11'd0;
    assign s_axis_c2h_cmpt_ctrl_cmpt_type        = 2'd3;      // HAS_PLD
    assign s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id  = (cq_cnt != 4'd0) ? cq_id[cq_rd] : 16'd0;
    assign s_axis_c2h_cmpt_ctrl_port_id          = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_marker           = 1'b0;
    assign s_axis_c2h_cmpt_ctrl_user_trig        = 1'b1;
    assign s_axis_c2h_cmpt_ctrl_col_idx          = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_err_idx          = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_no_wrb_marker    = 1'b0;
  end else begin : g_nost
    assign m_axis_h2c_tready = 1'b0;
    assign s_axis_c2h_tdata = '0;
    assign s_axis_c2h_ctrl_len = 16'd0;
    assign s_axis_c2h_ctrl_qid = 11'd0;
    assign s_axis_c2h_ctrl_has_cmpt = 1'b0;
    assign s_axis_c2h_ctrl_marker = 1'b0;
    assign s_axis_c2h_ctrl_port_id = 3'd0;
    assign s_axis_c2h_mty = 6'd0;
    assign s_axis_c2h_tvalid = 1'b0;
    assign s_axis_c2h_tlast = 1'b0;
    assign s_axis_c2h_cmpt_tdata = '0;
    assign s_axis_c2h_cmpt_size = 2'd0;
    assign s_axis_c2h_cmpt_ctrl_qid = 11'd0;
    assign s_axis_c2h_cmpt_ctrl_cmpt_type = 2'd0;
    assign s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id = 16'd0;
    assign s_axis_c2h_cmpt_ctrl_port_id = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_marker = 1'b0;
    assign s_axis_c2h_cmpt_ctrl_user_trig = 1'b0;
    assign s_axis_c2h_cmpt_ctrl_col_idx = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_err_idx = 3'd0;
    assign s_axis_c2h_cmpt_ctrl_no_wrb_marker = 1'b0;
    assign s_axis_c2h_cmpt_tvalid = 1'b0;
    assign st_pkts = 32'd0;
    assign st_qmax = 32'd0;
  end

  // ---------------------------------------------------------------- BAR2: AXI4-Lite register block
  //  0x000 ID (RO) 0x0d3a0001      0x004 CFG (RO) {HAS_ST, HAS_MM, 14'b0, W[15:0]}
  //  0x010..0x02c SCRATCH0..7 (RW, byte strobes)
  //  0x040 ST_PKTS   0x044 ST_QMAX  0x050 WR_BURSTS  0x054 WR_MAX  0x058 WR_OOO  0x05c RD_BURSTS  0x060 RD_MAX  0x064 RD_OOO  0x068 RD_ILV  (RO)
  //  0x07c CLEAR (WO, bit 0 clears the counters)
  if (HAS_AXIL) begin : g_axil
    logic [31:0] scratch [8];
    logic        awl_v, wl_v, bv, rv;
    logic [11:0] awl_a;
    logic [31:0] wl_d;
    logic [3:0]  wl_s;
    logic [1:0]  br, rr_;
    logic [31:0] rd_d;
    logic        clr_q;

    assign m_axil_awready = !awl_v && !bv;
    assign m_axil_wready  = !wl_v && !bv;
    assign m_axil_bvalid  = bv;
    assign m_axil_bresp   = br;
    assign m_axil_arready = !rv;
    assign m_axil_rvalid  = rv;
    assign m_axil_rdata   = rd_d;
    assign m_axil_rresp   = rr_;
    assign stat_clr       = clr_q;

    function automatic logic [31:0] merge(input logic [31:0] old, input logic [31:0] nw, input logic [3:0] s);
      logic [31:0] r;
      r = old;
      for (int k = 0; k < 4; k++) if (s[k]) r[8*k +: 8] = nw[8*k +: 8];
      return r;
    endfunction

    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        awl_v <= 1'b0; wl_v <= 1'b0; bv <= 1'b0; rv <= 1'b0; clr_q <= 1'b0; br <= 2'b00; rr_ <= 2'b00;
        for (int i = 0; i < 8; i++) scratch[i] <= 32'd0;
      end else begin
        clr_q <= 1'b0;
        // write: the address and the data arrive independently; the access happens when both are here
        if (m_axil_awvalid && m_axil_awready) begin awl_v <= 1'b1; awl_a <= m_axil_awaddr[11:0]; end
        if (m_axil_wvalid && m_axil_wready) begin wl_v <= 1'b1; wl_d <= m_axil_wdata; wl_s <= m_axil_wstrb; end
        if (awl_v && wl_v && !bv) begin
          awl_v <= 1'b0; wl_v <= 1'b0; bv <= 1'b1; br <= 2'b10;
          if (awl_a[11:2] >= 10'h004 && awl_a[11:2] <= 10'h00b) begin
            scratch[awl_a[4:2] - 3'd4] <= merge(scratch[awl_a[4:2] - 3'd4], wl_d, wl_s);
            br <= 2'b00;
          end else if (awl_a[11:2] == 10'h01f) begin
            if (wl_s[0] && wl_d[0]) clr_q <= 1'b1;
            br <= 2'b00;
          end
        end
        if (bv && m_axil_bready) bv <= 1'b0;
        // read
        if (m_axil_arvalid && m_axil_arready) begin
          rv <= 1'b1; rr_ <= 2'b00;
          case (m_axil_araddr[11:2])
            10'h000: rd_d <= 32'h0d3a_0001;
            10'h001: rd_d <= {HAS_ST, HAS_MM, 14'd0, 16'(W)};
            10'h004, 10'h005, 10'h006, 10'h007, 10'h008, 10'h009, 10'h00a, 10'h00b: rd_d <= scratch[m_axil_araddr[4:2] - 3'd4];
            10'h010: rd_d <= st_pkts;
            10'h011: rd_d <= st_qmax;
            10'h014: rd_d <= wr_bursts;
            10'h015: rd_d <= wr_max;
            10'h016: rd_d <= wr_ooo;
            10'h017: rd_d <= rd_bursts;
            10'h018: rd_d <= rd_max;
            10'h019: rd_d <= rd_ooo;
            10'h01a: rd_d <= rd_ilv;
            10'h01f: rd_d <= 32'd0;
            default: begin rd_d <= 32'hdead_beef; rr_ <= 2'b10; end
          endcase
        end
        if (rv && m_axil_rready) rv <= 1'b0;
      end
    end
  end else begin : g_noaxil
    assign m_axil_awready = 1'b0;
    assign m_axil_wready  = 1'b0;
    assign m_axil_bvalid  = 1'b0;
    assign m_axil_bresp   = 2'b00;
    assign m_axil_arready = 1'b0;
    assign m_axil_rdata   = 32'd0;
    assign m_axil_rresp   = 2'b00;
    assign m_axil_rvalid  = 1'b0;
    assign stat_clr       = 1'b0;
  end
endmodule
