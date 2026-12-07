// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmit side of the MAC Merge sublayer (IEEE 802.3-2022 Clause 99) at the 64-bit XGMII, written from the clause independently of crates/eth: preemptable
// frames sent as an initial mPacket (SMD-S0..S3 by the rolling frame count, 7 preamble octets, mData, mCRC = FCS of the octets so far with the two low octets inverted: 99.3.6) and a
// final continuation mPacket (6 preamble octets, SMD-C, frag_count 0xE6 / 0x4C / 0x7F / 0xB3, mData of at least 60 octets, the FCS of the whole frame), an express frame (SFD 0xD5)
// sent in between, and the verify / respond mPackets of 99.4.3 (SMD-V 0x07, SMD-R 0x19, 60 octets of 0x00, mCRC). ROLE 0 (station A) sends NFR preemptable frames and VN verify
// mPackets VGAP clocks apart, ROLE 1 (station B) answers the first verify mPacket RESP clocks after it was sent (RESP = 0: never). Clock 6.4 ns, one column per clock; a packet starts on
// lane 0.
//
//   +FAULT=n  130 ETH-V1 SMD-S of the second frame carries frame count 2 instead of 1   131 ETH-V2 frag_count of the first continuation is 0x4C   132 ETH-V3 mCRC of the first fragment is wrong
//             133 ETH-V4 the first fragment of the second frame has 59 octets of mData   134 ETH-V5 frame 2 starts before frame 1 was completed
`timescale 1ps/1ps

module eth_merge_tx #(
  parameter int ROLE = 0,
  parameter int NFR = 6,
  parameter int VN = 1,
  parameter int VGAP = 156250,
  parameter int RESP = 200,
  parameter int GAP = 40
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  output logic [63:0] tx_d,
  output logic [7:0]  tx_c,
  output logic        done
);
  localparam integer MAXO = 400;
  localparam integer MAXP = 48;
  reg [7:0] po [0:MAXP * MAXO - 1];
  integer plen [0:MAXP - 1];
  integer pstart [0:MAXP - 1];
  integer np, cur, pos, cyc, k, i, f, base, fc, nxt_at;
  reg [31:0] c, csave;
  reg [7:0] fr [0:1023];
  reg [7:0] b;
  integer n, m1, m2, m3, fl;
  integer vn_v, vgap_v, resp_v;
  reg [63:0] d;
  reg [7:0] cc;

  function automatic [31:0] crc_upd(input [31:0] cs, input [7:0] bt);
    integer kk;
    reg [31:0] x;
    begin
      x = cs ^ {24'd0, bt};
      for (kk = 0; kk < 8; kk = kk + 1) x = x[0] ? ((x >> 1) ^ 32'hEDB88320) : (x >> 1);
      crc_upd = x;
    end
  endfunction

  task put(input integer p, input [7:0] bt);
    begin
      po[p * MAXO + plen[p]] = bt;
      plen[p] = plen[p] + 1;
    end
  endtask

  // a packet: Start (0xFB) then preamble octets to make `npre` in total (the Start is the first), then the SMD
  task head(input integer p, input integer npre, input [7:0] smd);
    integer j;
    begin
      plen[p] = 0;
      put(p, 8'hFB);
      for (j = 1; j < npre; j = j + 1) put(p, 8'h55);
      put(p, smd);
    end
  endtask

  // mData octets of frame f from `from` to `to - 1` (pattern), appended to packet p; the running CRC state c (over all frame octets so far) is updated
  task mdata(input integer p, input integer fnum, input integer from, input integer to);
    integer j;
    reg [7:0] v;
    begin
      for (j = from; j < to; j = j + 1) begin
        v = (j < 6) ? 8'h02 : (j < 12) ? 8'h00 + j : (j == 12) ? 8'h08 : (j == 13) ? 8'h00 : (8'h11 * fnum + 8'h07 * j);
        put(p, v);
        c = crc_upd(c, v);
      end
    end
  endtask

  task mcrc(input integer p, input integer bad);
    begin
      put(p, ~c[7:0] ^ (bad ? 8'h01 : 8'h00)); put(p, ~c[15:8]); put(p, c[23:16]); put(p, c[31:24]);
    end
  endtask

  task fcs(input integer p);
    begin
      put(p, ~c[7:0]); put(p, ~c[15:8]); put(p, ~c[23:16]); put(p, ~c[31:24]);
    end
  endtask

  task add_sched(input integer p, input integer gapcols);
    begin
      pstart[np] = nxt_at;
      // we only have one packet per entry: the packet index is the entry index
      nxt_at = nxt_at + (plen[p] + 7) / 8 + gapcols;
    end
  endtask

  initial begin
    vn_v = VN; vgap_v = VGAP; resp_v = RESP;
    if ($value$plusargs("VN=%d", vn_v)) begin end
    if ($value$plusargs("VGAP=%d", vgap_v)) begin end
    if ($value$plusargs("RESP=%d", resp_v)) begin end
    np = 0; nxt_at = 100; cur = 0; pos = 0; cyc = 0; done = 1'b0;
    tx_d = 64'h0707070707070707; tx_c = 8'hFF;
    // verify / respond mPackets and the frames
    if (ROLE == 0) begin
      for (i = 0; i < vn_v; i = i + 1) begin
        c = 32'hFFFFFFFF;
        head(np, 7, 8'h07);
        for (k = 0; k < 60; k = k + 1) begin put(np, 8'h00); c = crc_upd(c, 8'h00); end
        mcrc(np, 0);
        pstart[np] = (i == 0) ? 100 : 100 + i * vgap_v;
        np = np + 1;
      end
      nxt_at = 100 + (vn_v - 1) * vgap_v + 200;
    end else begin
      c = 32'hFFFFFFFF;
      head(np, 7, 8'h19);
      for (k = 0; k < 60; k = k + 1) begin put(np, 8'h00); c = crc_upd(c, 8'h00); end
      mcrc(np, 0);
      pstart[np] = (resp_v == 0) ? 2000000000 : 100 + resp_v;
      np = np + 1;
      nxt_at = 100 + resp_v + 200;
    end
    // preemptable frames with an express frame in between their fragments
    for (f = 0; f < NFR; f = f + 1) begin
      fc = f % 4;
      m1 = 100; m2 = 60;
      if (fault == 8'd133 && f == 1 && ROLE == 0) m1 = 59;
      // first fragment: SMD-S, mData m1, mCRC
      c = 32'hFFFFFFFF;
      head(np, 7, (fault == 8'd130 && f == 1 && ROLE == 0) ? 8'h7F : (fc == 0) ? 8'hE6 : (fc == 1) ? 8'h4C : (fc == 2) ? 8'h7F : 8'hB3);
      mdata(np, f, 0, m1);
      mcrc(np, fault == 8'd132 && f == 0 && ROLE == 0);
      pstart[np] = nxt_at; nxt_at = nxt_at + (plen[np] + 7) / 8 + GAP;
      if (!(fault == 8'd134 && f == 1 && ROLE == 0)) begin
        // an express frame in between: 64 octets with FCS
        csave = c;
        n = np + 1;
        plen[n] = 0;
        put(n, 8'hFB); for (k = 1; k < 7; k = k + 1) put(n, 8'h55); put(n, 8'hD5);
        c = 32'hFFFFFFFF;
        mdata(n, 100 + f, 0, 60);
        fcs(n);
        pstart[n] = nxt_at; nxt_at = nxt_at + (plen[n] + 7) / 8 + GAP;
        c = csave;
        // the final continuation
        n = np + 2;
        head(n, 6, (fc == 0) ? 8'h61 : (fc == 1) ? 8'h52 : (fc == 2) ? 8'h9E : 8'h2A);
        put(n, (fault == 8'd131 && f == 0 && ROLE == 0) ? 8'h4C : 8'hE6);
        mdata(n, f, m1, m1 + m2);
        fcs(n);
        pstart[n] = nxt_at; nxt_at = nxt_at + (plen[n] + 7) / 8 + GAP;
        np = np + 3;
      end else begin
        // fault 134: the second frame is started while the first is still interrupted: the next loop iteration's SMD-S follows without the continuation
        np = np + 1;
      end
    end
    // make the schedule monotonic where entries were not created in time order
  end

  // playout: a packet starts on lane 0 of the column in which its start cycle has come
  integer sel, sending, so;
  reg [7:0] ob;
  always @(posedge clk) begin
    if (!rst_n) begin
      tx_d <= 64'h0707070707070707; tx_c <= 8'hFF; cyc = 0; sending = 0; sel = -1;
    end else begin
      cyc = cyc + 1;
      d = 64'h0707070707070707; cc = 8'hFF;
      for (i = 0; i < 8; i = i + 1) begin
        if (sending == 0 && i == 0) begin
          for (k = 0; k < np; k = k + 1) if (sending == 0 && pstart[k] >= 0 && pstart[k] <= cyc) begin sel = k; sending = 1; so = 0; pstart[k] = -1; end
        end
        if (sending == 1) begin
          if (so < plen[sel]) begin
            ob = po[sel * MAXO + so];
            d[8 * i +: 8] = ob; cc[i] = (so == 0);
            so = so + 1;
          end else begin
            d[8 * i +: 8] = 8'hFD; cc[i] = 1'b1;
            sending = 0;
          end
        end
      end
      tx_d <= d; tx_c <= cc;
      done <= (cyc > nxt_at + 400);
    end
  end
endmodule
