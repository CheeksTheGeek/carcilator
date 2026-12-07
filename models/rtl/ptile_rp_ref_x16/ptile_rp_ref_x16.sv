// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// ptile_rp_ref_x16: the TWO-SEGMENT ROOT PORT application for the Intel P-tile Avalon-ST IP for PCI Express in Root Port mode on the x16 core (guide 683059 Tbl 10: Configuration
// Mode 0, "Gen3 x16 or Gen4 x16", EP/RP/BP; Tbl 45 / 51: two 256-bit segments, 512-bit data), docs/ref/intel_ptile_ports.md, rules docs/ref/intel_ptile_rules.md. Written from
// scratch from the guide's port and rule tables; no vendor model, example design or IP file was used. A SIMULATION reference: the user's logic is the root port, the IP model is
// the device behind it (crates/ptile-carc/src/rp.rs).
//
// The root port itself is rtl/ptile_rp_ref (one segment of 256 bits: Hard IP reconfiguration programming, enumeration with Type 0 configuration requests, BAR0 PIO, two DMAs with
// their interrupts, AER and hot plug steps, the TX credit gating of guide 4.4.7, the verdict written to TEST_DONE; its faults +PTILE_FAULT); this module is the TWO-SEGMENT
// INTERFACE AROUND IT, the half of an application that differs between the single-segment ports and the x16 core:
//  * RX: the two segments' slots (sop / eop / valid per segment, header 128 bits and data 256 bits per segment, empty 3 bits) are queued slot by slot (256 slots) and handed to the
//    root port one slot per cycle; rx_st_ready_o is low while the queue is more than 64 slots deep (readyLatency 27: 4.4.3: the IP sends up to 27 cycles after ready fell, the queue
//    holds the allowance);
//  * TX: the root port's slots are queued; a TLP starts only when all its slots are queued, and the slots of a TLP follow in segment order: segment 0 then segment 1, then segment 0
//    of the next cycle. A TLP that ends in segment 0 is followed by the next TLP's first slot in segment 1 (PT-FR-03 / PT-FR-04: sop[1] only when the TLP in progress ends in
//    segment 0). Valid only in ready cycles (tx_st_ready_o three cycles ago).
`timescale 1ps/1ps

module ptile_rp_ref_x16 #(
  parameter integer NSEG = 2,
  parameter integer SDW = 8,
  parameter integer PORTID = 0,
  parameter integer AER = 0,
  parameter integer HP = 0,
  parameter integer HPCHG = 0,
  parameter integer CRED = 1,
  parameter integer BP = 0,                  // 1: TLP Bypass Downstream (rtl/ptile_rp_ref BP = 1)
  parameter integer UP = 0,
  parameter [20:0] LITE_ST = 21'h1310                   // 1: TLP Bypass Upstream: the Transaction Layer of an upstream port (rtl/ptile_up_ref)
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [NSEG*SDW*32-1:0] rx_st_data,
  input  wire [NSEG*128-1:0]    rx_st_hdr,
  input  wire [NSEG-1:0]        rx_st_sop,
  input  wire [NSEG-1:0]        rx_st_eop,
  input  wire [NSEG-1:0]        rx_st_valid,
  input  wire [NSEG*3-1:0]      rx_st_empty,
  output reg                    rx_st_ready,
  // TX (to the IP)
  output reg  [NSEG*SDW*32-1:0] tx_st_data,
  output reg  [NSEG*128-1:0]    tx_st_hdr,
  output reg  [NSEG*32-1:0]     tx_st_tlp_prfx,
  output reg  [NSEG-1:0]        tx_st_sop,
  output reg  [NSEG-1:0]        tx_st_eop,
  output reg  [NSEG-1:0]        tx_st_valid,
  input  wire                   tx_st_ready,
  // configuration output
  input  wire [15:0] tl_cfg_ctl,
  input  wire [4:0]  tl_cfg_add,
  input  wire [2:0]  tl_cfg_func,
  // Hard IP reconfiguration interface
  output wire [20:0] hip_address,
  output wire        hip_read,
  output wire        hip_write,
  output wire [7:0]  hip_writedata,
  input  wire [7:0]  hip_readdata,
  input  wire        hip_readdatavalid,
  input  wire        hip_waitrequest,
  // TX credit limits, int_status_o, the hot plug inputs
  input  wire [15:0] tx_cdts_limit,
  input  wire [2:0]  tx_cdts_idx,
  input  wire        irq_status,
  output wire        sys_atten, sys_pwrfault, sys_cmdcpl, sys_predet, sys_mrl, sys_emi, sys_mrlchg, sys_predchg,
  output wire        pm_turnoff, init_rst
);
  localparam integer SW = SDW * 32;
  localparam integer EW = (SDW == 8) ? 3 : 2;

  integer FAULT;
  initial if (!$value$plusargs("PTILE_FAULT=%d", FAULT)) FAULT = 0;
  integer FPORT;
  initial begin
    if (!$value$plusargs("PTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;
  end

  wire rst = ~reset_status_n | ~link_up;

  // ------------------------------------------------------------------ the root port, one segment
  reg  [SW-1:0]  u_rx_data;
  reg  [127:0]   u_rx_hdr;
  reg            u_rx_sop, u_rx_eop, u_rx_valid;
  reg  [EW-1:0]  u_rx_empty;
  wire           u_rx_ready;
  wire [SW-1:0]  u_tx_data;
  wire [127:0]   u_tx_hdr;
  wire [31:0]    u_tx_prfx;
  wire           u_tx_sop, u_tx_eop, u_tx_valid;
  reg            u_tx_ready;

  generate
    if (UP != 0) begin : g_up
      ptile_up_ref #(.SDW(SDW), .PORTID(PORTID), .LITE_ST(LITE_ST)) rp (
        .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
        .rx_st_data(u_rx_data), .rx_st_hdr(u_rx_hdr), .rx_st_sop(u_rx_sop), .rx_st_eop(u_rx_eop), .rx_st_valid(u_rx_valid), .rx_st_empty(u_rx_empty),
        .rx_st_ready(u_rx_ready),
        .tx_st_data(u_tx_data), .tx_st_hdr(u_tx_hdr), .tx_st_tlp_prfx(u_tx_prfx), .tx_st_sop(u_tx_sop), .tx_st_eop(u_tx_eop), .tx_st_valid(u_tx_valid),
        .tx_st_ready(u_tx_ready),
        .hip_address(hip_address), .hip_read(hip_read), .hip_write(hip_write), .hip_writedata(hip_writedata),
        .hip_readdata(hip_readdata), .hip_readdatavalid(hip_readdatavalid), .hip_waitrequest(hip_waitrequest)
      );
      assign sys_atten = 1'b0; assign sys_pwrfault = 1'b0; assign sys_cmdcpl = 1'b0; assign sys_predet = 1'b0; assign sys_mrl = 1'b0; assign sys_emi = 1'b0;
      assign sys_mrlchg = 1'b0; assign sys_predchg = 1'b0; assign pm_turnoff = 1'b0; assign init_rst = 1'b0;
    end else begin : g_rp
      ptile_rp_ref #(.SDW(SDW), .PORTID(PORTID), .TLCFG((BP != 0) ? 0 : 1), .AER(AER), .HP(HP), .HPCHG(HPCHG), .CRED(CRED), .BP(BP), .LITE_ST(LITE_ST)) rp (
        .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
        .rx_st_data(u_rx_data), .rx_st_hdr(u_rx_hdr), .rx_st_sop(u_rx_sop), .rx_st_eop(u_rx_eop), .rx_st_valid(u_rx_valid), .rx_st_empty(u_rx_empty),
        .rx_st_ready(u_rx_ready),
        .tx_st_data(u_tx_data), .tx_st_hdr(u_tx_hdr), .tx_st_tlp_prfx(u_tx_prfx), .tx_st_sop(u_tx_sop), .tx_st_eop(u_tx_eop), .tx_st_valid(u_tx_valid),
        .tx_st_ready(u_tx_ready),
        .tl_cfg_ctl(tl_cfg_ctl), .tl_cfg_add(tl_cfg_add), .tl_cfg_func(tl_cfg_func),
        .hip_address(hip_address), .hip_read(hip_read), .hip_write(hip_write), .hip_writedata(hip_writedata),
        .hip_readdata(hip_readdata), .hip_readdatavalid(hip_readdatavalid), .hip_waitrequest(hip_waitrequest),
        .tx_cdts_limit(tx_cdts_limit), .tx_cdts_idx(tx_cdts_idx),
        .irq_status(irq_status), .sys_atten(sys_atten), .sys_pwrfault(sys_pwrfault), .sys_cmdcpl(sys_cmdcpl), .sys_predet(sys_predet), .sys_mrl(sys_mrl), .sys_emi(sys_emi),
        .sys_mrlchg(sys_mrlchg), .sys_predchg(sys_predchg), .pm_turnoff(pm_turnoff), .init_rst(init_rst)
      );
    end
  endgenerate

  // ------------------------------------------------------------------ RX: slot queue
  localparam integer RXD = 256;
  reg [255:0] f_data [0:RXD-1];
  reg [127:0] f_hdr  [0:RXD-1];
  reg [4:0]   f_flag [0:RXD-1];   // {empty[2:0], eop, sop}
  reg [8:0]   f_wp, f_rp;
  wire [8:0]  f_cnt = f_wp - f_rp;
  integer s;
  reg [8:0] wp_v;
  always @(posedge clk) begin
    u_rx_valid <= 1'b0;
    if (rst) begin
      f_wp <= 9'd0; f_rp <= 9'd0; rx_st_ready <= 1'b0;
    end else begin
      wp_v = f_wp;
      for (s = 0; s < NSEG; s = s + 1) begin
        if (rx_st_valid[s]) begin
          f_data[wp_v[7:0]] <= 256'(rx_st_data[s*SW +: SW]);
          f_hdr[wp_v[7:0]]  <= rx_st_hdr[s*128 +: 128];
          f_flag[wp_v[7:0]] <= {2'b00, 3'(rx_st_empty[s*3 +: 3]), rx_st_eop[s], rx_st_sop[s]} & 5'h1f;
          wp_v = wp_v + 9'd1;
        end
      end
      f_wp <= wp_v;
      rx_st_ready <= (wp_v - f_rp) < 9'd64;
      if (f_cnt != 9'd0 && u_rx_ready) begin
        u_rx_valid <= 1'b1;
        u_rx_data <= f_data[f_rp[7:0]][SW-1:0];
        u_rx_hdr <= f_hdr[f_rp[7:0]];
        u_rx_sop <= f_flag[f_rp[7:0]][0]; u_rx_eop <= f_flag[f_rp[7:0]][1];
        u_rx_empty <= f_flag[f_rp[7:0]][2 +: 3];
        f_rp <= f_rp + 9'd1;
      end
    end
  end

  // ------------------------------------------------------------------ TX: the root port's slots, laid out in segment order
  localparam integer TXD = 256;
  reg [255:0] t_data [0:TXD-1];
  reg [127:0] t_hdr  [0:TXD-1];
  reg [31:0]  t_prfx [0:TXD-1];
  reg [1:0]   t_flag [0:TXD-1];   // {eop, sop}
  reg [8:0]   t_wp, t_rp;
  wire [8:0]  t_cnt = t_wp - t_rp;
  reg [2:0]   rdy_sh;
  reg         e_open, gap_done;
  // complete TLPs queued (eop slots) and the cycles the oldest has waited: the application collects up to COLLECT cycles so that two TLPs can share a cycle (one ends in segment 0, the next starts in segment 1)
  localparam integer COLLECT = 6;
  reg [8:0]   t_eops;
  reg [3:0]   t_wait;
  integer     eop_out;
  reg [8:0]   rp_v;
  reg         open_v, c_ok;
  integer     sg, ns_v;
  reg [127:0] hdr_v;
  reg [2:0]   fmt_v;
  reg [9:0]   len_v;
  reg         hd_v;
  always @(posedge clk) begin
    rdy_sh <= {rdy_sh[1:0], tx_st_ready};
    eop_out = 0;
    u_tx_ready <= (t_cnt < 9'd192) && !rst;
    if (rst) begin
      t_wp <= 9'd0; t_rp <= 9'd0; e_open <= 1'b0; gap_done <= 1'b0; rdy_sh <= 3'b0; t_eops <= 9'd0; t_wait <= 4'd0;
      tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_data <= {NSEG*SW{1'b0}}; tx_st_hdr <= {NSEG*128{1'b0}}; tx_st_tlp_prfx <= {NSEG*32{1'b0}};
    end else begin
      if (u_tx_valid) begin
        t_data[t_wp[7:0]] <= 256'(u_tx_data);
        t_hdr[t_wp[7:0]] <= u_tx_hdr;
        t_prfx[t_wp[7:0]] <= u_tx_prfx;
        t_flag[t_wp[7:0]] <= {u_tx_eop, u_tx_sop};
        t_wp <= t_wp + 9'd1;
      end
      tx_st_valid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      if ((rdy_sh[1] || FAULT == 48) && t_cnt != 9'd0) begin   // FAULT 48: valid also in cycles that are not ready cycles (PT-RD-01)
        rp_v = t_rp; open_v = e_open;
        for (sg = 0; sg < NSEG; sg = sg + 1) begin
          if (t_wp != rp_v) begin
            hdr_v = t_hdr[rp_v[7:0]];
            fmt_v = hdr_v[127:125]; len_v = hdr_v[105:96];
            hd_v = fmt_v[1] && fmt_v != 3'b100;
            ns_v = hd_v ? ((((len_v == 10'd0) ? 1024 : int'(len_v)) + SDW - 1) / SDW) : 1;   // the slots of this TLP: it starts only when all of them are queued
            c_ok = 1'b0;
            if (open_v) c_ok = 1'b1;
            else if (t_flag[rp_v[7:0]][0] && 9'(t_wp - rp_v) >= ns_v && ((sg != 0) ? (eop_out != 0) : (t_eops >= 9'd2 || t_wait >= COLLECT[3:0]))) c_ok = 1'b1;   // segment 1 only behind a TLP that ended in segment 0 of this cycle
            if (c_ok) begin
              tx_st_data[sg*SW +: SW] <= t_data[rp_v[7:0]][SW-1:0];
              tx_st_hdr[sg*128 +: 128] <= t_flag[rp_v[7:0]][0] ? t_hdr[rp_v[7:0]] : 128'h0;
              tx_st_tlp_prfx[sg*32 +: 32] <= t_flag[rp_v[7:0]][0] ? t_prfx[rp_v[7:0]] : 32'h0;
              tx_st_valid[sg] <= 1'b1;
              tx_st_sop[sg] <= t_flag[rp_v[7:0]][0];
              tx_st_eop[sg] <= t_flag[rp_v[7:0]][1];
              open_v = !t_flag[rp_v[7:0]][1];
              eop_out = eop_out + (t_flag[rp_v[7:0]][1] ? 1 : 0);
              rp_v = rp_v + 9'd1;
            end
          end
        end
        t_rp <= rp_v; e_open <= open_v;
        t_wait <= (eop_out != 0 || t_eops == 9'd0) ? 4'd0 : (t_wait == 4'd15 ? t_wait : t_wait + 4'd1);
      end
      t_eops <= t_eops + 9'(u_tx_valid && u_tx_eop) - 9'(eop_out);
    end
  end
endmodule
