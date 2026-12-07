// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of a gPTP time-aware system port (IEEE Std 802.1AS-2025, full-duplex Ethernet) at a 10 Gb/s XGMII (64-bit columns): peer delay initiator and responder (11.2.19,
// 11.2.20: Pdelay_Req, Pdelay_Resp, Pdelay_Resp_Follow_Up, two-step), neighborRateRatio from successive responses and meanLinkDelay of Equation (11-5), and for ROLE 0 (the grandmaster side)
// two-step Sync, Follow_Up and Announce, sent only while asCapable. Written from the standard, not from crates/tsn. The local clock is local(t) = t + OFF + t x PPM / 10^6 (ps): ROLE 0 runs
// on the true time, ROLE 1 (the peer) with a frequency error of PPM ppm and an offset.
//
// All intervals are 2^-10 s (log interval -10, 976 562 500 ps) rounded UP to whole columns of 6400 ps: SI, AI and PI columns. The message timestamp point (11.3.9) is the first symbol after
// the SFD: the column after the Start column.
//
//   +FAULT=n (the rule it breaks, docs/ref/tsn/rules.md; ROLE 0 unless noted):
//     20 TSN-A1 minorVersionPTP 0   21 TSN-A2 wrong source address   22 TSN-A3 Sync messageLength 45   23 TSN-A4 twoStepFlag FALSE in Sync   24 TSN-A5 Pdelay_Req domainNumber 1
//     25 TSN-A6 a Sync sequenceId is skipped   26 TSN-A7 Sync logMessageInterval -4   27 TSN-A8 Sync interval doubled   28 TSN-A9 Pdelay_Req interval one column short
//     29 TSN-A10 the Follow_Up of the third Sync is not sent   30 TSN-A11 Pdelay_Resp of the second request carries a wrong sequenceId   31 TSN-A12 (ROLE 1) turnaround 11 ms, and ROLE 0 sends a single Pdelay_Req so that the late response is the only one in flight
//     32 TSN-A13 Follow_Up information TLV type 0   33 TSN-A14 meanLinkDelay reported 5 ns too large   34 TSN-A15 neighborRateRatio reported 0.2 ppm too large
//     35 TSN-A16 Sync sent while asCapable is FALSE   36 TSN-A18 Announce interval doubled (the logMessageInterval field stays)
`timescale 1ps/1ps

module tsn_gptp #(
  parameter integer ROLE = 0,
  parameter integer PERIOD = 6400,
  parameter integer PPM = 0,
  parameter longint OFF = 0,
  parameter integer TURN = 64,          // turnaround in columns
  parameter integer SI = 152588,        // columns between Sync messages (>= 2^-10 s)
  parameter integer PI = 152589,        // columns between Pdelay_Req messages (>= 2^-10 s: 152 588 columns is 1 ps shorter than... see below)
  parameter integer AI = 152588         // columns between Announce messages
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [63:0] rx_d,
  input  logic [7:0]  rx_c,
  output logic [63:0] tx_d,
  output logic [7:0]  tx_c,
  output logic [63:0] mld_ps,
  output logic [63:0] nrr_ppt,
  output logic        m_v
);
  localparam longint T_NOM = 976562500;   // 2^-10 s in ps
  function automatic longint local_t(input longint t);
    local_t = t + OFF + (t * PPM) / 1000000;
  endfunction
  function automatic [31:0] crc_upd(input [31:0] cc, input [7:0] bb);
    integer k;
    reg [31:0] x;
    begin
      x = cc ^ {24'd0, bb};
      for (k = 0; k < 8; k = k + 1) x = x[0] ? ((x >> 1) ^ 32'hEDB88320) : (x >> 1);
      crc_upd = x;
    end
  endfunction

  reg [7:0] fb [0:255];
  integer fb_len;
  task put(input [7:0] b); begin fb[fb_len] = b; fb_len = fb_len + 1; end endtask
  task put16(input [15:0] v); begin put(v[15:8]); put(v[7:0]); end endtask
  // timestamp: 48-bit seconds, 32-bit nanoseconds; the sub-nanosecond part goes to the correctionField
  task put_ts(input longint ps);
    longint ns;
    begin
      ns = ps / 1000;
      put16(16'd0); put16((ns / 1000000000) >> 16); put16((ns / 1000000000));
      put16((ns % 1000000000) >> 16); put16((ns % 1000000000));
    end
  endtask
  task put_id(input integer port_lo);
    begin put(8'h02); put(8'h00); put(8'h00); put(8'hFF); put(8'hFE); put(8'h00); put(8'h00); put((ROLE == 0) ? 8'hAA : 8'hBB); end
  endtask
  // header: type, length, domain, flags0, correction (ps frac), sequence, log interval
  task hdr(input integer typ, input integer len, input integer dom, input integer fl0, input longint corr, input integer seq, input integer logi);
    begin
      put((1 << 4) | typ); put((fault == 8'd20 && ROLE == 0) ? 8'h02 : 8'h12); put16(len); put(dom); put(8'h00); put(fl0); put(8'h00);
      put(corr[63:56]); put(corr[55:48]); put(corr[47:40]); put(corr[39:32]); put(corr[31:24]); put(corr[23:16]); put(corr[15:8]); put(corr[7:0]);
      put(8'h00); put(8'h00); put(8'h00); put(8'h00);
      put_id(1); put(8'h00); put(8'h01); put16(seq); put(8'h00); put(logi);
    end
  endtask
  function automatic longint frac_corr(input longint ps);
    frac_corr = ((ps % 1000) * 65536) / 1000;
  endfunction
  task begin_frame;
    begin
      fb_len = 0;
      put(8'h01); put(8'h80); put(8'hC2); put(8'h00); put(8'h00); put(8'h0E);
      put(8'h02); put(8'h00); put(8'h00); put(8'h00); put(8'h00); put((fault == 8'd21 && ROLE == 0) ? 8'hCC : ((ROLE == 0) ? 8'hAA : 8'hBB));
      put16(16'h88F7);
    end
  endtask
  reg [31:0] crc;
  integer jj;
  task end_frame;
    begin
      while (fb_len < 60) put(8'h00);
      crc = 32'hFFFFFFFF;
      for (jj = 0; jj < fb_len; jj = jj + 1) crc = crc_upd(crc, fb[jj]);
      crc = ~crc;
      put(crc[7:0]); put(crc[15:8]); put(crc[23:16]); put(crc[31:24]);
    end
  endtask

  // ---- transmit scheduling: kinds 0 Sync 1 Follow_Up 2 Announce 3 Pdelay_Req 4 Pdelay_Resp 5 Pdelay_Resp_Follow_Up
  integer due [0:5];
  integer cyc, free_cyc, k, pick;
  integer sync_seq, pd_seq, ann_seq, sync_sent, pd_sent, fu_seq, resp_seq, resp_n, ac_exch;
  longint ts_sync, ts_req, ts_resp, t2_peer;
  reg [79:0] peer_port;            // requestingPortIdentity of the request being answered
  integer peer_seq;
  reg busy;
  integer pos, tx_len, tx_kind;
  reg [63:0] d;
  reg [7:0] c;
  integer j, o;
  reg asc;                          // asCapable
  integer n_exch;
  // measurement
  longint t1, t2, t3, t4, t3p, t4p, nrr, dly, x;
  reg have_prev, have_t2;
  integer want_seq;
  // receive
  reg rin;
  integer rpos;
  reg [7:0] rb [0:127];
  longint rts;
  integer rtype;
  integer rseq;
  longint rt_ps;
  longint rcorr;

  function automatic longint ts_of(input integer off);
    // seconds, nanoseconds and the correctionField of a received timestamp at byte offset `off` of rb[34..]: returns ps (the correction is added by the caller)
    ts_of = (((rb[34 + off + 2] * 16777216 + rb[34 + off + 3] * 65536 + rb[34 + off + 4] * 256 + rb[34 + off + 5]) * 1000000000) + (rb[34 + off + 6] * 16777216 + rb[34 + off + 7] * 65536 + rb[34 + off + 8] * 256 + rb[34 + off + 9])) * 1000;
  endfunction

  initial begin
    for (k = 0; k < 6; k = k + 1) due[k] = -1;
    want_seq = -1; sync_seq = 0; pd_seq = 0; ann_seq = 0; sync_sent = 0; pd_sent = 0; busy = 0; free_cyc = 0; asc = 0; n_exch = 0; have_prev = 0; have_t2 = 0; rin = 0; resp_n = 0; fu_seq = 0;
    tx_d = 64'h0707070707070707; tx_c = 8'hFF; mld_ps = 0; nrr_ppt = 0; m_v = 0; ac_exch = 0;
  end

  task schedule_first;
    begin
      due[3] = cyc + 20 + ((ROLE == 1) ? 7 : 0);
    end
  endtask

  reg started;
  initial started = 0;

  always @(posedge clk) begin
    if (rst_n) begin
      cyc = $time / PERIOD;
      m_v <= 1'b0;
      if (!started) begin started = 1; schedule_first; end
      // ---------------- receive
      if (!rin) begin
        if (rx_c[0] && rx_d[7:0] == 8'hFB) begin rin = 1; rpos = 0; rts = local_t($time); end
      end else begin
        for (j = 0; j < 8; j = j + 1) begin
          if (rin) begin
            if (rx_c[j] && rx_d[8*j +: 8] == 8'hFD) begin
              rin = 0;
              // a complete frame: rb[0 .. rpos-1] is DA .. FCS; the PTP message starts at 14
              if (rpos > 60 && rb[12] == 8'h88 && rb[13] == 8'hF7) begin
                rtype = rb[14] & 15;
                // shift so that rb[34 ..] is the message body: rb holds the frame, message at 14: copy
                for (jj = 0; jj < 80; jj = jj + 1) rb[jj] = rb[jj + 14];
                rseq = rb[30] * 256 + rb[31];
                if (rtype == 2) begin  // Pdelay_Req: answer after the turnaround
                  peer_seq = rseq; t2_peer = rts;
                  for (jj = 0; jj < 10; jj = jj + 1) peer_port[8*jj +: 8] = rb[20 + 9 - jj];
                  due[4] = cyc + TURN + ((ROLE == 1 && fault == 8'd31) ? 1718750 : 0);
                  resp_n = resp_n + 1;
                end else if (rtype == 3 && rseq == want_seq) begin   // Pdelay_Resp to our request
                  t4 = rts;
                  rcorr = 0;
                  for (jj = 0; jj < 8; jj = jj + 1) rcorr = rcorr * 256 + rb[8 + jj];
                  t2 = ts_of(0) + ((rcorr * 1000 + 32768) / 65536);
                  have_t2 = 1;
                end else if (rtype == 10 && rseq == want_seq && have_t2) begin   // Pdelay_Resp_Follow_Up
                  rcorr = 0;
                  for (jj = 0; jj < 8; jj = jj + 1) rcorr = rcorr * 256 + rb[8 + jj];
                  t3 = ts_of(0) + ((rcorr * 1000 + 32768) / 65536);
                  have_t2 = 0;
                  // neighborRateRatio from the previous exchange (parts per trillion above one), then Equation (11-5)
                  if (have_prev) begin
                    nrr = (((t3 - t3p) - (t4 - t4p)) * 1000000000000) / (t4 - t4p);
                    x = t4 - t1;
                    dly = ((x + (x * nrr) / 1000000000000) - (t3 - t2)) / 2;
                    mld_ps <= dly + ((fault == 8'd33 && ROLE == 0) ? 5000 : 0);
                    nrr_ppt <= nrr + ((fault == 8'd34 && ROLE == 0) ? 200000 : 0);
                    m_v <= 1'b1;
                    asc = (dly <= 800000);
                    n_exch = n_exch + 1;
                    if (ROLE == 0 && n_exch == 1 && due[0] < 0 && (asc || fault == 8'd35)) begin due[0] = cyc + 30; due[2] = cyc + 40; end
                    if (ROLE == 0 && !asc && fault != 8'd35) begin due[0] = -1; due[2] = -1; end
                  end
                  t3p = t3; t4p = t4; have_prev = 1;
                end
              end
            end else begin
              rb[rpos] = rx_d[8*j +: 8];
              rpos = rpos + 1;
            end
          end
        end
      end
      // ---------------- transmit: finish the frame in progress, else choose the earliest due message
      d = {8{8'h07}}; c = 8'hFF;
      if (busy) begin
        for (j = 0; j < 8; j = j + 1) begin
          o = pos + j;
          if (o == 0) begin d[8*j +: 8] = 8'hFB; c[j] = 1'b1; end
          else if (o < 7) begin d[8*j +: 8] = 8'h55; c[j] = 1'b0; end
          else if (o == 7) begin d[8*j +: 8] = 8'hD5; c[j] = 1'b0; end
          else if (o < 8 + tx_len) begin d[8*j +: 8] = fb[o - 8]; c[j] = 1'b0; end
          else if (o == 8 + tx_len) begin d[8*j +: 8] = 8'hFD; c[j] = 1'b1; end
        end
        pos = pos + 8;
        if (pos >= 8 + tx_len + 1) busy = 0;
      end
      if (!busy && cyc >= free_cyc) begin
        pick = -1;
        for (k = 5; k >= 0; k = k - 1) if (due[k] >= 0 && due[k] <= cyc) pick = k;
        if (pick >= 0) begin
          tx_kind = pick;
          due[pick] = -1;
          begin_frame;
          case (pick)
            0: begin  // Sync (two-step): 10 reserved octets, length 44
              hdr(0, (fault == 8'd22 && ROLE == 0) ? 45 : 44, 0, (fault == 8'd23 && ROLE == 0) ? 8'h00 : 8'h02, 0, sync_seq, (fault == 8'd26 && ROLE == 0) ? 8'hFC : 8'hF6);
              for (jj = 0; jj < 10; jj = jj + 1) put(8'h00);
              ts_sync = local_t($time + PERIOD);
              fu_seq = sync_seq;
              sync_seq = sync_seq + ((fault == 8'd25 && sync_sent == 2) ? 2 : 1);
              sync_sent = sync_sent + 1;
              if (!(fault == 8'd29 && sync_sent == 3)) due[1] = cyc + 20;
              due[0] = cyc + SI * ((fault == 8'd27 && ROLE == 0) ? 2 : 1);
            end
            1: begin  // Follow_Up: preciseOriginTimestamp, the Follow_Up information TLV (32 octets), length 76
              hdr(8, 76, 0, 8'h00, frac_corr(ts_sync), fu_seq, 8'hF6);
              put_ts(ts_sync);
              put16((fault == 8'd32 && ROLE == 0) ? 16'h0000 : 16'h0003); put16(28); put(8'h00); put(8'h80); put(8'hC2); put(8'h00); put(8'h00); put(8'h01);
              for (jj = 0; jj < 22; jj = jj + 1) put(8'h00);
            end
            2: begin  // Announce (64 octets of message)
              hdr(11, 64, 0, 8'h00, 0, ann_seq, 8'hF6);
              ann_seq = ann_seq + 1;
              for (jj = 0; jj < 30; jj = jj + 1) put(8'h00);
              due[2] = cyc + AI * ((fault == 8'd36 && ROLE == 0) ? 2 : 1);
            end
            3: begin  // Pdelay_Req
              hdr(2, 54, (fault == 8'd24 && ROLE == 0) ? 1 : 0, 8'h00, 0, pd_seq, 8'hF6);
              for (jj = 0; jj < 20; jj = jj + 1) put(8'h00);
              ts_req = local_t($time + PERIOD);
              t1 = ts_req;
              want_seq = pd_seq;
              pd_seq = pd_seq + 1; pd_sent = pd_sent + 1;
              due[3] = (fault == 8'd31 && ROLE == 0) ? -1 : (cyc + PI - ((fault == 8'd28 && ROLE == 0) ? 21 : 0));
            end
            4: begin  // Pdelay_Resp: requestReceiptTimestamp t2 (sub-ns in the correctionField), requestingPortIdentity
              hdr(3, 54, 0, 8'h02, frac_corr(t2_peer), (fault == 8'd30 && resp_n == 2) ? (peer_seq + 7) : peer_seq, 8'h7F);
              put_ts(t2_peer);
              for (jj = 0; jj < 10; jj = jj + 1) put(peer_port[8*(9-jj) +: 8]);
              ts_resp = local_t($time + PERIOD);
              due[5] = cyc + 8;
            end
            5: begin  // Pdelay_Resp_Follow_Up: responseOriginTimestamp t3
              hdr(10, 54, 0, 8'h00, frac_corr(ts_resp), peer_seq, 8'h7F);
              put_ts(ts_resp);
              for (jj = 0; jj < 10; jj = jj + 1) put(peer_port[8*(9-jj) +: 8]);
            end
          endcase
          end_frame;
          tx_len = fb_len;
          busy = 1; pos = 0;
          free_cyc = cyc + (20 + tx_len + 7) / 8;
          // the first column of the frame goes out now
          for (j = 0; j < 8; j = j + 1) begin
            if (j == 0) begin d[7:0] = 8'hFB; c[0] = 1'b1; end
            else if (j < 7) begin d[8*j +: 8] = 8'h55; c[j] = 1'b0; end
            else begin d[8*j +: 8] = 8'hD5; c[j] = 1'b0; end
          end
          pos = 8;
        end
      end
      tx_d <= d; tx_c <= c;
    end
  end
endmodule

// a fixed delay of N columns (the propagation delay of the link: N x 6400 ps; the output register adds one column, so the ring holds N - 1 entries): the oldest entry is read before it is overwritten
module tsn_delay #(parameter integer N = 100) (input logic clk, input logic [63:0] d, input logic [7:0] c, output logic [63:0] qd, output logic [7:0] qc);
  reg [71:0] ring [0:1023];
  integer wp, i;
  initial begin
    wp = 0;
    for (i = 0; i < 1024; i = i + 1) ring[i] = {8'hFF, {8{8'h07}}};
    qd = 64'h0707070707070707; qc = 8'hFF;
  end
  always @(posedge clk) begin
    qd <= ring[wp][63:0];
    qc <= ring[wp][71:64];
    ring[wp] = {c, d};
    wp = (wp + 2 == N) ? 0 : wp + 1;
  end
endmodule
