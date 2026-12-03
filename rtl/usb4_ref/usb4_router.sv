// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A USB4 Router (Version 2.0) at the Transport Layer: the reference RTL of the E2E runs. Ports are Transport Layer Packet streams of one 32-bit DW per clock (valid, start, end,
// data), one stream pair per Adapter: the Lane 0 Adapters (links to other Routers) and the Protocol / Host Interface Adapters (to the traffic generators and checkers in
// crates/usb4-carc). The Control Adapter, the Configuration Spaces (reset values and access masks loaded from the files `mkcfg` writes from the Rust model: the registers are the
// model's, the behaviour here is the RTL's), routing by the Path Configuration Space, per-Path credit flow control on both sides of a Link, the three-layer egress scheduler
// (strict priority groups, weighted round robin by byte deficit), Credit Grant / Credit Sync generation, Notification / Hot Plug retransmission with the Notification Timeout,
// Router Operations (Get / Set Capabilities, DROM Read, Buffer Allocation Request, Get PCIe Downstream Entry Mapping, DP resource operations). USB4 numbers: USB4 Specification 2.0.
//
// +fault codes (input `fault`, each one defect that exactly one rule of crates/usb4 must report):
//    1 a Tunneled Packet is sent with a wrong HEC (U4-H1)           2 a Tunneled Packet carries header bit 25 (U4-H3)        3 Credit Grant Records advertise 3 credits too many (U4-F2)
//    4 packets are sent without waiting for credits (U4-F1)          5 Credit Grant Records are 400 us apart (U4-F3)          6 Path Credit Sync Packets carry PCC - 1 (U4-F5)
//    7 Read Responses have a wrong CRC (U4-C1)                       8 Read Responses are sent 5 ms late (U4-C7)              9 Read Responses repeat the wrong address (U4-C6)
//   10 Notification retransmissions come after 3x the timeout (U4-N2) 11 ROP_CMPLT is not sent after a Router Operation (U4-O1) 12 Hot Plug Events are not alternating: a Hot Plug is repeated (U4-N7)
//   13 the Sq bit never flips (U4-N8)                               14 a Write Request with a wrong Length is answered with a Write Response (U4-R2)
//   15 the Lock bit of a Downstream Facing Port is ignored (U4-R4)  16 a new Hot Plug Event is sent while one is pending (U4-N6)  17 Get PCIe Downstream Entry Mapping does not restart at index 0 (U4-O4)
//   19 the Host Controller Ack bit of the USB3 bandwidth negotiation comes 101 ms after the Request (U4-U5)  20 the Consumed Bandwidth exceeds the Allocated Bandwidth (U4-U8)
//   21 the Host Controller Ack bit is set without a Request (U4-U6)
//   27 the DPTX request / enable is not signalled with a DP_BW Notification Packet (U4-G6)  28 DPTX Req is cleared before the Connection Manager set CM Ack (U4-G8)
//   22 Time Posting is applied at once, before the Host Router Time reached the Post Time (U4-T8)  24 LocalTime after Time Posting is 200 ms too late (U4-T9)
//   25 PCIE_WAKE is sent although the Enumerated State PCIe Wake bit is 0 (U4-N10)  26 a PCIe Wake event is not signalled with PCIE_WAKE (U4-N11)
//   18 a Tunneled Packet is sent when PCL - PCC = 0, one packet beyond the credits (credit counter overflow, needs credit limited traffic) (U4-F1)
// Back pressure: `rx_rdy[a]` of a Protocol Adapter / Host Interface Adapter stream is 1 while at least FREE_RES packet buffers are free and the Adapter holds fewer than PA_MAX packets;
// a stream starts a packet only while it is 1 (a packet already started is accepted whole).
`timescale 1ps/1ps

module usb4_router #(
  parameter integer HOST    = 0,
  parameter integer NADP    = 7,                       // Adapters including Control Adapter 0
  parameter integer CLK_PS  = 3200,
  parameter integer NSLOT   = 160,                     // packet buffers (Lane Adapter credits: 2 Lane 0 Adapters x (24 + 4) + Control Packets, the rest is for the Protocol Adapters)
  parameter integer FREE_RES = 72,                     // free packet buffers kept back from the Protocol Adapter streams (back pressure, `rx_rdy`)
  parameter integer PA_MAX  = 40,                      // packets one Protocol Adapter may hold
  parameter integer UPSTREAM = 1,
  parameter integer HASDROM = 1,
  parameter integer MAXHOP  = 31,
  parameter integer ROUTER_ID = 0,                     // which router the fault applies to (0: all)
  parameter integer RESP_US = 20,                      // Control Packet processing time
  parameter string  F_KINDS = "host_kinds.hex",
  parameter string  F_RCS   = "host_rcs.hex",
  parameter string  F_RRW   = "host_rrw.hex",
  parameter string  F_ACS   = "host_acs.hex",
  parameter string  F_ARW   = "host_arw.hex",
  parameter string  F_AWCLR = "host_awclr.hex",
  parameter string  F_ARCLR = "host_arclr.hex",
  parameter string  F_DROM  = "host_drom.hex"
) (
  input  wire                 clk,
  input  wire [7:0]           fault,
  input  wire [7:0]           stim,                    // 1: Router 1 reports a link error once, 2: twice
  input  wire [NADP-1:0]      link_up,                 // a Router is connected and the Link is in CL0 (Lane 0 Adapters)
  input  wire [NADP-1:0]      rx_v, rx_sop, rx_eop,
  input  wire [NADP*32-1:0]   rx_d,
  input  wire [15:0]          dptx_i,                  // the DPTX of a DP IN Adapter acts (10.7.2): valid[15], request[14] (else: enable the mode), DP IN Adapter index[12], REQUESTED_BW[7:0]
  input  wire                 wake_i,                  // a PCIe Wake event from the PCIe device behind the Upstream PCIe Adapter (11.1.4.2)
  output reg  [NADP-1:0]      rx_rdy,                  // back pressure: a Protocol Adapter stream starts a packet only while its bit is 1 (Lane Adapters: always 1)
  output reg  [NADP-1:0]      tx_v, tx_sop, tx_eop,
  output reg  [NADP*32-1:0]   tx_d,
  output reg  [31:0]          n_fwd, n_ctrl, n_drop, n_grants, n_syncs,
  output reg  [NADP*32-1:0]   n_deliv                 // packets delivered per Adapter (the Protocol Adapters' egress)
);
  localparam integer AS = 48;                         // DWs per Adapter Configuration Space
  localparam integer HS = 32;                         // HopIDs per Adapter
  localparam integer SW = 72;                         // DWs per packet slot
  localparam integer US = (1000000 + CLK_PS - 1) / CLK_PS;       // clocks per us
  localparam integer GRANT_PERIOD = 100 * US;
  localparam integer SYNC_PERIOD  = 32000 * US;
  localparam integer TICK_MS = 1000 * US;

  // kinds: 0 ctrl 1 UFP lane0 2 UFP lane1 3 DFP lane0 4 DFP lane1 5 HI 6 PCIe down 7 PCIe up 8 DP IN 9 DP OUT 10 DP OUT AUX 11 USB3 down 12 USB3 up
  reg [31:0] kind   [0:NADP-1];
  reg [31:0] rcs    [0:63];
  reg [31:0] rrw    [0:63];
  reg [31:0] acs    [0:NADP*AS-1];
  reg [31:0] arw    [0:NADP*AS-1];
  reg [31:0] awclr  [0:NADP*AS-1];
  reg [31:0] arclr  [0:NADP*AS-1];
  reg [31:0] drom   [0:63];
  reg [31:0] pt0    [0:NADP*HS-1];                    // Path Configuration Space DW0 / DW1 of (adapter, hop)
  reg [31:0] pt1    [0:NADP*HS-1];

  // packet slots
  reg [31:0] sbuf   [0:NSLOT*SW-1];
  reg        s_v    [0:NSLOT-1];
  reg [3:0]  s_kind [0:NSLOT-1];                      // 1 control to process, 2 tunneled, 3 generated (control)
  reg [5:0]  s_in   [0:NSLOT-1];
  reg [6:0]  s_hop  [0:NSLOT-1];
  reg [6:0]  s_len  [0:NSLOT-1];                      // DWs including the header
  reg [5:0]  s_dest [0:NSLOT-1];
  reg [63:0] s_seq  [0:NSLOT-1];
  reg [63:0] s_rdy  [0:NSLOT-1];                      // time (clock count) at which a generated packet may leave

  // credits per (adapter, hop)
  reg [7:0]  ipca [0:NADP*HS-1];
  reg [7:0]  ipcr [0:NADP*HS-1];
  reg        gdue [0:NADP*HS-1];
  reg [63:0] glast[0:NADP*HS-1];
  reg [7:0]  epcc [0:NADP*HS-1];
  reg [7:0]  epcl [0:NADP*HS-1];
  reg [63:0] slast[0:NADP*HS-1];
  reg        eact [0:NADP*HS-1];                      // an enabled Path ends here (adapter = egress, hop = output HopID)
  reg        efcf [0:NADP*HS-1];
  reg [31:0] drr  [0:NADP*NADP*HS-1];
  reg [63:0] fu_t [0:NADP-1];                          // time of the last Follow-Up Packet of a Downstream Facing Port
  reg [63:0] lt_off;                                  // LocalTime = simulation time + lt_off (ns), moved by Time Posting (7.6.3)
  reg        pt_act;                                  // Post Time High was written
  reg        wake_q, dptx_q;
  integer    dn, da;
  reg [79:0] lt80;
  reg [63:0] sim_ns, hr_ns, ptv;
  reg        hca_p [0:NADP-1];                         // USB3 Request seen, Ack pending
  reg [63:0] hca_t [0:NADP-1];
  reg [31:0] bwc;
  reg [31:0] fu_n [0:NADP-1];

  // ingress assembly
  reg [31:0] stg [0:NADP*SW-1];
  reg [7:0]  stn [0:NADP-1];
  reg        sta [0:NADP-1];

  // egress
  reg        eg_b  [0:NADP-1];
  reg [7:0]  eg_i  [0:NADP-1];
  reg [7:0]  eg_n  [0:NADP-1];
  reg [31:0] eg_w  [0:NADP*SW-1];                     // the packet being sent (copied at the start)
  reg [6:0]  eg_src[0:NADP-1];                        // slot index + 1 (0: link management packet)
  reg [63:0] eg_gap[0:NADP-1];
  reg [NADP-1:0] lu_q;
  reg [NADP-1:0] hp_known_up;

  reg [63:0] cyc;
  reg [63:0] seqc;
  reg [31:0] rr_a;

  // router state
  reg        enumerated;
  reg [3:0]  caps [0:7];
  reg [7:0]  retry_limit;
  reg [7:0]  idx_pcie;
  reg        cmd_busy;
  // events: 0 notification needing ack, 1 hot plug
  reg [7:0]  evq_c [0:7];
  reg [7:0]  evq_i [0:7];
  reg        evq_k [0:7];
  reg [3:0]  evq_n;
  reg        pn_v; reg [7:0] pn_c; reg [7:0] pn_i; reg pn_sq; reg [63:0] pn_t; reg [15:0] pn_r;
  reg        ph_v; reg [5:0] ph_a; reg ph_u; reg [63:0] ph_t; reg [15:0] ph_r;
  reg        sq_cur;
  reg [63:0] hp_last_ev;                              // per adapter: last event was an unplug (bit a), seen (bit a + 32)
  reg        rop_done;
  reg        stim_a, stim_b;
  integer    i, j, a, h, k, n, e, s;
  integer    nq, nfree;
  integer    pa_n [0:NADP-1];
  reg        found;

  // ---------------------------------------------------------------------------------------------------------------------------------
  function [7:0] crc8;
    input [23:0] v;
    input [7:0]  xo;
    integer q;
    reg [7:0] c;
    begin
      c = 8'h00;
      for (q = 23; q >= 0; q = q - 1)
        c = {c[6:0], 1'b0} ^ ((c[7] ^ v[q]) ? 8'h07 : 8'h00);
      crc8 = c ^ xo;
    end
  endfunction

  function [31:0] crcdw;                              // CRC-32C state update with one DW, most significant byte first
    input [31:0] c0;
    input [31:0] d;
    integer q, r;
    reg [31:0] c;
    begin
      c = c0;
      for (q = 3; q >= 0; q = q - 1) begin
        c = c ^ {24'h0, d[q*8 +: 8]};
        for (r = 0; r < 8; r = r + 1)
          c = c[0] ? ((c >> 1) ^ 32'h82F63B78) : (c >> 1);
      end
      crcdw = c;
    end
  endfunction

  function [31:0] hdr;                                // header with HEC: pdf, supp, hop, length field
    input [3:0] pdf; input supp; input [6:0] hop; input [8:0] bytes;
    reg [31:0] w;
    begin
      w = {pdf, supp, 3'b000, 1'b0, hop, bytes[7:0], 8'h00};
      w[7:0] = crc8(w[31:8], 8'h55);
      hdr = w;
    end
  endfunction

  function integer hp_bytes;                          // payload bytes announced by a header (padded to DWs)
    input [31:0] hd;
    integer l;
    begin
      l = hd[15:8];
      if (l == 0) l = 256;
      if (hd[22:16] == 1 && hd[27] && hd[31:28] == 0 && hd[15:8] == 0) l = 0;
      hp_bytes = (l + 3) / 4 * 4;
    end
  endfunction

  function integer aidx; input integer ad; input integer dw; begin aidx = ad * AS + dw; end endfunction
  function integer pidx; input integer ad; input integer hp; begin pidx = ad * HS + hp; end endfunction
  function fa; input integer f; begin fa = (fault == f); end endfunction

  function is_lane0; input integer ad; begin is_lane0 = (kind[ad] == 1) || (kind[ad] == 3); end endfunction
  function is_lane;  input integer ad; begin is_lane  = (kind[ad] >= 1) && (kind[ad] <= 4); end endfunction
  function is_dfp;   input integer ad; begin is_dfp   = (kind[ad] == 3) || (kind[ad] == 4); end endfunction

  function window;                                    // credit window of 5.3.2.2.2: limit - consumed in 1..127
    input [7:0] lim; input [7:0] used;
    reg [7:0] d;
    begin
      d = lim - used;
      window = (d != 0) && (d < 8'd128);
    end
  endfunction

  function winp;                                      // the same window for a tunneled packet; defect 18 accepts PCL - PCC = 0 (one packet beyond the credits: credit counter overflow)
    input [7:0] lim; input [7:0] used;
    reg [7:0] d;
    begin
      d = lim - used;
      winp = fa(18) ? (d < 8'd128) : window(lim, used);
    end
  endfunction

  // topology of this Router
  function [63:0] topo; input dummy; begin topo = {8'h00, rcs[3][23:0], rcs[2]}; topo[63:56] = 8'h00; end endfunction
  function [7:0] depth; input dummy; begin depth = {5'b0, rcs[1][22:20]}; end endfunction
  function [5:0] maxadp; input dummy; begin maxadp = rcs[1][19:14]; end endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------
  // slots
  function integer free_slot;
    input dummy;
    integer q;
    begin
      free_slot = -1;
      for (q = NSLOT - 1; q >= 0; q = q - 1)
        if (!s_v[q]) free_slot = q;
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------
  // build and queue a Control Packet: payload DWs are cw[0..nd-1] (route string high first); the CRC DW is added
  reg [31:0] cw [0:70];
  task queue_ctrl;
    input [5:0]  dest;
    input [3:0]  pdf;
    input integer nd;
    input [63:0] delay;
    integer q, p, bytes;
    reg [31:0] c;
    begin
      q = free_slot(0);
      if (q >= 0 && dest != 0) begin
        c = 32'hffffffff;
        for (p = 0; p < nd; p = p + 1) c = crcdw(c, cw[p]);
        c = ~c;
        if ((pdf == 1 || pdf == 6 || pdf == 7) && cw[0][31] && fa(7) && nd > 4) c = c ^ 32'h00010000;
        bytes = (nd + 1) * 4;
        sbuf[q*SW] = hdr(pdf, 1'b0, 7'd0, bytes[8:0]);
        for (p = 0; p < nd; p = p + 1) sbuf[q*SW + 1 + p] = cw[p];
        sbuf[q*SW + 1 + nd] = c;
        s_v[q] = 1; s_kind[q] = 3; s_in[q] = 0; s_hop[q] = 0; s_len[q] = nd + 2; s_dest[q] = dest;
        s_seq[q] = seqc; seqc = seqc + 1; s_rdy[q] = cyc + delay;
      end
    end
  endtask

  // a Notification Packet toward the Connection Manager through the Upstream Adapter; `needs_ack` events go through the event queue
  task send_notif;
    input [7:0] code; input [7:0] info; input sq;
    begin
      cw[0] = {1'b1, 7'h0, 24'h0} | (enumerated ? {8'h80, rcs[3][23:0]} : 32'h80000000);
      cw[0] = enumerated ? {1'b1, 7'h0, rcs[3][23:0]} : 32'h80000000;
      cw[1] = enumerated ? rcs[2] : 32'h0;
      cw[2] = {2'b00, 15'h0, sq, 6'h0, 1'b0, info[5:0] & 6'h3f, code};
      cw[2] = {16'h0, 1'b0, sq, info[5:0], code};
      queue_ctrl(UPSTREAM, 4'd3, 3, 0);
    end
  endtask

  function needs_ack; input [7:0] c; begin needs_ack = (c == 1) || (c == 12) || (c == 13) || (c == 14) || (c == 32) || (c == 35) || (c == 36) || (c == 37); end endfunction

  task post_event;                                    // kind 0: notification code / info; kind 1: hot plug adapter / unplug
    input k0; input [7:0] c; input [7:0] inf;
    begin
      if (evq_n < 8) begin
        evq_k[evq_n] = k0; evq_c[evq_n] = c; evq_i[evq_n] = inf; evq_n = evq_n + 1;
      end
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------------------------------
  // Configuration Space access
  function [31:0] wmerge; input [31:0] old; input [31:0] v; input [31:0] rw; input [31:0] wc;
    begin wmerge = ((old & ~rw) | (v & rw)) & ~wc; end
  endfunction

  function integer space_len;
    input [1:0] cs; input [5:0] ad;
    begin
      case (cs)
        2'd2: space_len = 53;
        2'd1: space_len = (kind[ad] == 0) ? 0 : AS;
        2'd0: space_len = (kind[ad] == 0) ? 0 : 2 * (MAXHOP + 1);
        default: space_len = 0;
      endcase
    end
  endfunction

  reg [31:0] op_data [0:15];
  reg [31:0] op_meta;
  reg [31:0] op_opc;

  task path_changed;                                  // a Path entry was written: set up / tear down
    input integer ad; input integer hp; input [31:0] o0; input [31:0] n0;
    integer q;
    begin
      if (!o0[31] && n0[31]) begin
        ipca[pidx(ad, hp)] = n0[23:17]; ipcr[pidx(ad, hp)] = 0; gdue[pidx(ad, hp)] = 1; glast[pidx(ad, hp)] = cyc;
        if (n0[16:11] < NADP) begin
          eact[pidx(n0[16:11], n0[6:0])] = 1; epcc[pidx(n0[16:11], n0[6:0])] = 0; epcl[pidx(n0[16:11], n0[6:0])] = 0; slast[pidx(n0[16:11], n0[6:0])] = cyc;
          efcf[pidx(n0[16:11], n0[6:0])] = pt1[pidx(ad, hp)][25];
        end
      end
      if (o0[31] && !n0[31]) begin
        for (q = 0; q < NSLOT; q = q + 1)
          if (s_v[q] && s_kind[q] == 2 && s_in[q] == ad && s_hop[q] == hp) s_v[q] = 0;
        if (o0[16:11] < NADP) eact[pidx(o0[16:11], o0[6:0])] = 0;
      end
    end
  endtask

  task do_op;                                         // execute the Router Operation in ROUTER_CS_26
    integer q, nn, ent;
    reg [31:0] w;
    reg ok;
    reg [5:0] st;
    begin
      op_opc = rcs[26] & 32'hffff;
      op_meta = rcs[25];
      for (q = 0; q < 16; q = q + 1) op_data[q] = rcs[9 + q];
      st = 0; ok = 1;
      case (op_opc[15:0])
        16'h0031: begin                               // Get Capabilities
          if (op_meta[7:0] > 5) st = 1;
          else if (op_meta[7:0] == 0) begin
            for (q = 0; q < 16; q = q + 1) rcs[9 + q] = 0;
            for (q = 1; q <= 5; q = q + 1)
              rcs[9][2*q +: 2] = {caps[q][0] && (q <= 4), (q <= 4)};
            rcs[25] = 5;
          end else begin
            rcs[25] = 5 | (op_meta[7:0] << 8) | ((op_meta[7:0] <= 4) ? 32'h40000000 : 0) | ((caps[op_meta[2:0]][0] && op_meta[7:0] <= 4) ? 32'h80000000 : 0);
            if (op_meta[7:0] == 4) rcs[9] = {24'h0, retry_limit};
          end
        end
        16'h0032: begin                               // Set Capabilities
          if (op_meta[7:0] == 0 || op_meta[7:0] > 4) st = 1;
          else begin
            caps[op_meta[2:0]][0] = op_meta[8];
            if (op_meta[7:0] == 4) retry_limit = op_data[0][7:0];
          end
        end
        16'h0033: begin                               // Buffer Allocation Request
          nn = 0;
          for (q = 0; q < 16; q = q + 1) rcs[9 + q] = 0;
          q = 0;
          for (a = 1; a < NADP; a = a + 1) if (kind[a] == 11 || kind[a] == 12) begin if (q == 0) begin rcs[9 + nn] = {16'd8, 16'd1}; nn = nn + 1; end q = 1; end
          rcs[9 + nn] = {16'd1, 16'd2}; nn = nn + 1;
          rcs[9 + nn] = {16'd4, 16'd3}; nn = nn + 1;
          q = 0;
          for (a = 1; a < NADP; a = a + 1) if (kind[a] == 6 || kind[a] == 7) begin if (q == 0) begin rcs[9 + nn] = {16'd8, 16'd4}; nn = nn + 1; end q = 1; end
          if (HOST != 0) begin rcs[9 + nn] = {16'd8, 16'd5}; nn = nn + 1; end
          rcs[25] = nn;
        end
        16'h0024: begin                               // DROM Read
          if (!HASDROM || op_meta[19:15] == 0 || op_meta[19:15] > 16 || {19'h0, op_meta[14:2]} * 4 >= 56 + 8) st = 1;
          else begin
            for (q = 0; q < 16; q = q + 1) rcs[9 + q] = 0;
            for (q = 0; q < op_meta[19:15]; q = q + 1) rcs[9 + q] = drom[op_meta[14:2] + q];
          end
        end
        16'h0030: begin                               // Get PCIe Downstream Entry Mapping
          nn = 0; ent = 0;
          for (a = 1; a < NADP; a = a + 1) if (kind[a] == 6) nn = nn + 1;
          if (nn == 0) st = 1;
          else begin
            q = idx_pcie % nn;
            idx_pcie = (q + 1) % nn;
            ent = 0;
            for (a = 1; a < NADP; a = a + 1) if (kind[a] == 6) begin if (ent == q) rcs[9] = a << 1; ent = ent + 1; end
            rcs[10] = 0;
            rcs[25] = nn | ((fa(17) ? q + 1 : q) << 8);
          end
        end
        16'h0010, 16'h0011, 16'h0012: begin           // DP resource operations (a DP IN Adapter must exist)
          ok = 0;
          for (a = 1; a < NADP; a = a + 1) if (kind[a] == 8) ok = 1;
          if (ok) st = (op_meta[5:0] < NADP && kind[op_meta[5:0]] == 8) ? 0 : 1;
        end
        16'h0034, 16'h0035: ok = 1;
        default: ok = 0;
      endcase
      w = rcs[26] & 32'h0000ffff;
      if (!ok) w = w | 32'h40000000; else w = w | {2'b00, st, 24'h0} & 32'h3f000000;
      if (!ok) rcs[25] = op_meta;
      rcs[26] = w;                                    // Operation Valid reads 0
      if (!fa(11)) post_event(1'b0, 8'd33, 8'd0);
      else rop_done = 1;
    end
  endtask

  reg [31:0] pend_old0;
  reg [31:0] m1;
  localparam [31:0] M0 = 32'h7f | (32'h3f << 11) | (32'h7f << 17) | (32'h1 << 24) | (32'h1 << 31);
  function path_ok;
    input integer ad; input integer q;
    begin
      path_ok = ((q == 0) && ((kind[ad] >= 1 && kind[ad] <= 5))) ||
                ((q >= ((kind[ad] == 5) ? 1 : 8)) && (q <= MAXHOP));
    end
  endfunction

  task write_dw;                                      // one DW of a Write Request
    input [1:0] cs; input [5:0] ad; input integer dw; input [31:0] v;
    reg [31:0] old, nw;
    integer q;
    begin
      if (cs == 2'd2) begin
        old = rcs[dw];
        nw = wmerge(old, v, rrw[dw], 0);
        rcs[dw] = nw;
        if (dw == 5 && nw[31] && !old[31] && HOST == 0) begin rcs[6] = rcs[6] | 32'h02000000; post_event(1'b0, 8'd33, 8'd2); end
        if (dw == 26 && nw[31] && !old[31]) do_op;
        if (dw == 52) pt_act = 1;                      // TMU_RTR_CS_25: Time Posting is activated when Post Time High is written
      end else if (cs == 2'd1) begin
        old = acs[aidx(ad, dw)];
        acs[aidx(ad, dw)] = wmerge(old, v, arw[aidx(ad, dw)], awclr[aidx(ad, dw)]);
        // DP BW Allocation Mode: CM Ack (ADP_DP_CS_2 bit 10) set by the Connection Manager clears DPTX Req (10.7.3 step 4)
        if (HOST != 0 && kind[ad] == 8 && dw == 11 && acs[aidx(ad, 11)][10] && !old[10]) acs[aidx(ad, 17)] = acs[aidx(ad, 17)] & ~32'h8000_0000;
        // USB3 bandwidth negotiation (9.1.2, Figure 9-12) of the Host Router's USB3 Gen X Downstream Adapter: the Request bit (ADP_USB3_GX_CS_2 bit 31) starts the Ack, clearing it clears the Ack
        if (HOST != 0 && kind[ad] == 11 && dw == 11) begin
          if (acs[aidx(ad, dw)][31] && !old[31]) begin hca_p[ad] = 1; hca_t[ad] = cyc; end
          if (!acs[aidx(ad, dw)][31] && old[31]) begin
            hca_p[ad] = 0;
            if (!fa(21)) acs[aidx(ad, 10)] = acs[aidx(ad, 10)] & ~32'h8000_0000;
          end
        end
      end else if (cs == 2'd0) begin
        q = dw / 2;
        if (path_ok(ad, q)) begin
          if (dw % 2 == 0) begin
            pend_old0 = pt0[pidx(ad, q)];
            if (q != 0) pt0[pidx(ad, q)] = (pend_old0 & ~M0) | (v & M0);
          end else begin
            old = pt1[pidx(ad, q)];
            m1 = (q == 0) ? ((32'h7ff << 12) | (32'h1 << 23)) : (32'hf | (32'h7 << 8) | (32'h7ff << 12) | (32'h1 << 23) | (32'h1 << 25) | (32'h1 << 27) | ((kind[ad] <= 5) ? ((32'h1 << 24) | (32'h1 << 26)) : 32'h0));
            pt1[pidx(ad, q)] = (old & ~m1) | (v & m1);
            if (q != 0) path_changed(ad, q, pend_old0, pt0[pidx(ad, q)]);
          end
        end
      end
    end
  endtask


  function [31:0] read_dw;
    input [1:0] cs; input [5:0] ad; input integer dw;
    reg [31:0] v;
    begin
      case (cs)
        2'd2: begin v = rcs[dw]; end
        2'd1: begin v = acs[aidx(ad, dw)]; end
        2'd0: begin v = !path_ok(ad, dw/2) ? 32'h0 : (dw % 2 == 0) ? pt0[pidx(ad, dw/2)] : pt1[pidx(ad, dw/2)]; end
        default: v = 0;
      endcase
      read_dw = v;
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------
  // the Control Adapter: one Control Packet in slot q arrived on adapter ad
  reg [31:0] pk [0:70];
  task control;
    input integer q; input integer ad;
    integer nw, p, sz, lvl, eg, cnt;
    reg [31:0] c, d3, rh, rl;
    reg [3:0] pdf;
    reg crc_ok, cm, isreq, wr;
    reg [1:0] cs; reg [5:0] ap; reg [12:0] addr; reg [5:0] size; reg [1:0] sn;
    reg [5:0] eg_a;
    reg err; reg [7:0] ecode; reg [7:0] einfo;
    integer fits;
    begin
      n_ctrl = n_ctrl + 1;
      nw = s_len[q] - 1;                              // payload DWs including the CRC
      pdf = sbuf[q*SW][31:28];
      for (p = 0; p < nw; p = p + 1) pk[p] = sbuf[q*SW + 1 + p];
      c = 32'hffffffff;
      for (p = 0; p < nw - 1; p = p + 1) c = crcdw(c, pk[p]);
      crc_ok = (~c == pk[nw - 1]);
      rh = pk[0]; rl = pk[1]; cm = rh[31];
      if (nw >= 3 && crc_ok) begin
        if (cm) begin
          if (enumerated) begin
            // forward upstream
            for (p = 0; p < nw - 1; p = p + 1) cw[p] = pk[p];
            queue_ctrl(UPSTREAM, pdf, nw - 1, RESP_US * US);
          end
        end else if (ad == UPSTREAM) begin
          if (!enumerated) begin
            if ((pdf == 1 || pdf == 2) && pk[2][26:25] == 2'd2) process_rw(pdf, ad, nw);
          end else begin
            lvl = depth(0);
            eg = (lvl == 0) ? rl[5:0] : (lvl == 1) ? rl[13:8] : (lvl == 2) ? rl[21:16] : (lvl == 3) ? rl[29:24] : (lvl == 4) ? {rh[5:0]} : 0;
            eg_a = (lvl == 0) ? rl[5:0] : (lvl == 1) ? rl[13:8] : (lvl == 2) ? rl[21:16] : (lvl == 3) ? rl[29:24] : rh[5:0];
            if (lvl == 4) eg_a = rh[5:0];
            if (eg_a == 0) begin
              if (pdf == 1 || pdf == 2) process_rw(pdf, ad, nw);
              else if (pdf == 3 && pk[2][7:0] == 8'd7) hp_ack(pk[2][13:8], pk[2][31:30]);
              else if (pdf == 4) nack(0, 0);
              else if (pdf == 8) nack(1, pk[2][0]);
            end else if (eg_a > maxadp(0) || (kind[eg_a] != 3)) begin
              send_notif(8'd4, {2'b0, eg_a}, 0);
            end else if (!link_up[eg_a]) begin
              send_notif(8'd0, {2'b0, eg_a}, 0);
            end else if (acs[aidx(eg_a, 4)][31] && !fa(15)) begin
              send_notif(8'd15, {2'b0, eg_a}, 0);
            end else begin
              for (p = 0; p < nw - 1; p = p + 1) cw[p] = pk[p];
              queue_ctrl(eg_a, pdf, nw - 1, 0);
            end
          end
        end else begin
          // arrived on a Downstream Facing Port
          if (!enumerated) begin
            if (pdf == 1 || pdf == 2) begin
              // ERR_NUA to the originator
              cw[0] = 32'h80000000; cw[1] = 0; cw[2] = {16'h0, 6'h0, 2'b0, 8'd9};
              cw[2] = {16'h0, 8'h00, 8'd9};
              queue_ctrl(ad, 4'd3, 3, 0);
            end
          end else if (pdf == 6 || pdf == 7) begin
            cw[0] = {1'b1, 7'h0, rcs[3][23:0]}; cw[1] = rcs[2];
            // the Adapter Number of the ingress at this Router's depth
            if (depth(0) == 0) cw[1][5:0] = ad; else if (depth(0) == 1) cw[1][13:8] = ad; else cw[1][21:16] = ad;
            for (p = 2; p < nw - 1; p = p + 1) cw[p] = pk[p];
            queue_ctrl(UPSTREAM, pdf, nw - 1, 0);
          end else if (pdf == 1 || pdf == 2) begin
            cw[0] = {1'b1, 7'h0, rcs[3][23:0]}; cw[1] = rcs[2];
            cw[2] = {16'h0, 8'h00, 8'd8};
            queue_ctrl(UPSTREAM, 4'd3, 3, 0);
          end
        end
      end
    end
  endtask

  task process_rw;
    input [3:0] pdf; input integer ad; input integer nw;
    reg wr_l; reg [1:0] cs; reg [5:0] ap; reg [12:0] addr; reg [5:0] size;
    reg [31:0] d3;
    integer p, fits, slen;
    reg ok_len;
    begin
      d3 = pk[2];
      wr_l = (pdf == 2);
      addr = d3[12:0]; size = d3[18:13]; ap = d3[24:19]; cs = d3[26:25];
      cw[0] = {1'b1, 7'h0, pk[0][23:0]}; cw[1] = pk[1];
      ok_len = !wr_l || (nw - 1 == 3 + size) ;
      if (cs != 2'd2 && ap > maxadp(0)) begin
        send_notif(8'd4, {2'b0, ap}, 0);
      end else if (wr_l && size == 0) begin
        cw[2] = d3; queue_ctrl(UPSTREAM, 4'd2, 3, 0);
      end else if (cs != 2'd2 && ((kind[ap] == 15) || (cs != 2'd2 && kind[ap] == 0))) begin
        send_notif(8'd2, {2'b0, ap}, 0);
      end else if (wr_l && !ok_len && !fa(14)) begin
        send_notif(8'd11, {2'b0, ap}, 0);
      end else if (wr_l && !ok_len && fa(14)) begin
        cw[2] = d3; queue_ctrl(UPSTREAM, 4'd2, 3, 0);
      end else if (!wr_l && size > 60) begin
        send_notif(8'd11, {2'b0, ap}, 0);
      end else begin
        slen = space_len(cs, ap);
        if (slen == 0) begin
          send_notif(8'd2, {2'b0, ap}, 0);
        end else if (wr_l) begin
          fits = slen - addr; if (fits > size) fits = size;
          for (p = 0; p < fits; p = p + 1) write_dw(cs, ap, addr + p, pk[3 + p]);
          if (fits < size) send_notif(8'd2, {2'b0, ap}, 0);
          else begin
            if (cs == 2'd2 && addr <= 3 && addr + size > 3 && rcs[3][31] && !enumerated) begin
              enumerated = 1; rcs[6] = rcs[6] | 32'h01000000;
              post_event(1'b0, 8'd33, 8'd1);
              for (p = 1; p < NADP; p = p + 1) if (kind[p] == 3) acs[aidx(p, 4)] = acs[aidx(p, 4)] | 32'h80000000;
              idx_pcie = 0;
              for (p = 1; p < NADP; p = p + 1) if (kind[p] == 3 && link_up[p]) post_event(1'b1, p, 0);
            end
            cw[2] = d3; queue_ctrl(UPSTREAM, 4'd2, 3, fa(8) ? 1000 * US * 0 : 0);
          end
        end else begin
          if (addr + size > slen) send_notif(8'd2, {2'b0, ap}, 0);
          else begin
            cw[2] = (fa(9) && cs == 2'd2) ? ({d3[31:13], 13'd1}) : d3;
            if (cs == 2'd2) cw[2][24:19] = ad;
            // LocalTime (TMU_RTR_CS_1..3): reading the Low DW latches the 80 bit counter (Register Locking Mechanism, 8.2.1.2.1); nanoseconds in bits 79:16
            if (cs == 2'd2 && addr <= 28 && addr + size > 28) begin
              lt80 = {16'h0, (cyc * CLK_PS * 65536) / 1000} + {lt_off, 16'h0};
              rcs[28] = lt80[31:0]; rcs[29] = lt80[63:32]; rcs[30] = {rcs[30][31:16], lt80[79:64]};
            end
            for (p = 0; p < size; p = p + 1) cw[3 + p] = read_dw(cs, ap, addr + p);
            // R/Clr bits
            if (cs == 2'd1) for (p = 0; p < size; p = p + 1) acs[aidx(ap, addr + p)] = acs[aidx(ap, addr + p)] & ~arclr[aidx(ap, addr + p)];
            queue_ctrl(UPSTREAM, 4'd1, 3 + size, fa(8) ? 5000 * US : 0);
          end
        end
      end
    end
  endtask

  task hp_ack;
    input [5:0] adp_n; input [1:0] pg;
    begin
      if (ph_v && ph_a == adp_n && ph_u == (pg == 2'd3)) ph_v = 0;
    end
  endtask

  task nack;
    input enh; input sq;
    begin
      if (pn_v) begin
        if (caps[2][0] == enh && (!enh || sq == pn_sq)) pn_v = 0;
      end
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------------------------------
  // ingress of a packet that was assembled in stg[ad*SW ..] with n DWs
  task ingest;
    input integer ad; input integer nn;
    reg [31:0] h0;
    reg [3:0] pdf; reg supp; reg [6:0] hop;
    integer q, p, recs, hp_n, used, cap;
    reg [31:0] rec, pe0, pe1;
    reg [7:0] cr;
    begin
      h0 = stg[ad*SW];
      if (crc8(h0[31:8], 8'h55) != h0[7:0]) begin
        acs[aidx(ad, 3)] = acs[aidx(ad, 3)] | 32'h20000000;
        acs[aidx(ad, 6)] = acs[aidx(ad, 6)] + 1;
        n_drop = n_drop + 1;
      end else if (1 + hp_bytes(h0) / 4 != nn) begin
        n_drop = n_drop + 1;
      end else begin
        pdf = h0[31:28]; supp = h0[27]; hop = h0[22:16];
        if (hop == 1 && supp && pdf == 0) begin
        end else if (hop == 1 && !supp && pdf == 1) begin
          recs = (h0[15:8] == 0) ? 64 : h0[15:8] / 4;
          for (p = 0; p < recs; p = p + 1) begin
            rec = stg[ad*SW + 1 + p];
            if (crc8({8'h00, rec[31:8]}, 8'h00) == rec[7:0] && !rec[31]) begin
              hp_n = rec[22:16];
              if (hp_n < HS && (hp_n == 0 || eact[pidx(ad, hp_n)])) epcl[pidx(ad, hp_n)] = rec[15:8];
            end else if (crc8({8'h00, rec[31:8]}, 8'h00) != rec[7:0]) begin
              acs[aidx(ad, 8)] = acs[aidx(ad, 8)] + 1;
            end
          end
        end else if (hop == 1 && !supp && pdf == 2) begin
        end else if (supp && pdf == 0 && hop > 7) begin
          cr = stg[ad*SW + 1][15:8];
          if (hop < HS && pt0[pidx(ad, hop)][31]) begin
            ipca[pidx(ad, hop)] = ipca[pidx(ad, hop)] + (cr - ipcr[pidx(ad, hop)]);
            ipcr[pidx(ad, hop)] = cr; gdue[pidx(ad, hop)] = 1;
          end
        end else if (hop == 0 && !supp) begin
          q = free_slot(0);
          ipcr[pidx(ad, 0)] = ipcr[pidx(ad, 0)] + 1;
          if (q >= 0) begin
            for (p = 0; p < nn; p = p + 1) sbuf[q*SW + p] = stg[ad*SW + p];
            s_v[q] = 1; s_kind[q] = 1; s_in[q] = ad; s_hop[q] = 0; s_len[q] = nn; s_dest[q] = 0; s_seq[q] = seqc; seqc = seqc + 1; s_rdy[q] = 0;
          end else n_drop = n_drop + 1;
        end else if (!supp && hop >= 8 && hop < HS) begin
          pe0 = pt0[pidx(ad, hop)]; pe1 = pt1[pidx(ad, hop)];
          if (!pe0[31]) begin
            acs[aidx(ad, 7)] = acs[aidx(ad, 7)] + 1; n_drop = n_drop + 1;
          end else begin
            used = 0;
            for (q = 0; q < NSLOT; q = q + 1) if (s_v[q] && s_kind[q] == 2 && s_in[q] == ad && s_hop[q] == hop) used = used + 1;
            cap = pe0[23:17];
            if (is_lane(ad) && pe1[24] && used >= cap) begin
              acs[aidx(ad, 3)] = acs[aidx(ad, 3)] | 32'h40000000; n_drop = n_drop + 1;
            end else begin
              q = free_slot(0);
              if (q >= 0) begin
                if (pe1[24]) ipcr[pidx(ad, hop)] = ipcr[pidx(ad, hop)] + 1;
                for (p = 0; p < nn; p = p + 1) sbuf[q*SW + p] = stg[ad*SW + p];
                s_v[q] = 1; s_kind[q] = 2; s_in[q] = ad; s_hop[q] = hop; s_len[q] = nn; s_dest[q] = pe0[16:11]; s_seq[q] = seqc; seqc = seqc + 1; s_rdy[q] = 0;
              end else n_drop = n_drop + 1;
            end
          end
        end else begin
          n_drop = n_drop + 1;
        end
      end
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------------------------------
  // egress arbitration for adapter ad: picks a slot, returns its index or -1 (class: 0 none, 1 control, 2 tunneled)
  integer pick_slot, pick_cls;
  task pick;
    input integer ad;
    integer q, bestp, bests, bestd;
    reg [31:0] pe0, pe1;
    reg [7:0] oh;
    reg ok, older;
    integer r;
    reg [63:0] bseq;
    begin
      pick_slot = -1; pick_cls = 0;
      // generated / forwarded Control Packets (Priority Group 0)
      bseq = 64'hffffffffffffffff;
      for (q = 0; q < NSLOT; q = q + 1)
        if (s_v[q] && s_kind[q] == 3 && s_dest[q] == ad && cyc >= s_rdy[q] && s_seq[q] < bseq) begin
          ok = !is_lane(ad) || fa(4) || window(epcl[pidx(ad, 0)], epcc[pidx(ad, 0)]);
          if (ok) begin bseq = s_seq[q]; pick_slot = q; pick_cls = 1; end
        end
      if (pick_slot < 0) begin
        bestp = 99; bests = -1;
        for (q = 0; q < NSLOT; q = q + 1)
          if (s_v[q] && s_kind[q] == 2) begin
            pe0 = pt0[pidx(s_in[q], s_hop[q])]; pe1 = pt1[pidx(s_in[q], s_hop[q])];
            if (pe0[31] && pe0[16:11] == ad) begin
              older = 0;
              for (r = 0; r < NSLOT; r = r + 1)
                if (r != q && s_v[r] && s_kind[r] == 2 && s_in[r] == s_in[q] && s_hop[r] == s_hop[q] && s_seq[r] < s_seq[q]) older = 1;
              oh = pe0[6:0];
              ok = !is_lane(ad) || fa(4) || !pe1[25] || winp(epcl[pidx(ad, oh)], epcc[pidx(ad, oh)]);
              if (!older && ok && pe1[10:8] < bestp) begin bestp = pe1[10:8]; end
            end
          end
        if (bestp != 99) begin
          // weighted round robin by byte deficit inside the priority group
          bestd = 0;
          for (r = 0; r < 4 && bests < 0; r = r + 1) begin
            for (q = 0; q < NSLOT; q = q + 1)
              if (s_v[q] && s_kind[q] == 2) begin
                pe0 = pt0[pidx(s_in[q], s_hop[q])]; pe1 = pt1[pidx(s_in[q], s_hop[q])];
                if (pe0[31] && pe0[16:11] == ad && pe1[10:8] == bestp) begin
                  older = 0;
                  for (j = 0; j < NSLOT; j = j + 1)
                    if (j != q && s_v[j] && s_kind[j] == 2 && s_in[j] == s_in[q] && s_hop[j] == s_hop[q] && s_seq[j] < s_seq[q]) older = 1;
                  oh = pe0[6:0];
                  ok = !is_lane(ad) || fa(4) || !pe1[25] || winp(epcl[pidx(ad, oh)], epcc[pidx(ad, oh)]);
                  if (!older && ok && bests < 0 && drr[(ad * NADP + s_in[q]) * HS + s_hop[q]] >= (s_len[q] * 4)) bests = q;
                end
              end
            if (bests < 0)
              for (q = 0; q < NSLOT; q = q + 1)
                if (s_v[q] && s_kind[q] == 2) begin
                  pe0 = pt0[pidx(s_in[q], s_hop[q])]; pe1 = pt1[pidx(s_in[q], s_hop[q])];
                  if (pe0[31] && pe0[16:11] == ad && pe1[10:8] == bestp)
                    drr[(ad * NADP + s_in[q]) * HS + s_hop[q]] = drr[(ad * NADP + s_in[q]) * HS + s_hop[q]] + pe1[3:0] * 64;
                end
          end
          if (bests >= 0) begin pick_slot = bests; pick_cls = 2; end
        end
      end
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------------------------------
  integer lm_recs;
  reg [63:0] tsv;
  reg [31:0] crcv;
  reg lm_need;
  initial begin
    $readmemh(F_KINDS, kind);
    $readmemh(F_RCS, rcs);
    $readmemh(F_RRW, rrw);
    $readmemh(F_ACS, acs);
    $readmemh(F_ARW, arw);
    $readmemh(F_AWCLR, awclr);
    $readmemh(F_ARCLR, arclr);
    $readmemh(F_DROM, drom);
    for (i = 0; i < NSLOT; i = i + 1) begin s_v[i] = 0; s_kind[i] = 0; end
    for (i = 0; i < NADP * HS; i = i + 1) begin pt0[i] = 0; pt1[i] = 0; ipca[i] = 0; ipcr[i] = 0; gdue[i] = 0; glast[i] = 0; epcc[i] = 0; epcl[i] = 0; slast[i] = 0; eact[i] = 0; efcf[i] = 0; end
    for (i = 0; i < NADP * NADP * HS; i = i + 1) drr[i] = 0;
    for (i = 0; i < NADP; i = i + 1) begin eg_b[i] = 0; sta[i] = 0; stn[i] = 0; eg_gap[i] = 0; fu_t[i] = 0; fu_n[i] = 0; end
    for (i = 0; i < 8; i = i + 1) caps[i] = 0;
    for (i = 0; i < NADP; i = i + 1) begin hca_p[i] = 0; hca_t[i] = 0; end
    lt_off = 0; pt_act = 0; wake_q = 0; dptx_q = 0;
    // Path 0 of every Lane Adapter: 4 credits
    for (i = 1; i < NADP; i = i + 1) pt0[pidx(i, 0)] = 32'h0000_0000 | (32'd4 << 17);
    stim_a = 0; stim_b = 0;
    enumerated = 0; retry_limit = 0; idx_pcie = 0; evq_n = 0; pn_v = 0; ph_v = 0; sq_cur = 0; cyc = 0; seqc = 1; rr_a = 0; lu_q = 0; hp_last_ev = 0; rop_done = 0;
    n_fwd = 0; n_ctrl = 0; n_drop = 0; n_grants = 0; n_syncs = 0; n_deliv = 0;
    tx_v = 0; tx_sop = 0; tx_eop = 0; tx_d = 0; rx_rdy = {NADP{1'b1}};
    for (i = 0; i < NADP; i = i + 1) pa_n[i] = 0;
    if (HOST) enumerated = 0;
  end

  always @(posedge clk) begin
    cyc = cyc + 1;
    tx_v <= 0; tx_sop <= 0; tx_eop <= 0;
    // ---- link events
    for (a = 1; a < NADP; a = a + 1) if (is_lane0(a)) begin
      if (link_up[a] && !lu_q[a]) begin
        acs[aidx(a, 4)] = acs[aidx(a, 4)] | 32'h40000000;                 // Plugged
        acs[aidx(a, 22 + 18)] = acs[aidx(a, 22 + 18)] | 32'h00002000;     // Router Detected
        acs[aidx(a, 9 + 1)] = (acs[aidx(a, 9 + 1)] & ~(32'hf << 26)) | 0;
        ipca[pidx(a, 0)] = 4; ipcr[pidx(a, 0)] = 0; epcc[pidx(a, 0)] = 0; epcl[pidx(a, 0)] = 0; gdue[pidx(a, 0)] = 1; glast[pidx(a, 0)] = cyc; eact[pidx(a, 0)] = 1;
        if (is_dfp(a) && enumerated) begin post_event(1'b1, a, 0); if (fa(12)) post_event(1'b1, a, 0); end
      end
      if (!link_up[a] && lu_q[a]) begin
        acs[aidx(a, 4)] = (acs[aidx(a, 4)] & ~32'h40000000) | ((is_dfp(a)) ? 32'h80000000 : 32'h0);
        acs[aidx(a, 9 + 1)] = acs[aidx(a, 9 + 1)] | (32'h7 << 26);
        for (s = 0; s < NSLOT; s = s + 1) if (s_v[s]) s_v[s] = 0;
        // the credit state of the Link's Paths is gone with the Link
        for (j = 1; j < HS; j = j + 1) begin ipca[pidx(a, j)] = 0; ipcr[pidx(a, j)] = 0; gdue[pidx(a, j)] = 0; epcc[pidx(a, j)] = 0; epcl[pidx(a, j)] = 0; end
        if (is_dfp(a) && enumerated) post_event(1'b1, a, 1);
        if (!is_dfp(a)) begin
          // Upstream Facing Port disconnected: back to Uninitialized
          enumerated = 0; rcs[3] = rcs[3] & 32'h7fffffff; rcs[5] = 0; rcs[6] = rcs[6] & ~32'h03000000;
          for (i = 0; i < NADP; i = i + 1) for (j = 1; j < HS; j = j + 1) begin pt0[pidx(i, j)] = 0; pt1[pidx(i, j)] = 0; eact[pidx(i, j)] = 0; ipca[pidx(i, j)] = 0; ipcr[pidx(i, j)] = 0; gdue[pidx(i, j)] = 0; epcc[pidx(i, j)] = 0; epcl[pidx(i, j)] = 0; end
          for (i = 0; i < 8; i = i + 1) caps[i] = 0;
          evq_n = 0; pn_v = 0; ph_v = 0;
        end
      end
    end
    lu_q = link_up;
    // ---- Time Posting (7.6.3): when Post Time > 0 and <= the Host Router Time (a Device Router follows simulation time) LocalTime takes the Post Local Time and Post Time clears
    sim_ns = (cyc * CLK_PS) / 1000;
    if (pt_act) begin
      ptv = {rcs[52], rcs[51]};
      hr_ns = (HOST != 0) ? (sim_ns + lt_off) : sim_ns;
      if (ptv != 0 && (ptv <= hr_ns || fa(22))) begin
        lt_off = {rcs[50], rcs[49]} - sim_ns + (fa(24) ? 64'd200000000 : 64'd0);
        rcs[51] = 0; rcs[52] = 0; pt_act = 0;
      end
    end
    // ---- DP BW Allocation Mode (10.7): the DPTX enables the mode / writes REQUESTED_BW; the DP IN Adapter reflects it in ADP_DP_CS_8 (DPME bit 30, DPTX Req bit 31, Requested BW 7:0) and sends a
    // DP_BW Notification Packet with its Adapter Number
    if (HOST != 0 && dptx_i[15] && !dptx_q) begin
      dn = 0; da = 0;
      for (a = 1; a < NADP; a = a + 1) if (kind[a] == 8) begin if (dn == dptx_i[12]) da = a; dn = dn + 1; end
      if (da != 0) begin
        if (!dptx_i[14]) begin
          acs[aidx(da, 17)] = acs[aidx(da, 17)] | 32'h4000_0000;
          if (!fa(27)) post_event(1'b0, 8'd32, da);
        end else begin
          acs[aidx(da, 17)] = (acs[aidx(da, 17)] & 32'h4000_0000) | 32'h8000_0000 | dptx_i[7:0];
          if (!fa(27)) post_event(1'b0, 8'd32, da);
          if (fa(28)) acs[aidx(da, 17)] = acs[aidx(da, 17)] & ~32'h8000_0000;
        end
      end
    end
    dptx_q = dptx_i[15];
    // ---- PCIe Wake in the Enumerated state (11.1.4.2): Enumerated State PCIe Wake (ROUTER_CS_5 bit 4) set and Sleep Ready (ROUTER_CS_6 bit 0) clear
    if (wake_i && !wake_q && enumerated && HOST == 0 && !fa(26) && (fa(25) || (rcs[5][4] && !rcs[6][0]))) post_event(1'b0, 8'd35, 8'd0);
    wake_q = wake_i;
    // ---- the Internal USB3 Host Controller of the Host Router: Ack after the Request (within tSetHCA; defect 19 takes 101 ms), Consumed Bandwidth while the Ack bit is 0: what it needs (up 300,
    // down 500 units) at most the Allocated Bandwidth (defect 20 does not limit it); defect 21 raises the Ack bit without a Request
    for (a = 1; a < NADP; a = a + 1) if (HOST != 0 && kind[a] == 11) begin
      if (hca_p[a] && cyc >= hca_t[a] + (fa(19) ? 101000 : 20) * US) begin hca_p[a] = 0; acs[aidx(a, 10)] = acs[aidx(a, 10)] | 32'h8000_0000; end
      if (fa(21) && cyc > 5000 * US) acs[aidx(a, 10)] = acs[aidx(a, 10)] | 32'h8000_0000;
      if (!acs[aidx(a, 10)][31]) begin
        bwc = 0;
        bwc[11:0]  = (fa(20) || acs[aidx(a, 11)][11:0] > 300) ? 12'd300 : acs[aidx(a, 11)][11:0];
        bwc[23:12] = (fa(20) || acs[aidx(a, 11)][23:12] > 500) ? 12'd500 : acs[aidx(a, 11)][23:12];
        acs[aidx(a, 10)] = bwc;
      end
    end
    // ---- ingress assembly
    for (a = 1; a < NADP; a = a + 1) begin
      if (rx_v[a]) begin
        if (rx_sop[a]) stn[a] = 0;
        if (stn[a] < SW) stg[a*SW + stn[a]] = rx_d[a*32 +: 32];
        stn[a] = stn[a] + 1;
        if (rx_eop[a]) begin
          if (is_lane(a) ? link_up[a] : 1'b1) ingest(a, stn[a]);
          stn[a] = 0;
        end
      end
    end
    // ---- Control Adapter: one packet per clock
    found = 0;
    for (s = 0; s < NSLOT && !found; s = s + 1)
      if (s_v[s] && s_kind[s] == 1) begin
        found = 1;
        control(s, s_in[s]);
        ipca[pidx(s_in[s], 0)] = ipca[pidx(s_in[s], 0)] + 1; gdue[pidx(s_in[s], 0)] = 1;
        s_v[s] = 0;
      end
    // ---- events: notifications and hot plug, one pending of each, retransmission after the Notification Timeout
    if (evq_n != 0 && enumerated) begin
      if (!evq_k[0] && !pn_v) begin
        pn_v = 1; pn_c = evq_c[0]; pn_i = evq_i[0]; pn_t = cyc; pn_r = 0;
        if (!needs_ack(evq_c[0])) pn_v = 0;
        else if (caps[2][0] && !fa(13)) begin sq_cur = !sq_cur; end
        pn_sq = caps[2][0] ? sq_cur : 1'b0;
        send_notif(pn_c, pn_i, pn_sq);
        for (i = 0; i < 7; i = i + 1) begin evq_k[i] = evq_k[i+1]; evq_c[i] = evq_c[i+1]; evq_i[i] = evq_i[i+1]; end
        evq_n = evq_n - 1;
      end else if (evq_k[0] && (!ph_v || fa(16))) begin
        ph_v = 1; ph_a = evq_c[0]; ph_u = evq_i[0][0]; ph_t = cyc; ph_r = 0;
        cw[0] = {1'b1, 7'h0, rcs[3][23:0]}; cw[1] = rcs[2]; cw[2] = {ph_u, 25'h0, ph_a};
        queue_ctrl(UPSTREAM, 4'd5, 3, 0);
        for (i = 0; i < 7; i = i + 1) begin evq_k[i] = evq_k[i+1]; evq_c[i] = evq_c[i+1]; evq_i[i] = evq_i[i+1]; end
        evq_n = evq_n - 1;
      end
    end
    if (rop_done) begin rop_done = 0; end
    if (ROUTER_ID == 1 && enumerated && (stim == 1 || stim == 2)) begin
      if (!stim_a && cyc > 6000 * US) begin stim_a = 1; post_event(1'b0, 8'd1, 8'd3); end
      if (stim == 2 && !stim_b && stim_a && cyc > 20000 * US && !pn_v && evq_n == 0) begin stim_b = 1; post_event(1'b0, 8'd1, 8'd4); end
    end
    if (pn_v && cyc >= pn_t + ((rcs[4][7:0] == 0 ? 10 : rcs[4][7:0]) * TICK_MS) * (fa(10) ? 3 : 1)) begin
      if (!(caps[4][0] && pn_r >= retry_limit)) begin
        pn_t = cyc; pn_r = pn_r + 1; send_notif(pn_c, pn_i, pn_sq);
      end else pn_v = 0;
    end
    if (ph_v && cyc >= ph_t + ((rcs[4][7:0] == 0 ? 10 : rcs[4][7:0]) * TICK_MS)) begin
      if (!(caps[4][0] && ph_r >= retry_limit)) begin
        ph_t = cyc; ph_r = ph_r + 1;
        cw[0] = {1'b1, 7'h0, rcs[3][23:0]}; cw[1] = rcs[2]; cw[2] = {ph_u, 25'h0, ph_a};
        queue_ctrl(UPSTREAM, 4'd5, 3, 0);
      end else ph_v = 0;
    end
    // ---- egress
    nq = 0;
    for (s = 0; s < NSLOT; s = s + 1) if (s_v[s]) nq = nq + 1;
    for (e = 1; e < NADP; e = e + 1) begin
      if (eg_b[e]) begin
        // next DW of the packet in flight
        tx_v[e] <= 1; tx_sop[e] <= (eg_i[e] == 0); tx_eop[e] <= (eg_i[e] == eg_n[e] - 1);
        tx_d[e*32 +: 32] <= eg_w[e*SW + eg_i[e]];
        eg_i[e] = eg_i[e] + 1;
        if (eg_i[e] == eg_n[e]) eg_b[e] = 0;
      end else if (!is_lane(e) || (is_lane0(e) && link_up[e])) begin
        lm_need = 0; lm_recs = 0;
        if (is_lane(e)) begin
          // Credit Grant Records
          for (h = 0; h < HS; h = h + 1)
            if (((h == 0) || (pt0[pidx(e, h)][31] && pt1[pidx(e, h)][24])) && (gdue[pidx(e, h)] || cyc >= glast[pidx(e, h)] + GRANT_PERIOD * (fa(5) ? 4 : 1)) && lm_recs < 31) begin
              k = ipca[pidx(e, h)] + ((fa(3) && ipcr[pidx(e, h)] != 0) ? 3 : 0);
              rec_w(e, lm_recs, h, k);
              lm_recs = lm_recs + 1; gdue[pidx(e, h)] = 0; glast[pidx(e, h)] = cyc;
            end
          if (lm_recs > 0) begin
            eg_w[e*SW] = hdr(4'd1, 1'b0, 7'd1, lm_recs * 4);
            eg_n[e] = 1 + lm_recs; lm_need = 1; n_grants = n_grants + 1;
          end else begin
            // Path Credit Sync for every flow controlled egress Path
            for (h = 8; h < HS && !lm_need; h = h + 1)
              if (eact[pidx(e, h)] && efcf[pidx(e, h)] && cyc >= slast[pidx(e, h)] + SYNC_PERIOD) begin
                eg_w[e*SW] = hdr(4'd0, 1'b1, h, 9'd4);
                k = epcc[pidx(e, h)] - (fa(6) ? 1 : 0);
                eg_w[e*SW + 1] = {8'h00, 8'h00, k[7:0], 8'h00};
                eg_w[e*SW + 1][7:0] = crc8({8'h00, eg_w[e*SW + 1][31:8]}, 8'h00);
                eg_n[e] = 2; lm_need = 1; slast[pidx(e, h)] = cyc; n_syncs = n_syncs + 1;
              end
          end
        end
        if (!lm_need && is_dfp(e) && is_lane0(e) && link_up[e] && acs[aidx(e, 20)][15] && acs[aidx(e, 21)][31:16] != 0 && cyc >= fu_t[e] + acs[aidx(e, 21)][31:16] * US) begin
          // Time Sync: a Follow-Up Packet (7.3.3.2, Figure 7-22): HopID 3, PDF 1, 60 bytes; the time stamps are the Local Time (ns.16), S2U after DirSwitchN - 1 handshakes
          tsv = (cyc * CLK_PS * 65536) / 1000;
          fu_t[e] = cyc; fu_n[e] = fu_n[e] + 1;
          eg_w[e*SW] = hdr(4'd1, 1'b0, 7'd3, 9'd60);
          for (k = 0; k < 15; k = k + 1) eg_w[e*SW + 1 + k] = 32'h0;
          eg_w[e*SW + 2] = tsv[63:32]; eg_w[e*SW + 3] = tsv[31:0];
          eg_w[e*SW + 4] = tsv[63:32]; eg_w[e*SW + 5] = tsv[31:0];
          eg_w[e*SW + 9] = {((fu_n[e] >= acs[aidx(e, 21)][15:8]) ? 1'b1 : 1'b0), 31'h0};
          crcv = 32'hffffffff;
          for (k = 0; k < 14; k = k + 1) crcv = crcdw(crcv, eg_w[e*SW + 1 + k]);
          eg_w[e*SW + 15] = ~crcv;
          eg_n[e] = 16; lm_need = 1;
        end
        if (lm_need) begin
          eg_b[e] = 1; eg_i[e] = 0;
          tx_v[e] <= 1; tx_sop[e] <= 1; tx_eop[e] <= (eg_n[e] == 1); tx_d[e*32 +: 32] <= eg_w[e*SW];
          eg_i[e] = 1; if (eg_n[e] == 1) eg_b[e] = 0;
        end else begin
          if (nq != 0) pick(e); else begin pick_slot = -1; pick_cls = 0; end
          if (pick_slot >= 0) begin
            s = pick_slot;
            for (j = 0; j < s_len[s]; j = j + 1) eg_w[e*SW + j] = sbuf[s*SW + j];
            eg_n[e] = s_len[s];
            if (pick_cls == 2) begin
              // remap the HopID, fix the HEC
              pe0_t = pt0[pidx(s_in[s], s_hop[s])];
              eg_w[e*SW][22:16] = pe0_t[6:0];
              if (fa(2)) eg_w[e*SW][25] = 1'b1;
              eg_w[e*SW][7:0] = crc8(eg_w[e*SW][31:8], 8'h55);
              if (fa(1)) eg_w[e*SW][7:0] = eg_w[e*SW][7:0] ^ 8'h01;
              // dequeue: credits return at the ingress, count at the egress
              if (is_lane(s_in[s]) && pt1[pidx(s_in[s], s_hop[s])][24]) begin ipca[pidx(s_in[s], s_hop[s])] = ipca[pidx(s_in[s], s_hop[s])] + 1; gdue[pidx(s_in[s], s_hop[s])] = 1; end
              epcc[pidx(e, pe0_t[6:0])] = epcc[pidx(e, pe0_t[6:0])] + 1;
              drr[(e * NADP + s_in[s]) * HS + s_hop[s]] = drr[(e * NADP + s_in[s]) * HS + s_hop[s]] - (s_len[s] * 4);
              n_fwd = n_fwd + 1;
            end else begin
              if (is_lane(e)) epcc[pidx(e, 0)] = epcc[pidx(e, 0)] + 1;
            end
            if (!is_lane(e)) n_deliv[e*32 +: 32] = n_deliv[e*32 +: 32] + 1;
            s_v[s] = 0;
            eg_b[e] = 1; eg_i[e] = 0;
            tx_v[e] <= 1; tx_sop[e] <= 1; tx_eop[e] <= (eg_n[e] == 1); tx_d[e*32 +: 32] <= eg_w[e*SW];
            eg_i[e] = 1; if (eg_n[e] == 1) eg_b[e] = 0;
          end
        end
      end
    end
    // ---- back pressure on the Protocol Adapter and Host Interface streams: a stream may start a packet only while enough packet buffers are free (the buffers the Lane
    // Adapters were granted credits for are kept back) and the Adapter holds fewer than PA_MAX packets
    nfree = 0;
    for (a = 0; a < NADP; a = a + 1) pa_n[a] = 0;
    for (s = 0; s < NSLOT; s = s + 1) begin
      if (!s_v[s]) nfree = nfree + 1;
      else if ((s_kind[s] == 1 || s_kind[s] == 2) && !is_lane(s_in[s])) pa_n[s_in[s]] = pa_n[s_in[s]] + 1;
    end
    for (a = 0; a < NADP; a = a + 1) rx_rdy[a] <= is_lane(a) || (nfree >= FREE_RES && pa_n[a] < PA_MAX);
  end
  reg [31:0] pe0_t;

  task rec_w;
    input integer ad; input integer idx; input integer hp; input integer cr;
    reg [31:0] w;
    begin
      w = {1'b0, 8'h00, hp[6:0], cr[7:0], 8'h00};
      w[7:0] = crc8({8'h00, w[31:8]}, 8'h00);
      eg_w[ad*SW + 1 + idx] = w;
    end
  endtask
endmodule
