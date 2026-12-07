// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// gts_ref: reference endpoint for the Intel GTS AXI Streaming IP for PCI Express user interface (docs/ref/intel_gts_ports.md, rules docs/ref/intel_gts_rules.md), inline header
// mode. Written from the guide's port and rule tables (Intel/Altera 813754, 2026.08.14); no vendor model, example design or IP file was used.
//
// The device (BAR0 RAM, the register window at 0xF000, DMA engine, completion generator, MSI / MSI-X, FLR) is `ptile_ref` with one 256-bit segment (rtl/ptile_ref: the same
// register map, so the same host programs run); this module is the AXI4-Stream side around it, store and forward:
//  * RX: a received TLP is collected from its beats (header = the first 32 bytes, Tbl 23; payload from byte 32) and replayed to the device as one 256-bit segment per cycle;
//  * TX: the device's TLP (the Avalon header bus DW0 at [127:96], data 8 DWs per cycle, the length from its Length field) is queued as a byte stream (the 32-byte header, the payload)
//    and sent as beats of ABYTES bytes, tkeep contiguous, tlast on the last beat; a TLP always starts a beat;
//  * configuration: the device needs the Command, Device Control, Link Control, MSI and MSI-X fields: they are READ through the AXI4-Lite CSR responder (PF 0 configuration space
//    at 0x8_0000, Tbl 89 / 90: MSI at 0x50, PCI Express capability at 0x70, MSI-X at 0xB0) and presented to the device as the tl_cfg values it expects;
//  * FLR: the one-cycle `flrrcvd` pulse becomes the level the device holds until it completes; its completion pulse becomes one `flrcmpl` transfer.
`timescale 1ps/1ps

module gts_ref #(
  parameter integer ABYTES = 64,
  parameter integer MSIX_NV = 16,
  parameter integer MSIX_TBL_OFF = 32'hE000,
  parameter integer MSIX_PBA_OFF = 32'hF800
) (
  input  wire clk,
  input  wire reset_status_n,
  input  wire link_up,
  // AXI4-Stream RX (from the IP)
  input  wire                 rx_tvalid,
  output reg                  rx_tready,
  input  wire [ABYTES*8-1:0]  rx_tdata,
  input  wire [ABYTES-1:0]    rx_tkeep,
  input  wire                 rx_tlast,
  // AXI4-Stream TX (to the IP)
  output reg                  tx_tvalid,
  input  wire                 tx_tready,
  output reg  [ABYTES*8-1:0]  tx_tdata,
  output reg  [ABYTES-1:0]    tx_tkeep,
  output reg                  tx_tlast,
  // AXI4-Lite CSR master (to the IP's responder)
  output reg         csr_awvalid, input wire csr_awready, output reg [19:0] csr_awaddr,
  output reg         csr_wvalid,  input wire csr_wready,  output reg [31:0] csr_wdata, output reg [3:0] csr_wstrb,
  input  wire        csr_bvalid,  output reg csr_bready,  input wire [1:0] csr_bresp,
  output reg         csr_arvalid, input wire csr_arready, output reg [19:0] csr_araddr,
  input  wire        csr_rvalid,  output reg csr_rready,  input wire [31:0] csr_rdata, input wire [1:0] csr_rresp,
  // control shadow (guide 6.6): the Command / Device Control / MSI / MSI-X enable fields, as they change
  input  wire         shadow_tvalid,
  input  wire [39:0]  shadow_tdata,
  // function level reset
  input  wire         flrrcvd_tvalid,
  input  wire [21:0]  flrrcvd_tdata,
  output reg          flrcmpl_tvalid,
  output reg  [21:0]  flrcmpl_tdata,
  input  wire         flrcmpl_tready
);
  wire rst = ~reset_status_n | ~link_up;

  // fault injection for the checker tests (+GTS_FAULT=<n>, tools/gts/faults.py): 101 a hole in tkeep of a last beat, 102 a header cut short, 103 four bytes too many, 104 a reserved
  // header bit set, 105 a Prefix without Prefix Present, 106 a beat withdrawn before tready, 107 the FLR completion held for two cycles, 108 the FLR completion names another PF,
  // 109 the CSR read address changes before arready; 0 = a correct application. Each fires once, in the first TLP / transfer it applies to.
  integer GFAULT, gfdone;
  initial begin
    if (!$value$plusargs("GTS_FAULT=%d", GFAULT)) GFAULT = 0;
    gfdone = 0;
  end

  // ------------------------------------------------------------------ the device (one 256-bit segment of Avalon-ST)
  reg  [255:0] d_rx_data;   reg [127:0] d_rx_hdr;  reg d_rx_sop, d_rx_eop, d_rx_valid;  reg [2:0] d_rx_empty, d_rx_bar;
  wire         d_rx_ready;
  wire [255:0] d_tx_data;   wire [127:0] d_tx_hdr; wire [31:0] d_tx_prfx;  wire d_tx_sop, d_tx_eop, d_tx_valid, d_tx_err;
  reg          d_tx_ready;
  reg  [15:0]  d_cfg_ctl;   reg [4:0] d_cfg_add;
  wire [7:0]   d_app_int;
  reg  [7:0]   d_flr_rcvd;  wire [7:0] d_flr_completed;

  ptile_ref #(.NSEG(1), .MSIX_NV(MSIX_NV), .MSIX_TBL_OFF(MSIX_TBL_OFF), .MSIX_PBA_OFF(MSIX_PBA_OFF)) dev (
    .clk(clk), .reset_status_n(reset_status_n), .link_up(link_up),
    .rx_st_data(d_rx_data), .rx_st_hdr(d_rx_hdr), .rx_st_sop(d_rx_sop), .rx_st_eop(d_rx_eop), .rx_st_valid(d_rx_valid),
    .rx_st_empty(d_rx_empty), .rx_st_bar_range(d_rx_bar), .rx_st_ready(d_rx_ready),
    .tx_st_data(d_tx_data), .tx_st_hdr(d_tx_hdr), .tx_st_tlp_prfx(d_tx_prfx), .tx_st_sop(d_tx_sop), .tx_st_eop(d_tx_eop),
    .tx_st_valid(d_tx_valid), .tx_st_err(d_tx_err), .tx_st_ready(d_tx_ready),
    .tl_cfg_ctl(d_cfg_ctl), .tl_cfg_add(d_cfg_add), .tl_cfg_func(3'd0),
    .app_int(d_app_int), .flr_rcvd_pf(d_flr_rcvd), .flr_completed_pf(d_flr_completed));

  // ------------------------------------------------------------------ RX: beats -> one TLP buffer -> segments
  reg [7:0]  rxb [0:2175];
  integer    rxn, rpos, rpay, rem, nd, ones, k, rx_state;     // rx_state 0: collect, 1: replay
  integer    sweeps, need;    // complete reads of the configuration registers (below); a posted write is replayed to the device only after two more sweeps, so that the Command /
                              // Device Control / MSI values it may depend on are current (the guide's CSR interface is a read port, the device wants a level)

  always @(posedge clk) begin
    if (rst) begin
      rxn = 0; rpos = 0; rpay = 0; rx_state = 0; need = 0; rx_tready <= 1'b0;
      d_rx_valid <= 1'b0; d_rx_sop <= 1'b0; d_rx_eop <= 1'b0; d_rx_data <= 256'h0; d_rx_hdr <= 128'h0; d_rx_empty <= 3'd0; d_rx_bar <= 3'd0;
    end else begin
      d_rx_valid <= 1'b0; d_rx_sop <= 1'b0; d_rx_eop <= 1'b0;
      if (rx_state == 0) begin
        rx_tready <= 1'b1;
        if (rx_tvalid && rx_tready) begin
          ones = 0;
          for (k = 0; k < ABYTES; k = k + 1) if (rx_tkeep[k]) begin rxb[rxn + k] = rx_tdata[8*k +: 8]; ones = ones + 1; end
          rxn = rxn + ones;
          if (rx_tlast) begin rpay = rxn - 32; rpos = 0; rx_state = 1; rx_tready <= 1'b0; need = (rxb[3][6] && !rxb[3][7] && rxb[3][4:0] == 5'd0) ? sweeps + 2 : 0; end
        end
      end else begin
        rx_tready <= 1'b0;
        if (d_rx_ready && sweeps >= need) begin
          d_rx_valid <= 1'b1;
          rem = rpay - rpos;
          if (rpos == 0) begin
            d_rx_sop <= 1'b1;
            d_rx_hdr <= {rxb[3], rxb[2], rxb[1], rxb[0], rxb[7], rxb[6], rxb[5], rxb[4], rxb[11], rxb[10], rxb[9], rxb[8], rxb[15], rxb[14], rxb[13], rxb[12]};
            d_rx_bar <= {rxb[22][2:0], rxb[21][7]} & 3'b111;
          end
          for (k = 0; k < 32; k = k + 1) d_rx_data[8*k +: 8] <= (k < rem) ? rxb[32 + rpos + k] : 8'h00;
          if (rem <= 0) begin
            d_rx_eop <= 1'b1; d_rx_empty <= 3'd7; rx_state = 0; rxn = 0; rx_tready <= 1'b1;
          end else if (rem <= 32) begin
            nd = (rem + 3) / 4;
            d_rx_eop <= 1'b1; d_rx_empty <= 3'(8 - nd); rx_state = 0; rxn = 0; rx_tready <= 1'b1;
          end else rpos = rpos + 32;
        end
      end
    end
  end

  // ------------------------------------------------------------------ TX: segments -> TLP queue -> beats
  localparam QN = 8;
  reg [7:0]  tq [0:QN*1056-1];
  integer    tql [0:QN-1];
  integer    qw, qr, qcnt, tn, tdw, sbeat, j, sb_n, sb_i, tdone, gi;

  always @(posedge clk) begin
    if (rst) begin
      qw = 0; qr = 0; qcnt = 0; tn = 0; tdw = 0; sbeat = 0;
      tx_tvalid <= 1'b0; tx_tlast <= 1'b0; tx_tkeep <= {ABYTES{1'b0}}; tx_tdata <= {ABYTES*8{1'b0}};
      d_tx_ready <= 1'b0;
    end else begin
      d_tx_ready <= (qcnt <= QN - 4);
      // the beat that was transferred at this edge
      if (tx_tvalid && tx_tready) begin
        if (tx_tlast) begin qr = (qr + 1) % QN; qcnt = qcnt - 1; sbeat = 0; end else sbeat = sbeat + ABYTES;
        tx_tvalid <= 1'b0;
      end
      // collect the device's segments
      if (d_tx_valid) begin
        if (d_tx_sop) begin
          for (j = 0; j < 32; j = j + 1) tq[qw*1056 + j] = 8'h00;
          for (j = 0; j < 4; j = j + 1) begin
            tq[qw*1056 + 4*j + 0] = d_tx_hdr[32*(3-j) +: 8];
            tq[qw*1056 + 4*j + 1] = d_tx_hdr[32*(3-j) + 8 +: 8];
            tq[qw*1056 + 4*j + 2] = d_tx_hdr[32*(3-j) + 16 +: 8];
            tq[qw*1056 + 4*j + 3] = d_tx_hdr[32*(3-j) + 24 +: 8];
          end
          // the requester / completer ID field of DW1 is the IP's to fill (Tbl 23 note); the function goes into the side fields: PF [162:160], VF [173:163], VF Active [174]
          tq[qw*1056 + 6] = 8'h00; tq[qw*1056 + 7] = 8'h00;
          tq[qw*1056 + 20] = {d_tx_hdr[88:84], d_tx_hdr[82:80]};
          tq[qw*1056 + 21] = {1'b0, d_tx_hdr[83], d_tx_hdr[94:89]};
          tn = 32;
          tdw = (d_tx_hdr[126] ? ((d_tx_hdr[105:96] == 10'd0) ? 1024 : {22'd0, d_tx_hdr[105:96]}) : 0) * 4;
        end
        if (tdw > 0) begin
          tdone = tn - 32;
          for (j = 0; j < 32; j = j + 1) if (tdone + j < tdw) tq[qw*1056 + tn + j] = d_tx_data[8*j +: 8];
          tn = tn + ((tdw - tdone > 32) ? 32 : (tdw - tdone));
        end
        if (d_tx_eop) begin tql[qw] = tn; qw = (qw + 1) % QN; qcnt = qcnt + 1; end
      end
      // fault 106: the first beat that is not accepted is withdrawn
      if (GFAULT == 106 && gfdone == 0 && tx_tvalid && !tx_tready && tql[qr] > ABYTES) begin tx_tvalid <= 1'b0; gfdone = 1; end
      // drive the next beat when the channel is free
      if (!tx_tvalid || tx_tready) begin
        if (qcnt > 0) begin
          sb_n = tql[qr] - sbeat;
          if (sb_n > ABYTES) sb_n = ABYTES;
          tx_tvalid <= 1'b1;
          tx_tlast <= (tql[qr] - sbeat <= ABYTES);
          for (sb_i = 0; sb_i < ABYTES; sb_i = sb_i + 1) begin
            tx_tdata[8*sb_i +: 8] <= (sb_i < sb_n) ? tq[qr*1056 + sbeat + sb_i] : 8'h00;
            tx_tkeep[sb_i] <= (sb_i < sb_n);
          end
          if (gfdone == 0) begin
            if (GFAULT == 101 && sb_n < ABYTES && sb_n > 1 && tql[qr] - sbeat <= ABYTES) begin tx_tkeep[sb_n-1] <= 1'b0; tx_tkeep[sb_n] <= 1'b1; gfdone = 1; end
            if (GFAULT == 102 && tql[qr] == 32 && sbeat == 0) begin tx_tkeep <= ({ABYTES{1'b1}} >> (ABYTES - 16)); gfdone = 1; end
            if (GFAULT == 103 && tql[qr] == 32 && sbeat == 0 && ABYTES >= 64) begin for (gi = 32; gi < 36; gi = gi + 1) if (gi < ABYTES) tx_tkeep[gi] <= 1'b1; gfdone = 1; end
            if (GFAULT == 104 && sbeat == 0) begin gi = 28; if (gi < ABYTES) tx_tdata[8*gi +: 8] <= 8'h01; gfdone = 1; end
            if (GFAULT == 105 && sbeat == 0) begin gi = 16; if (gi < ABYTES) tx_tdata[8*gi +: 8] <= 8'h11; gfdone = 1; end
          end
        end else tx_tvalid <= 1'b0;
      end
    end
  end

  // ------------------------------------------------------------------ configuration: CSR reads -> tl_cfg values
  reg [15:0] c0, c2, c6, c7, c8, c9, c12, c13;
  reg [1:0]  cstate;
  reg [2:0]  cidx;
  reg [31:0] cmdreg;
  initial sweeps = 0;
  function [19:0] caddr(input [2:0] i);
    case (i)
      3'd0: caddr = 20'h80004;   // Command / Status
      3'd1: caddr = 20'h80078;   // Device Control / Status (PCI Express capability at 0x70)
      3'd2: caddr = 20'h80080;   // Link Control / Status
      3'd3: caddr = 20'h80050;   // MSI capability: control
      3'd4: caddr = 20'h80054;   // MSI address
      3'd5: caddr = 20'h80058;   // MSI upper address
      3'd6: caddr = 20'h8005C;   // MSI data
      default: caddr = 20'h800B0; // MSI-X capability: control
    endcase
  endfunction
  always @(posedge clk) begin
    csr_awvalid <= 1'b0; csr_wvalid <= 1'b0; csr_awaddr <= 20'h0; csr_wdata <= 32'h0; csr_wstrb <= 4'h0; csr_bready <= 1'b1;
    if (rst) begin
      cstate <= 2'd0; cidx <= 3'd0; csr_arvalid <= 1'b0; csr_araddr <= 20'h0; csr_rready <= 1'b0;
      c2 <= 16'h0; c6 <= 16'h0; c7 <= 16'h0; c8 <= 16'h0; c9 <= 16'h0; c13 <= 16'h0; cmdreg <= 32'h0;
    end else begin
      case (cstate)
        2'd0: begin csr_arvalid <= 1'b1; csr_araddr <= caddr(cidx); csr_rready <= 1'b0; cstate <= 2'd1; end
        2'd1: begin
          if (csr_arvalid && csr_arready) begin csr_arvalid <= 1'b0; csr_rready <= 1'b1; cstate <= 2'd2; end
          else if (GFAULT == 109 && gfdone == 0) begin csr_araddr <= csr_araddr + 20'h4; gfdone = 1; end
        end
        2'd2: if (csr_rvalid && csr_rready) begin
          csr_rready <= 1'b0;
          case (cidx)
            3'd0, 3'd1: cmdreg <= csr_rdata;   // (Command and Device Control come from the control shadow)
            3'd2: c2 <= {1'b0, csr_rdata[3], 14'h0};
            3'd3: c12[4:2] <= csr_rdata[22:20];   // Multiple Message Enable (the enable bit comes from the control shadow)
            3'd4: begin c6 <= csr_rdata[15:0]; c7 <= csr_rdata[31:16]; end
            3'd5: begin c8 <= csr_rdata[15:0]; c9 <= csr_rdata[31:16]; end
            3'd6: c13 <= csr_rdata[15:0];
            default: cmdreg <= csr_rdata;
          endcase
          cidx <= cidx + 3'd1;
          if (cidx == 3'd7) sweeps = sweeps + 1;
          cstate <= 2'd0;
        end
        default: cstate <= 2'd0;
      endcase
    end
  end
  // the control shadow: Bus Master Enable [20], MSI-X mask [21] / enable [22], MSI enable [27], Extended Tag [29], MPS [34:32], MRRS [37:35]
  always @(posedge clk) begin
    if (rst) begin c0 <= 16'h0; c12 <= 16'h0; end
    else if (shadow_tvalid) begin
      c0 <= {8'h0, shadow_tdata[20], shadow_tdata[29], shadow_tdata[37:35], shadow_tdata[34:32]};
      c12[0] <= shadow_tdata[27]; c12[5] <= shadow_tdata[22]; c12[6] <= shadow_tdata[21];
    end
  end
  // tl_cfg stream for the device: the values of the registers it uses, cycling through their addresses
  reg [2:0] tsel;
  always @(posedge clk) begin
    if (rst) begin tsel <= 3'd0; d_cfg_add <= 5'd0; d_cfg_ctl <= 16'h0; end
    else begin
      tsel <= tsel + 3'd1;
      case (tsel)
        3'd0: begin d_cfg_add <= 5'd0;  d_cfg_ctl <= c0; end
        3'd1: begin d_cfg_add <= 5'd2;  d_cfg_ctl <= c2; end
        3'd2: begin d_cfg_add <= 5'd6;  d_cfg_ctl <= c6; end
        3'd3: begin d_cfg_add <= 5'd7;  d_cfg_ctl <= c7; end
        3'd4: begin d_cfg_add <= 5'd8;  d_cfg_ctl <= c8; end
        3'd5: begin d_cfg_add <= 5'd9;  d_cfg_ctl <= c9; end
        3'd6: begin d_cfg_add <= 5'd12; d_cfg_ctl <= c12; end
        default: begin d_cfg_add <= 5'd13; d_cfg_ctl <= c13; end
      endcase
    end
  end

  // ------------------------------------------------------------------ FLR
  reg flr_wait;
  reg [2:0] flr_pf;
  always @(posedge clk) begin
    if (rst) begin d_flr_rcvd <= 8'h0; flrcmpl_tvalid <= 1'b0; flrcmpl_tdata <= 22'h0; flr_wait <= 1'b0; flr_pf <= 3'd0; end
    else begin
      if (flrrcvd_tvalid && !flrrcvd_tdata[14]) begin d_flr_rcvd <= d_flr_rcvd | (8'h1 << flrrcvd_tdata[2:0]); flr_pf <= flrrcvd_tdata[2:0]; end
      if (d_flr_completed != 8'h0 && !flr_wait) begin
        flrcmpl_tvalid <= 1'b1; flrcmpl_tdata <= {19'h0, (GFAULT == 108) ? flr_pf + 3'd1 : flr_pf}; flr_wait <= 1'b1;
        d_flr_rcvd <= d_flr_rcvd & ~d_flr_completed;
      end
      if (flr_wait && flrcmpl_tvalid && flrcmpl_tready) begin
        flrcmpl_tvalid <= (GFAULT == 107 && gfdone == 0);   // fault 107: held for a second cycle
        if (GFAULT == 107) gfdone = 1;
        flr_wait <= 1'b0;
      end
    end
  end
endmodule
