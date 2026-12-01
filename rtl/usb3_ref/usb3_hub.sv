// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A USB 3.x hub with one downstream port (README 7.43): the upstream port is a usb3_dev_pipe with HUB = 1 (hub controller on endpoint 0: hub descriptor, SET_HUB_DEPTH,
// GET_PORT_STATUS, SET_PORT_FEATURE, CLEAR_PORT_FEATURE; transaction packets whose route string names the downstream port are handed to the forwarder), the downstream port is a
// usb3_dev_pipe with DSP = 1 (its own LTSSM and link layer, ITPs, every transaction packet the device sends is handed to the forwarder). usb3_hub_copy moves a held packet and its
// payload from one port to the other (store and forward: header packet 10.7); each port keeps its own sequence numbers, credits and retry buffer.
//   +FAULT=92  every forwarded header packet carries Hub Depth 1 without the Deferred bit (U3-S8)   +FAULT=94  the ACK that ends an IN stream's Move Data is forwarded down with Retry set (U3-S7)
//   the other faults of usb3_dev_pipe act on the upstream port
`timescale 1ps/1ps

module usb3_hub_copy (
  input  logic        pclk,
  input  logic        fw_req,
  input  logic [95:0] fw_hdr,
  input  logic [10:0] fw_len,
  input  logic        fw_df, fw_dl,
  input  logic [2:0]  fw_depth,
  input  logic [7:0]  fw_data,
  output logic [10:0] fw_addr,
  output logic        fw_done,
  output logic        fi_valid,
  output logic [95:0] fi_hdr,
  output logic [10:0] fi_len,
  output logic        fi_df, fi_dl,
  output logic [2:0]  fi_depth,
  output logic        fi_wr_en,
  output logic [10:0] fi_wr_addr,
  output logic [7:0]  fi_wr_data,
  input  logic        fi_ready,
  output logic [31:0] n_fwd
);
  // 0: idle, 1: reading the payload (one byte per clock, written two clocks later), 2: drain, 3: wait for the other port to take the header, 4: header handed over, 5: wait for fw_req to drop
  integer ph, i;
  logic       v1, v2;
  logic [10:0] a1, a2;
  initial begin ph = 0; i = 0; v1 = 0; v2 = 0; a1 = 0; a2 = 0; fw_addr = 0; fw_done = 0; fi_valid = 0; fi_hdr = 0; fi_len = 0; fi_df = 0; fi_dl = 0; fi_depth = 0; fi_wr_en = 0; fi_wr_addr = 0; fi_wr_data = 0; n_fwd = 0; end
  always @(posedge pclk) begin
    fw_done <= 1'b0;
    fi_valid <= 1'b0;
    fi_wr_en <= v2;
    fi_wr_addr <= a2;
    fi_wr_data <= fw_data;
    v2 <= v1; a2 <= a1;
    v1 <= 1'b0;
    case (ph)
      0: if (fw_req) begin
        fi_hdr <= fw_hdr; fi_len <= fw_len; fi_df <= fw_df; fi_dl <= fw_dl; fi_depth <= fw_depth;
        i = 0; ph = (fw_len == 0) ? 3 : 1;
      end
      1: begin
        fw_addr <= i[10:0]; v1 <= 1'b1; a1 <= i[10:0];
        i = i + 1;
        if (i >= fi_len) ph = 2;
      end
      2: begin i = i + 1; if (i >= fi_len + 6) ph = 3; end
      3: if (fi_ready) begin fi_valid <= 1'b1; ph = 4; i = 0; n_fwd <= n_fwd + 1; end
      4: begin i = i + 1; if (i >= 4) begin fw_done <= 1'b1; ph = 5; i = 0; end end
      5: begin i = i + 1; if (!fw_req && i >= 8) ph = 0; end
      default: ph = 0;
    endcase
  end
endmodule

module usb3_hub #(
  parameter integer TSEQ_SETS = 65536,
  parameter integer QUIET     = 6000000,
  parameter integer POLL_TO   = 180000000,
  parameter integer ACT_TO    = 6000000
) (
  input  logic        pclk,
  // upstream port PIPE (MAC side), lane 0
  output logic        reset_n,
  output logic [3:0]  power_down,
  output logic [7:0]  tx_data,
  output logic        tx_data_k,
  output logic        tx_elec_idle,
  output logic        tx_detect_rx,
  output logic        rx_termination,
  output logic        rx_polarity,
  output logic [3:0]  rate,
  output logic        tx_start_block,
  output logic [3:0]  tx_sync_header,
  output logic        tx_data_valid,
  output logic        tx_ones_zeros,
  input  logic        phy_status,
  input  logic        rx_valid,
  input  logic [7:0]  rx_data,
  input  logic        rx_data_k,
  input  logic        rx_elec_idle,
  input  logic [2:0]  rx_status,
  input  logic        rx_start_block,
  input  logic [3:0]  rx_sync_header,
  input  logic        rx_data_valid,
  // downstream port PIPE (MAC side), lane 0
  output logic        d_reset_n,
  output logic [3:0]  d_power_down,
  output logic [7:0]  d_tx_data,
  output logic        d_tx_data_k,
  output logic        d_tx_elec_idle,
  output logic        d_tx_detect_rx,
  output logic        d_rx_termination,
  output logic        d_rx_polarity,
  output logic [3:0]  d_rate,
  input  logic        d_phy_status,
  input  logic        d_rx_valid,
  input  logic [7:0]  d_rx_data,
  input  logic        d_rx_data_k,
  input  logic        d_rx_elec_idle,
  input  logic [2:0]  d_rx_status,
  input  logic [6:0]  fault,
  output logic [31:0] n_down, n_up
);
  wire        u_fw_req, d_fw_req, u_fw_df, u_fw_dl, d_fw_df, d_fw_dl, u_fi_ready, d_fi_ready;
  wire [95:0] u_fw_hdr, d_fw_hdr;
  wire [10:0] u_fw_len, d_fw_len, u_fw_addr, d_fw_addr;
  wire [2:0]  u_fw_depth, d_fw_depth;
  wire [7:0]  u_fw_data, d_fw_data;
  wire        u_fw_done, d_fw_done;
  wire        u_fi_valid, d_fi_valid, u_fi_df, u_fi_dl, d_fi_df, d_fi_dl, u_fi_wr_en, d_fi_wr_en;
  wire [95:0] u_fi_hdr, d_fi_hdr;
  wire [10:0] u_fi_len, d_fi_len, u_fi_wr_addr, d_fi_wr_addr;
  wire [2:0]  u_fi_depth, d_fi_depth;
  wire [7:0]  u_fi_wr_data, d_fi_wr_data;
  wire        hub_power, hub_reset, d_hub_power, d_hub_reset;
  wire [4:0]  u_st, d_st;
  // the downstream port is connected / enabled when its link has left Rx.Detect / is in U0 (S_POLL_LFPS = 4, S_U0 = 9)
  wire        port_conn = (d_st >= 5'd4) && (d_st != 5'd22);
  wire        port_en   = (d_st == 5'd9);
  wire        unused_tx_start, unused_sync_d, unused_valid_d, unused_oz_d, unused_sb_d;
  wire [3:0]  unused_sh_d;

  usb3_dev_pipe #(.TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .HUB(1)) up (
    .pclk(pclk), .reset_n(reset_n), .power_down(power_down), .tx_data(tx_data), .tx_data_k(tx_data_k), .tx_elec_idle(tx_elec_idle),
    .tx_detect_rx(tx_detect_rx), .rx_termination(rx_termination), .rx_polarity(rx_polarity),
    .rate(rate), .tx_start_block(tx_start_block), .tx_sync_header(tx_sync_header), .tx_data_valid(tx_data_valid), .tx_ones_zeros(tx_ones_zeros),
    .phy_status(phy_status), .rx_valid(rx_valid), .rx_data(rx_data), .rx_data_k(rx_data_k), .rx_elec_idle(rx_elec_idle), .rx_status(rx_status),
    .rx_start_block(rx_start_block), .rx_sync_header(rx_sync_header), .rx_data_valid(rx_data_valid),
    .power_down1(), .tx_data1(), .tx_data_k1(), .tx_elec_idle1(), .tx_detect_rx1(), .rx_termination1(), .rx_polarity1(),
    .phy_status1(1'b0), .rx_valid1(1'b0), .rx_data1(8'h00), .rx_data_k1(1'b0), .rx_elec_idle1(1'b1), .rx_status1(3'b000),
    .tx_start_block1(), .tx_sync_header1(), .rx_start_block1(1'b0), .rx_sync_header1(4'b0000), .rx_data_valid1(1'b0),
    .fault(fault),
    .fw_req(u_fw_req), .fw_hdr(u_fw_hdr), .fw_len(u_fw_len), .fw_df(u_fw_df), .fw_dl(u_fw_dl), .fw_depth(u_fw_depth), .fw_data(u_fw_data), .fw_addr(u_fw_addr), .fw_done(u_fw_done),
    .fi_valid(u_fi_valid), .fi_hdr(u_fi_hdr), .fi_len(u_fi_len), .fi_df(u_fi_df), .fi_dl(u_fi_dl), .fi_depth(u_fi_depth), .fi_wr_en(u_fi_wr_en), .fi_wr_addr(u_fi_wr_addr), .fi_wr_data(u_fi_wr_data), .fi_ready(u_fi_ready),
    .hub_conn(port_conn), .hub_en(port_en), .hub_pen(1'b1), .hub_power(hub_power), .hub_reset(hub_reset), .st_o(u_st));

  usb3_dev_pipe #(.TSEQ_SETS(TSEQ_SETS), .QUIET(QUIET), .POLL_TO(POLL_TO), .ACT_TO(ACT_TO), .DSP(1)) down (
    .pclk(pclk), .reset_n(d_reset_n), .power_down(d_power_down), .tx_data(d_tx_data), .tx_data_k(d_tx_data_k), .tx_elec_idle(d_tx_elec_idle),
    .tx_detect_rx(d_tx_detect_rx), .rx_termination(d_rx_termination), .rx_polarity(d_rx_polarity),
    .rate(d_rate), .tx_start_block(unused_sb_d), .tx_sync_header(unused_sh_d), .tx_data_valid(unused_valid_d), .tx_ones_zeros(unused_oz_d),
    .phy_status(d_phy_status), .rx_valid(d_rx_valid), .rx_data(d_rx_data), .rx_data_k(d_rx_data_k), .rx_elec_idle(d_rx_elec_idle), .rx_status(d_rx_status),
    .rx_start_block(1'b0), .rx_sync_header(4'b0000), .rx_data_valid(1'b1),
    .power_down1(), .tx_data1(), .tx_data_k1(), .tx_elec_idle1(), .tx_detect_rx1(), .rx_termination1(), .rx_polarity1(),
    .phy_status1(1'b0), .rx_valid1(1'b0), .rx_data1(8'h00), .rx_data_k1(1'b0), .rx_elec_idle1(1'b1), .rx_status1(3'b000),
    .tx_start_block1(), .tx_sync_header1(), .rx_start_block1(1'b0), .rx_sync_header1(4'b0000), .rx_data_valid1(1'b0),
    .fault((fault == 7'd92 || fault == 7'd94) ? fault : 7'd0),
    .fw_req(d_fw_req), .fw_hdr(d_fw_hdr), .fw_len(d_fw_len), .fw_df(d_fw_df), .fw_dl(d_fw_dl), .fw_depth(d_fw_depth), .fw_data(d_fw_data), .fw_addr(d_fw_addr), .fw_done(d_fw_done),
    .fi_valid(d_fi_valid), .fi_hdr(d_fi_hdr), .fi_len(d_fi_len), .fi_df(d_fi_df), .fi_dl(d_fi_dl), .fi_depth(d_fi_depth), .fi_wr_en(d_fi_wr_en), .fi_wr_addr(d_fi_wr_addr), .fi_wr_data(d_fi_wr_data), .fi_ready(d_fi_ready),
    .hub_conn(1'b0), .hub_en(1'b0), .hub_pen(hub_power), .hub_power(d_hub_power), .hub_reset(d_hub_reset), .st_o(d_st));

  // upstream -> downstream: packets the upstream port holds go out of the downstream port; downstream -> upstream: what the device sent goes to the host
  usb3_hub_copy c_down (.pclk(pclk), .fw_req(u_fw_req), .fw_hdr(u_fw_hdr), .fw_len(u_fw_len), .fw_df(u_fw_df), .fw_dl(u_fw_dl), .fw_depth(u_fw_depth), .fw_data(u_fw_data), .fw_addr(u_fw_addr), .fw_done(u_fw_done),
    .fi_valid(d_fi_valid), .fi_hdr(d_fi_hdr), .fi_len(d_fi_len), .fi_df(d_fi_df), .fi_dl(d_fi_dl), .fi_depth(d_fi_depth), .fi_wr_en(d_fi_wr_en), .fi_wr_addr(d_fi_wr_addr), .fi_wr_data(d_fi_wr_data), .fi_ready(d_fi_ready), .n_fwd(n_down));
  usb3_hub_copy c_up (.pclk(pclk), .fw_req(d_fw_req), .fw_hdr(d_fw_hdr), .fw_len(d_fw_len), .fw_df(d_fw_df), .fw_dl(d_fw_dl), .fw_depth(d_fw_depth), .fw_data(d_fw_data), .fw_addr(d_fw_addr), .fw_done(d_fw_done),
    .fi_valid(u_fi_valid), .fi_hdr(u_fi_hdr), .fi_len(u_fi_len), .fi_df(u_fi_df), .fi_dl(u_fi_dl), .fi_depth(u_fi_depth), .fi_wr_en(u_fi_wr_en), .fi_wr_addr(u_fi_wr_addr), .fi_wr_data(u_fi_wr_data), .fi_ready(u_fi_ready), .n_fwd(n_up));
endmodule
