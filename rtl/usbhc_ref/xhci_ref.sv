// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// SV reference xHCI controller (xHCI 2.0), independent of the Rust model (crates/usbhc), behind the simple register bus and 16-byte DMA bus
// of rtl/usbhc_ref/axi_adapt.sv (same ports as the foreign module `xhci_user`). Register map and layout are those of the Rust model
// (CAPLENGTH 0x20, ports at 0x420, runtime registers at 0x600, doorbells at 0x800, no extended capabilities).
//
// Implemented (the "command" subset): the capability / operational / runtime registers with HCRST, Run/Stop, CNR, USBSTS write-1-to-clear
// bits, CRCR (pointer, RCS, CS, CA, CRR), DCBAAP, CONFIG, the interrupter (IMAN, IMOD, ERSTSZ, ERSTBA, ERDP with EHB), the command ring
// (No Op, Enable Slot, Disable Slot; every other command answers TRB Error), Link TRBs, the event ring with the Event Ring Segment Table
// (one segment is used: ERST(0)) and its cycle state, Command Completion Events, Command Ring Stopped events, MSI vector 0, and two root
// ports (port 1 has a full-speed device that appears 40 clocks after reset; PORTSC change bits and Port Status Change Events).
// NOT implemented (the Rust model has them): contexts and slots beyond Enable / Disable, transfer rings, endpoints, USB 3 ports, extended
// capabilities, interrupt moderation timing, Event Ring Full. The host program runs the matching driver session (`+USBHC_SCEN=cmd`).
module xhci_ref (
  input  wire         clk, input wire rstn,
  input  wire         rb_req, input wire rb_we, input wire [15:0] rb_addr, input wire [31:0] rb_wdata, input wire [3:0] rb_be,
  output reg          rb_ack, output reg [31:0] rb_rdata,
  output reg          dm_req, output reg dm_we, output reg [31:0] dm_addr, output reg [127:0] dm_wdata, output reg [15:0] dm_be,
  input  wire         dm_ack, input wire [127:0] dm_rdata,
  output reg          irq, input wire irq_ack
);
  // ---- registers
  reg        run, hch, inte, hse_en, eint, pcd, cnr_pending;
  reg [7:0]  cnr_cnt;
  reg [7:0]  max_en;
  reg [63:0] dcbaap;
  reg [63:0] crcr_ptr;    // the command ring dequeue pointer (CRCR pointer bits, 64-byte aligned when written)
  reg        crcr_rcs, crr, cs_req, ca_req;
  reg [31:0] dnctrl;
  reg [15:0] iman_ie_ip; // bit0 IP, bit1 IE
  reg [31:0] imod;
  reg [15:0] erstsz;
  reg [63:0] erstba, erdp;
  reg        ehb;
  // ports
  reg [31:0] portsc [0:1];
  reg [7:0]  pr_cnt [0:1];
  reg [7:0]  att_cnt;
  reg        psc_pend [0:1];
  // command engine
  reg [63:0] cmd_deq;
  reg        cmd_ccs, cmd_rung;
  reg [7:0]  slots_en;    // bitmap of enabled slots 1..8
  // event ring
  reg        erst_ok;
  reg [63:0] ev_base;
  reg [15:0] ev_size;
  reg [15:0] ev_off;
  reg        ev_ccs;
  reg [127:0] ev_trb;
  reg        ev_pending;       // an event is waiting to be written
  reg        ev_is_psc;
  // FSM
  localparam S_IDLE = 0, S_CFETCH = 1, S_CWAIT = 2, S_EXEC = 3, S_ERST = 4, S_ERSTWAIT = 5, S_EVWR = 6, S_EVWAIT = 7, S_GAP = 8, S_STOPEV = 9;
  reg [3:0]  st, ret;
  reg [127:0] ctrb;
  reg [63:0]  ctrb_addr;
  reg [7:0]  code, slot_out;
  reg [7:0]  gap;
  reg        dm_busy;
  reg [2:0]  irq_gap;
  reg        irq_active;
  reg        pending_irq;

  wire [63:0] link_ptr = ctrb[63:0];
  wire [5:0]  ctype    = ctrb[111:106];
  wire        ccyc     = ctrb[96];
  wire [7:0]  cslot    = ctrb[127:120];
  integer i;
  reg [7:0] free_slot;
  reg found;

  // register reads
  function [31:0] rreg(input [15:0] a);
    case (a)
      16'h0000: rreg = 32'h0100_0020;
      16'h0004: rreg = 32'h0200_0108;
      16'h0008: rreg = 32'h0000_0040;
      16'h000c: rreg = 32'h0;
      16'h0010: rreg = 32'h0000_0001;
      16'h0014: rreg = 32'h0000_0800;
      16'h0018: rreg = 32'h0000_0600;
      16'h001c: rreg = 32'h0;
      16'h0020: rreg = {29'b0, inte, 1'b0, run};   // USBCMD: R/S, INTE
      16'h0024: rreg = {20'b0, cnr_pending, 6'b0, pcd, eint, 1'b0, 1'b0, hch};   // USBSTS: CNR, PCD, EINT, HCH
      16'h0028: rreg = 32'h1;
      16'h0034: rreg = dnctrl;
      16'h0038: rreg = {28'b0, crr, 1'b0, 1'b0, crcr_rcs};
      16'h003c: rreg = 32'h0;
      16'h0050: rreg = dcbaap[31:0];
      16'h0054: rreg = dcbaap[63:32];
      16'h0058: rreg = {24'b0, max_en};
      16'h0420: rreg = portsc[0];
      16'h0430: rreg = portsc[1];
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

  // an event is produced: remember it and let the FSM write it
  task automatic post_event(input [127:0] t, input psc);
    begin
      ev_trb <= t; ev_pending <= 1; ev_is_psc <= psc;
    end
  endtask

  reg rb_busy;
  always @(posedge clk) begin
    if (!rstn) begin
      run <= 0; hch <= 1; inte <= 0; hse_en <= 0; eint <= 0; pcd <= 0; cnr_pending <= 0; cnr_cnt <= 0; max_en <= 0; dcbaap <= 0; crcr_ptr <= 0;
      crcr_rcs <= 0; crr <= 0; cs_req <= 0; ca_req <= 0; dnctrl <= 0; iman_ie_ip <= 0; imod <= 32'd4000; erstsz <= 0; erstba <= 0; erdp <= 0; ehb <= 0;
      portsc[0] <= 32'h0000_02a0; portsc[1] <= 32'h0000_02a0; pr_cnt[0] <= 0; pr_cnt[1] <= 0; att_cnt <= 8'd20; psc_pend[0] <= 0; psc_pend[1] <= 0;
      cmd_deq <= 0; cmd_ccs <= 0; cmd_rung <= 0; slots_en <= 0; erst_ok <= 0; ev_base <= 0; ev_size <= 0; ev_off <= 0; ev_ccs <= 1; ev_trb <= 0;
      ev_pending <= 0; ev_is_psc <= 0; st <= S_IDLE; ret <= S_IDLE; ctrb <= 0; ctrb_addr <= 0; code <= 0; slot_out <= 0; gap <= 0; dm_busy <= 0;
      irq_gap <= 0; irq_active <= 0; pending_irq <= 0; rb_ack <= 0; rb_rdata <= 0; dm_req <= 0; dm_we <= 0; dm_addr <= 0; dm_wdata <= 0; dm_be <= 0; irq <= 0;
      rb_busy <= 0;
    end else begin
      rb_ack <= 0;
      // ---- CNR countdown, run/stop
      if (cnr_cnt != 0) begin cnr_cnt <= cnr_cnt - 1; if (cnr_cnt == 1) cnr_pending <= 0; end
      if (run && hch) hch <= 0;
      if (!run) begin hch <= 1; crr <= 0; cmd_rung <= 0; end
      // ---- root port 1: the device appears a while after the controller leaves reset (PORTSC.PP is always set)
      if (att_cnt != 0) att_cnt <= att_cnt - 1;
      else if (!portsc[0][0] && !portsc[0][4]) begin
        portsc[0][0] <= 1; portsc[0][17] <= 1; portsc[0][8:5] <= 4'd7; psc_pend[0] <= 1; pcd <= 1;
      end
      for (i = 0; i < 2; i = i + 1) begin
        if (pr_cnt[i] != 0) begin
          pr_cnt[i] <= pr_cnt[i] - 1;
          if (pr_cnt[i] == 1) begin
            portsc[i][4] <= 0; portsc[i][1] <= 1; portsc[i][21] <= 1; portsc[i][13:10] <= 4'd1; portsc[i][8:5] <= 4'd0; psc_pend[i] <= 1; pcd <= 1;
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
                eint <= 0; pcd <= 0; portsc[0] <= 32'h0000_02a0; portsc[1] <= 32'h0000_02a0; att_cnt <= 8'd20; ev_off <= 0; ev_ccs <= 1; pending_irq <= 0;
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
            16'h0420, 16'h0430: begin
              // PORTSC: RW1C change bits; PR starts a reset of a connected port
              i = (rb_addr[15:2] == 14'h010c) ? 1 : 0;
              portsc[i][17] <= portsc[i][17] & ~rb_wdata[17];
              portsc[i][18] <= portsc[i][18] & ~rb_wdata[18];
              portsc[i][19] <= portsc[i][19] & ~rb_wdata[19];
              portsc[i][20] <= portsc[i][20] & ~rb_wdata[20];
              portsc[i][21] <= portsc[i][21] & ~rb_wdata[21];
              portsc[i][22] <= portsc[i][22] & ~rb_wdata[22];
              portsc[i][23] <= portsc[i][23] & ~rb_wdata[23];
              if (rb_wdata[4] && portsc[i][0] && portsc[i][9]) begin portsc[i][4] <= 1; pr_cnt[i] <= 8'd30; end
              if (rb_wdata[1] && portsc[i][1]) begin portsc[i][1] <= 0; portsc[i][18] <= 1; end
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
              end
            end
          endcase
        end
      end
      // ---- the DMA bus: one request at a time; ack ends it, then a gap cycle
      // (the FSM below starts a request by setting dm_busy and the dm_* regs)
      if (dm_busy && dm_ack) begin dm_req <= 0; dm_busy <= 0; gap <= 1; end
      else if (gap != 0) gap <= gap - 1;
      // ---- engine FSM
      case (st)
        S_IDLE: if (run && gap == 0 && !dm_busy) begin
          if (cs_req || ca_req) begin
            cs_req <= 0; ca_req <= 0; crr <= 0; cmd_rung <= 0;
            ev_trb <= {8'd0, 8'd0, 6'd33, 10'd0, 8'd24, 24'd0, cmd_deq}; // Command Ring Stopped: slot 0, code 24
            ev_trb[95:88] <= 8'd24;
            ev_pending <= 1; ev_is_psc <= 0;
            st <= S_ERST;
          end else if (ev_pending) st <= S_ERST;
          else if (psc_pend[0] || psc_pend[1]) begin
            ev_trb <= {8'd0, 8'd0, 6'd34, 10'd0, 8'd1, 24'd0, (psc_pend[0] ? 32'h0100_0000 : 32'h0200_0000), 32'd0};
            ev_trb[95:88] <= 8'd1;
            ev_trb[63:0] <= {32'd0, (psc_pend[0] ? 8'd1 : 8'd2), 24'd0};
            if (psc_pend[0]) psc_pend[0] <= 0; else psc_pend[1] <= 0;
            ev_pending <= 1; ev_is_psc <= 1; st <= S_ERST;
          end else if (cmd_rung) begin
            dm_req <= 1; dm_we <= 0; dm_addr <= cmd_deq[31:0]; dm_busy <= 1; ctrb_addr <= cmd_deq; st <= S_CWAIT;
          end
        end
        S_CWAIT: if (dm_busy && dm_ack) begin ctrb <= dm_rdata; st <= S_EXEC; end
        S_EXEC: begin
          if (ctrb[96] != cmd_ccs) begin cmd_rung <= 0; st <= S_IDLE; end            // ring empty: stays running (CRR = 1)
          else if (ctrb[111:106] == 6'd6) begin                                       // Link TRB
            cmd_deq <= {ctrb[63:4], 4'b0}; if (ctrb[97]) cmd_ccs <= ~cmd_ccs; st <= S_IDLE;
          end else begin
            cmd_deq <= cmd_deq + 16; code <= 8'd5; slot_out <= 0;
            case (ctrb[111:106])
              6'd23: code <= 8'd1;                                                    // No Op Command
              6'd9: begin                                                             // Enable Slot
                found = 0; free_slot = 0;
                for (i = 1; i <= 8; i = i + 1) if (!found && !slots_en[i-1] && i <= max_en) begin found = 1; free_slot = i; end
                if (found) begin slots_en[free_slot-1] <= 1; slot_out <= free_slot; code <= 8'd1; end else code <= 8'd9;
              end
              6'd10: begin                                                            // Disable Slot
                slot_out <= ctrb[127:120];
                if (ctrb[127:120] != 0 && ctrb[127:120] <= 8 && slots_en[ctrb[127:120]-1]) begin slots_en[ctrb[127:120]-1] <= 0; code <= 8'd1; end
                else code <= 8'd11;
              end
              default: code <= 8'd5;                                                  // TRB Error
            endcase
            st <= S_STOPEV;
          end
        end
        S_STOPEV: begin
          // build the Command Completion Event TRB (6.4.2.2)
          ev_trb <= {slot_out, 8'd0, 6'd33, 10'd0, code, 24'd0, ctrb_addr};
          ev_trb[111:106] <= 6'd33; ev_trb[127:120] <= slot_out; ev_trb[119:112] <= 8'd0;
          ev_pending <= 1; ev_is_psc <= 0; st <= S_ERST;
        end
        // ---- the event ring: read ERST(0) once after ERSTBA was written, then write the event
        S_ERST: if (!dm_busy && gap == 0) begin
          if (!erst_ok && erstsz != 0 && erstba != 0) begin
            dm_req <= 1; dm_we <= 0; dm_addr <= erstba[31:0]; dm_busy <= 1; st <= S_ERSTWAIT;
          end else if (erst_ok) st <= S_EVWR;
          else begin /* no event ring yet: hold the event */ st <= S_IDLE; ev_pending <= ev_pending; end
        end
        S_ERSTWAIT: if (dm_busy && dm_ack) begin
          ev_base <= dm_rdata[63:0]; ev_size <= dm_rdata[79:64]; erst_ok <= 1; ev_off <= 0; ev_ccs <= 1; st <= S_EVWR;
        end
        S_EVWR: if (!dm_busy && gap == 0) begin
          dm_req <= 1; dm_we <= 1; dm_addr <= ev_base[31:0] + {12'b0, ev_off, 4'b0};
          dm_wdata <= {ev_trb[127:97], ev_ccs, ev_trb[95:0]}; dm_be <= 16'hffff; dm_busy <= 1; st <= S_EVWAIT;
        end
        S_EVWAIT: if (dm_busy && dm_ack) begin
          ev_pending <= 0;
          if (ev_off + 1 >= ev_size) begin ev_off <= 0; ev_ccs <= ~ev_ccs; end else ev_off <= ev_off + 1;
          // interrupt: IP, EINT, MSI if IE and INTE (interrupt moderation is not modelled)
          if (!ehb) begin iman_ie_ip[0] <= 1; ehb <= 1; eint <= 1; if (iman_ie_ip[1] && inte) pending_irq <= 1; end
          st <= S_IDLE;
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
