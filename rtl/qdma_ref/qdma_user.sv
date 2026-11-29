// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference user logic for the qdma (PG302) AXI-MM + AXI-ST variants (ports: docs/ref/qdma_ports.md; 128 / 256 / 512 bit):
//  * an AXI4 memory (64 KB) behind the DMA's `m_axi_*` master (H2C MM writes it, C2H MM reads it), one burst at a time per channel,
//    write responses and read data carry the request's id,
//  * an AXI4-Stream loopback: every H2C packet is stored, then sent back on the C2H stream of the same queue with a completion
//    entry carrying its length ({length[31:0], 16'h0} in the 8-byte entry: bits 15:0 are left to the DMA's color / error stamps).
// Parameters: W = AXI data width in bits (128, 256, 512), HAS_MM / HAS_ST = which interface the instance has (the other one's ports are
// not on the IP: the testbench leaves them open and ties their inputs to 0, this module then drives its outputs 0 and ignores its inputs).
// The interface names are the IP's; connect them to the instance of `qdma_0` (or to the Carcilator shell).
module qdma_user #(
  parameter int AW = 16,                     // memory address bits (64 KB)
  parameter int W = 512,                     // AXI data width in bits
  parameter bit HAS_MM = 1'b1,
  parameter bit HAS_ST = 1'b1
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

  // ---------------------------------------------------------------- AXI4 memory
  if (HAS_MM) begin : g_mm
    localparam int LINES = 1 << (AW - B);
    logic [W-1:0] mem [LINES];

    // write channel: one burst at a time
    typedef enum logic [1:0] {W_IDLE, W_DATA, W_RESP} wstate_t;
    wstate_t wst;
    logic [AW-B-1:0] waddr;
    logic [3:0]      wid;
    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        wst <= W_IDLE;
      end else begin
        case (wst)
          W_IDLE: if (m_axi_awvalid) begin
            waddr <= m_axi_awaddr[AW-1:B];
            wid   <= m_axi_awid;
            wst   <= W_DATA;
          end
          W_DATA: if (m_axi_wvalid) begin
            for (int b = 0; b < BB; b++) if (m_axi_wstrb[b]) mem[waddr][8*b +: 8] <= m_axi_wdata[8*b +: 8];
            waddr <= waddr + 1'b1;
            if (m_axi_wlast) wst <= W_RESP;
          end
          W_RESP: if (m_axi_bready) wst <= W_IDLE;
          default: wst <= W_IDLE;
        endcase
      end
    end
    assign m_axi_awready = (wst == W_IDLE);
    assign m_axi_wready  = (wst == W_DATA);
    assign m_axi_bvalid  = (wst == W_RESP);
    assign m_axi_bid     = wid;
    assign m_axi_bresp   = 2'b00;

    // read channel
    typedef enum logic [0:0] {R_IDLE, R_DATA} rstate_t;
    rstate_t rst;
    logic [AW-B-1:0] raddr;
    logic [7:0]      rleft;
    logic [3:0]      rid;
    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        rst <= R_IDLE;
      end else begin
        case (rst)
          R_IDLE: if (m_axi_arvalid) begin
            raddr <= m_axi_araddr[AW-1:B];
            rleft <= m_axi_arlen;
            rid   <= m_axi_arid;
            rst   <= R_DATA;
          end
          R_DATA: if (m_axi_rready) begin
            raddr <= raddr + 1'b1;
            if (rleft == 8'd0) rst <= R_IDLE; else rleft <= rleft - 8'd1;
          end
          default: rst <= R_IDLE;
        endcase
      end
    end
    assign m_axi_arready = (rst == R_IDLE);
    assign m_axi_rvalid  = (rst == R_DATA);
    assign m_axi_rdata   = mem[raddr];
    assign m_axi_rid     = rid;
    assign m_axi_rresp   = 2'b00;
    assign m_axi_rlast   = (rst == R_DATA) && (rleft == 8'd0);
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
  end

  // ---------------------------------------------------------------- AXI4-Stream loopback with completions
  if (HAS_ST) begin : g_st
    localparam int PKT_BEATS = 8192 / BB;               // 8 KB packet buffer
    localparam int IDXW = $clog2(PKT_BEATS);
    logic [W-1:0] pbuf [PKT_BEATS];
    logic [IDXW:0] nbeats;                              // beats stored
    logic [IDXW:0] txi;                                 // beat being sent
    logic [10:0]  pqid;
    logic [5:0]   pmty;
    logic         pzero;
    logic [15:0]  pkt_id;
    logic [31:0]  plen;
    logic [31:0]  total_bytes;

    typedef enum logic [1:0] {S_RX, S_TX, S_CMPT} sstate_t;
    sstate_t sst;

    assign total_bytes = ({{(31-IDXW){1'b0}}, nbeats} + 32'd1) * 32'(BB);

    always_ff @(posedge axi_aclk) begin
      if (!axi_aresetn) begin
        sst    <= S_RX;
        nbeats <= '0;
        txi    <= '0;
        pkt_id <= 16'd0;
      end else begin
        case (sst)
          S_RX: if (m_axis_h2c_tvalid) begin
            pbuf[nbeats[IDXW-1:0]] <= m_axis_h2c_tdata;
            nbeats <= nbeats + 1'b1;
            pqid   <= m_axis_h2c_tuser_qid;
            if (m_axis_h2c_tlast) begin
              pmty  <= m_axis_h2c_tuser_mty;
              pzero <= m_axis_h2c_tuser_zero_byte;
              plen  <= m_axis_h2c_tuser_zero_byte ? 32'd0 : total_bytes - {26'd0, m_axis_h2c_tuser_mty};
              txi   <= '0;
              sst   <= S_TX;
            end
          end
          S_TX: if (s_axis_c2h_tready) begin
            if (txi == (pzero ? '0 : nbeats - 1'b1)) begin
              pkt_id <= pkt_id + 16'd1;
              sst    <= S_CMPT;
            end else begin
              txi <= txi + 1'b1;
            end
          end
          S_CMPT: if (s_axis_c2h_cmpt_tready) begin
            nbeats <= '0;
            sst    <= S_RX;
          end
          default: sst <= S_RX;
        endcase
      end
    end

    assign m_axis_h2c_tready = (sst == S_RX);

    logic last_tx;
    assign last_tx = (txi == (pzero ? '0 : nbeats - 1'b1));
    assign s_axis_c2h_tvalid        = (sst == S_TX);
    assign s_axis_c2h_tdata         = pzero ? '0 : pbuf[txi[IDXW-1:0]];
    assign s_axis_c2h_tlast         = last_tx;
    assign s_axis_c2h_mty           = last_tx ? pmty : 6'd0;
    assign s_axis_c2h_ctrl_len      = plen[15:0];
    assign s_axis_c2h_ctrl_qid      = pqid;
    assign s_axis_c2h_ctrl_has_cmpt = 1'b1;
    assign s_axis_c2h_ctrl_marker   = 1'b0;
    assign s_axis_c2h_ctrl_port_id  = 3'd0;

    assign s_axis_c2h_cmpt_tvalid                = (sst == S_CMPT);
    // 8-byte completion entry in the format the Linux driver parses: [0] format 0, [1] color and [2] error stamped by the DMA, [3] desc_used, [19:4] length
    assign s_axis_c2h_cmpt_tdata                 = {448'd0, 44'd0, plen[15:0], 4'b1000};
    assign s_axis_c2h_cmpt_size                  = 2'd0;
    assign s_axis_c2h_cmpt_ctrl_qid              = pqid;
    assign s_axis_c2h_cmpt_ctrl_cmpt_type        = 2'd3;      // HAS_PLD
    assign s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id  = pkt_id;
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
  end
endmodule
