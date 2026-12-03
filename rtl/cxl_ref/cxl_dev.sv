// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL reference device (Upstream Port) at the Flex Bus link interface of crates/cxl (cxl::mon): one 32-bit beat per clock per direction (v, k, s, d), kind 1 = ordered
// set block (4 beats), 2 = 68B frame (Protocol ID + 66 B flit, 17 beats), 3 = 256B flit body (242 B, 61 beats).
//
// Written from the CXL Specification 4.0 (6.4 link training, 5 ARB/MUX, 4.2 / 4.3 link layers), independently of the Rust model; the two meet on the link interface and the
// checkers of crates/cxl judge the device's beats. +FAULT=n (parameter FAULT) makes the device break one rule:
//    1  symbol 11 of every modified TS is 1Fh (Vendor ID byte)                                      CXL-FB1
//    2  the Upstream Port starts its Active exchange before the Downstream Port has spoken          CXL-AM4
//    3  (68B) the fourth copy of the ALMP DWORD differs                                             CXL-AM1
//    4  the device echoes a different CXL.mem enable in its Phase 2 TS2                             CXL-FB5
`timescale 1ps/1ps

module cxl_dev #(
  parameter integer CAPS        = 32'h0000_001E,   // Phase 1 advertisement (CXL.io, .mem, .cache, 68B / VH)
  parameter integer PCIE_FLIT   = 0,               // PCIe Flit mode was negotiated by the PCIe training: 256B flits
  parameter integer L0_BEATS    = 64,
  parameter integer SPEED_BEATS = 32
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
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
    blen = (k == 2'd1) ? 7'd4 : (k == 2'd2) ? 7'd17 : 7'd61;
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

  // ---------------------------------------------------------------------------------------------------------------------------
  // control
  // ---------------------------------------------------------------------------------------------------------------------------
  localparam [3:0] S_TRAIN = 4'd0, S_IDLE = 4'd1, S_SPEED = 4'd2, S_SDS = 4'd3, S_DATA = 4'd4, S_NOCXL = 4'd5;
  logic [3:0]  state;
  logic        ts_req;            // a TS block is to be sent
  logic        ts_req2;           // ... a TS2
  logic [23:0] ts_flex;
  logic        ph2;
  logic [23:0] en;
  logic [7:0]  ts2cnt;
  logic [15:0] cnt;
  logic        rx_sds;
  logic        f256;
  logic        want_cm;
  logic        seen_nonphy;
  logic        prior;

  // ARB/MUX, per interface (0 CXL.io, 1 CXL.cachemem)
  logic [1:0]  sent_req, sent_st, recv_st, rxreq, act;

  // work variables
  logic [127:0] tsv;
  logic [31:0]  almp;
  logic [1951:0] tb;
  logic [3:0]   pick;             // 0 none, 1 status io, 2 req io, 3 status cm, 4 req cm
  logic [31:0]  dw;
  logic         ts_fixed_ok, ts_is2;
  logic [23:0]  ts_flex_rx;
  integer       i, j;
  logic         start_blk;

  assign dbg_state  = state;
  assign dbg_active = act;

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
      want_cm     <= 1'b0;
      seen_nonphy <= 1'b0;
      prior       <= 1'b0;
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
                  want_cm <= ts_flex_rx[2] | ts_flex_rx[3];
                end
              end
            end
          end else if (rxw[0][7:0] == 8'hE1) begin
            rx_sds <= 1'b1;
          end
        end else if (rx_sds && state != S_TRAIN) begin
          // an ALMP: 68B: Protocol ID CCCCh, DWORD at bytes 2..5; 256B: Flit Type 11b, DWORD at bytes 2..5
          if ((blk_k == 2'd2 && rxw[0][15:0] == 16'hCCCC) || (blk_k == 2'd3 && rxw[0][7:6] == 2'b11)) begin
            dw = {rxw[1][15:0], rxw[0][31:16]};
            seen_nonphy <= 1'b1;
            if (dw[15:8] == 8'h08) begin
              if (dw[31:24] == 8'h01 || dw[31:24] == 8'h02) begin
                i = (dw[31:24] == 8'h01) ? 0 : 1;
                if (dw[23] && dw[19:16] == 4'h1) rxreq[i] <= 1'b1;
                if (!dw[23] && dw[19:16] == 4'h1) recv_st[i] <= 1'b1;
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
            // ARB/MUX: Status ALMPs first, then Requests
            pick = 4'd0;
            if (rxreq[0] && !sent_st[0]) pick = 4'd1;
            else if (!sent_req[0] && (seen_nonphy || fault == 2)) pick = 4'd2;
            else if (want_cm && rxreq[1] && !sent_st[1]) pick = 4'd3;
            else if (want_cm && !sent_req[1] && (seen_nonphy || fault == 2)) pick = 4'd4;
            if (pick != 4'd0) begin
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
                for (j = 0; j < 61; j = j + 1) txw[j] <= tb[32*j +: 32];
                txlen <= 7'd61; txkind <= 2'd3;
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
            end
          end
          default: ;
        endcase
      end
    end
  end
endmodule
