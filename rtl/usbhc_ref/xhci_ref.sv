// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SV reference xHCI controller (xHCI 2.0), independent of the Rust model (crates/usbhc), behind the simple register bus and 16-byte DMA bus
// of rtl/usbhc_ref/axi_adapt.sv (same ports as the foreign module `xhci_user`). Register map and layout are those of the Rust model
// (CAPLENGTH 0x20, ports at 0x420, runtime registers at 0x600, doorbells at 0x800, no extended capabilities, 32-byte contexts).
//
// Implemented: the capability / operational / runtime registers (HCRST, Run/Stop, CNR, USBSTS write-1-to-clear bits, CRCR, DCBAAP, CONFIG,
// the interrupter with IMAN / IMOD / ERSTSZ / ERSTBA / ERDP and EHB, one event ring segment, MSI vector 0); the command ring with Link TRBs
// and every command the driver session issues: No Op, Enable / Disable Slot, Address Device, Configure Endpoint (also Deconfigure), Evaluate
// Context, Stop / Reset Endpoint, Set TR Dequeue Pointer, Reset Device (every other command answers TRB Error); command ring stop; the Output
// Device Contexts, which live in host memory and are read and written by DMA (the controller keeps only the slot / endpoint bookkeeping
// bits); transfer rings for control, bulk and interrupt endpoints on DCI 1 .. 7 (Setup / Data / Status TDs, Normal TDs with chained TRBs
// across the buffers, Link TRBs, short packets, Transfer Events with residuals, Stalled endpoints); and three root ports: port 1 USB 2 with a
// full-speed device (PLUG1 = 1), port 2 USB 2 without a device, port 3 USB 3 with a SuperSpeed device (PLUG3 = 3).
// The device behind a port is a behavioural bulk-loopback function in this file (descriptors, SET_ADDRESS / SET_CONFIGURATION, the vendor
// register file of requests 10h / 11h, a bulk loopback FIFO on endpoint 1, an interrupt IN endpoint 2 of the full-speed device); there is no
// UTMI / PIPE link in the reference (the Rust model's pin-level variant is `crates/usbhc-carc`).
// NOT implemented (the Rust model has them): isochronous endpoints and alternate settings, the STALL hook, Event Data TRBs, interrupt
// moderation timing, Event Ring Full, extended capabilities, streams, hubs. The host program runs the full driver session with +USBHC_NOSTALL.
module xhci_ref #(
  parameter PLUG1 = 1, parameter PLUG2 = 0, parameter PLUG3 = 0, parameter PLUG4 = 0, parameter CLK_PER_UFRAME = 250
) (
  input  wire         clk, input wire rstn,
  input  wire         rb_req, input wire rb_we, input wire [15:0] rb_addr, input wire [31:0] rb_wdata, input wire [3:0] rb_be,
  output reg          rb_ack, output reg [31:0] rb_rdata,
  output reg          dm_req, output reg dm_we, output reg [31:0] dm_addr, output reg [127:0] dm_wdata, output reg [15:0] dm_be,
  input  wire         dm_ack, input wire [127:0] dm_rdata,
  output reg          irq, input wire irq_ack
);
  // ------------------------------------------------------------------------------------------------------------------------------
  // registers
  // ------------------------------------------------------------------------------------------------------------------------------
  reg        run, hch, inte, eint, pcd, cnr_pending;
  reg [7:0]  cnr_cnt;
  reg [7:0]  max_en;
  reg [63:0] dcbaap;
  reg [63:0] crcr_ptr;
  reg        crcr_rcs, crr, cs_req, ca_req;
  reg [31:0] dnctrl;
  reg [1:0]  iman_ie_ip;
  reg [31:0] imod;
  reg [15:0] erstsz;
  reg [63:0] erstba, erdp;
  reg        ehb;
  reg [31:0] portsc [0:2];
  reg [7:0]  pr_cnt [0:2];
  reg        psc_pend [0:2];
  reg [2:0]  att_done;
  reg [7:0]  att_cnt;
  reg [63:0] cmd_deq;
  reg        cmd_ccs, cmd_rung;
  // slot bookkeeping (everything else lives in the Output Device Context in host memory)
  reg [3:0]  slots_en;
  reg [1:0]  s_st [0:3];          // 0 enabled, 1 Default, 2 Addressed, 3 Configured
  reg [1:0]  s_pidx [0:3];        // root port index of the slot
  reg [7:0]  ep_en [0:3];         // bit d: DCI d is enabled
  reg [31:0] s_dev [0:3];
  reg [39:0] db_pend;             // doorbell rung, not yet served: bit 8 * slot + DCI
  reg [39:0] nak_pend;            // TD waiting for the device (NAK): retried
  reg [9:0]  retry_cnt;
  // event ring
  reg        erst_ok;
  reg [63:0] ev_base;
  reg [15:0] ev_size, ev_off;
  reg        ev_ccs;
  reg [127:0] ev_trb;
  reg        ev_pending;
  reg [5:0]  evret;
  // the byte buffer and its layout
  reg [7:0]  bm [0:6143];
  localparam [12:0] BM_TRB = 13'd0, BM_CTX = 13'd64, BM_OUT = 13'd512, BM_EV = 13'd1024, BM_DATA = 13'd2048, BM_RESP = 13'd4096;
  // the behavioural device
  reg [7:0]  fifo [0:8191];
  reg [12:0] fifo_r [0:1];
  reg [12:0] fifo_w [0:1];
  reg [7:0]  vend [0:31];
  reg [5:0]  vend_n;
  reg [7:0]  int_seq;
  // ------------------------------------------------------------------------------------------------------------------------------
  // the DMA job engine: copy bm[bo .. bo + len) from / to host memory at ha, one 16-byte aligned beat at a time
  // ------------------------------------------------------------------------------------------------------------------------------
  reg        jb_start, jb_busy, jb_done, jb_dir;
  reg [31:0] jb_ha;
  reg [12:0] jb_bo, jb_len;
  reg [4:0]  jb_lo, jb_n;
  reg        dm_busy;
  reg [2:0]  gap;
  integer    k;
  // ------------------------------------------------------------------------------------------------------------------------------
  // main FSM
  // ------------------------------------------------------------------------------------------------------------------------------
  localparam S_IDLE = 0, S_JW = 1, S_CX = 2, S_CDONE = 3, S_EVS = 4, S_EVR = 5, S_EVW = 6, S_EVW2 = 7, S_EVD = 8,
             S_AD1 = 10, S_AD2 = 11, S_CE1 = 12, S_CE2 = 13, S_CE3 = 14, S_EC1 = 15, S_EC2 = 16, S_EC3 = 17, S_EP1 = 18, S_EP2 = 19, S_EP3 = 20, S_RD2 = 21, S_RD3 = 22,
             S_TD1 = 30, S_TD2 = 31, S_TF = 32, S_TF1 = 33, S_TG = 34, S_TG1 = 35, S_TDEV = 36, S_TS = 37, S_TS1 = 38, S_TE = 39, S_TE2 = 40, S_TE3 = 41, S_TNEXT = 42;
  reg [5:0]  st, ret;
  reg [63:0] ctrb_addr;
  reg [127:0] ctrb;
  reg [7:0]  code, slot_out;
  reg [3:0]  c_slot;
  reg [4:0]  c_dci;
  reg [31:0] c_dptr;
  reg [31:0] c_add, c_drop;
  // transfer processing
  reg [3:0]  t_slot;
  reg [3:0]  t_dci;
  reg [31:0] t_dptr;
  reg [2:0]  t_state;
  reg [63:0] cur_deq;
  reg        cur_dcs;
  reg [3:0]  loops;
  reg [127:0] td_trb [0:7];
  reg [31:0] td_ad [0:7];
  reg [3:0]  td_n, td_i;
  reg [12:0] td_off;
  reg [63:0] stp;
  reg [2:0]  t_ep_type;
  reg        t_dev;               // 0 full speed, 1 SuperSpeed device
  reg [1:0]  t_res;               // 0 done, 1 NAK / incomplete, 2 stall, 3 TRB error
  reg [12:0] t_total, t_got;
  reg        t_ev;                // an event is due
  reg [3:0]  t_ev_i;
  reg [7:0]  t_ev_code;
  reg [23:0] t_ev_res;
  reg        progressed;
  reg [2:0]  irq_gap;
  reg        irq_active, pending_irq;
  integer    i, j;
  reg        found;
  reg [3:0]  free_slot;
  reg [12:0] acc;
  reg [3:0]  ended;
  reg [31:0] tmp32;

  function [31:0] r32(input [12:0] o);
    r32 = {bm[o + 13'd3], bm[o + 13'd2], bm[o + 13'd1], bm[o]};
  endfunction
  task w32(input [12:0] o, input [31:0] v);
    begin bm[o] <= v[7:0]; bm[o + 13'd1] <= v[15:8]; bm[o + 13'd2] <= v[23:16]; bm[o + 13'd3] <= v[31:24]; end
  endtask
  task job(input d, input [31:0] ha, input [12:0] bo, input [12:0] len, input [5:0] rs);
    begin jb_dir <= d; jb_ha <= ha; jb_bo <= bo; jb_len <= len; jb_start <= 1; ret <= rs; st <= S_JW; end
  endtask
  // the Command Completion Event (6.4.2.2) or Transfer Event (6.4.2.1) in ev_trb; the event ring write then continues at `rs`
  task cmd_event(input [7:0] c, input [7:0] sl, input [5:0] rs);
    begin ev_trb <= {sl, 8'd0, 6'd33, 10'd0, c, 24'd0, ctrb_addr}; ev_pending <= 1; evret <= rs; st <= S_EVS; end
  endtask

  // ---- the device descriptors (byte i first): full-speed bulk-loopback function and SuperSpeed one
  localparam [143:0] FSDEV = {8'h12,8'h01,8'h00,8'h02,8'h00,8'h00,8'h00,8'h08,8'h09,8'h12,8'h01,8'h00,8'h00,8'h01,8'h01,8'h02,8'h00,8'h01};
  localparam [311:0] FSCFG = {8'h09,8'h02,8'h27,8'h00,8'h01,8'h01,8'h00,8'ha0,8'h32, 8'h09,8'h04,8'h00,8'h00,8'h03,8'hff,8'h00,8'h00,8'h00,
                              8'h07,8'h05,8'h01,8'h02,8'h40,8'h00,8'h00, 8'h07,8'h05,8'h81,8'h02,8'h40,8'h00,8'h00, 8'h07,8'h05,8'h82,8'h03,8'h08,8'h00,8'h04};
  localparam [143:0] SSDEV = {8'h12,8'h01,8'h00,8'h03,8'h00,8'h00,8'h00,8'h09,8'h09,8'h12,8'h01,8'h00,8'h00,8'h01,8'h01,8'h02,8'h00,8'h01};
  localparam [351:0] SSCFG = {8'h09,8'h02,8'h2c,8'h00,8'h01,8'h01,8'h00,8'ha0,8'h32, 8'h09,8'h04,8'h00,8'h00,8'h02,8'hff,8'h00,8'h00,8'h00,
                              8'h07,8'h05,8'h01,8'h02,8'h00,8'h04,8'h00, 8'h06,8'h30,8'h00,8'h00,8'h00,8'h00,
                              8'h07,8'h05,8'h81,8'h02,8'h00,8'h04,8'h00, 8'h06,8'h30,8'h00,8'h00,8'h00,8'h00};
  function [7:0] rom(input dev, input cfg, input [7:0] ix);
    begin
      if (!dev && !cfg)      rom = (ix < 18) ? FSDEV[8 * (17 - ix) +: 8] : 8'h00;
      else if (!dev && cfg)  rom = (ix < 39) ? FSCFG[8 * (38 - ix) +: 8] : 8'h00;
      else if (dev && !cfg)  rom = (ix < 18) ? SSDEV[8 * (17 - ix) +: 8] : 8'h00;
      else                   rom = (ix < 44) ? SSCFG[8 * (43 - ix) +: 8] : 8'h00;
    end
  endfunction

  // ---- register reads
  function [31:0] rreg(input [15:0] a);
    case (a)
      16'h0000: rreg = 32'h0100_0020;
      16'h0004: rreg = 32'h0300_0104;      // MaxSlots 4, MaxIntrs 1, MaxPorts 3
      16'h0008: rreg = 32'h0000_0040;
      16'h000c: rreg = 32'h0;
      16'h0010: rreg = 32'h0000_0001;      // AC64, 32-byte contexts
      16'h0014: rreg = 32'h0000_0800;
      16'h0018: rreg = 32'h0000_0600;
      16'h001c: rreg = 32'h0;
      16'h0020: rreg = {29'b0, inte, 1'b0, run};
      16'h0024: rreg = {20'b0, cnr_pending, 6'b0, pcd, eint, 1'b0, 1'b0, hch};
      16'h0028: rreg = 32'h1;
      16'h0034: rreg = dnctrl;
      16'h0038: rreg = {28'b0, crr, 1'b0, 1'b0, crcr_rcs};
      16'h003c: rreg = 32'h0;
      16'h0050: rreg = dcbaap[31:0];
      16'h0054: rreg = dcbaap[63:32];
      16'h0058: rreg = {24'b0, max_en};
      16'h0420: rreg = portsc[0];
      16'h0430: rreg = portsc[1];
      16'h0440: rreg = portsc[2];
      16'h0620: rreg = {30'b0, iman_ie_ip[1], iman_ie_ip[0]};
      16'h0624: rreg = imod;
      16'h0628: rreg = {16'b0, erstsz};
      16'h0630: rreg = erstba[31:0];
      16'h0634: rreg = erstba[63:32];
      16'h0638: rreg = {erdp[31:4], ehb, 3'b0};
      16'h063c: rreg = erdp[63:32];
      default: rreg = 32'h0;
    endcase
  endfunction

  reg rb_busy;
  reg [3:0] pi;
  reg [2:0] dbs;
  always @(posedge clk) begin
    if (!rstn) begin
      run <= 0; hch <= 1; inte <= 0; eint <= 0; pcd <= 0; cnr_pending <= 0; cnr_cnt <= 0; max_en <= 0; dcbaap <= 0; crcr_ptr <= 0;
      crcr_rcs <= 0; crr <= 0; cs_req <= 0; ca_req <= 0; dnctrl <= 0; iman_ie_ip <= 0; imod <= 32'd4000; erstsz <= 0; erstba <= 0; erdp <= 0; ehb <= 0;
      for (i = 0; i < 3; i = i + 1) begin portsc[i] <= 32'h0000_02a0; pr_cnt[i] <= 0; psc_pend[i] <= 0; end
      att_done <= 0; att_cnt <= 8'd20;
      cmd_deq <= 0; cmd_ccs <= 0; cmd_rung <= 0; slots_en <= 0; erst_ok <= 0; ev_base <= 0; ev_size <= 0; ev_off <= 0; ev_ccs <= 1; ev_trb <= 0;
      ev_pending <= 0; evret <= S_IDLE; st <= S_IDLE; ret <= S_IDLE; ctrb <= 0; ctrb_addr <= 0; code <= 0; slot_out <= 0; gap <= 0; dm_busy <= 0;
      irq_gap <= 0; irq_active <= 0; pending_irq <= 0; rb_ack <= 0; rb_rdata <= 0; dm_req <= 0; dm_we <= 0; dm_addr <= 0; dm_wdata <= 0; dm_be <= 0; irq <= 0;
      rb_busy <= 0; jb_start <= 0; jb_busy <= 0; jb_done <= 0; jb_dir <= 0; jb_ha <= 0; jb_bo <= 0; jb_len <= 0; jb_lo <= 0; jb_n <= 0;
      db_pend <= 0; nak_pend <= 0; retry_cnt <= 0; int_seq <= 0; vend_n <= 0;
      for (i = 0; i < 4; i = i + 1) begin s_st[i] <= 0; s_pidx[i] <= 0; ep_en[i] <= 0; s_dev[i] <= 0; end
      for (i = 0; i < 2; i = i + 1) begin fifo_r[i] <= 0; fifo_w[i] <= 0; end
      td_n <= 0; td_i <= 0; loops <= 0; progressed <= 0;
    end else begin
      rb_ack <= 0; jb_done <= 0;
      // ---- CNR countdown, run/stop
      if (cnr_cnt != 0) begin cnr_cnt <= cnr_cnt - 1; if (cnr_cnt == 1) cnr_pending <= 0; end
      if (run && hch) hch <= 0;
      if (!run) begin hch <= 1; crr <= 0; cmd_rung <= 0; end
      // ---- root ports: the devices appear a while after the controller leaves reset (PORTSC.PP is always set)
      if (att_cnt != 0) att_cnt <= att_cnt - 1;
      else begin
        if (PLUG1 == 1 && !att_done[0] && !portsc[0][4]) begin
          att_done[0] <= 1; portsc[0][0] <= 1; portsc[0][17] <= 1; portsc[0][8:5] <= 4'd7; psc_pend[0] <= 1; pcd <= 1;
        end
        if (PLUG3 == 3 && !att_done[2] && !portsc[2][4]) begin
          // link training brings a SuperSpeed port to U0 and enables it (4.19.1)
          att_done[2] <= 1; portsc[2][0] <= 1; portsc[2][1] <= 1; portsc[2][17] <= 1; portsc[2][21] <= 1; portsc[2][8:5] <= 4'd0; portsc[2][13:10] <= 4'd4;
          psc_pend[2] <= 1; pcd <= 1;
        end
      end
      for (i = 0; i < 3; i = i + 1) begin
        if (pr_cnt[i] != 0) begin
          pr_cnt[i] <= pr_cnt[i] - 1;
          if (pr_cnt[i] == 1) begin
            portsc[i][4] <= 0; portsc[i][1] <= 1; portsc[i][21] <= 1; portsc[i][13:10] <= (i == 2) ? 4'd4 : 4'd1; portsc[i][8:5] <= 4'd0; psc_pend[i] <= 1; pcd <= 1;
          end
        end
      end
      // ---- register bus
      if (rb_busy) begin
        rb_busy <= 0;
      end else if (rb_req) begin
        rb_busy <= 1; rb_ack <= 1;
        if (!rb_we) rb_rdata <= rreg({rb_addr[15:2], 2'b00});
        else begin
          case ({rb_addr[15:2], 2'b00})
            16'h0020: begin // USBCMD
              if (rb_wdata[1]) begin // HCRST
                run <= 0; inte <= 0; hch <= 1; cnr_pending <= 1; cnr_cnt <= 8'd20; max_en <= 0; dcbaap <= 0; crcr_ptr <= 0; crcr_rcs <= 0; crr <= 0;
                iman_ie_ip <= 0; erstsz <= 0; erstba <= 0; erdp <= 0; ehb <= 0; erst_ok <= 0; slots_en <= 0; cmd_rung <= 0; ev_pending <= 0; st <= S_IDLE;
                eint <= 0; pcd <= 0; att_cnt <= 8'd20; att_done <= 0; ev_off <= 0; ev_ccs <= 1; pending_irq <= 0; db_pend <= 0; nak_pend <= 0;
                for (i = 0; i < 3; i = i + 1) begin portsc[i] <= 32'h0000_02a0; psc_pend[i] <= 0; pr_cnt[i] <= 0; end
                for (i = 0; i < 4; i = i + 1) begin s_st[i] <= 0; ep_en[i] <= 0; end
                for (i = 0; i < 2; i = i + 1) begin fifo_r[i] <= 0; fifo_w[i] <= 0; end
              end else begin
                run <= rb_wdata[0]; inte <= rb_wdata[2];
                if (rb_wdata[0] && !run) begin cmd_deq <= crcr_ptr; cmd_ccs <= crcr_rcs; end
              end
            end
            16'h0024: begin // USBSTS: RW1C EINT, PCD (and HSE)
              if (rb_wdata[3]) eint <= 0;
              if (rb_wdata[4]) pcd <= 0;
            end
            16'h0034: dnctrl <= rb_wdata & 32'hffff;
            16'h0038: begin // CRCR low
              if (!crr) begin
                crcr_rcs <= rb_wdata[0]; crcr_ptr[31:0] <= {rb_wdata[31:6], 6'b0}; cmd_deq[31:0] <= {rb_wdata[31:6], 6'b0}; cmd_ccs <= rb_wdata[0];
              end else begin
                if (rb_wdata[1]) cs_req <= 1;
                if (rb_wdata[2]) ca_req <= 1;
              end
            end
            16'h003c: if (!crr) begin crcr_ptr[63:32] <= rb_wdata; cmd_deq[63:32] <= rb_wdata; end
            16'h0050: dcbaap[31:0] <= {rb_wdata[31:6], 6'b0};
            16'h0054: dcbaap[63:32] <= rb_wdata;
            16'h0058: max_en <= rb_wdata[7:0];
            16'h0420, 16'h0430, 16'h0440: begin
              // PORTSC: RW1C change bits; PR starts a reset of a connected port
              pi = (rb_addr[15:4] == 12'h042) ? 0 : (rb_addr[15:4] == 12'h043) ? 1 : 2;
              portsc[pi][17] <= portsc[pi][17] & ~rb_wdata[17];
              portsc[pi][18] <= portsc[pi][18] & ~rb_wdata[18];
              portsc[pi][19] <= portsc[pi][19] & ~rb_wdata[19];
              portsc[pi][20] <= portsc[pi][20] & ~rb_wdata[20];
              portsc[pi][21] <= portsc[pi][21] & ~rb_wdata[21];
              portsc[pi][22] <= portsc[pi][22] & ~rb_wdata[22];
              portsc[pi][23] <= portsc[pi][23] & ~rb_wdata[23];
              if (rb_wdata[4] && portsc[pi][0] && portsc[pi][9]) begin portsc[pi][4] <= 1; pr_cnt[pi] <= 8'd30; end
              if (rb_wdata[1] && portsc[pi][1]) begin portsc[pi][1] <= 0; portsc[pi][18] <= 1; end
            end
            16'h0620: begin iman_ie_ip[1] <= rb_wdata[1]; if (rb_wdata[0]) iman_ie_ip[0] <= 0; end
            16'h0624: imod <= rb_wdata;
            16'h0628: erstsz <= rb_wdata[15:0];
            16'h0630: begin erstba[31:0] <= {rb_wdata[31:6], 6'b0}; erst_ok <= 0; ev_off <= 0; ev_ccs <= 1; end
            16'h0634: begin erstba[63:32] <= rb_wdata; erst_ok <= 0; ev_off <= 0; ev_ccs <= 1; end
            16'h0638: begin erdp[31:0] <= {rb_wdata[31:4], 4'b0}; if (rb_wdata[3]) ehb <= 0; end
            16'h063c: erdp[63:32] <= rb_wdata;
            default: begin
              if (rb_addr[15:2] == 14'h0200) begin // doorbell 0 (0x800)
                if (rb_wdata[7:0] == 0 && run) begin cmd_rung <= 1; crr <= 1; end
              end else if (rb_addr[15:2] > 14'h0200 && rb_addr[15:2] <= 14'h0204) begin // device slot doorbells 1 .. 4
                dbs = rb_addr[4:2];
                if (run && slots_en[dbs - 1] && rb_wdata[7:0] >= 1 && rb_wdata[7:0] <= 7) db_pend[{dbs, 3'b000} + rb_wdata[2:0]] <= 1;
              end
            end
          endcase
        end
      end
      // ---- the DMA bus: one request at a time; ack ends it, then a gap cycle
      if (dm_busy && dm_ack) begin
        dm_req <= 0; dm_busy <= 0; gap <= 1;
        if (jb_busy) begin
          if (!jb_dir) for (k = 0; k < 16; k = k + 1) if (k >= jb_lo && k < jb_lo + jb_n) bm[jb_bo + k - jb_lo] <= dm_rdata[8 * k +: 8];
          jb_ha <= jb_ha + jb_n; jb_bo <= jb_bo + jb_n; jb_len <= jb_len - jb_n;
        end
      end else if (gap != 0) gap <= gap - 1;
      // ---- the job engine
      if (jb_start) begin jb_busy <= 1; end
      else if (jb_busy && !dm_busy && gap == 0 && !(dm_busy && dm_ack)) begin
        if (jb_len == 0) begin jb_busy <= 0; jb_done <= 1; end
        else begin
          jb_lo <= jb_ha[3:0]; jb_n <= (jb_len > {8'b0, 5'd16 - {1'b0, jb_ha[3:0]}}) ? (5'd16 - {1'b0, jb_ha[3:0]}) : jb_len[4:0];
          dm_req <= 1; dm_we <= jb_dir; dm_addr <= {jb_ha[31:4], 4'b0}; dm_busy <= 1;
          dm_wdata <= 0; dm_be <= 0;
          if (jb_dir) for (k = 0; k < 16; k = k + 1) begin
            if (k >= jb_ha[3:0] && k < jb_ha[3:0] + ((jb_len > {8'b0, 5'd16 - {1'b0, jb_ha[3:0]}}) ? (5'd16 - {1'b0, jb_ha[3:0]}) : jb_len[4:0])) begin
              dm_wdata[8 * k +: 8] <= bm[jb_bo + k - jb_ha[3:0]]; dm_be[k] <= 1;
            end
          end
        end
      end
      // ---- engine FSM
      case (st)
        S_IDLE: if (run && gap == 0 && !dm_busy && !jb_busy && !jb_start) begin
          if (cs_req || ca_req) begin
            cs_req <= 0; ca_req <= 0; crr <= 0; cmd_rung <= 0;
            ctrb_addr <= cmd_deq;
            cmd_event(8'd24, 8'd0, S_IDLE);
          end else if (ev_pending) begin st <= S_EVS; evret <= S_IDLE; end
          else if (psc_pend[0] || psc_pend[1] || psc_pend[2]) begin
            pi = psc_pend[0] ? 0 : psc_pend[1] ? 1 : 2;
            ev_trb <= {8'd0, 8'd0, 6'd34, 10'd0, 8'd1, 24'd0, 32'd0, 8'd1 + {4'b0, pi}, 24'd0};
            ev_trb[95:88] <= 8'd1;
            ev_trb[63:0] <= {32'd0, 8'd1 + {4'b0, pi}, 24'd0};
            psc_pend[pi] <= 0;
            ev_pending <= 1; evret <= S_IDLE; st <= S_EVS;
          end else if (cmd_rung) begin
            ctrb_addr <= cmd_deq;
            job(1'b0, cmd_deq[31:0], BM_TRB, 13'd16, S_CX);
          end else if (db_pend != 0) begin
            found = 0;
            for (i = 0; i < 40; i = i + 1) if (!found && db_pend[i]) begin found = 1; t_slot <= i / 8; t_dci <= i % 8; db_pend[i] <= 0; end
            progressed <= 0;
            st <= S_TD1;
          end else if (nak_pend != 0) begin
            retry_cnt <= retry_cnt + 1;
            if (retry_cnt == 10'd255) begin db_pend <= db_pend | nak_pend; nak_pend <= 0; end
          end
        end
        S_JW: if (jb_done) st <= ret;
        // ------------------------------------------------------------------------------------------------------------------------
        // the command ring
        // ------------------------------------------------------------------------------------------------------------------------
        S_CX: begin
          ctrb <= {bm[15], bm[14], bm[13], bm[12], bm[11], bm[10], bm[9], bm[8], bm[7], bm[6], bm[5], bm[4], bm[3], bm[2], bm[1], bm[0]};
          if (bm[12][0] != cmd_ccs) begin cmd_rung <= 0; st <= S_IDLE; end                       // ring empty: stays running (CRR = 1)
          else if (bm[13][7:2] == 6'd6) begin                                                       // Link TRB
            cmd_deq <= {r32(BM_TRB + 13'd4), r32(BM_TRB) & 32'hffff_fff0}; if (bm[13][1]) cmd_ccs <= ~cmd_ccs; st <= S_IDLE;
          end else begin
            cmd_deq <= cmd_deq + 16; code <= 8'd5; slot_out <= 0;
            c_slot <= bm[15][3:0]; c_dci <= bm[14][4:0];
            case (bm[13][7:2])
              6'd23: begin code <= 8'd1; st <= S_CDONE; end                                         // No Op Command
              6'd9: begin                                                                           // Enable Slot
                found = 0; free_slot = 0;
                for (i = 1; i <= 4; i = i + 1) if (!found && !slots_en[i-1] && i <= max_en) begin found = 1; free_slot = i; end
                if (found) begin slots_en[free_slot-1] <= 1; s_st[free_slot-1] <= 0; ep_en[free_slot-1] <= 0; slot_out <= free_slot; code <= 8'd1; end else code <= 8'd9;
                st <= S_CDONE;
              end
              6'd10: begin                                                                          // Disable Slot
                slot_out <= bm[15];
                if (bm[15] != 0 && bm[15] <= 4 && slots_en[bm[15]-1]) begin slots_en[bm[15]-1] <= 0; ep_en[bm[15]-1] <= 0; code <= 8'd1; end
                else code <= 8'd11;
                st <= S_CDONE;
              end
              6'd11: begin                                                                          // Address Device
                slot_out <= bm[15];
                if (bm[15] == 0 || bm[15] > 4 || !slots_en[bm[15]-1]) begin code <= 8'd11; st <= S_CDONE; end
                else job(1'b0, {r32(BM_TRB) & 32'hffff_ffc0}, BM_CTX, 13'd96, S_AD1);
              end
              6'd12: begin                                                                          // Configure Endpoint
                slot_out <= bm[15];
                if (bm[15] == 0 || bm[15] > 4 || !slots_en[bm[15]-1]) begin code <= 8'd11; st <= S_CDONE; end
                else if (s_st[bm[15]-1] < 2) begin code <= 8'd19; st <= S_CDONE; end
                else if (bm[13][1]) begin                                                           // Deconfigure (DC): no input context
                  if (s_st[bm[15]-1] != 3) begin code <= 8'd19; st <= S_CDONE; end
                  else begin
                    c_add <= 0; c_drop <= 32'hffff_fffc;
                    job(1'b0, dcbaap[31:0] + {bm[15], 3'b000}, BM_TRB, 13'd8, S_CE2);
                  end
                end
                else job(1'b0, {r32(BM_TRB) & 32'hffff_ffc0}, BM_CTX, 13'd288, S_CE1);
              end
              6'd13: begin                                                                          // Evaluate Context
                slot_out <= bm[15];
                if (bm[15] == 0 || bm[15] > 4 || !slots_en[bm[15]-1]) begin code <= 8'd11; st <= S_CDONE; end
                else if (s_st[bm[15]-1] == 0) begin code <= 8'd19; st <= S_CDONE; end
                else job(1'b0, {r32(BM_TRB) & 32'hffff_ffc0}, BM_CTX, 13'd96, S_EC1);
              end
              6'd14, 6'd15, 6'd16: begin                                                            // Reset / Stop Endpoint, Set TR Dequeue Pointer
                slot_out <= bm[15];
                if (bm[15] == 0 || bm[15] > 4 || !slots_en[bm[15]-1]) begin code <= 8'd11; st <= S_CDONE; end
                else if (bm[14][4:0] == 0 || bm[14][4:0] > 31) begin code <= 8'd5; st <= S_CDONE; end
                else if (bm[14][4:0] > 7 || !ep_en[bm[15]-1][bm[14][2:0]]) begin code <= 8'd12; st <= S_CDONE; end
                else job(1'b0, dcbaap[31:0] + {bm[15], 3'b000}, BM_TRB + 13'd32, 13'd8, S_EP1);
              end
              6'd17: begin                                                                          // Reset Device
                slot_out <= bm[15];
                if (bm[15] == 0 || bm[15] > 4 || !slots_en[bm[15]-1]) begin code <= 8'd11; st <= S_CDONE; end
                else if (s_st[bm[15]-1] == 0) begin code <= 8'd19; st <= S_CDONE; end
                else job(1'b0, dcbaap[31:0] + {bm[15], 3'b000}, BM_TRB + 13'd32, 13'd8, S_RD2);
              end
              default: begin code <= 8'd5; st <= S_CDONE; end                                       // TRB Error
            endcase
          end
        end
        S_CDONE: cmd_event(code, slot_out, S_IDLE);
        // ---- Address Device
        S_AD1: begin
          c_add <= r32(BM_CTX + 13'd4); c_drop <= r32(BM_CTX);
          if (r32(BM_CTX + 13'd4) != 32'd3 && r32(BM_CTX + 13'd4) != 32'd7 && r32(BM_CTX + 13'd4) != 32'd3 || r32(BM_CTX) != 0 || r32(BM_CTX + 13'd36)[23:16] == 0 || r32(BM_CTX + 13'd36)[23:16] > 3 ||
              r32(BM_CTX + 13'd68)[31:16] == 0) begin code <= 8'd17; st <= S_CDONE; end
          else if (!(r32(BM_CTX + 13'd4)[1:0] == 2'b11)) begin code <= 8'd17; st <= S_CDONE; end
          else if (!(s_st[c_slot-1] == 0 || (s_st[c_slot-1] == 1 && !ctrb[105]))) begin code <= 8'd19; st <= S_CDONE; end
          else if (!portsc[r32(BM_CTX + 13'd36)[23:16] - 1][1]) begin code <= 8'd17; st <= S_CDONE; end
          else begin
            s_pidx[c_slot-1] <= r32(BM_CTX + 13'd36)[23:16] - 1;
            job(1'b0, dcbaap[31:0] + {c_slot, 3'b000}, BM_TRB + 13'd32, 13'd8, S_AD2);
          end
        end
        S_AD2: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          if (tmp32 == 0) begin code <= 8'd17; st <= S_CDONE; end
          else begin
            s_dev[c_slot-1] <= tmp32;
            // the Output Slot Context: speed from the port, Addressed (or Default with BSR), the slot number as the device address;
            // the Output EP0 Context: Running, control type
            w32(BM_CTX + 13'd32, (r32(BM_CTX + 13'd32) & 32'hff0f_ffff) | ({28'd0, (s_pidx[c_slot-1] == 2) ? 4'd4 : 4'd1} << 20));
            w32(BM_CTX + 13'd44, ({27'd0, ctrb[105] ? 5'd1 : 5'd2} << 27) | (ctrb[105] ? 32'd0 : {24'd0, 4'd0, c_slot}));
            w32(BM_CTX + 13'd64, (r32(BM_CTX + 13'd64) & 32'hffff_fff8) | 32'd1);
            w32(BM_CTX + 13'd68, (r32(BM_CTX + 13'd68) & 32'hffff_ffc7) | (32'd4 << 3));
            s_st[c_slot-1] <= ctrb[105] ? 2'd1 : 2'd2;
            ep_en[c_slot-1] <= 8'b0000_0010;
            code <= 8'd1;
            job(1'b1, tmp32, BM_CTX + 13'd32, 13'd64, S_CDONE);
          end
        end
        // ---- Configure Endpoint
        S_CE1: begin
          c_add <= r32(BM_CTX + 13'd4); c_drop <= r32(BM_CTX);
          code <= 8'd1;
          begin : cechk
            reg bad;
            bad = (r32(BM_CTX) & 32'd3) != 0;
            for (j = 2; j < 8; j = j + 1) if (r32(BM_CTX + 13'd4)[j]) begin
              if (j % 2 == 0) begin if (!(r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd1 || r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd2 || r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd3)) bad = 1; end
              else begin if (!(r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd5 || r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd6 || r32(BM_CTX + 32 * (j + 1) + 4)[5:3] == 3'd7)) bad = 1; end
              if (r32(BM_CTX + 32 * (j + 1) + 4)[31:16] == 0) bad = 1;
            end
            if (bad) begin code <= 8'd17; st <= S_CDONE; end
            else job(1'b0, dcbaap[31:0] + {c_slot, 3'b000}, BM_TRB + 13'd32, 13'd8, S_CE2);
          end
        end
        S_CE2: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          if (tmp32 == 0) begin code <= 8'd17; st <= S_CDONE; end
          else begin s_dev[c_slot-1] <= tmp32; job(1'b0, tmp32, BM_OUT, 13'd256, S_CE3); end
        end
        S_CE3: begin
          code <= 8'd1;
          for (j = 2; j < 8; j = j + 1) begin
            if (c_drop[j]) begin
              for (k = 0; k < 32; k = k + 1) bm[BM_OUT + 32 * j + k] <= 8'd0;
              ep_en[c_slot-1][j] <= 0; db_pend[{c_slot[2:0], 3'b000} + j] <= 0; nak_pend[{c_slot[2:0], 3'b000} + j] <= 0;
            end
            if (c_add[j]) begin
              for (k = 0; k < 32; k = k + 1) bm[BM_OUT + 32 * j + k] <= bm[BM_CTX + 32 * (j + 1) + k];
              bm[BM_OUT + 32 * j] <= (bm[BM_CTX + 32 * (j + 1)] & 8'hf8) | 8'd1;
              ep_en[c_slot-1][j] <= 1;
            end
          end
          // the slot: Context Entries from the Input Slot Context when A0 is set, Configured when any endpoint remains, else Addressed
          begin : cestate
            reg [7:0] en;
            en = ep_en[c_slot-1];
            for (j = 2; j < 8; j = j + 1) begin if (c_drop[j]) en[j] = 0; if (c_add[j]) en[j] = 1; end
            w32(BM_OUT + 13'd12, ({27'd0, (en[7:2] != 0) ? 5'd3 : 5'd2} << 27) | (r32(BM_OUT + 13'd12) & 32'h0000_00ff));
            s_st[c_slot-1] <= (en[7:2] != 0) ? 2'd3 : 2'd2;
            if (c_add[0]) w32(BM_OUT, (r32(BM_OUT) & 32'h07ff_ffff) | (r32(BM_CTX + 13'd32) & 32'hf800_0000));
            if (!c_add[0] && c_drop == 32'hffff_fffc) w32(BM_OUT, (r32(BM_OUT) & 32'h07ff_ffff) | (32'd1 << 27));
          end
          job(1'b1, s_dev[c_slot-1], BM_OUT, 13'd256, S_CDONE);
        end
        // ---- Evaluate Context
        S_EC1: begin
          c_add <= r32(BM_CTX + 13'd4);
          if ((r32(BM_CTX + 13'd4) & ~32'd3) != 0) begin code <= 8'd17; st <= S_CDONE; end
          else job(1'b0, dcbaap[31:0] + {c_slot, 3'b000}, BM_TRB + 13'd32, 13'd8, S_EC2);
        end
        S_EC2: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          if (tmp32 == 0) begin code <= 8'd17; st <= S_CDONE; end
          else begin s_dev[c_slot-1] <= tmp32; job(1'b0, tmp32, BM_OUT, 13'd64, S_EC3); end
        end
        S_EC3: begin
          code <= 8'd1;
          if (c_add[0]) begin
            w32(BM_OUT + 13'd4, (r32(BM_OUT + 13'd4) & 32'hffff_0000) | (r32(BM_CTX + 13'd36) & 32'h0000_ffff));
            w32(BM_OUT + 13'd8, (r32(BM_OUT + 13'd8) & 32'h003f_ffff) | (r32(BM_CTX + 13'd40) & 32'hffc0_0000));
          end
          if (c_add[1]) w32(BM_OUT + 13'd36, (r32(BM_OUT + 13'd36) & 32'h0000_ffff) | (r32(BM_CTX + 13'd68) & 32'hffff_0000));
          job(1'b1, s_dev[c_slot-1], BM_OUT, 13'd64, S_CDONE);
        end
        // ---- Stop / Reset Endpoint, Set TR Dequeue Pointer: the endpoint context at DCI c_dci
        S_EP1: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          if (tmp32 == 0) begin code <= 8'd17; st <= S_CDONE; end
          else begin s_dev[c_slot-1] <= tmp32; job(1'b0, tmp32 + {c_dci[4:0], 5'b0}, BM_OUT, 13'd32, S_EP2); end
        end
        S_EP2: begin
          code <= 8'd1;
          case (ctrb[111:106])
            6'd15: if (r32(BM_OUT)[2:0] == 3'd1) w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd3); else code <= (r32(BM_OUT)[2:0] == 0) ? 8'd12 : 8'd19;
            6'd14: if (r32(BM_OUT)[2:0] == 3'd2) w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd3); else code <= 8'd19;
            default: begin
              if (r32(BM_OUT)[2:0] == 3'd3 || r32(BM_OUT)[2:0] == 3'd4) begin
                w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd3);
                w32(BM_OUT + 13'd8, (ctrb[31:0] & 32'hffff_fff0) | {31'd0, ctrb[0]});
                w32(BM_OUT + 13'd12, ctrb[63:32]);
              end else code <= 8'd19;
            end
          endcase
          st <= S_EP3;
        end
        S_EP3: begin
          if (code == 8'd1) job(1'b1, s_dev[c_slot-1] + {c_dci[4:0], 5'b0}, BM_OUT, 13'd32, S_CDONE);
          else st <= S_CDONE;
        end
        // ---- Reset Device: the slot goes back to Default, its endpoints (but EP0) are disabled
        S_RD2: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          if (tmp32 == 0) begin code <= 8'd17; st <= S_CDONE; end
          else begin s_dev[c_slot-1] <= tmp32; job(1'b0, tmp32, BM_OUT, 13'd256, S_RD3); end
        end
        S_RD3: begin
          code <= 8'd1;
          for (k = 64; k < 256; k = k + 1) bm[BM_OUT + k] <= 8'd0;
          w32(BM_OUT + 13'd12, 32'd1 << 27);
          w32(BM_OUT, (r32(BM_OUT) & 32'h07ff_ffff) | (32'd1 << 27));
          s_st[c_slot-1] <= 2'd1; ep_en[c_slot-1] <= 8'b0000_0010;
          for (j = 2; j < 8; j = j + 1) begin db_pend[{c_slot[2:0], 3'b000} + j] <= 0; nak_pend[{c_slot[2:0], 3'b000} + j] <= 0; end
          job(1'b1, s_dev[c_slot-1], BM_OUT, 13'd256, S_CDONE);
        end
        // ------------------------------------------------------------------------------------------------------------------------
        // the event ring: read ERST(0) once after ERSTBA was written, then write the event
        // ------------------------------------------------------------------------------------------------------------------------
        S_EVS: if (!jb_busy && gap == 0 && !dm_busy) begin
          if (!erst_ok && erstsz != 0 && erstba != 0) job(1'b0, erstba[31:0], BM_TRB, 13'd16, S_EVR);
          else if (erst_ok) st <= S_EVW;
          else begin /* no event ring yet: hold the event */ st <= S_IDLE; end
        end
        S_EVR: begin
          ev_base <= {r32(BM_TRB + 13'd4), r32(BM_TRB)}; ev_size <= r32(BM_TRB + 13'd8)[15:0]; erst_ok <= 1; ev_off <= 0; ev_ccs <= 1; st <= S_EVW;
        end
        S_EVW: begin
          w32(BM_EV, ev_trb[31:0]); w32(BM_EV + 13'd4, ev_trb[63:32]); w32(BM_EV + 13'd8, ev_trb[95:64]); w32(BM_EV + 13'd12, {ev_trb[127:97], ev_ccs});
          st <= S_EVW2;
        end
        S_EVW2: job(1'b1, ev_base[31:0] + {12'b0, ev_off, 4'b0}, BM_EV, 13'd16, S_EVD);
        S_EVD: begin
          ev_pending <= 0;
          if (ev_off + 1 >= ev_size) begin ev_off <= 0; ev_ccs <= ~ev_ccs; end else ev_off <= ev_off + 1;
          if (!ehb) begin iman_ie_ip[0] <= 1; ehb <= 1; eint <= 1; if (iman_ie_ip[1] && inte) pending_irq <= 1; end
          st <= evret;
        end
        // ------------------------------------------------------------------------------------------------------------------------
        // transfer rings
        // ------------------------------------------------------------------------------------------------------------------------
        S_TD1: begin   // the Output Device Context pointer of the slot
          if (t_slot == 0 || t_slot > 4 || !slots_en[t_slot-1] || !ep_en[t_slot-1][t_dci[2:0]]) st <= S_IDLE;
          else job(1'b0, dcbaap[31:0] + {t_slot, 3'b000}, BM_TRB + 13'd32, 13'd8, S_TD2);
        end
        S_TD2: begin
          tmp32 = r32(BM_TRB + 13'd32) & 32'hffff_ffc0;
          t_dptr <= tmp32;
          job(1'b0, tmp32 + {t_dci, 5'b0}, BM_OUT, 13'd32, S_TF);
        end
        S_TF: begin    // the endpoint context is in bm[BM_OUT]
          t_state <= r32(BM_OUT)[2:0];
          t_ep_type <= r32(BM_OUT + 13'd4)[5:3];
          t_dev <= (s_pidx[t_slot-1] == 2);
          cur_deq <= {r32(BM_OUT + 13'd12), r32(BM_OUT + 13'd8) & 32'hffff_fff0}; cur_dcs <= r32(BM_OUT + 13'd8)[0];
          td_n <= 0; loops <= 0;
          if (r32(BM_OUT)[2:0] == 3'd0 || r32(BM_OUT)[2:0] == 3'd2) st <= S_IDLE;                  // Disabled or Halted: the doorbell is ignored
          else begin
            if (r32(BM_OUT)[2:0] == 3'd3) begin t_state <= 3'd1; w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd1); end   // Stopped -> Running
            st <= S_TF1;
          end
        end
        S_TF1: job(1'b0, cur_deq[31:0], BM_TRB, 13'd16, S_TG);        // fetch the TRB at the dequeue pointer
        S_TG: begin
          if (bm[12][0] != cur_dcs) begin                                // the ring is empty (or the TD is not complete yet)
            t_res <= 2'd1; st <= (td_n == 0) ? S_TNEXT : S_TS;
            if (td_n == 0) t_res <= 2'd0;
          end else if (bm[13][7:2] == 6'd6) begin                         // Link TRB
            cur_deq <= {r32(BM_TRB + 13'd4), r32(BM_TRB) & 32'hffff_fff0}; if (bm[13][1]) cur_dcs <= ~cur_dcs;
            loops <= loops + 1; st <= (loops == 4'd8) ? S_TNEXT : S_TF1;
          end else begin
            td_trb[td_n] <= {bm[15], bm[14], bm[13], bm[12], bm[11], bm[10], bm[9], bm[8], bm[7], bm[6], bm[5], bm[4], bm[3], bm[2], bm[1], bm[0]};
            td_ad[td_n] <= cur_deq[31:0];
            td_n <= td_n + 1; cur_deq <= cur_deq + 16;
            if (t_dci == 1) begin
              if (td_n == 0 && bm[13][7:2] != 6'd2) begin t_res <= 2'd3; st <= S_TS; end          // a control TD starts with a Setup Stage TRB
              else if (bm[13][7:2] == 6'd4) st <= S_TG1;                                              // Status Stage: the TD is complete
              else if (td_n == 7) begin t_res <= 2'd3; st <= S_TS; end
              else st <= S_TF1;
            end else begin
              if (!bm[13][4] || td_n == 7) st <= S_TG1; else st <= S_TF1;                            // chained TRBs belong to the TD
            end
          end
        end
        S_TG1: begin                                                      // a complete TD: gather the OUT data
          td_i <= (t_dci == 1) ? 4'd1 : 4'd0; td_off <= 0; t_got <= 0;
          t_total <= 0;
          st <= S_TS1;
        end
        // S_TS1: gather loop; S_TDEV: the device; S_TS: scatter / finish; S_TE: events
        S_TS1: begin
          if (td_i >= td_n || (t_dci == 1 && td_trb[td_i][111:106] == 6'd4)) st <= S_TDEV;
          else begin
            // a Data / Normal TRB: its buffer is read when the transfer goes to the device (OUT); the length is counted either way
            tmp32 = td_trb[td_i][80:64];
            t_total <= t_total + tmp32[12:0];
            if (td_trb[td_i][111:106] == 6'd7 || tmp32 == 0) begin td_i <= td_i + 1; st <= S_TS1; end
            else if ((t_dci == 1 && !td_trb[0][7]) == 1'b0 && (t_dci != 1) && t_dci[0]) begin td_i <= td_i + 1; st <= S_TS1; end   // IN endpoints: nothing to gather
            else if (t_dci == 1 && td_trb[0][7]) begin td_i <= td_i + 1; st <= S_TS1; end                                           // control IN
            else begin
              td_i <= td_i + 1; td_off <= td_off + tmp32[12:0];
              job(1'b0, td_trb[td_i][31:0], BM_DATA + td_off, tmp32[12:0], S_TS1);
            end
          end
        end
        S_TDEV: begin                                                       // the device
          t_res <= 2'd0; t_got <= 0; stp <= td_trb[0][63:0];
          if (t_dci == 1) begin
            // control request (USB 2.0 9.4)
            begin : ctl
              reg [7:0] bm_, br; reg [15:0] wv, wl; reg [12:0] n; reg dv;
              bm_ = td_trb[0][7:0]; br = td_trb[0][15:8]; wv = td_trb[0][31:16]; wl = td_trb[0][63:48]; dv = t_dev;
              n = 0;
              if (bm_ == 8'h80 && br == 8'd6 && wv[15:8] == 8'd1) begin
                n = (wl < 18) ? wl[12:0] : 13'd18; for (k = 0; k < 18; k = k + 1) if (k < n) bm[BM_RESP + k] <= rom(dv, 1'b0, k[7:0]);
              end else if (bm_ == 8'h80 && br == 8'd6 && wv[15:8] == 8'd2) begin
                n = dv ? ((wl < 44) ? wl[12:0] : 13'd44) : ((wl < 39) ? wl[12:0] : 13'd39);
                for (k = 0; k < 64; k = k + 1) if (k < n) bm[BM_RESP + k] <= rom(dv, 1'b1, k[7:0]);
              end else if ((bm_ == 8'h00 && br == 8'd5) || (bm_ == 8'h00 && br == 8'd9) || (bm_ == 8'h02 && (br == 8'd1 || br == 8'd3)) || (bm_ == 8'h01 && br == 8'd11 && wv == 0)) begin
                n = 0;
              end else if (bm_ == 8'h40 && br == 8'h10 && !dv) begin
                vend_n <= wl[5:0] > 6'd32 ? 6'd32 : wl[5:0];
                for (k = 0; k < 32; k = k + 1) if (k < wl) vend[k] <= bm[BM_DATA + k];
              end else if (bm_ == 8'hc0 && br == 8'h11 && !dv) begin
                n = (wl < vend_n) ? wl[12:0] : {7'd0, vend_n};
                for (k = 0; k < 32; k = k + 1) if (k < n) bm[BM_RESP + k] <= vend[k];
              end else t_res <= 2'd2;                                                                 // anything else: STALL
              t_got <= n;
            end
          end else if (!t_dci[0]) begin
            // bulk OUT (endpoint 1): into the loopback FIFO
            if (t_dci == 2) begin
              for (k = 0; k < 2048; k = k + 1) if (k < t_total) fifo[{t_dev, 12'b0} + fifo_w[t_dev] + k] <= bm[BM_DATA + k];
              fifo_w[t_dev] <= fifo_w[t_dev] + t_total;
            end
          end else begin
            // IN: endpoint 1 pops the FIFO (NAK when it is empty), endpoint 2 of the full-speed device returns 8 bytes
            if (t_dci == 3) begin
              if (fifo_w[t_dev] == fifo_r[t_dev]) t_res <= 2'd1;
              else begin
                acc = fifo_w[t_dev] - fifo_r[t_dev];
                if (acc > t_total) acc = t_total;
                if (acc > 2048) acc = 2048;
                for (k = 0; k < 2048; k = k + 1) if (k < acc) bm[BM_RESP + k] <= fifo[{t_dev, 12'b0} + fifo_r[t_dev] + k];
                fifo_r[t_dev] <= fifo_r[t_dev] + acc;
                if (fifo_r[t_dev] + acc == fifo_w[t_dev]) begin fifo_r[t_dev] <= 0; fifo_w[t_dev] <= 0; end
                t_got <= acc;
              end
            end else if (t_dci == 5 && !t_dev) begin
              for (k = 0; k < 8; k = k + 1) bm[BM_RESP + k] <= int_seq + k[7:0];
              t_got <= 13'd8;
            end else t_res <= 2'd2;
          end
          td_i <= (t_dci == 1) ? 4'd1 : 4'd0; td_off <= 0;
          st <= S_TS;
        end
        S_TS: begin   // scatter the IN data over the Data / Normal TRBs, decide the event
          if (t_res == 2'd0 && td_i < td_n && t_got > 0 && td_off < t_got && ((t_dci == 1 && td_trb[0][7]) || (t_dci != 1 && t_dci[0])) &&
              td_trb[td_i][111:106] != 6'd4 && td_trb[td_i][111:106] != 6'd7) begin
            tmp32 = td_trb[td_i][80:64];
            td_i <= td_i + 1;
            if (tmp32 == 0) st <= S_TS;
            else begin
              // the number of bytes this TRB receives
              acc = (t_got - td_off > tmp32[12:0]) ? tmp32[12:0] : (t_got - td_off);
              td_off <= td_off + acc;
              ended <= td_i;
              job(1'b1, td_trb[td_i][31:0], BM_RESP + td_off, acc, S_TS);
            end
          end else st <= S_TE;
        end
        S_TE: begin   // the event of the TD and the endpoint state; nothing else happens once the TD is judged
          t_ev <= 0; t_ev_code <= 8'd1; t_ev_res <= 0; t_ev_i <= td_n - 1;
          progressed <= progressed;
          if (t_res == 2'd1) begin
            // NAK or an incomplete TD: nothing moves, the TD is tried again later
            nak_pend[{t_slot[2:0], 3'b000} + t_dci[2:0]] <= 1; st <= S_IDLE;
          end else if (t_res == 2'd2) begin
            t_ev <= 1; t_ev_code <= 8'd6; t_ev_res <= td_trb[(t_dci == 1) ? ((td_n > 2) ? 1 : 0) : 0][80:64];
            t_ev_i <= (t_dci == 1) ? ((td_n > 2) ? 4'd1 : 4'd0) : 4'd0;
            w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd2);                                       // Halted; the dequeue pointer stays at the TD
            t_state <= 3'd2;
            st <= S_TE2;
          end else if (t_res == 2'd3) begin
            t_ev <= 1; t_ev_code <= 8'd5; t_ev_i <= td_n - 1;
            w32(BM_OUT, (r32(BM_OUT) & 32'hffff_fff8) | 32'd4);                                       // Error
            t_state <= 3'd4;
            st <= S_TE2;
          end else begin
            // a completed TD: the dequeue pointer moves behind it
            w32(BM_OUT + 13'd8, (cur_deq[31:0] & 32'hffff_fff0) | {31'd0, cur_dcs});
            w32(BM_OUT + 13'd12, cur_deq[63:32]);
            progressed <= 1;
            if (t_dci == 1) begin
              if (td_trb[td_n - 1][5]) begin t_ev <= 1; t_ev_i <= td_n - 1; end                         // the Status Stage with IOC
            end else if (!t_dci[0]) begin
              if (td_trb[td_n - 1][5]) begin t_ev <= 1; t_ev_i <= td_n - 1; end
            end else begin
              if (t_got < t_total) begin
                // short packet (4.10.1.1): the event is on the TRB where the data ended if it has ISP, else on the last TRB if it has IOC
                begin : sh
                  reg [12:0] used; reg [3:0] e; reg [12:0] c;
                  used = 0; e = 0; c = 0;
                  for (j = 0; j < 8; j = j + 1) if (j < td_n) begin
                    if (c < t_got) begin e = j; used = c; end
                    c = c + td_trb[j][80:64];
                  end
                  if (td_trb[e][2]) begin t_ev <= 1; t_ev_i <= e; t_ev_code <= 8'd13; t_ev_res <= td_trb[e][80:64] - (t_got - used); end
                  else if (td_trb[td_n - 1][5]) begin t_ev <= 1; t_ev_i <= td_n - 1; t_ev_code <= 8'd13; t_ev_res <= t_total - t_got; end
                end
              end else if (td_trb[td_n - 1][5]) begin t_ev <= 1; t_ev_i <= td_n - 1; end
            end
            if (t_dci == 5 && !t_dev) int_seq <= int_seq + 1;
            st <= S_TE2;
          end
        end
        S_TE2: begin   // write the endpoint context back, then the event
          job(1'b1, t_dptr + {t_dci, 5'b0}, BM_OUT, 13'd32, S_TE3);
        end
        S_TE3: begin
          if (t_ev) begin
            ev_trb <= {t_slot, 4'd0, t_dci, 8'd0, 6'd32, 10'd0, t_ev_code, t_ev_res, td_ad[t_ev_i]};
            ev_trb[127:120] <= {4'd0, t_slot}; ev_trb[119:112] <= {3'd0, 1'b0, t_dci}; ev_trb[111:106] <= 6'd32; ev_trb[105:96] <= 10'd0;
            ev_trb[95:88] <= t_ev_code; ev_trb[87:64] <= t_ev_res; ev_trb[63:0] <= {32'd0, td_ad[t_ev_i]};
            ev_pending <= 1; evret <= (t_res == 2'd0) ? S_TNEXT : S_IDLE; st <= S_EVS;
          end else st <= (t_res == 2'd0) ? S_TNEXT : S_IDLE;
        end
        S_TNEXT: begin   // the next TD of the ring
          td_n <= 0; loops <= 0;
          if (t_res == 2'd0 && progressed) begin t_res <= 2'd0; progressed <= 0; st <= S_TF1; end
          else st <= S_IDLE;
        end
        default: st <= S_IDLE;
      endcase
      // ---- MSI request: level until the shell's ack, then a gap
      if (irq_active && irq_ack) begin irq_active <= 0; irq_gap <= 3; end
      else if (irq_gap != 0) irq_gap <= irq_gap - 1;
      else if (!irq_active && pending_irq) begin irq_active <= 1; pending_irq <= 0; end
      irq <= irq_active;
    end
  end
endmodule
