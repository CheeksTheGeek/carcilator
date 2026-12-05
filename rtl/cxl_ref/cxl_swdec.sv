// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL switch decode reference: the Type 1 headers, ACS capabilities and routing decisions of a single-level switch (one Upstream Switch Port = index 0, NDSP Downstream
// Switch Ports = indices 1..NDSP with Port Number PORTNO0 + index - 1), written from PCIe Base 6.0 7.5.1.3 (Type 1 header), 7.5.1.1.3 (Command), 7.3.3 (configuration
// routing), 2.2.4.1 (address routing), 6.12 / 7.7.11 (ACS) independently of crates/cxl (swcfg.rs / swref.rs / swacs.rs): its own register file built from the RAW
// configuration writes, its own decode. The Rust foreign module (crates/cxl-carc swtop.rs) sends one query per clock and takes the reply two clocks later:
//
//   q_kind 1  configuration request   q_addr {off[11:0] @ 43:32, wr @ 17, type1 @ 16, dev[4:0] @ 12:8, bus[7:0] @ 7:0}, q_val = write data
//          2  memory request          q_addr = address, q_aux[0] = 64-bit header format
//          3  I/O request             q_addr[31:0] = address
//          4  Upstream Request        q_port = ingress Downstream Port (0-based), q_val[15:0] = Requester ID, q_aux {posted @ 3, io @ 2, AT @ 1:0}, q_addr = address
//          5  Upstream Completion     q_port, q_val[15:0] = Requester ID of the destination, q_aux[0] = Relaxed Ordering
//   r_val[31:0] = class | port << 8 | status << 16 | type0 << 24, class 0 reject (Unsupported Request), 1 Upstream Port, 2 forward / peer on port, 3 Upstream, 4 ACS Violation,
//                 5 header of Downstream Port; status = Completion status sent or FF; class FE: undefined by the specification.  r_val[63:32] = register data of a header read.
//
// +FAULT=n (input `fault`) makes the decode break one rule (the Rust checker must catch exactly that rule):
//    99  forward a memory request nobody claims on port 0                                 CXL-SW6        100  forward a non-prefetchable hit on the next port    CXL-SW5
//   101  forward a prefetchable hit on the next port                                      CXL-SW7        102  Address[19:0] of the pf limit decode as 00000h        CXL-SW7
//   103  prefetchable decode ignores Address[63:32]                                       CXL-SW6        104  I/O hit on the next port                              CXL-SW8
//   105  Address[11:0] of the I/O limit decode as 000h                                    CXL-SW8        106  an I/O request nobody claims goes to port 0           CXL-SW9
//   107  16-bit I/O bridge ignores Address[31:16]                                         CXL-SW9        108  I/O Space Enable ignored                              CXL-SW9
//   109  Prefetchable Base / Limit read nibble 0                                          CXL-SW10       110  I/O upper 16 bits writable on a 16-bit bridge          CXL-SW10
//   111  Bus Master Enable ignored                                                        CXL-SW11       112  peer request sent Upstream without an ACS control     CXL-SW12
//   120  Source Validation off                                                            CXL-AC1        121  Source Validation: Subordinate exclusive              CXL-AC1
//   122  Translation Blocking off                                                         CXL-AC2        123  Request Redirect off (Egress Control off)            CXL-AC3
//   124  Completion Redirect off                                                          CXL-AC4        125  Completion Redirect also redirects RO Completions    CXL-AC4
//   126  Upstream Forwarding off                                                          CXL-AC5        127  Egress Control off                                   CXL-AC6
//   128  Egress Control Vector bit inverted                                               CXL-AC6        129  Direct Translated P2P off                            CXL-AC7
//   130  ACS control bits writable without capability                                     CXL-AC8        131  own Egress Control Vector bit writable               CXL-AC8
//   132  violated Non-Posted request gets no Completion                                   CXL-AC9        133  violated request completed with UR status           CXL-AC9
//   134  Signaled Target Abort not set                                                    CXL-AC9
`timescale 1ps/1ps

module cxl_swdec #(
  parameter integer NDSP    = 2,
  parameter integer PORTNO0 = 1,
  parameter integer IO16    = 2        // bit i set: Downstream Port i is a 16-bit I/O bridge (upper 16 bits registers read-only 0)
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic        q_v,
  input  logic [3:0]  q_kind,
  input  logic [3:0]  q_port,
  input  logic [63:0] q_addr,
  input  logic [31:0] q_val,
  input  logic [15:0] q_aux,
  output logic        r_v,
  output logic [63:0] r_val
);
  localparam integer N = NDSP + 1;

  // register file, index 0 = Upstream Port
  logic [15:0] cmd  [0:N-1];
  logic [7:0]  pri  [0:N-1];
  logic [7:0]  sec  [0:N-1];
  logic [7:0]  sub  [0:N-1];
  logic [31:0] bar0;
  logic [7:0]  iob  [0:N-1];
  logic [7:0]  iol  [0:N-1];
  logic [15:0] iobu [0:N-1];
  logic [15:0] iolu [0:N-1];
  logic [15:0] mb   [0:N-1];
  logic [15:0] ml   [0:N-1];
  logic [15:0] pb   [0:N-1];
  logic [15:0] pl   [0:N-1];
  logic [31:0] pbu  [0:N-1];
  logic [31:0] plu  [0:N-1];
  logic        sta  [0:N-1];
  logic [15:0] actl [0:N-1];
  logic [31:0] aecv [0:N-1];

  integer k;
  initial begin
    for (k = 0; k < N; k = k + 1) begin
      cmd[k] = 0; pri[k] = 0; sec[k] = 0; sub[k] = 0; iob[k] = 0; iol[k] = 0; iobu[k] = 0; iolu[k] = 0; mb[k] = 0; ml[k] = 0; pb[k] = 0; pl[k] = 0;
      pbu[k] = 0; plu[k] = 0; sta[k] = 0; actl[k] = 0; aecv[k] = 0;
    end
    bar0 = 0;
    r_v = 0;
    r_val = 0;
  end

  function automatic logic is_io16(input integer p);
    is_io16 = (p >= 1) && ((IO16 >> (p - 1)) & 1);
  endfunction

  // ---- windows (7.5.1.3.6 to 7.5.1.3.11): Address[19:0] of a base are 0 and of a limit F FFFFh (memory); Address[11:0] of an I/O base 000h, of a limit FFFh
  function automatic logic [63:0] np_base(input integer p);   np_base = {32'b0, mb[p], 16'b0};                    endfunction
  function automatic logic [63:0] np_lim(input integer p);    np_lim  = {32'b0, ml[p], 16'b0} | 64'hF_FFFF;       endfunction
  function automatic logic [63:0] pf_base(input integer p);   pf_base = {pbu[p], pb[p], 16'b0};                    endfunction
  function automatic logic [63:0] pf_lim(input integer p);    pf_lim  = {plu[p], pl[p], 16'b0} | 64'hF_FFFF;       endfunction
  function automatic logic [63:0] io_base(input integer p);   io_base = {32'b0, (is_io16(p) ? 16'b0 : iobu[p]), iob[p], 8'b0};   endfunction
  function automatic logic [63:0] io_lim(input integer p);    io_lim  = {32'b0, (is_io16(p) ? 16'b0 : iolu[p]), iol[p], 8'b0} | 64'hFFF; endfunction

  function automatic logic in_np(input integer p, input logic [63:0] a);
    in_np = (np_base(p) <= np_lim(p)) && (a >= np_base(p)) && (a <= np_lim(p));
  endfunction

  function automatic logic in_pf(input integer p, input logic [63:0] a);
    logic [63:0] x;
    x = (fault == 103 && pbu[p] == 0 && plu[p] == 0) ? {32'b0, a[31:0]} : a;
    in_pf = (pf_base(p) <= pf_lim(p)) && (x >= pf_base(p)) && ((fault == 102) ? (x <= (pf_lim(p) & ~64'hF_FFFF)) : (x <= pf_lim(p)));
  endfunction

  logic ds_io;   // set while a downstream I/O request is decoded: the I/O decode faults 105 and 107 act on that path only
  initial ds_io = 0;

  function automatic logic in_io(input integer p, input logic [63:0] a);
    logic [63:0] x, b, l;
    x = a; b = io_base(p); l = io_lim(p);
    if (fault == 107 && ds_io && is_io16(p)) begin x = {48'b0, a[15:0]}; b = {48'b0, b[15:0]}; l = {48'b0, l[15:0]}; end
    in_io = (b <= l) && (x >= b) && ((fault == 105 && ds_io) ? (x <= (l & ~64'hFFF)) : (x <= l));
  endfunction

  function automatic logic in_mem(input integer p, input logic [63:0] a);
    in_mem = in_np(p, a) || in_pf(p, a);
  endfunction

  function automatic logic bar_hit(input logic [63:0] a);
    bar_hit = cmd[0][1] && (bar0 != 0) && (a >= {32'b0, bar0}) && (a < ({32'b0, bar0} + 64'h1_0000));
  endfunction

  // ---- ACS capability of a Downstream Port (7.7.11): controls 0..6 implemented, Egress Control Vector Size 8
  function automatic logic [31:0] ecv_mask(input integer p);
    ecv_mask = 32'hFF & ~(32'b1 << (PORTNO0 + p - 1));
  endfunction

  // ---- configuration header read of port p at byte offset off
  function automatic logic [31:0] hdr_rd(input integer p, input logic [11:0] off);
    logic [31:0] v;
    v = 0;
    case (off)
      12'h000: v = (p == 0) ? 32'h0A00_1E98 : {16'h0A10 + p[15:0] - 16'd1, 16'h1E98};
      12'h004: v = {16'b0, cmd[p]};
      12'h008: v = 32'h0604_0000;
      12'h00C: v = 32'h0001_0000;
      12'h010: v = (p == 0) ? bar0 : 32'b0;
      12'h018: v = {8'b0, sub[p], sec[p], pri[p]};
      12'h01C: v = {4'b0, sta[p], 11'b0, ((p >= 1 && is_io16(p)) ? 8'h00 : 8'h01) | iol[p], ((p >= 1 && is_io16(p)) ? 8'h00 : 8'h01) | iob[p]};
      12'h020: v = {ml[p], mb[p]};
      12'h024: v = {pl[p] | ((fault == 109 && p == 1) ? 16'h0 : 16'h1), pb[p] | ((fault == 109 && p == 1) ? 16'h0 : 16'h1)};
      12'h028: v = pbu[p];
      12'h02C: v = plu[p];
      12'h030: v = (is_io16(p) && fault != 110) ? 32'b0 : {iolu[p], iobu[p]};
      12'h100: v = (p >= 1) ? 32'h0001_000D : 32'b0;
      12'h104: v = (p >= 1) ? {actl[p], 16'h087F} : 32'b0;
      12'h108: v = (p >= 1) ? aecv[p] : 32'b0;
      default: v = 0;
    endcase
    hdr_rd = v;
  endfunction

  // the I/O Base / Limit registers read the 32-bit I/O capability nibble 1h only when the bridge has 32-bit I/O addressing: the field above is composed so that the
  // low nibble of a 16-bit bridge reads 0; the registers store only bits 7:4

  // ---- registers written by the query below (blocking temporaries)
  integer      cls;       // class of the reply
  integer      prt;       // port field
  integer      st;        // status field (255 = none)
  integer      t0;
  logic [31:0] rdata;
  integer      p_h;       // header selected by a configuration request
  integer      d;
  integer      ing;       // ingress index (1-based)
  logic        found;
  logic        viol;
  logic [63:0] ad;
  logic [7:0]  bus;
  logic [4:0]  dev;
  logic [11:0] off;
  logic        type1, wr, io, posted, ro;
  logic [1:0]  at;
  logic [15:0] rid;
  logic [7:0]  rbus;
  integer      tgt;       // target of an Upstream TLP: -1 upstream, 0 Upstream Port BAR, j >= 1 Downstream Port j
  logic        e, r, v, bit_;
  logic [31:0] w;
  integer      peer_idx;

  always @(posedge clk) begin
    r_v <= 1'b0;
    if (rst_n && q_v) begin
      cls = 0; prt = 0; st = 255; t0 = 0; rdata = 32'b0;
      ad = q_addr;
      case (q_kind)
        // ------------------------------------------------------------------------------------------------------------ configuration request (7.3.3)
        4'd1: begin
          bus = q_addr[7:0]; dev = q_addr[12:8]; type1 = q_addr[16]; wr = q_addr[17]; off = q_addr[43:32];
          p_h = -1;
          if (!type1) begin
            if (bus == pri[0] && dev == 0) begin cls = 1; p_h = 0; end
          end else if (bus == sec[0]) begin
            if (dev < NDSP) begin cls = 5; prt = dev; p_h = dev + 1; end
          end else begin
            found = 0;
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && sec[d+1] != 0 && bus >= sec[d+1] && bus <= sub[d+1]) begin
                found = 1; cls = 2; prt = d; t0 = (bus == sec[d+1]);
              end
            end
          end
          if (p_h >= 0) begin
            if (wr) begin
              w = q_val;
              case (off)
                12'h004: cmd[p_h] <= w[15:0] & 16'h7;
                12'h010: if (p_h == 0) bar0 <= w & 32'hFFFF_0000;
                12'h018: begin pri[p_h] <= w[7:0]; sec[p_h] <= w[15:8]; sub[p_h] <= w[23:16]; end
                12'h01C: begin iob[p_h] <= w[7:0] & 8'hF0; iol[p_h] <= w[15:8] & 8'hF0; if (w[27]) sta[p_h] <= 1'b0; end
                12'h020: begin mb[p_h] <= w[15:0] & 16'hFFF0; ml[p_h] <= w[31:16] & 16'hFFF0; end
                12'h024: begin pb[p_h] <= w[15:0] & 16'hFFF0; pl[p_h] <= w[31:16] & 16'hFFF0; end
                12'h028: pbu[p_h] <= w;
                12'h02C: plu[p_h] <= w;
                12'h030: if (!is_io16(p_h) || fault == 110) begin iobu[p_h] <= w[15:0]; iolu[p_h] <= w[31:16]; end
                12'h104: if (p_h >= 1) actl[p_h] <= w[31:16] & ((fault == 130) ? 16'h1FFF : 16'h007F);
                12'h108: if (p_h >= 1) aecv[p_h] <= w & ((fault == 131) ? 32'hFF : ecv_mask(p_h));
                default: ;
              endcase
            end else begin
              rdata = hdr_rd(p_h, off);
            end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ memory request from the Upstream link (2.2.4.1, 7.5.1.3.8 to 7.5.1.3.10)
        4'd2: begin
          if (q_aux[0] && q_addr[63:32] == 0) begin cls = 254; end
          else if (bar_hit(ad)) cls = 1;
          else if (!cmd[0][1] || !in_mem(0, ad)) begin cls = 0; end
          else begin
            found = 0;
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && cmd[d+1][1] && in_mem(d+1, ad)) begin
                found = 1; cls = 2; prt = d;
                if (fault == 100 && !in_pf(d+1, ad)) prt = (d + 1) % NDSP;
                if (fault == 101 && in_pf(d+1, ad) && !in_np(d+1, ad)) prt = (d + 1) % NDSP;
              end
            end
          end
          if (cls == 0 && fault == 99) begin cls = 2; prt = 0; end
        end
        // ------------------------------------------------------------------------------------------------------------ I/O request (7.5.1.3.6)
        4'd3: begin
          ad = {32'b0, q_addr[31:0]};
          ds_io = 1;
          if ((cmd[0][0] || fault == 108) && in_io(0, ad)) begin
            found = 0;
            for (d = 0; d < NDSP; d = d + 1) begin
              if (!found && (cmd[d+1][0] || fault == 108) && in_io(d+1, ad)) begin
                found = 1; cls = 2; prt = d;
                if (fault == 104) prt = (d + 1) % NDSP;
              end
            end
          end
          if (cls == 0 && fault == 106) begin cls = 2; prt = 0; end
          ds_io = 0;
        end
        // ------------------------------------------------------------------------------------------------------------ Upstream Request at a Downstream Port (7.5.1.1.3, 6.12)
        4'd4: begin
          ing = q_port + 1;
          rid = q_val[15:0]; rbus = rid[15:8]; at = q_aux[1:0]; io = q_aux[2]; posted = q_aux[3];
          viol = 0; tgt = -1; peer_idx = 0;
          if (!cmd[ing][2] && fault != 111) begin
            cls = 0; st = posted ? 255 : 1;
          end else begin
            if (actl[ing][0] && fault != 120 && !(rbus >= sec[ing] && ((fault == 121) ? (rbus < sub[ing]) : (rbus <= sub[ing])))) viol = 1;
            if (!io && actl[ing][1] && fault != 122 && at != 0) viol = 1;
            if (viol) begin
              cls = 4; st = posted ? 255 : ((fault == 133) ? 1 : 4);
              if (fault == 132 && !posted) st = 255;
              if (fault != 134) sta[ing] <= 1'b1;
            end else begin
              // normal routing target
              found = 0;
              if (io) begin
                for (d = 0; d < NDSP; d = d + 1) if (!found && cmd[d+1][0] && in_io(d+1, ad)) begin found = 1; tgt = d + 1; end
              end else begin
                if (bar_hit(ad)) begin found = 1; tgt = 0; end
                for (d = 0; d < NDSP; d = d + 1) if (!found && cmd[d+1][1] && in_mem(d+1, ad)) begin found = 1; tgt = d + 1; end
              end
              if (tgt == -1) cls = 3;
              else if (tgt == 0) cls = 1;
              else if (tgt == ing) begin
                if (actl[ing][4] && fault != 126) cls = 3;
                else begin cls = 254; st = posted ? 255 : 1; end   // undefined by the specification (6.12.1.1): the Rust side does not judge it
              end else begin
                peer_idx = tgt - 1;
                if (!io && actl[ing][6] && fault != 129 && at == 2) begin cls = 2; prt = peer_idx; end
                else begin
                  e = actl[ing][5] && fault != 127;
                  r = actl[ing][2];
                  bit_ = ((aecv[ing] >> (PORTNO0 + tgt - 1)) & 1) != 0;
                  v = (fault == 128) ? !bit_ : bit_;
                  if (!e && !r) begin
                    if (fault == 112) cls = 3; else begin cls = 2; prt = peer_idx; end
                  end else if (!e && r) begin
                    if (fault == 123 && !actl[ing][5]) begin cls = 2; prt = peer_idx; end else cls = 3;
                  end else if (e && !r && v) begin
                    cls = 4; st = posted ? 255 : ((fault == 133) ? 1 : 4);
                    if (fault == 132 && !posted) st = 255;
                    if (fault != 134) sta[ing] <= 1'b1;
                  end else if (e && !r && !v) begin cls = 2; prt = peer_idx; end
                  else if (e && r && v) cls = 3;
                  else begin cls = 2; prt = peer_idx; end
                end
              end
            end
          end
        end
        // ------------------------------------------------------------------------------------------------------------ Upstream Completion (routed by Requester ID)
        4'd5: begin
          ing = q_port + 1;
          rbus = q_val[15:8]; ro = q_aux[0];
          found = 0; tgt = -1;
          for (d = 0; d < NDSP; d = d + 1) if (!found && sec[d+1] != 0 && rbus >= sec[d+1] && rbus <= sub[d+1]) begin found = 1; tgt = d + 1; end
          if (tgt == -1) cls = 3;
          else if (tgt == ing) begin
            if (actl[ing][4] && fault != 126) cls = 3; else cls = 254;
          end else begin
            if (actl[ing][3] && fault != 124 && (!ro || fault == 125)) cls = 3;
            else begin cls = 2; prt = tgt - 1; end
          end
        end
        default: cls = 0;
      endcase
      r_val <= {rdata, 7'b0, t0[0], st[7:0], prt[7:0], cls[7:0]};
      r_v <= 1'b1;
    end
  end
endmodule
