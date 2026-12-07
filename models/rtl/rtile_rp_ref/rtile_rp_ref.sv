// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// rtile_rp_ref: a ROOT PORT application for the Intel R-tile Avalon-ST IP for PCI Express in Root Port mode (guide 683501 Tbl 2: every R-tile topology is EP / RP / BP;
// the Port Mode parameter selects Root Port), docs/ref/intel_rtile_ports.md, rules docs/ref/intel_rtile_rules.md. Written from scratch from the guide's port and rule
// tables (Intel/Altera 683501 v26.1.1); no vendor model, example design or IP file was used. A SIMULATION reference: the user's logic is the root port, the IP model
// is the device behind it (crates/rtile-carc/src/rp.rs on the P-tile's device crates/ptile-carc/src/rp.rs: a 64 KiB BAR0 RAM, a DMA engine behind the register window at
// BAR0 + 0xF000).
//
// The root port itself is rtl/ptile_rp_ref (configuration through the Hard IP reconfiguration interface, enumeration with Type 0 configuration requests, BAR0 PIO, two
// DMAs with their interrupts, the verdict written to TEST_DONE; its faults 4 / 5 / 40 / 41 / 42, +PTILE_FAULT, +PTILE_FAULT_PORT); this module is the R-TILE INTERFACE AROUND IT, the half of an application that differs between the tiles (as rtl/rtile_ref_sr_sr):
//  * RX: the R-tile's segments (hvalid / dvalid / pvalid, a TLP's slots in segment order) are queued slot by slot (256 slots) and handed to the root port one slot per
//    cycle. rx_st_ready is tied high: the buffer is protected by the credits this application grants (init / ack / update: 32 / 32 / 32 header and 64 / 32 / 128 data
//    credits for P / NP / CPL) and returns the credits of a TLP when its last slot has left the queue;
//  * TX: the root port's TLPs are queued slot by slot and sent in segment 0 only (and 0 / 2 of four), one slot per cycle, valid only while tx_st_ready is high, and a TLP
//    starts only when this application holds the credits the IP reported (one header credit, one data credit per 16 bytes; infinite counters excepted); the IP's init is
//    acknowledged. The requester / completer ID field of every header is 0 (guide 4.3.1.4): the IP supplies 00:0<port>.0, which the root port checks on the completions
//    (RID = 8 * PORTID);
//  * there is no tl_cfg in the R-tile: the root port's own configuration is what it programmed through hip_reconfig and reads back.
// Interface faults (+RTILE_FAULT=<n>, +RTILE_FAULT_PORT, tools/rtile/faults.py): 2 valid while ready is low (RT-RD-01), 3 a pause inside a TLP (RT-FR-10), 26 / 27 RX credit
// initialisation faults (RT-CR-02 / RT-CR-03), 43 a hip_reconfig write presented again after it was accepted and dropped while waitrequest is high (RT-RC-04), 28 a TX TLP without credits (implemented, never fires with these programs: they do not exhaust the IP's grants).
`timescale 1ps/1ps

module rtile_rp_ref #(
  parameter integer NSEG = 1,
  parameter integer SDW = 8,                 // data DWs per segment: 8 (256-bit), 4 (the x4 ports' 128-bit bus)
  parameter integer PORTID = 0,
  parameter integer AER = 0,
  parameter integer HP = 0,
  parameter integer SLOT = 0,
  parameter integer UEC = 0,
  parameter integer PM = 0,
  parameter integer BP = 0,                  // 1: TL Bypass Downstream (the application's requester ID is its own: rtl/ptile_rp_ref BP = 1)
  parameter integer UP = 0                   // 1: TL Bypass Upstream: the application is rtl/ptile_up_ref (the Transaction Layer of an upstream port)
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // RX (from the IP)
  input  wire [NSEG*SDW*32-1:0] rx_st_data,
  input  wire [NSEG*128-1:0] rx_st_hdr,
  input  wire [NSEG*32-1:0]  rx_st_prefix,
  input  wire [NSEG-1:0]     rx_st_sop,
  input  wire [NSEG-1:0]     rx_st_eop,
  input  wire [NSEG-1:0]     rx_st_dvalid,
  input  wire [NSEG-1:0]     rx_st_hvalid,
  input  wire [NSEG-1:0]     rx_st_pvalid,
  input  wire [NSEG*(SDW == 8 ? 3 : 2)-1:0] rx_st_empty,
  input  wire [NSEG*3-1:0]   rx_st_bar,
  input  wire [NSEG*3-1:0]   rx_st_pfnum,
  input  wire [NSEG*11-1:0]  rx_st_vfnum,
  input  wire [NSEG-1:0]     rx_st_vfactive,
  output reg                 rx_st_ready,
  // TX (to the IP)
  output reg  [NSEG*SDW*32-1:0] tx_st_data,
  output reg  [NSEG*128-1:0] tx_st_hdr,
  output reg  [NSEG*32-1:0]  tx_st_tlp_prfx,
  output reg  [NSEG-1:0]     tx_st_sop,
  output reg  [NSEG-1:0]     tx_st_eop,
  output reg  [NSEG-1:0]     tx_st_dvalid,
  output reg  [NSEG-1:0]     tx_st_hvalid,
  output reg  [NSEG-1:0]     tx_st_pvalid,
  input  wire                tx_st_ready,
  // credits: RX (this application is the sink), TX (the IP is the sink)
  output reg  [2:0]  rx_hcrdt_update,
  output reg  [5:0]  rx_hcrdt_cnt,
  output reg  [2:0]  rx_hcrdt_init,
  input  wire [2:0]  rx_hcrdt_init_ack,
  output reg  [2:0]  rx_dcrdt_update,
  output reg  [11:0] rx_dcrdt_cnt,
  output reg  [2:0]  rx_dcrdt_init,
  input  wire [2:0]  rx_dcrdt_init_ack,
  input  wire [2:0]  tx_hcrdt_update,
  input  wire [5:0]  tx_hcrdt_cnt,
  input  wire [2:0]  tx_hcrdt_init,
  output wire [2:0]  tx_hcrdt_init_ack,
  input  wire [2:0]  tx_dcrdt_update,
  input  wire [11:0] tx_dcrdt_cnt,
  input  wire [2:0]  tx_dcrdt_init,
  output wire [2:0]  tx_dcrdt_init_ack,
  // Hard IP reconfiguration interface (Avalon-MM, 8-bit): the root port programs its own configuration space through it
  output wire [31:0] hip_address,
  output wire        hip_read,
  output wire        hip_write,
  output wire [7:0]  hip_writedata,
  input  wire [7:0]  hip_readdata,
  input  wire        hip_readdatavalid,
  input  wire        hip_waitrequest,
  // irq_status_o and the hot plug inputs
  input  wire        irq_status,
  output wire        sys_atten, sys_pwrfault, sys_cmdcpl, sys_predet, sys_mrl, sys_emi,
  output wire        pm_turnoff, init_rst
);
  localparam integer SW = SDW * 32;
  localparam integer EW = (SDW == 8) ? 3 : 2;

  integer FAULT, FPORT;
  initial begin
    if (!$value$plusargs("RTILE_FAULT=%d", FAULT)) FAULT = 0;
    if (!$value$plusargs("RTILE_FAULT_PORT=%d", FPORT)) FPORT = 0;
    if (FPORT != PORTID) FAULT = 0;   // a bifurcated IP: the fault is in the application of port +RTILE_FAULT_PORT (default 0) only
  end

  wire rst = ~reset_status_n | (~link_up && FAULT != 54);   // FAULT 54: the application keeps sending while the link is down after a hot reset (RT-RS-02)

  // ------------------------------------------------------------------ the root port (rtl/ptile_rp_ref), one segment
  reg  [SW-1:0]  u_rx_data;
  reg  [127:0]   u_rx_hdr;
  reg            u_rx_sop, u_rx_eop, u_rx_valid;
  reg  [EW-1:0]  u_rx_empty;
  reg  [2:0]     u_rx_bar, u_rx_pf;
  reg            u_rx_vfa;
  reg  [10:0]    u_rx_vfn;
  wire           u_rx_ready;
  wire [SW-1:0]  u_tx_data;
  wire [127:0]   u_tx_hdr;
  wire [31:0]    u_tx_prfx;
  wire           u_tx_sop, u_tx_eop, u_tx_valid;
  reg            u_tx_ready;
  wire [20:0]    u_hip_address;
  wire           u_hip_read, u_hip_write;
  wire [7:0]     u_hip_writedata;
  wire           u_hip_waitrequest;

  generate
    if (UP != 0) begin : g_up
      // TL Bypass Upstream: the Transaction Layer of an upstream port
      ptile_up_ref #(.SDW(SDW), .PORTID(PORTID)) rp (
        .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
        .rx_st_data(u_rx_data), .rx_st_hdr(u_rx_hdr), .rx_st_sop(u_rx_sop), .rx_st_eop(u_rx_eop), .rx_st_valid(u_rx_valid), .rx_st_empty(u_rx_empty),
        .rx_st_ready(u_rx_ready),
        .tx_st_data(u_tx_data), .tx_st_hdr(u_tx_hdr), .tx_st_tlp_prfx(u_tx_prfx), .tx_st_sop(u_tx_sop), .tx_st_eop(u_tx_eop), .tx_st_valid(u_tx_valid),
        .tx_st_ready(u_tx_ready),
        .hip_address(u_hip_address), .hip_read(u_hip_read), .hip_write(u_hip_write), .hip_writedata(u_hip_writedata),
        .hip_readdata(hip_readdata), .hip_readdatavalid(hip_readdatavalid), .hip_waitrequest(u_hip_waitrequest)
      );
      assign sys_atten = 1'b0; assign sys_pwrfault = 1'b0; assign sys_cmdcpl = 1'b0; assign sys_predet = 1'b0; assign sys_mrl = 1'b0; assign sys_emi = 1'b0;
      assign pm_turnoff = 1'b0; assign init_rst = 1'b0;
    end else begin : g_rp
      ptile_rp_ref #(.SDW(SDW), .PORTID(PORTID), .TLCFG(0), .RID((BP != 0) ? (16'h0100 + PORTID * 8) : PORTID * 8), .AER(AER), .HP(HP), .SLOT(SLOT), .UEC(UEC), .PM(PM), .BP(BP)) rp (
        .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
        .rx_st_data(u_rx_data), .rx_st_hdr(u_rx_hdr), .rx_st_sop(u_rx_sop), .rx_st_eop(u_rx_eop), .rx_st_valid(u_rx_valid), .rx_st_empty(u_rx_empty),
        .rx_st_ready(u_rx_ready),
        .tx_st_data(u_tx_data), .tx_st_hdr(u_tx_hdr), .tx_st_tlp_prfx(u_tx_prfx), .tx_st_sop(u_tx_sop), .tx_st_eop(u_tx_eop), .tx_st_valid(u_tx_valid),
        .tx_st_ready(u_tx_ready),
        .tl_cfg_ctl(16'h0), .tl_cfg_add(5'h0), .tl_cfg_func(3'h0),
        .hip_address(u_hip_address), .hip_read(u_hip_read), .hip_write(u_hip_write), .hip_writedata(u_hip_writedata),
        .hip_readdata(hip_readdata), .hip_readdatavalid(hip_readdatavalid), .hip_waitrequest(u_hip_waitrequest),
        .irq_status(irq_status), .sys_atten(sys_atten), .sys_pwrfault(sys_pwrfault), .sys_cmdcpl(sys_cmdcpl), .sys_predet(sys_predet), .sys_mrl(sys_mrl), .sys_emi(sys_emi),
        .pm_turnoff(pm_turnoff), .init_rst(init_rst), .sys_mrlchg(), .sys_predchg(), .tx_cdts_limit(16'h0), .tx_cdts_idx(3'b0)
      );
    end
  endgenerate

  // ------------------------------------------------------------------ Hard IP reconfiguration: an Avalon-MM master around the root port's request tasks
  // The root port raises a request and waits; this master drives the IP's ports as Avalon-MM wants them: a request (address, data, read or write) is held until an edge at
  // which waitrequest is low (accepted), then dropped. The root port sees waitrequest while the master is busy. Fault 43: the write is presented once more after it was
  // accepted, while the IP's waitrequest is high, and dropped there (RT-RC-04).
  reg        hip_busy, f43_state;
  reg        hip_read_r, hip_write_r;
  reg [31:0] hip_address_r;
  reg [7:0]  hip_writedata_r;
  reg        f43_done;
  assign hip_read = hip_read_r;
  assign hip_write = hip_write_r;
  assign hip_address = hip_address_r;
  assign hip_writedata = hip_writedata_r;
  assign u_hip_waitrequest = hip_busy;
  initial begin hip_busy = 1'b0; hip_read_r = 1'b0; hip_write_r = 1'b0; f43_done = 1'b0; f43_state = 1'b0; hip_address_r = 32'h0; hip_writedata_r = 8'h0; end
  always @(posedge clk) begin
    if (!reset_status_n) begin   // (the reconfiguration interface works while the link is down: Retrain Link / Link Disable are written and read through it)
      hip_busy <= 1'b0; hip_read_r <= 1'b0; hip_write_r <= 1'b0; f43_state <= 1'b0;
    end else if (f43_state) begin
      hip_write_r <= 1'b0; hip_busy <= 1'b0; f43_state <= 1'b0;   // fault 43: dropped while the IP's waitrequest is high
    end else if (!hip_busy && (u_hip_read || u_hip_write)) begin
      hip_address_r <= {11'h0, u_hip_address}; hip_writedata_r <= u_hip_writedata; hip_read_r <= u_hip_read; hip_write_r <= u_hip_write; hip_busy <= 1'b1;
    end else if (hip_busy && (hip_read_r || hip_write_r) && !hip_waitrequest) begin
      if (FAULT == 43 && hip_write_r && !f43_done) begin f43_done <= 1'b1; f43_state <= 1'b1; end
      else begin hip_read_r <= 1'b0; hip_write_r <= 1'b0; hip_busy <= 1'b0; end
    end
  end

  // ------------------------------------------------------------------ RX: slot queue, credits
  localparam integer RXD = 256;
  reg [255:0] f_data [0:RXD-1];
  reg [127:0] f_hdr  [0:RXD-1];
  reg [7:0]   f_flag [0:RXD-1];   // {bar[2:0], empty[2:0], eop, sop}
  reg [14:0]  f_fn   [0:RXD-1];   // {vf_num[10:0], vf_active, pf[2:0]}
  reg [8:0]   f_wp, f_rp;
  wire [8:0]  f_cnt = f_wp - f_rp;
  integer s;
  reg [8:0] wp_v;
  reg [15:0] rx_cyc;
  // the credits of the TLP that leaves the queue
  reg         rel_ev;
  reg [1:0]   rel_cls;
  reg [10:0]  rel_dcr;
  reg [1:0]   x_cls;
  reg         x_hasdata;
  reg [10:0]  x_len;
  wire [2:0]  c_fmt = f_hdr[f_rp[7:0]][127:125];
  wire [4:0]  c_typ = f_hdr[f_rp[7:0]][124:120];
  wire [10:0] c_len = (f_hdr[f_rp[7:0]][105:96] == 10'd0) ? 11'd1024 : {1'b0, f_hdr[f_rp[7:0]][105:96]};
  wire        c_sop = f_flag[f_rp[7:0]][0];
  wire        c_eop = f_flag[f_rp[7:0]][1];
  wire [1:0]  c_cls = (c_typ == 5'b01010 || c_typ == 5'b01011) ? 2'd2 : ((c_typ == 5'b00000 && c_fmt[1]) || (c_typ[4:3] == 2'b10)) ? 2'd0 : 2'd1;
  wire        c_hasdata = c_fmt[1] && c_fmt != 3'b100;
  reg  [1:0]  e_cls;
  reg         e_hasdata;
  reg  [10:0] e_len;
  integer     ui;

  always @(posedge clk) begin
    rx_cyc <= rx_cyc + 16'd1;
    rx_st_ready <= 1'b1;   // tied high (683501 4.3.1.3)
    rel_ev <= 1'b0;
    u_rx_valid <= 1'b0;
    if (rst) begin
      f_wp <= 9'd0; f_rp <= 9'd0; rx_cyc <= 16'd0;
    end else begin
      wp_v = f_wp;
      for (s = 0; s < NSEG; s = s + 1) begin
        if (rx_st_hvalid[s] || rx_st_dvalid[s] || rx_st_pvalid[s]) begin
          f_data[wp_v[7:0]] <= 256'(rx_st_data[s*SW +: SW]);
          f_hdr[wp_v[7:0]]  <= rx_st_hdr[s*128 +: 128];
          f_flag[wp_v[7:0]] <= {rx_st_bar[s*3 +: 3], 3'(rx_st_empty[s*EW +: EW]), rx_st_eop[s], rx_st_sop[s]};
          f_fn[wp_v[7:0]]   <= {rx_st_vfnum[s*11 +: 11], rx_st_vfactive[s], rx_st_pfnum[s*3 +: 3]};
          wp_v = wp_v + 9'd1;
        end
      end
      f_wp <= wp_v;
      // hand one slot to the device while it is ready
      if (f_cnt != 9'd0 && u_rx_ready) begin
        u_rx_valid <= 1'b1;
        u_rx_data <= f_data[f_rp[7:0]][SW-1:0];
        u_rx_hdr <= f_hdr[f_rp[7:0]];
        u_rx_sop <= c_sop; u_rx_eop <= c_eop;
        u_rx_empty <= f_flag[f_rp[7:0]][1 + EW:2];
        u_rx_bar <= f_flag[f_rp[7:0]][7:5];
        u_rx_pf <= f_fn[f_rp[7:0]][2:0]; u_rx_vfa <= f_fn[f_rp[7:0]][3]; u_rx_vfn <= f_fn[f_rp[7:0]][14:4];
        f_rp <= f_rp + 9'd1;
        // a TLP leaves the queue at its last slot: its header and data credits go back (class: 0 posted, 1 non-posted, 2 completion)
        e_cls = c_sop ? c_cls : x_cls;
        e_hasdata = c_sop ? c_hasdata : x_hasdata;
        e_len = c_sop ? c_len : x_len;
        if (c_sop) begin x_cls <= c_cls; x_hasdata <= c_hasdata; x_len <= c_len; end
        if (c_eop) begin
          rel_ev <= 1'b1; rel_cls <= e_cls; rel_dcr <= e_hasdata ? (e_len + 11'd3) >> 2 : 11'd0;
        end
      end
    end
  end

  // RX credits: this application is the sink (as rtl/rtile_ref_sr): init for the six counters at link-up, the grants as update cycles (header <= 3, data <= 15
  // per cycle), init dropped three cycles after the last update; afterwards every TLP that left the queue returns its credits.
  reg [15:0] g_r [0:5];
  reg [15:0] acc [0:5];
  reg [2:0]  rcr_s;
  reg [1:0]  gap_c;
  integer    ck;
  reg [15:0] mn;
  reg        any_left;
  always @(posedge clk) begin
    rx_hcrdt_update <= 3'b0; rx_dcrdt_update <= 3'b0; rx_hcrdt_cnt <= 6'h0; rx_dcrdt_cnt <= 12'h0;
    if (rst) begin
      rcr_s <= 3'd0; rx_hcrdt_init <= 3'b0; rx_dcrdt_init <= 3'b0; gap_c <= 2'd0;
      for (ck = 0; ck < 6; ck = ck + 1) begin acc[ck] <= 16'h0; g_r[ck] <= 16'h0; end
    end else begin
      case (rcr_s)
        3'd0: begin
          rx_hcrdt_init <= 3'b111; rx_dcrdt_init <= 3'b111;
          if (FAULT == 26) begin rx_hcrdt_update <= 3'b111; rx_hcrdt_cnt <= 6'b010101; rx_dcrdt_update <= 3'b111; rx_dcrdt_cnt <= 12'h111; end   // FAULT 26: updates in the cycle init is asserted, before init_ack
          g_r[0] <= 16'd32; g_r[1] <= 16'd32; g_r[2] <= 16'd32; g_r[3] <= 16'd64; g_r[4] <= 16'd32; g_r[5] <= 16'd128;
          rcr_s <= 3'd1;
        end
        3'd1: if (&{rx_hcrdt_init_ack, rx_dcrdt_init_ack}) rcr_s <= 3'd2;
        3'd2: begin
          any_left = 1'b0;
          for (ck = 0; ck < 6; ck = ck + 1) begin
            if (g_r[ck] != 16'd0) begin
              mn = (g_r[ck] < ((ck < 3) ? 16'd3 : 16'd15)) ? g_r[ck] : ((ck < 3) ? 16'd3 : 16'd15);
              if (ck < 3) begin rx_hcrdt_update[ck] <= 1'b1; rx_hcrdt_cnt[2*ck +: 2] <= mn[1:0]; end
              else begin rx_dcrdt_update[ck-3] <= 1'b1; rx_dcrdt_cnt[4*(ck-3) +: 4] <= mn[3:0]; end
              g_r[ck] <= g_r[ck] - mn;
              if (g_r[ck] != mn) any_left = 1'b1;
            end
          end
          if (!any_left) begin rcr_s <= 3'd3; gap_c <= 2'd0; end
        end
        3'd3: begin
          gap_c <= gap_c + 2'd1;
          if (gap_c == 2'd2 - ((FAULT == 27) ? 2'd2 : 2'd0)) begin rx_hcrdt_init <= 3'b0; rx_dcrdt_init <= 3'b0; rcr_s <= 3'd4; end   // FAULT 27: init drops right after the last update
        end
        default: begin
          for (ck = 0; ck < 6; ck = ck + 1) begin
            mn = (acc[ck] < ((ck < 3) ? 16'd3 : 16'd15)) ? acc[ck] : ((ck < 3) ? 16'd3 : 16'd15);
            if (rel_ev && ((ck < 3 && rel_cls == ck) || (ck >= 3 && rel_cls == ck - 3)))
              acc[ck] <= acc[ck] - mn + ((ck < 3) ? 16'd1 : {5'h0, rel_dcr});
            else acc[ck] <= acc[ck] - mn;
            if (mn != 16'd0) begin
              if (ck < 3) begin rx_hcrdt_update[ck] <= 1'b1; rx_hcrdt_cnt[2*ck +: 2] <= mn[1:0]; end
              else begin rx_dcrdt_update[ck-3] <= 1'b1; rx_dcrdt_cnt[4*(ck-3) +: 4] <= mn[3:0]; end
            end
          end
        end
      endcase
    end
  end

  // ------------------------------------------------------------------ TX: the device's slots, credits, ready
  // TX credits: the IP is the sink. The application acknowledges every init and adds up the grants; infinite = an update with count 0 during init.
  assign tx_hcrdt_init_ack = tx_hcrdt_init;
  assign tx_dcrdt_init_ack = tx_dcrdt_init;
  reg [31:0] tx_gr [0:5];
  reg [31:0] tx_cs [0:5];
  reg [5:0]  tx_inf;
  integer    tk;
  always @(posedge clk) begin
    if (rst) begin
      for (tk = 0; tk < 6; tk = tk + 1) tx_gr[tk] <= 32'h0;
      tx_inf <= 6'h0;
    end else begin
      for (tk = 0; tk < 3; tk = tk + 1) begin
        if (tx_hcrdt_update[tk]) begin
          tx_gr[tk] <= tx_gr[tk] + {30'h0, tx_hcrdt_cnt[2*tk +: 2]};
          if (tx_hcrdt_cnt[2*tk +: 2] == 2'd0 && tx_hcrdt_init[tk]) tx_inf[tk] <= 1'b1;
        end
        if (tx_dcrdt_update[tk]) begin
          tx_gr[3+tk] <= tx_gr[3+tk] + {28'h0, tx_dcrdt_cnt[4*tk +: 4]};
          if (tx_dcrdt_cnt[4*tk +: 4] == 4'd0 && tx_dcrdt_init[tk]) tx_inf[3+tk] <= 1'b1;
        end
      end
    end
  end

  // the device's TX slots (it sees tx_st_ready_o three cycles late, as on the P-tile: ready for it drops with margin)
  localparam integer TXD = 256;
  reg [255:0] t_data [0:TXD-1];
  reg [127:0] t_hdr  [0:TXD-1];
  reg [31:0]  t_prfx [0:TXD-1];
  reg [1:0]   t_flag [0:TXD-1];   // {eop, sop}
  reg [8:0]   t_wp, t_rp;
  wire [8:0]  t_cnt = t_wp - t_rp;
  wire [2:0]  h_fmt = t_hdr[t_rp[7:0]][127:125];
  wire [4:0]  h_typ = t_hdr[t_rp[7:0]][124:120];
  wire [10:0] h_len = (t_hdr[t_rp[7:0]][105:96] == 10'd0) ? 11'd1024 : {1'b0, t_hdr[t_rp[7:0]][105:96]};
  wire        h_sop = t_flag[t_rp[7:0]][0];
  wire        h_eop = t_flag[t_rp[7:0]][1];
  wire [1:0]  h_cls = (h_typ == 5'b01010 || h_typ == 5'b01011) ? 2'd2 : ((h_typ == 5'b00000 && h_fmt[1]) || (h_typ[4:3] == 2'b10)) ? 2'd0 : 2'd1;
  wire        h_hasdata = h_fmt[1] && h_fmt != 3'b100;
  wire [10:0] h_dc = h_hasdata ? (h_len + 11'd3) >> 2 : 11'd0;
  reg         e_open, e_data, gap_done;
  reg  [31:0] cs_v [0:5];
  reg  [8:0]  rp_v;
  reg         open_v, ed_v, c_ok, gap_v;
  reg  [1:0]  sl_cls;
  wire [1:0]  h_cls_n = h_cls;
  integer     ci2, sg;
  reg  [127:0] hdr_v;
  reg  [2:0]  fmt_v;
  reg  [4:0]  typ_v;
  reg  [9:0]  len_v;
  reg  [10:0] dc_v;
  reg  [1:0]  cl_v;
  reg         hd_v;
  integer     ns_v;

  always @(posedge clk) begin
    u_tx_ready <= (t_cnt < 9'd192) && !rst;
    if (rst) begin
      t_wp <= 9'd0; t_rp <= 9'd0; e_open <= 1'b0; e_data <= 1'b0; gap_done <= 1'b0;
      tx_st_dvalid <= {NSEG{1'b0}}; tx_st_hvalid <= {NSEG{1'b0}}; tx_st_pvalid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_data <= {NSEG*SW{1'b0}}; tx_st_hdr <= {NSEG*128{1'b0}}; tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) tx_cs[ci2] <= 32'h0;
    end else begin
      if (u_tx_valid) begin
        t_data[t_wp[7:0]] <= 256'(u_tx_data);
        t_hdr[t_wp[7:0]] <= u_tx_hdr;
        t_prfx[t_wp[7:0]] <= u_tx_prfx;
        t_flag[t_wp[7:0]] <= {u_tx_eop, u_tx_sop};
        t_wp <= t_wp + 9'd1;
      end
      tx_st_dvalid <= {NSEG{1'b0}}; tx_st_hvalid <= {NSEG{1'b0}}; tx_st_pvalid <= {NSEG{1'b0}}; tx_st_sop <= {NSEG{1'b0}}; tx_st_eop <= {NSEG{1'b0}};
      tx_st_tlp_prfx <= {NSEG*32{1'b0}};
      if ((tx_st_ready || FAULT == 2 || FAULT == 54) && t_cnt != 9'd0) begin   // FAULT 2: valid also while ready is low (with +RTILE_TX_STALL: for more than 16 cycles)
        rp_v = t_rp; open_v = e_open; ed_v = e_data; gap_v = 1'b0;
        for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) cs_v[ci2] = tx_cs[ci2];
        // the slots of one TLP follow in segment order, then segment 0 of the next cycle; a TLP starts in segment 0 (and 2 of four) only
        for (sg = 0; sg < NSEG; sg = sg + 1) begin
          if (t_wp != rp_v) begin
            hdr_v = t_hdr[rp_v[7:0]];
            fmt_v = hdr_v[127:125]; typ_v = hdr_v[124:120]; len_v = hdr_v[105:96];
            hd_v = fmt_v[1] && fmt_v != 3'b100;
            cl_v = (typ_v == 5'b01010 || typ_v == 5'b01011) ? 2'd2 : ((typ_v == 5'b00000 && fmt_v[1]) || (typ_v[4:3] == 2'b10)) ? 2'd0 : 2'd1;
            dc_v = hd_v ? (((len_v == 10'd0) ? 11'd1024 : {1'b0, len_v}) + 11'd3) >> 2 : 11'd0;
            ns_v = hd_v ? ((((len_v == 10'd0) ? 1024 : int'(len_v)) + SDW - 1) / SDW) : 1;   // the slots of this TLP: it starts only when all of them are queued (the segments of a TLP follow without a gap)
            c_ok = 1'b0;
            if (open_v) begin
              // FAULT 3: a pause inside a TLP (one cycle without a valid segment)
              if (FAULT == 3 && !gap_done && !(sg == 0 && 1'b0)) begin gap_v = 1'b1; end
              else c_ok = 1'b1;
            end else if (t_flag[rp_v[7:0]][0] && (sg == 0 || (NSEG == 4 && sg == 2)) && 9'(t_wp - rp_v) >= ns_v) begin
              // a TLP starts when the credits are there: one header credit and one per 16 bytes of data (an infinite counter always)
              if (FAULT == 28 || ((tx_inf[cl_v] || (tx_gr[cl_v] - cs_v[cl_v]) >= 32'd1) && (tx_inf[3 + cl_v] || (tx_gr[3 + cl_v] - cs_v[3 + cl_v]) >= {21'h0, dc_v}))) begin
                cs_v[cl_v] = cs_v[cl_v] + 32'd1; cs_v[3 + cl_v] = cs_v[3 + cl_v] + {21'h0, dc_v};
                ed_v = hd_v;
                c_ok = 1'b1;
              end
            end
            if (c_ok) begin
              tx_st_data[sg*SW +: SW] <= t_data[rp_v[7:0]][SW-1:0];
              tx_st_hdr[sg*128 +: 128] <= t_flag[rp_v[7:0]][0] ? t_hdr[rp_v[7:0]] : 128'h0;
              tx_st_tlp_prfx[sg*32 +: 32] <= t_flag[rp_v[7:0]][0] ? t_prfx[rp_v[7:0]] : 32'h0;
              tx_st_hvalid[sg] <= t_flag[rp_v[7:0]][0];
              tx_st_dvalid[sg] <= t_flag[rp_v[7:0]][0] ? hd_v : ed_v;
              tx_st_pvalid[sg] <= t_flag[rp_v[7:0]][0] && t_prfx[rp_v[7:0]] != 32'h0;
              tx_st_sop[sg] <= t_flag[rp_v[7:0]][0];
              tx_st_eop[sg] <= t_flag[rp_v[7:0]][1];
              open_v = !t_flag[rp_v[7:0]][1];
              rp_v = rp_v + 9'd1;
            end
          end
        end
        t_rp <= rp_v; e_open <= open_v; e_data <= ed_v;
        for (ci2 = 0; ci2 < 6; ci2 = ci2 + 1) tx_cs[ci2] <= cs_v[ci2];
        if (gap_v) gap_done <= 1'b1;
        if (!open_v) gap_done <= 1'b0;
      end
    end
  end
endmodule
