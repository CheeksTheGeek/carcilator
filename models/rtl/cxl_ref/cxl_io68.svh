// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL.io of the reference device in 68B Flit mode (CXL 4.0 4.1, 6.2.2): the PCIe non-Flit-Mode data link layer written from the PCI Express Base 6.0 text (3.5 DLLPs, 3.6
// Ack / Nak, LCRC, sequence numbers, replay, 3.4 flow control initialisation, 4.2.2.3.1 framing tokens), independently of crates/cxl/src/iodll.rs. Included into the module
// body of cxl_dev (LL68 and PROGRAMMABLE): the CXL.io stream of the 68B frames with Protocol ID FFFFh is 64 bytes of framed stream per frame (STP + TLP + LCRC, SDP + DLLP,
// IDL), the TLP handler serves configuration, memory and the PM VDM requests of the host with the same register tasks as the 256B flit path (cxl_regs.svh) and queues the
// completions in crsp_* (shared with the 256B path).
//
// "Defined here": AckNak_LATENCY_TIMER 1 us, REPLAY_TIMER 12 us, the retry buffer holds 8 TLPs, VC0 advertises infinite credits (HdrFC = DataFC = 0), IDL fills whole DWs.
//
// +FAULT knobs: 70 the LCRC of the third TLP is wrong (CXL-DL2), 71 the third TLP skips a sequence number (DL3), 72 the Frame CRC of the third STP is wrong (DL1),
// 73 TLPs are never acknowledged (DL8), 74 a bad TLP is never answered with a Nak (DL7), 75 Acks carry a sequence number beyond the last TLP received (DL5), 76 a replay starts
// with the newest TLP (DL6; the device's traffic is request / completion, one TLP in flight, so the run of DL6 arms the host's own fault instead), 77 the CRC of the ninth DLLP is wrong (DL4), 78 the TLP with sequence number 1 ends exactly at the end of a flit and no flit follows (DL9),
// 79 the device sends a TLP before an InitFC2 or TLP of the host was received (DL10).

function automatic [7:0] rev8(input [7:0] x);
  rev8 = {x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]};
endfunction

