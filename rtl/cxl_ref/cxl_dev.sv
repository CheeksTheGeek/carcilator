// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL reference device (Upstream Port) at the Flex Bus link interface of crates/cxl (cxl::mon): one 32-bit beat per clock per direction (v, k, s, d), kind 1 = ordered
// set block (4 beats), 2 = 68B frame (Protocol ID + 66 B flit, 17 beats), 3 = 256B flit (242 B body, 8 B CRC, 6 B FEC: 64 beats).
//
// Written from the CXL Specification 4.0 (6.4 link training, 5 ARB/MUX, 4.2 / 4.3 link layers), independently of the Rust model; the two meet on the link interface and the
// checkers of crates/cxl judge the device's beats. +FAULT=n (parameter FAULT) makes the device break one rule:
//    1  symbol 11 of every modified TS is 1Fh (Vendor ID byte)                                      CXL-FB1
//    2  the Upstream Port starts its Active exchange without waiting for the Downstream Port (a race with the host: not on the run matrix)
//    3  (68B) the fourth copy of the ALMP DWORD differs                                             CXL-AM1
//    4  the device echoes a different CXL.mem enable in its Phase 2 TS2                             CXL-FB5
//    5  (256B CXL.mem) the HDM decoder gives a DPA with bit 6 flipped                              CXL-DV8
//    6  (256B CXL.mem) a read of an undecoded address returns zeros instead of all ones             CXL-DV11
//    7  (256B CXL.mem) the DRS / NDR answer carries the wrong tag                                    CXL-CM9
//    8  (256B CXL.mem) a write is answered with NDR opcode 5 (does not exist)                        CXL-CM7
//    9  (256B CXL.mem) the credit return uses a reserved CRD encoding                               CXL-XF3
//   10  (256B CXL.mem) a flit that returns credits is marked Empty                                   CXL-XF4
//   11  (256B) a bit of the first CRC byte of every CXL.cachemem flit is wrong                         CXL-XF13
//   12  (256B) a bit of the first FEC byte of every CXL.cachemem flit is wrong                         CXL-XF14
//   13  (256B CXL.mem) a reserved (RSVD) bit of the response slot (NDR / DRS, slot 1) is set          CXL-FL14
//
// 256B CXL.mem (Type 3 style): the device decodes M2S Req / RwD with two fixed HDM decoders (a second implementation of the interleave arithmetic of 9.13.1: decoder 0 =
// 256 MB at 0x1000_0000, 2-way at 256 B; decoder 1 = 768 MB at 0x4000_0000, 3-way at 512 B, DPA base 128 MB), backs them with a small written-lines
// table (an unwritten line holds a function of its DPA), answers with S2M DRS (+ 4 data slots) / NDR, one per flit, and returns request credits. It has no CXL.io: the
// registers of the real device are covered Rust <-> Rust (tools/cxl/run_all.sh rr256).
`timescale 1ps/1ps

module cxl_dev #(
  parameter integer CAPS        = 32'h0000_001E,   // Phase 1 advertisement (CXL.io, .mem, .cache, 68B / VH)
  parameter integer PCIE_FLIT   = 0,               // PCIe Flit mode was negotiated by the PCIe training: 256B flits
  parameter integer L0_BEATS    = 64,
  parameter integer SPEED_BEATS = 32,
  parameter integer DEVTYPE     = 2,               // 1, 2 or 3 (CXL.io registers; PROGRAMMABLE = 1)
  parameter integer LL68        = 0,               // 1: CXL.mem link layer in 68B Flit mode (cxl_ll68.svh)
  parameter integer PROGRAMMABLE = 0,               // 1: CXL.io registers and HDM decoders programmed by the host; 0: two fixed decoders, no CXL.io
  parameter integer IDE         = 0                 // link IDE for CXL.cachemem in 68B Flit mode (LL68 = 1): 1 Containment, 2 Skid (cxl_ide68.svh)
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic        viral,
  input  logic        rx_v,
  input  logic [1:0]  rx_k,
  input  logic        rx_s,
  input  logic [31:0] rx_d,
  output logic        tx_v,
  output logic [1:0]  tx_k,
  output logic        tx_s,
  output logic [31:0] tx_d,
  output logic [3:0]  dbg_state,
  output logic [1:0]  dbg_active
);
  localparam [23:0] ENABLES = 24'h040D3F;

  // ---------------------------------------------------------------------------------------------------------------------------
  // receive: assemble blocks
  // ---------------------------------------------------------------------------------------------------------------------------
  logic [31:0] rxw [0:63];
  logic [6:0]  rxn;
  logic [1:0]  rxk;
  logic        blk_v;
  logic [1:0]  blk_k;

  function automatic [6:0] blen(input [1:0] k);
    blen = (k == 2'd1) ? 7'd4 : (k == 2'd2) ? 7'd17 : 7'd64;
  endfunction

  always_ff @(posedge clk) begin
    blk_v <= 1'b0;
    if (!rst_n) begin
      rxn <= 7'd0;
    end else if (rx_v) begin
      if (rx_s) begin
        rxw[0] <= rx_d;
        rxk    <= rx_k;
        rxn    <= 7'd1;
        if (blen(rx_k) == 7'd1) begin
          blk_v <= 1'b1;
          blk_k <= rx_k;
        end
      end else begin
        rxw[rxn[5:0]] <= rx_d;
        if (rxn + 7'd1 == blen(rxk)) begin
          blk_v <= 1'b1;
          blk_k <= rxk;
          rxn   <= 7'd0;
        end else begin
          rxn <= rxn + 7'd1;
        end
      end
    end
  end

  // ---------------------------------------------------------------------------------------------------------------------------
  // transmit: one block at a time, one beat per clock
  // ---------------------------------------------------------------------------------------------------------------------------
  logic [31:0] txw [0:63];
  logic [6:0]  txlen, txi;
  logic [1:0]  txkind;
  logic        txbusy;

`include "cxl_slots.svh"
`include "cxl_phy256.svh"

  logic [23:0] en;
  wire  [23:0] neg_en = en;
`include "cxl_regs.svh"

  // content of a line the host sees from the CXL.cache agent: byte i = (addr >> 6) * 9Eh + 7 i (chunk j of 4, 16 bytes each)
  function automatic [127:0] line_of(input [63:0] addr, input integer chunk);
    reg [127:0] r;
    integer k2;
    begin
      r = 128'd0;
      for (k2 = 0; k2 < 16; k2 = k2 + 1) r[8*k2 +: 8] = ((addr >> 6) * 64'h9E + (chunk * 16 + k2) * 7);
      line_of = r;
    end
  endfunction

  // what the CXL.cachemem transmitter has to send: 1 D2H Rsp, 2 D2H Req, 3 second D2H Req, 4 an S2M response, 5 a D2H data header with data, 6 a credit return only, 0 nothing
  function automatic integer ca_item(input integer dummy);
    integer r2, k3;
    reg any;
    begin
      r2 = 0;
      any = 1'b0;
      for (k3 = 0; k3 < 12; k3 = k3 + 1) if (owe[k3] != 6'd0) any = 1'b1;
      if (ca_snp && c_drsp != 6'd0) r2 = 1;
      else if (ca_st == 3'd1 && c_dreq != 6'd0) r2 = 2;
      else if (ca_st == 3'd3 && c_dreq != 6'd0) r2 = 3;
      else if (ca_st == 3'd5 && c_ddh != 6'd0) r2 = 5;
      else if (rsp_tail != lh && ((rsp_k[lh % 32] == 1'b0 && ldrs != 6'd0) || (rsp_k[lh % 32] == 1'b1 && lndr != 6'd0))) r2 = 4;
      else if (any) r2 = 6;
      ca_item = r2;
    end
  endfunction

  function automatic [127:0] mk_ts(input logic ts2, input logic [1:0] apn, input logic [23:0] flex, input logic [7:0] fault);
    logic [7:0] s11;
    begin
      s11 = (fault == 1) ? 8'h1F : 8'h1E;
      mk_ts = {8'h00, flex[23:16], flex[15:8], flex[7:0], s11, 8'h98, 8'h00, {3'b000, apn, 3'b010},
               (ts2 ? 8'h45 : 8'h4A), (ts2 ? 8'h45 : 8'h4A), 8'hC0, 8'h00, 8'h00, 8'h00, 8'h00, 8'hBC};
      // bytes (15 down to 0): sym15 = 0, sym14..12 = flex[23:16], flex[15:8], flex[7:0], sym11 = 1Eh, sym10 = 98h, sym9 = 0, sym8 = apn | 010b,
      // sym7 = sym6 = identifier, sym5 = C0h, sym4..1 = 0, sym0 = BCh
    end
  endfunction

  // two fixed HDM decoders: {hit, DPA}
  function automatic [64:0] hdm_decode(input [63:0] hpa);
    reg [63:0] off, chunk, dpa;
    reg hit;
    begin
      hit = 1'b0;
      dpa = 64'd0;
      if (hpa >= 64'h1000_0000 && hpa < 64'h2000_0000) begin
        off = hpa - 64'h1000_0000;
        chunk = off >> 8;
        hit = 1'b1;
        dpa = ((chunk / 64'd2) << 8) | (off & 64'hFF);
      end else if (hpa >= 64'h4000_0000 && hpa < 64'h7000_0000) begin
        off = hpa - 64'h4000_0000;
        chunk = off >> 9;
        hit = 1'b1;
        dpa = 64'h0800_0000 + ((chunk / 64'd3) << 9) + (off & 64'h1FF);
      end
      hdm_decode = {hit, dpa};
    end
  endfunction

  // content of an unwritten line: byte i = ((x >> 6) * 9Eh + 7 i) mod 256 with x = DPA ^ 5A5A0000h
  function automatic [511:0] line_of_dpa(input [63:0] dpa);
    reg [63:0] x;
    reg [511:0] r;
    integer k;
    begin
      x = dpa ^ 64'h5A5A_0000;
      r = 512'd0;
      for (k = 0; k < 64; k = k + 1) r[8*k +: 8] = ((x >> 6) * 64'h9E + k * 7);
      line_of_dpa = r;
    end
  endfunction

  // CRD count index of a credit count n: the largest of 1, 4, 8, 12, 16 that does not exceed n (bit 3 = valid)
  function automatic [3:0] crd_idx(input [4:0] n);
    begin
      if (n >= 5'd16) crd_idx = 4'h8 | 4'd4;
      else if (n >= 5'd12) crd_idx = 4'h8 | 4'd3;
      else if (n >= 5'd8) crd_idx = 4'h8 | 4'd2;
      else if (n >= 5'd4) crd_idx = 4'h8 | 4'd1;
      else if (n >= 5'd1) crd_idx = 4'h8 | 4'd0;
      else crd_idx = 4'd0;
    end
  endfunction

  function automatic [4:0] crd_cnt(input [2:0] idx);
    begin
      case (idx)
        3'd0: crd_cnt = 5'd1;
        3'd1: crd_cnt = 5'd4;
        3'd2: crd_cnt = 5'd8;
        3'd3: crd_cnt = 5'd12;
        default: crd_cnt = 5'd16;
      endcase
    end
  endfunction

  // CXL.mem state
  logic [1951:0] rb;               // the receive buffer as one vector
  logic [127:0]  sl;               // a slot under parse
  logic [127:0]  simg;             // a slot image under construction
  logic [511:0]  wbuf;             // write data being collected
  integer        sx;
  logic [3:0]    owed;             // data slots owed to a received RwD header
  logic [15:0]   pend_tag, ptag;
  logic [63:0]   pend_hpa, phpa;
  integer        rsp_head, rsp_tail; // response FIFO (32 entries): head = next to send
  logic          rsp_k [0:31];      // 0 DRS, 1 NDR
  logic [11:0]   rsp_tag [0:31];
  logic [511:0]  rsp_dat [0:31];
  logic [63:0]   wtag [0:63];
  logic          wval [0:63];
  logic [511:0]  wdat [0:63];
  integer        widx, wi;
  logic [4:0]    ret_req, ret_rwd; // request / data credits to return to the host
  logic [5:0]    crd_drs, crd_ndr; // credits the host gave for S2M DRS / NDR
  logic [9:0]    seq;
  logic          crd_started;
  logic [4:0]    cf0, cf1;
  logic [15:0]   crd_rx;
  logic [64:0]   dec;
  logic [63:0]   hpa_v, dpa_v;
  logic [511:0]  ldat;
  integer        q, qi;
  logic [4:0]    ff0, ff1;
  logic [3:0]    ci0, ci1;
  logic [4:0]    cn0, cn1;
  integer        lh;
  logic [4:0]    lreq, lrwd;
  logic [5:0]    ldrs, lndr;
  logic          isrsp;

  // ---------------------------------------------------------------------------------------------------------------------------
  // control
  // ---------------------------------------------------------------------------------------------------------------------------
  localparam [3:0] S_TRAIN = 4'd0, S_IDLE = 4'd1, S_SPEED = 4'd2, S_SDS = 4'd3, S_DATA = 4'd4, S_NOCXL = 4'd5;
  logic [3:0]  state;
  logic        ts_req;            // a TS block is to be sent
  logic        ts_req2;           // ... a TS2
  logic [23:0] ts_flex;
  logic        ph2;
  logic [7:0]  ts2cnt;
  logic [15:0] cnt;
  logic        rx_sds;
  logic        f256;
  logic        lopt;
  logic        want_cm;
  logic        seen_nonphy;
  logic        prior;

  // ARB/MUX, per interface (0 CXL.io, 1 CXL.cachemem)
  logic [1:0]  sent_req, sent_st, recv_st, rxreq, act;

  // work variables
  logic [127:0] tsv;
  logic [31:0]  almp;
  logic [1951:0] tb;
  // CXL.io: completion queue (8 entries), TLP parser variables
  logic [1:0]   crsp_k   [0:7];   // 0 none, 1 CplD, 2 Cpl
  logic [13:0]  crsp_tag [0:7];
  logic [15:0]  crsp_dst [0:7];
  logic [31:0]  crsp_dat [0:7];
  integer       io_head, io_tail, iq, ih;
  integer       pp, tl, hdw, tdw, ldw, tbyte, np;
  logic         stop;
  logic [31:0]  tdw0, tdw1, tdw2, tdw3, todw, tpay;
  logic [7:0]   t8;
  logic [4:0]   tohc;
  logic [15:0]  trid;
  logic [13:0]  ttag;
  logic [63:0]  taddr;
  logic [3:0]   tbe;
  logic [31:0]  rdv;
  logic [16:0]  moff;
  logic         rsp_poi [0:31];
  // credit return: credits owed to the host per class * 4 + channel (class 0 request, 1 data, 2 response; channel 0 H2D, 1 D2H, 2 M2S, 3 S2M); credits held for the
  // D2H channels; header queue of data owed by the host (kind 0 M2S RwD, 1 H2D data header); CXL.cache agent state
  logic [5:0]   owe [0:11];
  logic [5:0]   c_dreq, c_ddh, c_drsp;
  logic         dq_k   [0:7];
  logic [15:0]  dq_tag [0:7];
  logic [63:0]  dq_hpa [0:7];
  logic [11:0]  dq_id  [0:7];
  integer       dq_h, dq_t, dq_rem;
  logic [2:0]   ca_st;             // 0 idle, 1 send request, 2 wait GO, 3 send second request, 4 wait pull, 5 send data, 6 done
  logic         ca_s, ca_snp, crd_first;
  logic [11:0]  ca_pull, ca_snpid;
  logic [15:0]  ca_wait;
  integer       kk, tx_item;
  integer       gpf_n;
  logic         ca_alt;
  logic [31:0]  gpf_p0;
  logic         anyo;
  logic [4:0]   fv0, fv1, fv2, cfx;
  logic [127:0] hs;
  logic [7:0]   hop;
  logic [11:0]  hid;
  logic [11:0]  hrd;
  logic         rv;
  logic [511:0] cdat;
  logic [2047:0] rxwire, txwire;
  logic [1937:0] rxres;
  logic [1935:0] fbody;
  logic          fok;
  logic [3:0]   pick;             // 0 none, 1 status io, 2 req io, 3 status cm, 4 req cm
  logic [31:0]  dw;
  logic         ts_fixed_ok, ts_is2;
  logic [23:0]  ts_flex_rx;
  integer       i, j;
  logic         start_blk;

  assign dbg_state  = state;
  assign dbg_active = act;

`include "cxl_ide68.svh"
`include "cxl_ll68.svh"
`include "cxl_io68.svh"
`include "cxl_retry256.svh"

  always_ff @(posedge clk) begin
    // defaults: the transmit engine
    if (!rst_n) begin
      state       <= S_TRAIN;
      ts_req      <= 1'b0;
      ph2         <= 1'b0;
      ts2cnt      <= 8'd0;
      cnt         <= 16'd0;
      rx_sds      <= 1'b0;
      f256        <= 1'b0;
      lopt        <= 1'b0;
      want_cm     <= 1'b0;
      seen_nonphy <= 1'b0;
      prior       <= 1'b0;
      owed        <= 4'd0;
      rsp_head    <= 0;
      rsp_tail    <= 0;
      widx        <= 0;
      ret_req     <= 5'd0;
      ret_rwd     <= 5'd0;
      crd_drs     <= 6'd0;
      crd_ndr     <= 6'd0;
      seq         <= 10'd0;
      crd_started <= 1'b0;
      for (i = 0; i < 64; i = i + 1) wval[i] <= 1'b0;
      regs_reset();
      ll68_reset();
      io68_reset();
      p256_reset();
      for (i = 0; i < 12; i = i + 1) owe[i] = 6'd0;
      owe[0] = 6'd16; owe[4] = 6'd16; owe[8] = 6'd16; owe[2] = 6'd16; owe[6] = 6'd16;
      c_dreq = 6'd0; c_ddh = 6'd0; c_drsp = 6'd0;
      dq_h = 0; dq_t = 0; dq_rem = 4;
      gpf_n = 0; ca_alt = 1'b0;
      ca_st = 3'd0; ca_s = 1'b0; ca_snp = 1'b0; ca_wait = 16'd0; crd_first = 1'b1;
      io_head     <= 0;
      io_tail     <= 0;
      for (i = 0; i < 8; i = i + 1) crsp_k[i] <= 2'd0;
      for (i = 0; i < 32; i = i + 1) rsp_poi[i] <= 1'b0;
      sent_req    <= 2'b00;
      sent_st     <= 2'b00;
      recv_st     <= 2'b00;
      rxreq       <= 2'b00;
      act         <= 2'b00;
      txbusy      <= 1'b0;
      txi         <= 7'd0;
      tx_v        <= 1'b0;
      tx_k        <= 2'd0;
      tx_s        <= 1'b0;
      tx_d        <= 32'd0;
    end else begin
      // CXL.mem queue / credit counters: updated with blocking assignments during the cycle (receive adds, transmit consumes), written back at the end
      regs_tick();
      if (viral && !l_viral) begin l_viral = 1'b1; l_viral_pend = 1'b1; end
      // CXL.cache agent: once the link is up (and, on a Type 2 device, the HDM decoder 1 is committed) the first request is sent 2000 clocks later
      if (ca_st == 3'd0 && PROGRAMMABLE != 0 && act[1] && (DEVTYPE != 3 || fault == 8'd30)) begin
        if (ca_wait < 16'd2000) ca_wait = ca_wait + 16'd1;
        else if (DEVTYPE == 1 || d_ctrl[1][10]) ca_st = 3'd1;
      end
      iq   = io_tail;
      ih   = io_head;
      q    = rsp_tail;
      lh   = rsp_head;
      lreq = ret_req;
      lrwd = ret_rwd;
      ldrs = crd_drs;
      lndr = crd_ndr;
      // ---- transmit engine
      tx_v <= 1'b0;
      tx_s <= 1'b0;
      if (txbusy) begin
        tx_v <= 1'b1;
        tx_k <= txkind;
        tx_s <= (txi == 7'd0);
        tx_d <= txw[txi[5:0]];
        if (txi + 7'd1 == txlen) begin
          txbusy <= 1'b0;
          txi    <= 7'd0;
        end else begin
          txi <= txi + 7'd1;
        end
      end

      // ---- receive: a block completed
      if (blk_v) begin
        if (blk_k == 2'd1) begin
          if (rxw[0][7:0] == 8'hBC) begin
            ts_fixed_ok = (rxw[1][15:14] == 2'b11) && (rxw[2][2:0] == 3'b010) && (rxw[2][7:5] == 3'b000) && (rxw[2][31:16] == 16'h1E98);
            ts_is2      = (rxw[1][23:16] == 8'h45);
            ts_flex_rx  = rxw[3][23:0];
            if (ts_fixed_ok && state == S_TRAIN) begin
              if (!ts_is2) begin
                if (!ph2) begin
                  ts_req  <= 1'b1;
                  ts_req2 <= 1'b0;
                  ts_flex <= CAPS[23:0];
                end
              end else begin
                ph2     <= 1'b1;
                en      <= ts_flex_rx & ENABLES;
                ts2cnt  <= ts2cnt + 8'd1;
                ts_req  <= 1'b1;
                ts_req2 <= 1'b1;
                ts_flex <= (ts_flex_rx & ENABLES) ^ ((fault == 4) ? 24'h000004 : 24'h0);
                if (ts2cnt + 8'd1 >= 8'd16) begin
                  state   <= S_IDLE;
                  cnt     <= L0_BEATS[15:0];
                  f256    <= (PCIE_FLIT != 0) && !ts_flex_rx[4];
                  lopt    <= (PCIE_FLIT != 0) && !ts_flex_rx[4] && ts_flex_rx[11];
                  want_cm <= ts_flex_rx[2] | ts_flex_rx[3];
                end
              end
            end
          end else if (rxw[0][7:0] == 8'hE1) begin
            rx_sds <= 1'b1;
          end
        end else if (rx_sds && state != S_TRAIN) begin
          // a 256B flit: CRC check and FEC correction first (a flit that stays bad is dropped, 6.2.3.1)
          fok = 1'b1;
          if (blk_k == 2'd3) begin
            for (j = 0; j < 64; j = j + 1) rxwire[32*j +: 32] = rxw[j];
            rxres = phy_rx(rxwire, lopt);
            fbody = rxres[1935:0];
            fok   = (rxres[1937:1936] != 2'd2);
            p_acc = 1'b1;
            if (f256) p256_rx(fbody, fok);
          end
          // an ALMP: 68B: Protocol ID CCCCh, DWORD at bytes 2..5; 256B: Flit Type 11b, DWORD at bytes 2..5
          if (blk_k == 2'd3 && f256 && !p_acc) begin
            // discarded by the retry layer (control flit, bad flit, duplicate, out of sequence)
          end else if (blk_k == 2'd3 && !fok) begin
            // dropped
          end else if (blk_k == 2'd3 && fbody[7:6] == 2'b10 && f256 && want_cm) begin
            // a CXL.cachemem flit: credits, then the slots (data slots owed to a header come first)
            rb = {16'd0, fbody};
            crd_rx = fbody[1920 +: 16];
            // credit return fields: class 0 bits 4:0, class 1 bits 9:5, class 2 bits 14:10; the host grants D2H (09h to 0Dh) and S2M (19h to 1Dh) credits
            for (kk = 0; kk < 3; kk = kk + 1) begin
              cfx = crd_rx[5*kk +: 5];
              if (cfx >= 5'h09 && cfx <= 5'h0D) begin
                if (kk == 0) c_dreq = c_dreq + {1'b0, crd_cnt(3'(cfx - 5'h09))};
                if (kk == 1) c_ddh  = c_ddh  + {1'b0, crd_cnt(3'(cfx - 5'h09))};
                if (kk == 2) c_drsp = c_drsp + {1'b0, crd_cnt(3'(cfx - 5'h09))};
              end
              if (cfx >= 5'h19 && cfx <= 5'h1D) begin
                if (kk == 1) ldrs = ldrs + {1'b0, crd_cnt(3'(cfx - 5'h19))};
                if (kk == 2) lndr = lndr + {1'b0, crd_cnt(3'(cfx - 5'h19))};
              end
            end
            seen_nonphy <= 1'b1;
            wi = widx;
            for (j = 0; j < 15; j = j + 1) begin
              sl = (j == 0) ? {16'd0, rb[16 +: 112]} : rb[128*j +: 128];
              if (j >= 1 && dq_h != dq_t) begin
                // a data slot of the header at the head of the queue
                wbuf[128*(4 - dq_rem) +: 128] = sl;
                dq_rem = dq_rem - 1;
                if (dq_rem == 0) begin
                  if (!dq_k[dq_h % 8]) begin
                    // the RwD is complete: decode and write
                    phpa = dq_hpa[dq_h % 8];
                    ptag = dq_tag[dq_h % 8];
                    dec = (PROGRAMMABLE != 0) ? hdm_decode_prog(phpa) : hdm_decode(phpa);
                    dpa_v = (fault == 8'd5) ? (dec[63:0] ^ 64'h40) : dec[63:0];
                    if (dec[64]) begin
                      wtag[wi] <= {dpa_v[63:6], 6'd0};
                      wval[wi] <= 1'b1;
                      wdat[wi] <= wbuf;
                      wi = (wi + 1) % 64;
                    end
                    rsp_k[q % 32]   <= 1'b1;
                    rsp_tag[q % 32] <= ptag[11:0];
                    rsp_dat[q % 32] <= 512'd0;
                    rsp_poi[q % 32] <= 1'b0;
                    q = q + 1;
                    owe[6] = owe[6] + 6'd1;
                  end else begin
                    owe[4] = owe[4] + 6'd1;                    // H2D data header and its data slots consumed
                  end
                  dq_h = dq_h + 1;
                  dq_rem = 4;
                end
              end else begin
                case (sl[3:0])
                  4'd4: if (g256_G4_m0_Val(sl)) begin
                    // M2S Req (Figure 4-54, cxl_slots.svh): Addr[51:6]
                    hpa_v = {18'd0, g256_G4_m0_Addr(sl)} << 6;
                    dec = (PROGRAMMABLE != 0) ? hdm_decode_prog(hpa_v) : hdm_decode(hpa_v);
                    dpa_v = (fault == 8'd5) ? (dec[63:0] ^ 64'h40) : dec[63:0];
                    ldat = line_of_dpa(dpa_v);
                    for (qi = 0; qi < 64; qi = qi + 1) begin
                      if (wval[qi] && wtag[qi] == {dpa_v[63:6], 6'd0}) ldat = wdat[qi];
                    end
                    if (!dec[64]) ldat = (fault == 8'd6 || (PROGRAMMABLE != 0 && r_hglob[0])) ? 512'd0 : {512{1'b1}};
                    rsp_poi[q % 32] <= !dec[64] && (PROGRAMMABLE != 0) && r_hglob[0];
                    rsp_k[q % 32]   <= 1'b0;
                    rsp_tag[q % 32] <= g256_G4_m0_Id(sl);
                    rsp_dat[q % 32] <= ldat;
                    q = q + 1;
                    owe[2] = owe[2] + 6'd1;
                  end
                  4'd14: if (g256_G14_m0_Val(sl)) begin
                    // M2S RwD header (Figure 4-66): Addr[51:6]; four data slots follow
                    dq_k[dq_t % 8]   = 1'b0;
                    dq_hpa[dq_t % 8] = {18'd0, g256_G14_m0_Addr(sl)} << 6;
                    dq_tag[dq_t % 8] = g256_G14_m0_Id(sl);
                    dq_t = dq_t + 1;
                  end
                  4'd0, 4'd1: begin
                    // H2D Req (format 0, Figure 4-46: message 0) and H2D Rsp (format 0 message 1, format 1 messages 0..2, Figures 4-46 / 4-48)
                    if (sl[3:0] == 4'd0) begin
                      if (g256_G0_m0_Val(sl)) begin
                        ca_snp = 1'b1;
                        ca_snpid = g256_G0_m0_Id(sl);
                        owe[0] = owe[0] + 6'd1;
                      end
                    end
                    for (kk = 0; kk < 3; kk = kk + 1) begin
                      rv = 1'b0; hop = 8'd0; hid = 12'd0; hrd = 12'd0;
                      if (sl[3:0] == 4'd0 && kk == 0) begin
                        rv = g256_G0_m1_Val(sl); hop = {4'd0, g256_G0_m1_Op(sl)}; hid = g256_G0_m1_Id(sl); hrd = g256_G0_m1_RspData(sl);
                      end else if (sl[3:0] == 4'd1) begin
                        case (kk)
                          0: begin rv = g256_G1_m0_Val(sl); hop = {4'd0, g256_G1_m0_Op(sl)}; hid = g256_G1_m0_Id(sl); hrd = g256_G1_m0_RspData(sl); end
                          1: begin rv = g256_G1_m1_Val(sl); hop = {4'd0, g256_G1_m1_Op(sl)}; hid = g256_G1_m1_Id(sl); hrd = g256_G1_m1_RspData(sl); end
                          default: begin rv = g256_G1_m2_Val(sl); hop = {4'd0, g256_G1_m2_Op(sl)}; hid = g256_G1_m2_Id(sl); hrd = g256_G1_m2_RspData(sl); end
                        endcase
                      end
                      if (rv) begin
                        owe[8] = owe[8] + 6'd1;
                        if (hop == 8'd4) begin
                          if (ca_st == 3'd2) begin ca_s = 1'b1; ca_st = 3'd3; end
                        end else if (hop == 8'd5) begin
                          if (ca_st == 3'd4) begin ca_pull = hrd; ca_st = 3'd5; end
                        end
                      end
                    end
                  end
                  4'd12: begin
                    // four H2D data headers (Figure 4-62); each is followed by four data slots
                    for (kk = 0; kk < 4; kk = kk + 1) begin
                      case (kk)
                        0: begin rv = g256_G12_m0_Val(sl); hid = g256_G12_m0_Id(sl); end
                        1: begin rv = g256_G12_m1_Val(sl); hid = g256_G12_m1_Id(sl); end
                        2: begin rv = g256_G12_m2_Val(sl); hid = g256_G12_m2_Id(sl); end
                        default: begin rv = g256_G12_m3_Val(sl); hid = g256_G12_m3_Id(sl); end
                      endcase
                      if (rv) begin
                        dq_k[dq_t % 8]  = 1'b1;
                        dq_id[dq_t % 8] = hid;
                        dq_t = dq_t + 1;
                      end
                    end
                  end
                  default: ;
                endcase
              end
            end
            widx  <= wi;
          end else if (blk_k == 2'd2 && LL68 != 0 && PROGRAMMABLE != 0 && !f256 && rxw[0][15:0] == 16'hFFFF) begin
            // a CXL.io frame in 68B Flit mode: 64 bytes of the framed PCIe stream (cxl_io68.svh)
            for (j = 0; j < 17; j = j + 1) l_fr[32*j +: 32] = rxw[j];
            seen_nonphy <= 1'b1;
            io68_rx(l_fr[16 +: 512]);
          end else if (blk_k == 2'd2 && LL68 != 0 && !f256 && want_cm && rxw[0][15:0] == 16'h5555) begin
            // a CXL.cachemem frame in 68B Flit mode: CRC-16, then the link layer
            for (j = 0; j < 17; j = j + 1) l_fr[32*j +: 32] = rxw[j];
            seen_nonphy <= 1'b1;
            l_crc = crc16_68(l_fr[16 +: 512]);
            wi = widx;
            if (l_crc == l_fr[528 +: 16]) rx68_good(l_fr[16 +: 528]);
            else rx68_bad();
            widx <= wi;
          end else if ((blk_k == 2'd2 && rxw[0][15:0] == 16'hCCCC) || (blk_k == 2'd3 && fbody[7:6] == 2'b11)) begin
            dw = (blk_k == 2'd3) ? fbody[47:16] : {rxw[1][15:0], rxw[0][31:16]};
            seen_nonphy <= 1'b1;
            if (dw[15:8] == 8'h08) begin
              if (dw[31:24] == 8'h01 || dw[31:24] == 8'h02) begin
                i = (dw[31:24] == 8'h01) ? 0 : 1;
                if (dw[23] && dw[19:16] == 4'h1) rxreq[i] <= 1'b1;
                if (!dw[23] && dw[19:16] == 4'h1) recv_st[i] <= 1'b1;
              end
            end
          end else if (blk_k == 2'd3 && fbody[7:6] == 2'b01 && PROGRAMMABLE != 0) begin
            // a CXL.io flit: TLPs (Flex Bus flit-mode encoding) from byte 2; configuration and memory requests to Function 0
            seen_nonphy <= 1'b1;
            pp   = 2;
            stop = 1'b0;
            for (tl = 0; tl < 60; tl = tl + 1) begin
              if (!stop && pp + 4 <= 238) begin
                tdw0 = fbody[8*pp +: 32];
                t8   = tdw0[7:0];
                if (t8 == 8'd0) begin
                  pp = pp + 4;                                   // NOP
                end else begin
                  tohc = tdw0[12:8];
                  ldw  = {tdw0[17:16], tdw0[31:24]};
                  if (ldw == 0) ldw = 1024;
                  tdw1 = fbody[8*(pp + 4) +: 32];
                  tdw2 = fbody[8*(pp + 8) +: 32];
                  tdw3 = (pp + 16 <= 238) ? fbody[8*(pp + 12) +: 32] : 32'd0;
                  trid = {tdw1[7:0], tdw1[15:8]};
                  ttag = {tdw1[21:16], tdw1[31:24]};
                  tbe  = 4'hF;
                  if (t8 == 8'd4 || t8 == 8'd68) begin
                    // configuration request type 0: DW1 requester / tag, DW2 destination / register (byte 2 [3:0], byte 3 [7:2]), OHC-A3 (first BE in byte 3 [3:0])
                    hdw = 3;
                    tdw = hdw + (tohc[0] ? 1 : 0) + ((t8 == 8'd68) ? ldw : 0);
                    todw = tdw3;
                    if (tohc[0]) tbe = tdw3[27:24];
                    tpay = fbody[8*(pp + 4 * hdw + (tohc[0] ? 4 : 0)) +: 32];
                    if (t8 == 8'd4) begin
                      rdv = cfg_rd({tdw2[19:16], tdw2[31:26]});
                      crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= rdv;
                      iq = iq + 1;
                    end else begin
                      cfg_wr({tdw2[19:16], tdw2[31:26]}, tpay, tbe);
                      crsp_k[iq % 8] <= 2'd2; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'd0;
                      iq = iq + 1;
                    end
                    pp = pp + 4 * tdw;
                  end else if (t8 == 8'd3 || t8 == 8'd32 || t8 == 8'd64 || t8 == 8'd96) begin
                    // memory request: 32-bit (3 MRd, 64 MWr) or 64-bit (32 MRd, 96 MWr) address; OHC-A1 carries the byte enables
                    hdw = (t8 == 8'd32 || t8 == 8'd96) ? 4 : 3;
                    tdw = hdw + (tohc[0] ? 1 : 0) + ((t8 == 8'd64 || t8 == 8'd96) ? ldw : 0);
                    taddr = (hdw == 4) ? {tdw2[7:0], tdw2[15:8], tdw2[23:16], tdw2[31:24], tdw3[7:0], tdw3[15:8], tdw3[23:16], tdw3[31:26], 2'b00}
                                       : {32'd0, tdw2[7:0], tdw2[15:8], tdw2[23:16], tdw2[31:26], 2'b00};
                    if (tohc[0]) tbe = fbody[8*(pp + 4 * hdw) + 24 +: 4];
                    tpay = fbody[8*(pp + 4 * hdw + (tohc[0] ? 4 : 0)) +: 32];
                    moff = taddr - bar_base(0);
                    if (r_cmd[1] && bar_base(0) != 64'd0 && taddr >= bar_base(0) && taddr < bar_base(0) + 64'h2_0000) begin
                      if (t8 == 8'd3 || t8 == 8'd32) begin
                        rdv = mem_rd({moff[16:2], 2'b00});
                        crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= rdv;
                        iq = iq + 1;
                      end else begin
                        mem_wr({moff[16:2], 2'b00}, tpay);
                      end
                    end else if (t8 == 8'd3 || t8 == 8'd32) begin
                      crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'hFFFF_FFFF;
                      iq = iq + 1;
                    end
                    pp = pp + 4 * tdw;
                  end else if (t8 >= 8'h70 && t8 <= 8'h77 && ldw == 4) begin
                    // a message with data: the CXL PM VDM (vendor 1E98h, message code 7Eh, CXL VDM code 68h); GPF is PM Logical Opcode 06h with REQUEST set
                    tdw = 8;
                    gpf_p0 = fbody[8*(pp + 16) +: 32];
                    if (tdw1[31:24] == 8'h7E && tdw2[7:0] == 8'h1E && tdw2[15:8] == 8'h98 && tdw3[31:24] == 8'h68 && gpf_p0[7:0] == 8'h06 && gpf_p0[16]) begin
                      gpf_n = gpf_n + 1;
                      if (gpf_n == 1 && fault == 8'd60 && ca_st == 3'd6) begin ca_st = 3'd1; ca_alt = 1'b1; end   // a CXL.cache read after Phase 1 (GP4)
                      if (!(gpf_n == 2 && fault == 8'd61)) begin
                        crsp_k[iq % 8] <= 2'd3; crsp_tag[iq % 8] <= 14'd0; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'd0;
                        iq = iq + 1;
                      end
                    end
                    pp = pp + 4 * tdw;
                  end else begin
                    stop = 1'b1;                                    // a TLP type this device does not parse ends the flit
                  end
                end
              end
            end
          end else begin
            seen_nonphy <= 1'b1;
          end
        end
      end

      // ---- active when the Status of both directions has been exchanged
      for (i = 0; i < 2; i = i + 1) begin
        if (sent_st[i] && recv_st[i]) act[i] <= 1'b1;
      end

      // ---- decisions (when the engine is free)
      if (!txbusy && !tx_v) begin
        case (state)
          S_TRAIN: begin
            if (ts_req) begin
              tsv = mk_ts(ts_req2, 2'd2, ts_flex, fault);
              for (j = 0; j < 4; j = j + 1) txw[j] <= tsv[32*j +: 32];
              txlen <= 7'd4; txkind <= 2'd1; txbusy <= 1'b1; txi <= 7'd0;
              ts_req <= 1'b0;
            end
          end
          S_IDLE: begin
            if (cnt == 16'd0) begin
              state <= S_SPEED;
              cnt   <= SPEED_BEATS[15:0];
            end else cnt <= cnt - 16'd1;
          end
          S_SPEED: begin
            if (cnt == 16'd0) state <= S_SDS;
            else cnt <= cnt - 16'd1;
          end
          S_SDS: begin
            txw[0] <= 32'h5555_55E1; txw[1] <= 32'h5555_5555; txw[2] <= 32'h5555_5555; txw[3] <= 32'h5555_5555;
            txlen <= 7'd4; txkind <= 2'd1; txbusy <= 1'b1; txi <= 7'd0;
            state <= S_DATA;
          end
          S_DATA: begin
            // retry layer (cxl_retry256.svh): a Nak / Ack flit or a replayed flit goes first; a full retry buffer holds back new payload flits
            p_took = 1'b0;
            if (f256) begin
              if (p_rn > 0) p_slots = p_slots + 1;
              if (p_ackcnt > 0) p_ackidle = p_ackidle + 1;
              if (p256_work(0)) begin
                p_took = 1'b1;
                if (p_repn == 0 && p_rn > 0 && p_slots >= 3000) begin p_repn = p_rn; p_repi = 0; p_slots = 0; end
                if (p_nak_due) begin
                  p256_nop(2'b10);
                  p_nak_due = 1'b0; p_ackcnt = 0; p_ackidle = 0;
                  prior <= 1'b0;
                end else if (p_repn > 0) begin
                  tb = 1952'd0;
                  tb[1935:0] = p_rb[(fault == 8'd83 && p_repi == 0 && p_rn > 1) ? (p_rn - 1) : p_repi];
                  tb[5] = prior;
                  p_repi = p_repi + 1;
                  p_repn = p_repn - 1;
                  prior <= 1'b1;
                end else begin
                  p256_nop(2'b01);
                  p_ackcnt = 0; p_ackidle = 0;
                  prior <= 1'b0;
                end
                txwire = phy_tx(tb[1935:0], lopt, 2'b00);
                for (j = 0; j < 64; j = j + 1) txw[j] <= txwire[32*j +: 32];
                txlen <= 7'd64; txkind <= 2'd3; txbusy <= 1'b1; txi <= 7'd0;
              end
            end
            p_hold = p_took || (f256 && p_rn >= 16);
            // ARB/MUX: Status ALMPs first, then Requests
            pick = 4'd0;
            if (rxreq[0] && !sent_st[0]) pick = 4'd1;
            else if (!sent_req[0] && (seen_nonphy || fault == 2)) pick = 4'd2;
            else if (want_cm && rxreq[1] && !sent_st[1]) pick = 4'd3;
            else if (want_cm && !sent_req[1] && (seen_nonphy || fault == 2)) pick = 4'd4;
            if (p_hold) begin
            end else if (pick != 4'd0) begin
              // DWORD bytes: b0 = 0, b1 = 08h, b2 = state | request << 7, b3 = instance
              case (pick)
                4'd1: almp = {8'h01, 8'h01, 8'h08, 8'h00};
                4'd2: almp = {8'h01, 8'h81, 8'h08, 8'h00};
                4'd3: almp = {8'h02, 8'h01, 8'h08, 8'h00};
                default: almp = {8'h02, 8'h81, 8'h08, 8'h00};
              endcase
              tb = 1952'd0;
              if (f256) begin
                tb[7:0]   = {2'b11, prior, 5'b00000};
                tb[47:16] = almp;
                prior <= 1'b1;
                p256_stamp();
                txwire = phy_tx(tb[1935:0], lopt, 2'b00);
                for (j = 0; j < 64; j = j + 1) txw[j] <= txwire[32*j +: 32];
                txlen <= 7'd64; txkind <= 2'd3;
              end else begin
                tb[15:0]    = 16'hCCCC;
                tb[47:16]   = almp;
                tb[79:48]   = almp;
                tb[111:80]  = almp;
                tb[143:112] = (fault == 3) ? {almp[31:8], 8'h77} : almp;
                for (j = 0; j < 17; j = j + 1) txw[j] <= tb[32*j +: 32];
                txlen <= 7'd17; txkind <= 2'd2;
              end
              txbusy <= 1'b1; txi <= 7'd0;
              case (pick)
                4'd1: begin sent_st[0] <= 1'b1; rxreq[0] <= 1'b0; end
                4'd2: sent_req[0] <= 1'b1;
                4'd3: begin sent_st[1] <= 1'b1; rxreq[1] <= 1'b0; end
                default: sent_req[1] <= 1'b1;
              endcase
            end else if (LL68 != 0 && PROGRAMMABLE != 0 && !f256 && act[0] && io68_work(0) && (io_turn || !(want_cm && act[1]))) begin
              io_turn = 1'b0;
              io68_tx_step();
            end else if (LL68 != 0 && !f256 && want_cm && act[1]) begin
              io_turn = 1'b1;
              tx68_step();
            end else if (f256 && PROGRAMMABLE != 0 && act[0] && ih != io_tail) begin
              // a CXL.io flit: the queued completions (Flex Bus flit-mode TLP encoding), the Prior Flit Type bit as for every payload flit
              tb = 1952'd0;
              tb[7:0] = {2'b01, prior, 5'b00000};
              np = 2;
              for (tl = 0; tl < 8; tl = tl + 1) begin
                if (ih != io_tail && np + 32 <= 238) begin
                  // DW0: type (CplD 4Ah / Cpl 0Ah), Length 1 DW for CplD; DW1: completer ID 0100h, tag; DW2: requester ID, byte count 4
                  tb[8*np +: 32]       = (crsp_k[ih % 8] == 2'd1) ? 32'h0100_004A : 32'h0000_000A;
                  tb[8*(np + 4) +: 32] = {crsp_tag[ih % 8][7:0], 2'b00, crsp_tag[ih % 8][13:8], 8'h00, 8'h01};
                  tb[8*(np + 8) +: 32] = {8'h04, 8'h00, crsp_dst[ih % 8][7:0], crsp_dst[ih % 8][15:8]};   // (rewritten for a GPF response below)
                  if (crsp_k[ih % 8] == 2'd3) begin
                    // GPF response: a PM VDM with data (type 74h: message with data, local, terminate at receiver), 4 DWORDs of payload; opcode 06h (FEh with fault 62),
                    // Parameter bit 0 clear (bits 1 and 0 set with fault 63)
                    tb[8*np +: 32]        = 32'h0400_0074;
                    tb[8*(np + 4) +: 32]  = 32'h7E00_0001;
                    tb[8*(np + 8) +: 32]  = 32'h0000_981E;
                    tb[8*(np + 12) +: 32] = 32'h6800_0000;
                    tb[8*(np + 16) +: 32] = {8'h00, (fault == 8'd63) ? 8'h03 : 8'h00, 8'h00, (fault == 8'd62) ? 8'hFE : 8'h06};
                    tb[8*(np + 20) +: 96] = 96'd0;
                    np = np + 32;
                  end else if (crsp_k[ih % 8] == 2'd1) begin
                    tb[8*(np + 12) +: 32] = crsp_dat[ih % 8];
                    np = np + 16;
                  end else np = np + 12;
                  ih = ih + 1;
                end
              end
              prior <= 1'b1;
              p256_stamp();
              txwire = phy_tx(tb[1935:0], lopt, 2'b00);
              for (j = 0; j < 64; j = j + 1) txw[j] <= txwire[32*j +: 32];
              txlen <= 7'd64; txkind <= 2'd3; txbusy <= 1'b1; txi <= 7'd0;
            end else if (f256 && want_cm && act[1] && ca_item(0) != 0) begin
              // a CXL.cachemem flit: one message (D2H Rsp / Req / data header + data, or an S2M response) with the credits owed to the host
              tx_item = ca_item(0);
              anyo = 1'b0;
              for (kk = 0; kk < 12; kk = kk + 1) if (owe[kk] != 6'd0) anyo = 1'b1;
              tb = 1952'd0;
              tb[7:0]  = {2'b10, prior, 1'b0, 2'b00, seq[9:8]};
              tb[15:8] = seq[7:0];
              for (j = 0; j < 15; j = j + 1) tb[((j == 0) ? 16 : 128 * j) +: 4] = 4'h2;   // empty slots: G2 (valid bits clear)
              case (tx_item)
                1: begin
                  // D2H Rsp in slot 0 (the H-slot, format 3, Figure 4-52 message 0)
                  simg = 128'd3 | p256_G3_m0_Val(1'b1) | p256_G3_m0_Op((fault == 8'd41) ? 5'd2 : (fault == 8'd43) ? 5'd1 : (ca_s ? 5'd5 : 5'd4)) | p256_G3_m0_Id(ca_snpid);
                  tb[16 +: 112] = simg[111:0];
                  ca_snp = 1'b0;
                  ca_s = 1'b0;
                  c_drsp = c_drsp - 6'd1;
                end
                2: begin
                  // D2H Req in slot 0, format 2 (Figure 4-50 message 0): Addr[51:6]
                  simg = 128'd2 | p256_G2_m0_Val(1'b1) | p256_G2_m0_Op((fault == 8'd40) ? 5'd15 : 5'd3) | p256_G2_m0_Id(ca_alt ? 12'd4 : 12'd1) | p256_G2_m0_Addr(ca_alt ? (46'h4000 >> 6) : (46'h2000 >> 6));
                  tb[16 +: 112] = simg[111:0];
                  c_dreq = c_dreq - 6'd1;
                  ca_st = ca_alt ? 3'd7 : 3'd2;
                  if (fault == 8'd42) begin
                    // CQID 1 again in slot 1 of the same flit while the first request is outstanding (CA5)
                    // RdAny (the host model answers only RdShared and ItoMWr; GO-S is a legal answer to it)
                    simg = 128'd2 | p256_G2_m0_Val(1'b1) | p256_G2_m0_Op(5'd4) | p256_G2_m0_Id(12'd1) | p256_G2_m0_Addr(46'h2040 >> 6);
                    tb[128 +: 128] = simg;
                    c_dreq = c_dreq - 6'd1;
                    ca_st = 3'd6;
                  end
                end
                3: begin
                  // D2H Req ItoMWr (op 6) / CacheFlushed (fault 45) in slot 0
                  simg = 128'd2 | p256_G2_m0_Val(1'b1) | p256_G2_m0_Op((fault == 8'd45) ? 5'd16 : 5'd6) | p256_G2_m0_Id(12'd2) | p256_G2_m0_Addr(46'h2040 >> 6);
                  tb[16 +: 112] = simg[111:0];
                  c_dreq = c_dreq - 6'd1;
                  ca_st = 3'd4;
                end
                5: begin
                  // D2H data header in slot 0, format 13 (Figure 4-64 message 0), the four data slots 1 to 4 follow: the line of 2040h
                  simg = 128'd13 | p256_G13_m0_Val(1'b1) | p256_G13_m0_Id(ca_pull);
                  tb[16 +: 112] = simg[111:0];
                  for (j = 0; j < 4; j = j + 1) tb[128 * (1 + j) +: 128] = line_of(64'h2040, j);
                  c_ddh = c_ddh - 6'd1;
                  ca_st = 3'd6;
                end
                4: begin
                  if (rsp_k[lh % 32]) begin
                    // S2M NDR in slot 1, format 7 (Figure 4-60 message 0)
                    simg = 128'd7 | p256_G7_m0_Val(1'b1) | p256_G7_m0_Op((fault == 8'd8) ? 3'd5 : 3'd0) | p256_G7_m0_Id({4'd0, (fault == 8'd7) ? (rsp_tag[lh % 32] + 12'd1000) : rsp_tag[lh % 32]});
                    tb[128 +: 128] = simg;
                    lndr = lndr - 6'd1;
                  end else begin
                    // S2M DRS in slot 1, format 15 (Figure 4-68 message 0), four data slots
                    simg = 128'd15 | p256_G15_m0_Val(1'b1) | p256_G15_m0_Id({4'd0, (fault == 8'd7) ? (rsp_tag[lh % 32] + 12'd1000) : rsp_tag[lh % 32]}) | p256_G15_m0_Poison(rsp_poi[lh % 32]);
                    tb[128 +: 128] = simg;
                    for (j = 0; j < 4; j = j + 1) tb[128 * (2 + j) +: 128] = rsp_dat[lh % 32][128 * j +: 128];
                    ldrs = ldrs - 6'd1;
                  end
                  lh = lh + 1;
                end
                default: ;
              endcase
              // credit return: per class the lowest channel with credits owed, in counts of 1, 4, 8, 12 or 16 (Table 4-19)
              for (kk = 0; kk < 3; kk = kk + 1) begin
                cfx = 5'd0;
                for (j = 0; j < 4; j = j + 1) begin
                  if (cfx == 5'd0 && owe[4 * kk + j] != 6'd0) begin
                    ci0 = crd_idx((owe[4 * kk + j] > 6'd16) ? 5'd16 : owe[4 * kk + j][4:0]);
                    cn0 = crd_cnt(ci0[2:0]);
                    cfx = ((j == 0) ? 5'h04 : (j == 1) ? 5'h09 : (j == 2) ? 5'h14 : 5'h19) + {2'b00, ci0[2:0]};
                    owe[4 * kk + j] = owe[4 * kk + j] - {1'b0, cn0};
                  end
                end
                if (kk == 0) fv0 = cfx;
                if (kk == 1) fv1 = cfx;
                if (kk == 2) fv2 = cfx;
              end
              if (fault == 8'd13 && tx_item == 4) tb[128 + 8*4 + 7] = 1'b1;         // a reserved bit of the response slot (RSVD of Figures 4-60 / 4-68 byte 4) set (CXL-FL14)
              if (fault == 8'd9 && fv0 != 5'd0) fv0 = 5'h02;                    // a reserved encoding
              if (fault == 8'd10 && crd_first) fv0 = 5'h01;   // the Empty marker together with a credit return
              crd_first = 1'b0;
              tb[8 * 240 +: 16] = {1'b0, fv2, fv1, fv0};
              seq   <= seq + 10'd1;
              prior <= 1'b1;
              p256_stamp();
              txwire = phy_tx(tb[1935:0], lopt, {fault == 8'd12, fault == 8'd11});
              for (j = 0; j < 64; j = j + 1) txw[j] <= txwire[32*j +: 32];
              txlen <= 7'd64; txkind <= 2'd3; txbusy <= 1'b1; txi <= 7'd0;
            end
          end
          default: ;
        endcase
      end
      io_tail  <= iq;
      io_head  <= ih;
      rsp_tail <= q;
      rsp_head <= lh;
      ret_req  <= lreq;
      ret_rwd  <= lrwd;
      crd_drs  <= ldrs;
      crd_ndr  <= lndr;
    end
  end
endmodule
