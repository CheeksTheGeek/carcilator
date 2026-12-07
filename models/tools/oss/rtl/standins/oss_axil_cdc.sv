// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for the Xilinx AXI Clock Converter (AXI Interconnect v2.1, PG059; the "axi_clock_converter" IP) in its AXI4-Lite
// configuration with asynchronous clocks, written from the public product guide's port list and function. No vendor simulation model or
// generated IP output was read or copied.
//
// Function: the slave interface (clock s_axi_aclk) and the master interface (clock m_axi_aclk) are on unrelated clocks; every AXI4-Lite
// transaction accepted on the slave side is replayed unchanged (address, prot, data, strobes) on the master side and its response (BRESP /
// RDATA + RRESP) returns. Realised as a two-phase request / acknowledge handshake over STAGES flop synchronisers, one transaction in
// flight (the real IP queues several; an AXI4-Lite master that issues one at a time cannot tell). Each side has its own active-low reset.
//
// The IP instances of the design (axi_lite_clock_converter, qdma_subsystem_axi_cdc, system_config_axi_clock_converter) are wrappers with
// the port list of the instance.
`timescale 1ns/1ps

module oss_axil_cdc #(
  parameter int STAGES = 2
) (
  input  wire        s_axi_aclk,
  input  wire        s_axi_aresetn,
  input  wire [31:0] s_axi_awaddr,
  input  wire [2:0]  s_axi_awprot,
  input  wire        s_axi_awvalid,
  output wire        s_axi_awready,
  input  wire [31:0] s_axi_wdata,
  input  wire [3:0]  s_axi_wstrb,
  input  wire        s_axi_wvalid,
  output wire        s_axi_wready,
  output wire [1:0]  s_axi_bresp,
  output wire        s_axi_bvalid,
  input  wire        s_axi_bready,
  input  wire [31:0] s_axi_araddr,
  input  wire [2:0]  s_axi_arprot,
  input  wire        s_axi_arvalid,
  output wire        s_axi_arready,
  output wire [31:0] s_axi_rdata,
  output wire [1:0]  s_axi_rresp,
  output wire        s_axi_rvalid,
  input  wire        s_axi_rready,

  input  wire        m_axi_aclk,
  input  wire        m_axi_aresetn,
  output wire [31:0] m_axi_awaddr,
  output wire [2:0]  m_axi_awprot,
  output wire        m_axi_awvalid,
  input  wire        m_axi_awready,
  output wire [31:0] m_axi_wdata,
  output wire [3:0]  m_axi_wstrb,
  output wire        m_axi_wvalid,
  input  wire        m_axi_wready,
  input  wire [1:0]  m_axi_bresp,
  input  wire        m_axi_bvalid,
  output wire        m_axi_bready,
  output wire [31:0] m_axi_araddr,
  output wire [2:0]  m_axi_arprot,
  output wire        m_axi_arvalid,
  input  wire        m_axi_arready,
  input  wire [31:0] m_axi_rdata,
  input  wire [1:0]  m_axi_rresp,
  input  wire        m_axi_rvalid,
  output wire        m_axi_rready
);
  // all declarations first (a name used before its declaration would be an implicit 1-bit wire)
  localparam [2:0] S_IDLE = 3'd0, S_WAIT = 3'd2, S_RESP = 3'd3;
  localparam [2:0] M_IDLE = 3'd0, M_GO = 3'd1;
  reg [2:0]  ss, ms;
  reg        is_wr, got_aw, got_w;
  reg [31:0] a_q, d_q;
  reg [2:0]  p_q;
  reg [3:0]  st_q;
  reg        req_t;                             // request toggle (slave domain)
  reg        ack_m;                             // acknowledge toggle (master domain)
  reg [STAGES-1:0] ack_s;                       // acknowledge toggle synchronised into the slave domain
  reg [STAGES-1:0] req_s;                       // request toggle synchronised into the master domain
  reg [1:0]  resp_m, resp_s;                    // the response travels in registers that are stable while the toggle is in flight
  reg [31:0] rdata_m, rdata_s;
  reg        aw_d, w_d, ar_d;
  wire       ack_t   = ack_s[STAGES-1];
  wire       req_t_m = req_s[STAGES-1];
  wire       idle    = (ss == S_IDLE);

  // ---------------- slave domain: capture, request, wait for the acknowledge, answer (a write has priority over a read)
  assign s_axi_awready = idle && !got_aw;
  assign s_axi_wready  = idle && !got_w;
  assign s_axi_arready = idle && !got_aw && !got_w && !s_axi_awvalid && !s_axi_wvalid;
  wire   aw_now = s_axi_awvalid && s_axi_awready;
  wire   w_now  = s_axi_wvalid && s_axi_wready;
  always @(posedge s_axi_aclk) begin
    ack_s <= {ack_s[STAGES-2:0], ack_m};
    if (!s_axi_aresetn) begin
      ss <= S_IDLE; got_aw <= 1'b0; got_w <= 1'b0; req_t <= 1'b0; ack_s <= {STAGES{1'b0}}; is_wr <= 1'b0;
    end else begin
      case (ss)
        S_IDLE: begin
          if (aw_now) begin got_aw <= 1'b1; a_q <= s_axi_awaddr; p_q <= s_axi_awprot; end
          if (w_now)  begin got_w <= 1'b1; d_q <= s_axi_wdata; st_q <= s_axi_wstrb; end
          if ((got_aw || aw_now) && (got_w || w_now)) begin
            is_wr <= 1'b1; req_t <= ~req_t; ss <= S_WAIT;
          end else if (s_axi_arvalid && s_axi_arready) begin
            is_wr <= 1'b0; a_q <= s_axi_araddr; p_q <= s_axi_arprot; req_t <= ~req_t; ss <= S_WAIT;
          end
        end
        S_WAIT: if (ack_t == req_t) begin
          resp_s <= resp_m; rdata_s <= rdata_m; ss <= S_RESP;
        end
        S_RESP: if (is_wr ? s_axi_bready : s_axi_rready) begin ss <= S_IDLE; got_aw <= 1'b0; got_w <= 1'b0; end
        default: ss <= S_IDLE;
      endcase
    end
  end
  assign s_axi_bvalid = (ss == S_RESP) && is_wr;
  assign s_axi_bresp  = resp_s;
  assign s_axi_rvalid = (ss == S_RESP) && !is_wr;
  assign s_axi_rdata  = rdata_s;
  assign s_axi_rresp  = resp_s;

  // ---------------- master domain: replay the request, flip the acknowledge
  always @(posedge m_axi_aclk) begin
    req_s <= {req_s[STAGES-2:0], req_t};
    if (!m_axi_aresetn) begin
      ms <= M_IDLE; ack_m <= 1'b0; req_s <= {STAGES{1'b0}}; aw_d <= 1'b0; w_d <= 1'b0; ar_d <= 1'b0;
    end else begin
      case (ms)
        M_IDLE: if (req_t_m != ack_m) begin ms <= M_GO; aw_d <= 1'b0; w_d <= 1'b0; ar_d <= 1'b0; end
        M_GO: begin
          if (is_wr) begin
            if (m_axi_awready && !aw_d) aw_d <= 1'b1;
            if (m_axi_wready && !w_d)   w_d <= 1'b1;
            if (m_axi_bvalid && aw_d && w_d) begin resp_m <= m_axi_bresp; ack_m <= req_t_m; ms <= M_IDLE; end
          end else begin
            if (m_axi_arready && !ar_d) ar_d <= 1'b1;
            if (m_axi_rvalid && ar_d) begin resp_m <= m_axi_rresp; rdata_m <= m_axi_rdata; ack_m <= req_t_m; ms <= M_IDLE; end
          end
        end
        default: ms <= M_IDLE;
      endcase
    end
  end
  assign m_axi_awaddr  = a_q;
  assign m_axi_awprot  = p_q;
  assign m_axi_awvalid = (ms == M_GO) && is_wr && !aw_d;
  assign m_axi_wdata   = d_q;
  assign m_axi_wstrb   = st_q;
  assign m_axi_wvalid  = (ms == M_GO) && is_wr && !w_d;
  assign m_axi_bready  = (ms == M_GO) && is_wr && aw_d && w_d;
  assign m_axi_araddr  = a_q;
  assign m_axi_arprot  = p_q;
  assign m_axi_arvalid = (ms == M_GO) && !is_wr && !ar_d;
  assign m_axi_rready  = (ms == M_GO) && !is_wr && ar_d;
endmodule

// ---- the IP instances of the design: one wrapper per module name, the port list of the instance
`define OSS_CDC_WRAPPER(NAME) \
module NAME ( \
  input  wire [31:0] s_axi_awaddr, input wire [2:0] s_axi_awprot, input wire s_axi_awvalid, output wire s_axi_awready, \
  input  wire [31:0] s_axi_wdata, input wire [3:0] s_axi_wstrb, input wire s_axi_wvalid, output wire s_axi_wready, \
  output wire [1:0] s_axi_bresp, output wire s_axi_bvalid, input wire s_axi_bready, \
  input  wire [31:0] s_axi_araddr, input wire [2:0] s_axi_arprot, input wire s_axi_arvalid, output wire s_axi_arready, \
  output wire [31:0] s_axi_rdata, output wire [1:0] s_axi_rresp, output wire s_axi_rvalid, input wire s_axi_rready, \
  output wire [31:0] m_axi_awaddr, output wire [2:0] m_axi_awprot, output wire m_axi_awvalid, input wire m_axi_awready, \
  output wire [31:0] m_axi_wdata, output wire [3:0] m_axi_wstrb, output wire m_axi_wvalid, input wire m_axi_wready, \
  input  wire [1:0] m_axi_bresp, input wire m_axi_bvalid, output wire m_axi_bready, \
  output wire [31:0] m_axi_araddr, output wire [2:0] m_axi_arprot, output wire m_axi_arvalid, input wire m_axi_arready, \
  input  wire [31:0] m_axi_rdata, input wire [1:0] m_axi_rresp, input wire m_axi_rvalid, output wire m_axi_rready, \
  input  wire s_axi_aclk, input wire s_axi_aresetn, input wire m_axi_aclk, input wire m_axi_aresetn); \
  oss_axil_cdc c (.*); \
endmodule

`OSS_CDC_WRAPPER(axi_lite_clock_converter)
`OSS_CDC_WRAPPER(qdma_subsystem_axi_cdc)
`OSS_CDC_WRAPPER(system_config_axi_clock_converter)