// LCRC: bytes[8*i +: 8] is byte i of the TLP, n bytes; the result's byte 0 is bits [7:0]
function automatic [31:0] lcrc_nf(input [11:0] seq, input [1023:0] bytes, input integer n);
  reg [31:0] crc;
  reg [7:0] b;
  reg fb;
  integer i, k;
  begin
    crc = 32'hFFFF_FFFF;
    for (i = -2; i < n; i = i + 1) begin
      b = (i == -2) ? {4'd0, seq[11:8]} : (i == -1) ? seq[7:0] : bytes[8*i +: 8];
      for (k = 0; k < 8; k = k + 1) begin
        fb = crc[31] ^ b[k];
        crc = {crc[30:0], 1'b0} ^ (fb ? 32'h04C1_1DB7 : 32'd0);
      end
    end
    lcrc_nf = {~rev8(crc[7:0]), ~rev8(crc[15:8]), ~rev8(crc[23:16]), ~rev8(crc[31:24])};
  end
endfunction

// DLLP CRC-16 over d[7:0] (byte 0) .. d[31:24]; result {byte 1, byte 0}
function automatic [15:0] dcrc_nf(input [31:0] d);
  reg [15:0] crc;
  reg fb;
  integer i, k;
  begin
    crc = 16'hFFFF;
    for (i = 0; i < 4; i = i + 1)
      for (k = 0; k < 8; k = k + 1) begin
        fb = crc[15] ^ d[8*i + k];
        crc = {crc[14:0], 1'b0} ^ (fb ? 16'h100B : 16'd0);
      end
    dcrc_nf = {~rev8(crc[7:0]), ~rev8(crc[15:8])};
  end
endfunction

// Frame CRC (4 bits) and Frame Parity of the 11-bit TLP Length: {P, C[3:0]}
function automatic [4:0] fcp_nf(input [10:0] l);
  reg c0, c1, c2, c3, p;
  begin
    c0 = l[10] ^ l[7] ^ l[6] ^ l[4] ^ l[2] ^ l[1] ^ l[0];
    c1 = l[10] ^ l[9] ^ l[7] ^ l[5] ^ l[4] ^ l[3] ^ l[2];
    c2 = l[9] ^ l[8] ^ l[6] ^ l[4] ^ l[3] ^ l[2] ^ l[1];
    c3 = l[8] ^ l[7] ^ l[5] ^ l[3] ^ l[2] ^ l[1] ^ l[0];
    p  = ^l ^ c3 ^ c2 ^ c1 ^ c0;
    fcp_nf = {p, c3, c2, c1, c0};
  end
endfunction

// ---- state
logic          io_turn;                  // CXL.io and CXL.cachemem frames alternate while both have work (neither starves the other)
integer        d_st;                     // 0 DL_Inactive, 1 FC_INIT1, 2 FC_INIT2, 3 DL_Active
logic [2:0]    d_fi1;
logic          d_fc2seen;
logic          d_early;
logic          d_esent;
integer        d_fck, d_fc2r;
logic [11:0]   d_ntx, d_ackd, d_nrcv;
logic          d_nak_sch, d_nak_due, d_ack_now;
time           d_ack_t, d_rep_t;
logic          d_ack_run, d_rep_run;
logic [2047:0] d_ibuf;                   // received stream bytes not yet parsed
integer        d_ilen;
logic [1023:0] d_tbuf;                   // the TLP being collected
integer        d_thave, d_twant;
logic [11:0]   d_tseq;
logic          d_tbusy;
logic [1023:0] d_obuf;                   // stream bytes to send
integer        d_olen;
logic [511:0]  d_rtlp [0:7];             // retry buffer: TLP bytes, length, sequence number
integer        d_rlen [0:7];
logic [11:0]   d_rseq [0:7];
integer        d_rn;                     // TLPs in the retry buffer
integer        d_repi, d_repn;           // replay: next index, TLPs left
logic          d_rep_wrong;
integer        d_ntlp, d_ndllp;          // TLPs / DLLPs put on the link
logic          d_lastTlp;
logic          d_noflit;
logic [1023:0] d_txt;                    // TLP under construction
integer        d_txn;

task automatic io68_reset;
  begin
    io_turn = 1'b0;
    d_st = 0; d_early = 1'b0; d_esent = 1'b0; d_fc2seen = 1'b0; d_fi1 = 3'd0; d_fck = 0; d_fc2r = 0; d_ntx = 12'd0; d_ackd = 12'hFFF; d_nrcv = 12'd0;
    d_nak_sch = 1'b0; d_nak_due = 1'b0; d_ack_now = 1'b0; d_ack_run = 1'b0; d_rep_run = 1'b0; d_ack_t = 0; d_rep_t = 0;
    d_ibuf = 2048'd0; d_ilen = 0; d_tbuf = 1024'd0; d_thave = 0; d_twant = 0; d_tbusy = 1'b0; d_obuf = 1024'd0; d_olen = 0;
    d_rn = 0; d_repi = 0; d_repn = 0; d_rep_wrong = 1'b0; d_ntlp = 0; d_ndllp = 0; d_lastTlp = 1'b0; d_noflit = 1'b0;
  end
endtask

task automatic io68_put(input [1023:0] b, input integer n);
  integer pk;
  begin
    for (pk = 0; pk < n; pk = pk + 1) d_obuf[8*(d_olen + pk) +: 8] = b[8*pk +: 8];
    d_olen = d_olen + n;
  end
endtask

task automatic io68_dllp(input [31:0] d);
  reg [15:0] c;
  reg [63:0] f;
  begin
    c = dcrc_nf(d);
    if (fault == 8'd77 && d_ndllp == 8) c[0] = ~c[0];
    f = {c, d, 16'hACF0};
    d_ndllp = d_ndllp + 1;
    io68_put({960'd0, f}, 8);
    d_lastTlp = 1'b0;
  end
endtask

// a TLP of n bytes in d_txt with sequence number `seq`
task automatic io68_tlp_out(input [11:0] seq, input [1023:0] t, input integer n, input replay);
  reg [31:0] stp, l;
  reg [4:0] cp;
  reg [10:0] len;
  begin
    len = (n / 4) + 2;
    cp = fcp_nf(len);
    if (fault == 8'd72 && d_ntlp == 2 && !replay) cp[3] = ~cp[3];
    stp = {seq[7:0], cp[3:0], seq[11:8], cp[4], len[10:4], len[3:0], 4'hF};
    l = lcrc_nf(seq, t, n);
    if (fault == 8'd70 && d_ntlp == 2 && !replay) l[0] = ~l[0];
    io68_put({992'd0, stp}, 4);
    io68_put(t, n);
    io68_put({992'd0, l}, 4);
    d_ntlp = d_ntlp + 1;
    d_lastTlp = 1'b1;
  end
endtask

// the completion at the head of the queue as a non-Flit TLP in d_txt; returns its length in d_txn
task automatic io68_build_cpl;
  begin
    d_txt = 1024'd0;
    if (crsp_k[ih % 8] == 2'd1) begin
      // CplD of one DWORD: Fmt/Type 4Ah, Length 1; DW1 completer 0100h, Success, Byte Count 4; DW2 requester, tag, lower address 0
      d_txt[31:0]   = 32'h0100_004A;
      d_txt[63:32]  = {8'h04, 8'h00, 8'h00, 8'h01};
      d_txt[95:64]  = {8'h00, crsp_tag[ih % 8][7:0], crsp_dst[ih % 8][7:0], crsp_dst[ih % 8][15:8]};
      d_txt[127:96] = crsp_dat[ih % 8];
      d_txt[11] = crsp_tag[ih % 8][8];         // T8 is bit 3 and T9 bit 7 of byte 1
      d_txt[15] = crsp_tag[ih % 8][9];
      d_txn = 16;
    end else if (crsp_k[ih % 8] == 2'd2) begin
      d_txt[31:0]   = 32'h0000_000A;
      d_txt[63:32]  = {8'h04, 8'h00, 8'h00, 8'h01};
      d_txt[95:64]  = {8'h00, crsp_tag[ih % 8][7:0], crsp_dst[ih % 8][7:0], crsp_dst[ih % 8][15:8]};
      d_txt[11] = crsp_tag[ih % 8][8];
      d_txt[15] = crsp_tag[ih % 8][9];
      d_txn = 12;
    end else begin
      // GPF response: PM VDM with data (type 74h), 4 DWORDs of payload; opcode 06h (FEh with fault 62), Parameter bit 0 clear (bits 1 and 0 set with fault 63)
      d_txt[31:0]    = 32'h0400_0074;
      d_txt[63:32]   = 32'h7E00_0001;
      d_txt[95:64]   = 32'h0000_981E;
      d_txt[127:96]  = 32'h6800_0000;
      d_txt[135:128] = (fault == 8'd62) ? 8'hFE : 8'h06;
      d_txt[143:136] = (fault == 8'd63) ? 8'h03 : 8'h00;
      d_txn = 32;
    end
  end
endtask

task automatic io68_item;
  reg [11:0] s;
  reg [31:0] dl;
  integer ri;
  begin
    if (d_nak_due) begin
      d_nak_due = 1'b0;
      s = d_nrcv - 12'd1;
      dl = {s[7:0], 4'd0, s[11:8], 8'h00, 8'h10};
      io68_dllp(dl);
      d_ack_run = 1'b0; d_ack_now = 1'b0;
    end else if ((d_ack_now || (d_ack_run && $time >= d_ack_t + 1000000)) && fault != 8'd73) begin
      d_ack_now = 1'b0; d_ack_run = 1'b0;
      s = (fault == 8'd75) ? (d_nrcv + 12'd5) : (d_nrcv - 12'd1);
      dl = {s[7:0], 4'd0, s[11:8], 8'h00, 8'h00};
      io68_dllp(dl);
    end else if (d_fc2r > 0) begin
      dl = {8'h00, 8'h00, 8'h00, 8'hC0 | (8'(3 - d_fc2r) << 4)};
      d_fc2r = d_fc2r - 1;
      io68_dllp(dl);
    end else if ((d_st == 1 || d_st == 2) && !(fault == 8'd79 && !d_esent && ih != io_tail)) begin
      dl = {8'h00, 8'h00, 8'h00, ((d_st == 2) ? 8'hC0 : 8'h40) | (8'(d_fck % 3) << 4)};
      d_fck = d_fck + 1;
      io68_dllp(dl);
      io68_put(1024'd0, 4);
    end else if (d_repn > 0) begin
      ri = d_rep_wrong ? ((d_repi + d_rn - 1) % d_rn) : d_repi;
      if (d_rep_wrong) begin d_repi = 0; d_rep_wrong = 1'b0; end
      else d_repi = d_repi + 1;
      d_repn = d_repn - 1;
      io68_tlp_out(d_rseq[ri], {512'd0, d_rtlp[ri]}, d_rlen[ri], 1'b1);
    end else if ((d_st == 3 || (fault == 8'd79 && d_st <= 2)) && ih != io_tail && d_rn < 8) begin
      io68_build_cpl();
      d_esent = 1'b1;
      if (fault == 8'd78 && crsp_k[ih % 8] == 2'd3) begin
        // the Ack owed for the host's TLPs goes out in front of this TLP, so that nothing else has to follow it (the delayed Ack would be a further flit)
        if (d_ack_run) begin
          s = d_nrcv - 12'd1;
          dl = {s[7:0], 4'd0, s[11:8], 8'h00, 8'h00};
          io68_dllp(dl);
          d_ack_run = 1'b0; d_ack_now = 1'b0;
        end
        // pad with IDL so that this TLP ends exactly at the end of a flit (and no flit follows: DL9)
        while (((d_olen + d_txn + 8) % 64) != 0) io68_put(1024'd0, 4);
      end
      s = d_ntx;
      if (fault == 8'd71 && d_ntlp == 2) begin s = s + 12'd1; d_ntx = s; end
      d_ntx = s + 12'd1;
      d_rtlp[d_rn] = d_txt[511:0]; d_rlen[d_rn] = d_txn; d_rseq[d_rn] = s; d_rn = d_rn + 1;
      if (!d_rep_run) begin d_rep_run = 1'b1; d_rep_t = $time; end
      ih = ih + 1;
      io68_tlp_out(s, d_txt, d_txn, 1'b0);
    end else begin
      io68_put(1024'd0, 4);
      d_lastTlp = 1'b0;
    end
  end
endtask

function automatic io68_work(input integer dummy);
  io68_work = (d_olen > 0) || d_st == 0 || d_nak_due || d_ack_now || d_fc2r > 0 || d_st == 1 || d_st == 2 || d_repn > 0
           || ((d_st == 3 || (fault == 8'd79 && d_st == 2)) && ih != io_tail && d_rn < 8)
           || (d_ack_run && $time >= d_ack_t + 1000000)
           || (d_rn > 0 && d_rep_run && $time >= d_rep_t + 12000000)
           || (d_lastTlp && fault != 8'd78);
endfunction

task automatic io68_tx_step;
  integer g;
  begin
    if (d_st == 0) d_st = 1;
    if (fault == 8'd79 && d_st == 1 && !d_early) begin
      // an unsolicited Cpl before an InitFC2 / TLP of the peer was received: the flow control initialisation is not complete (CXL-DL10)
      d_early = 1'b1;
      crsp_k[iq % 8] <= 2'd2; crsp_tag[iq % 8] <= 14'd0; crsp_dst[iq % 8] <= 16'h0; crsp_dat[iq % 8] <= 32'd0;
      iq = iq + 1;
    end
    // a replay due to the REPLAY_TIMER
    if (d_rn > 0 && d_repn == 0 && d_rep_run && $time >= d_rep_t + 12000000) begin
      d_repn = d_rn; d_repi = 0; d_rep_t = $time;
    end
    g = 0;
    while (d_olen < 64 && g < 64) begin
      g = g + 1;
      io68_item();
    end
    put68({16'd0, d_obuf[511:0]}, 16'hFFFF);
    d_obuf = d_obuf >> 512;
    d_olen = d_olen - 64;
    if (d_olen == 0 && d_lastTlp && fault == 8'd78) d_noflit = 1'b1;
  end
endtask

// the replay of the unacknowledged TLPs (a Nak, or an Ack that leaves some)
task automatic io68_ack_upto(input [11:0] s);
  integer j, found;
  begin
    found = -1;
    for (j = 0; j < d_rn; j = j + 1) if (d_rseq[j] == s) found = j;
    if (found >= 0) begin
      for (j = found + 1; j < d_rn; j = j + 1) begin
        d_rtlp[j - found - 1] = d_rtlp[j]; d_rlen[j - found - 1] = d_rlen[j]; d_rseq[j - found - 1] = d_rseq[j];
      end
      d_rn = d_rn - found - 1;
      d_ackd = s;
      d_rep_t = $time;
      if (d_rn == 0) d_rep_run = 1'b0;
    end
  end
endtask

task automatic io68_rx_dllp(input [31:0] d);
  begin
    if (d[7:0] == 8'h00 && d[23:20] == 4'd0 && d[15:8] == 8'h00) io68_ack_upto({d[19:16], d[31:24]});
    else if (d[7:0] == 8'h10 && d[23:20] == 4'd0 && d[15:8] == 8'h00) begin
      io68_ack_upto({d[19:16], d[31:24]});
      if (d_rn > 0) begin d_repn = d_rn; d_repi = 0; d_rep_t = $time; d_rep_wrong = (fault == 8'd76) && d_rn > 1; end
    end else if (d[7:6] == 2'b01 || d[7:6] == 2'b11) begin
      // InitFC1 / InitFC2 of P (0), NP (1), Cpl (2): FC_INIT1 records both kinds; FC_INIT2 completes on an InitFC2
      if (d_st == 1) begin
        d_fi1[(d[5:4] > 2'd2) ? 2 : d[5:4]] = 1'b1;
        if (d_fi1 == 3'b111) begin d_st = 2; d_fck = 0; end
      end else if (d_st == 2 && d[7:6] == 2'b11) d_st = 3;
      else if (d_st == 3 && d[7:6] == 2'b11 && d_fc2r == 0 && !d_fc2seen) begin d_fc2r = 3; d_fc2seen = 1'b1; end
    end
  end
endtask

// a complete TLP (n bytes, in d_tbuf) with sequence number d_tseq and the received LCRC
task automatic io68_rx_tlp(input [31:0] l);
  reg [31:0] c;
  reg [7:0] t8;
  reg [9:0] ldw;
  reg [63:0] taddr, moff;
  reg [31:0] tpay, rdv;
  reg [3:0] tbe;
  reg [15:0] trid;
  reg [13:0] ttag;
  integer hdw;
  begin
    c = lcrc_nf(d_tseq, d_tbuf, d_twant - 4);
    if (c != l) begin
      if (!d_nak_sch && fault != 8'd74) begin d_nak_sch = 1'b1; d_nak_due = 1'b1; end
    end else if (d_st != 3 && d_st != 2) begin
    end else if (d_tseq != d_nrcv) begin
      if (((d_nrcv - d_tseq) & 12'hFFF) <= 12'd2048) d_ack_now = 1'b1;
      else if (!d_nak_sch && fault != 8'd74) begin d_nak_sch = 1'b1; d_nak_due = 1'b1; end
    end else begin
      if (d_st == 2) d_st = 3;
      d_nrcv = d_nrcv + 12'd1;
      d_nak_sch = 1'b0;
      if (!d_ack_run) begin d_ack_run = 1'b1; d_ack_t = $time; end
      t8 = d_tbuf[7:0];
      ldw = {d_tbuf[17:16], d_tbuf[31:24]};
      trid = {d_tbuf[39:32], d_tbuf[47:40]};
      ttag = {4'd0, d_tbuf[15], d_tbuf[11], d_tbuf[55:48]};
      tbe  = d_tbuf[59:56];
      if (t8 == 8'h04 || t8 == 8'h44) begin
        // configuration request type 0: DW2 destination / register (byte 10 [3:0] extended register, byte 11 [7:2] register), the data DWORD follows
        if (t8 == 8'h04) begin
          rdv = cfg_rd({d_tbuf[83:80], d_tbuf[95:90]});
          crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= rdv;
          iq = iq + 1;
        end else begin
          cfg_wr({d_tbuf[83:80], d_tbuf[95:90]}, d_tbuf[96 +: 32], tbe);
          crsp_k[iq % 8] <= 2'd2; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'd0;
          iq = iq + 1;
        end
      end else if (t8 == 8'h00 || t8 == 8'h20 || t8 == 8'h40 || t8 == 8'h60) begin
        hdw = (t8 == 8'h20 || t8 == 8'h60) ? 4 : 3;
        taddr = (hdw == 4) ? {d_tbuf[71:64], d_tbuf[79:72], d_tbuf[87:80], d_tbuf[95:88], d_tbuf[103:96], d_tbuf[111:104], d_tbuf[119:112], d_tbuf[127:122], 2'b00}
                           : {32'd0, d_tbuf[71:64], d_tbuf[79:72], d_tbuf[87:80], d_tbuf[95:90], 2'b00};
        tpay = d_tbuf[8*4*hdw +: 32];
        moff = taddr - bar_base(0);
        if (r_cmd[1] && bar_base(0) != 64'd0 && taddr >= bar_base(0) && taddr < bar_base(0) + 64'h2_0000) begin
          if (t8 == 8'h00 || t8 == 8'h20) begin
            rdv = mem_rd({moff[16:2], 2'b00});
            crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= rdv;
            iq = iq + 1;
          end else mem_wr({moff[16:2], 2'b00}, tpay);
        end else if (t8 == 8'h00 || t8 == 8'h20) begin
          crsp_k[iq % 8] <= 2'd1; crsp_tag[iq % 8] <= ttag; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'hFFFF_FFFF;
          iq = iq + 1;
        end
      end else if (t8 >= 8'h70 && t8 <= 8'h77 && ldw == 10'd4) begin
        // the CXL PM VDM (vendor 1E98h, message code 7Eh, CXL VDM code 68h): GPF is PM Logical Opcode 06h with REQUEST set
        gpf_p0 = d_tbuf[128 +: 32];
        if (d_tbuf[63:56] == 8'h7E && d_tbuf[71:64] == 8'h1E && d_tbuf[79:72] == 8'h98 && d_tbuf[127:120] == 8'h68 && gpf_p0[7:0] == 8'h06 && gpf_p0[16]) begin
          gpf_n = gpf_n + 1;
          if (!(gpf_n == 2 && fault == 8'd61)) begin
            crsp_k[iq % 8] <= 2'd3; crsp_tag[iq % 8] <= 14'd0; crsp_dst[iq % 8] <= trid; crsp_dat[iq % 8] <= 32'd0;
            iq = iq + 1;
          end
        end
      end
    end
  end
endtask

// 64 bytes of the stream arrived
task automatic io68_rx(input [511:0] p);
  reg [31:0] w;
  reg [15:0] c;
  reg [10:0] len;
  reg [4:0] cp;
  integer take, guard, prog, k;
  begin
    for (k = 0; k < 64; k = k + 1) d_ibuf[8*(d_ilen + k) +: 8] = p[8*k +: 8];
    d_ilen = d_ilen + 64;
    guard = 0;
    prog = 1;
    while (prog != 0 && guard < 64) begin
      guard = guard + 1;
      prog = 0;
      if (d_tbusy) begin
        take = (d_twant - d_thave < d_ilen) ? (d_twant - d_thave) : d_ilen;
        if (take > 0) begin
          for (k = 0; k < take; k = k + 1) d_tbuf[8*(d_thave + k) +: 8] = d_ibuf[8*k +: 8];
          d_thave = d_thave + take;
          d_ibuf = d_ibuf >> (8 * take);
          d_ilen = d_ilen - take;
          prog = 1;
        end
        if (d_thave == d_twant) begin
          d_tbusy = 1'b0;
          io68_rx_tlp(d_tbuf[8*(d_twant - 4) +: 32]);
          prog = 1;
        end
      end else if (d_ilen >= 4) begin
        w = d_ibuf[31:0];
        if (w == 32'd0) begin d_ibuf = d_ibuf >> 32; d_ilen = d_ilen - 4; prog = 1; end
        else if (w[15:0] == 16'hACF0) begin
          if (d_ilen >= 8) begin
            c = d_ibuf[63:48];
            if (c == dcrc_nf(d_ibuf[47:16])) io68_rx_dllp(d_ibuf[47:16]);
            d_ibuf = d_ibuf >> 64; d_ilen = d_ilen - 8; prog = 1;
          end
        end else if (w == 32'h0090_801F || w == 32'hC0C0_C0C0) begin d_ibuf = d_ibuf >> 32; d_ilen = d_ilen - 4; prog = 1; end
        else if (w[3:0] == 4'hF) begin
          len = {w[14:8], w[7:4]};
          cp = fcp_nf(len);
          d_ibuf = d_ibuf >> 32; d_ilen = d_ilen - 4; prog = 1;
          if (w[15] == cp[4] && w[23:20] == cp[3:0] && len >= 11'd2) begin
            d_tseq = {w[19:16], w[31:24]};
            d_twant = 4 * len - 4;
            d_thave = 0;
            d_tbuf = 1024'd0;
            d_tbusy = 1'b1;
          end else if (!d_nak_sch && fault != 8'd74) begin
            d_nak_sch = 1'b1; d_nak_due = 1'b1;
          end
        end else begin d_ibuf = d_ibuf >> 32; d_ilen = d_ilen - 4; prog = 1; end
      end
    end
  end
endtask
