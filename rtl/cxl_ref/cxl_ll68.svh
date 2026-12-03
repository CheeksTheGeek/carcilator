// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// CXL.cachemem link layer of the reference device in 68B Flit mode (CXL 4.0 4.2), CXL.mem only (a Type 3 style device): flit header and slot formats of 4.2.2 / 4.2.3,
// all-data flits, control flits (LLCRD, RETRY.*, INIT.Param; Tables 4-9, 4-10), credits (4.2.6), Acks and the Link Layer Retry Buffer with Link Layer Retry
// (4.2.8), CRC-16 with polynomial 1F053h (4.2.8.7). Included into the module body of cxl_dev (parameter LL68); written from the specification text, independently of
// crates/cxl/src/ll.rs and flit68.rs. Slot layouts: the generated functions of cxl_slots.svh (docs/ref/cxl/slot_formats.def, CXL 4.0 Figures 4-8 .. 4-36). "Defined here": the Ack Force Threshold (16),
// the flush timer (8 transmit opportunities), the number of RETRY.Frame flits before a RETRY.Req / RETRY.Ack (5).
//
// +FAULT knobs: 50 an INIT.Param is sent twice (LL3), 51 a protocol flit is sent before INIT.Param (LL1), 52 the Ak bit is set after one received flit (LL8),
// 53 the second byte of the Protocol ID of a CXL.cachemem frame differs from the first (FL12), 54 the RETRY.Ack carries the wrong Eseq (RT5),
// 55 viral is raised but no CRC error is forced (VR1), 56 the RETRY.Ack omits the viral status (VR2), 57 a reserved slot bit is set (FL14); the input `viral` (testbench stimulus, +VIRAL_PS) raises viral

localparam integer LLR_SIZE = 22;

logic [527:0] llrb [0:21];
integer l_wr, l_rd, l_free, l_replay_left, l_replay_from, l_req_seq, l_ack_seq;
integer l_eseq, l_wrap_peer, l_numack, l_initst, l_lrsm, l_nretry, l_last_nr, l_peer_nr, l_rxroll, l_txroll, l_flush;
logic   l_saw_rx, l_init_rx, l_prev_frame, l_rrsm_ack, l_init2_sent;
logic   l_viral, l_viral_pend;
integer l_cred_req, l_cred_data;               // credits owed to the host: M2S Req, M2S RwD
logic [127:0] l_roll [0:3];
integer l_dq_h, l_dq_t;                        // RwD headers awaiting their data chunks
logic [63:0]  l_dq_hpa [0:7];
logic [15:0]  l_dq_tag [0:7];
logic [511:0] l_wbuf;
integer l_wchunk;
logic [511:0] l_flit;
logic [543:0] l_fr;
logic [527:0] l_img;
logic [127:0] l_slot;
logic [63:0]  l_pay;
integer       l_k, l_s;
logic [15:0]  l_crc;
logic [3:0]   l_fq, l_fd, l_fr_;

function automatic [15:0] crc16_68(input [511:0] b);
  reg [15:0] r;
  reg        top;
  integer    ci, cb;
  begin
    r = 16'd0;
    for (ci = 63; ci >= 0; ci = ci - 1) begin
      for (cb = 7; cb >= 0; cb = cb - 1) begin
        top = r[15] ^ b[8*ci + cb];
        r   = {r[14:0], 1'b0};
        if (top) r = r ^ 16'hF053;
      end
    end
    crc16_68 = r;
  end
endfunction

// Table 4-4 credit counts: 1, 2, 4, 8, 16, 32, 64 as 3-bit codes 1..7 with bit 3 = CXL.mem
function automatic [3:0] crd68_enc(input integer n);
  begin
    if (n >= 64) crd68_enc = 4'hF;
    else if (n >= 32) crd68_enc = 4'hE;
    else if (n >= 16) crd68_enc = 4'hD;
    else if (n >= 8) crd68_enc = 4'hC;
    else if (n >= 4) crd68_enc = 4'hB;
    else if (n >= 2) crd68_enc = 4'hA;
    else if (n >= 1) crd68_enc = 4'h9;
    else crd68_enc = 4'h0;
  end
endfunction

function automatic integer crd68_n(input [3:0] code);
  begin
    case (code[2:0])
      3'd1: crd68_n = 1;
      3'd2: crd68_n = 2;
      3'd3: crd68_n = 4;
      3'd4: crd68_n = 8;
      3'd5: crd68_n = 16;
      3'd6: crd68_n = 32;
      3'd7: crd68_n = 64;
      default: crd68_n = 0;
    endcase
  end
endfunction

// transmit a flit image (flit and CRC) in a frame with Protocol ID `pid`
task automatic put68(input [527:0] img, input [15:0] pid);
  integer pj;
  begin
    l_fr = {img, pid};
    for (pj = 0; pj < 17; pj = pj + 1) txw[pj] <= l_fr[32*pj +: 32];
    txlen <= 7'd17; txkind <= 2'd2; txbusy <= 1'b1; txi <= 7'd0;
  end
endtask

// build a flit image from 64 bytes, store it in the retry buffer when `retryable`, and transmit it
task automatic send68(input [511:0] flit, input retryable);
  reg [15:0] c;
  reg [15:0] pid;
  begin
    if (IDE != 0 && retryable) begin
      i_cm_frames = i_cm_frames + 1;
      if (i_refresh_after != 0 && i_cm_frames == i_refresh_after) i_refresh_req = 1'b1;
    end
    c = crc16_68(flit);
    l_img = {c, flit};
    pid = (fault == 8'd53) ? 16'h5545 : 16'h5555;
    if (retryable && l_viral_pend && fault != 8'd55) begin
      // 4.2.9: the flit is sent with a CRC error; the retry buffer holds the good one
      llrb[l_wr] = l_img;
      l_wr = (l_wr + 1) % LLR_SIZE;
      l_rd = l_wr;
      if (l_free > 0) l_free = l_free - 1;
      l_viral_pend = 1'b0;
      put68({~l_img[527:512], l_img[511:0]}, pid);
    end else if (retryable) begin
      if (l_viral_pend) l_viral_pend = 1'b0;
      llrb[l_wr] = l_img;
      l_wr = (l_wr + 1) % LLR_SIZE;
      l_rd = l_wr;
      if (l_free > 0) l_free = l_free - 1;
      put68(l_img, pid);
    end else put68(l_img, pid);
  end
endtask

// control flit bytes: b0 = 1 | ak << 2, b2 = RspCrd << 4, b3 = ReqCrd | DataCrd << 4, b4 = LLCTRL | sub << 4, payload bytes 8..15
function automatic [511:0] ctl68(input [3:0] llctrl, input [3:0] sub, input ak, input [3:0] rsp, input [3:0] req, input [3:0] dat, input [63:0] pay);
  reg [511:0] b;
  begin
    b = 512'd0;
    b[7:0]     = {5'd0, ak, 1'b0, 1'b1};
    b[8*2 +: 8] = {rsp, 4'd0};
    b[8*3 +: 8] = {dat, req};
    b[8*4 +: 8] = {sub, llctrl};
    b[8*8 +: 64] = pay;
    ctl68 = b;
  end
endfunction

task automatic send_retry_seq;
  reg req;
  reg [63:0] pay;
  reg [7:0]  es;
  integer    n;
  begin
    req = (l_req_seq > 0);
    if (req) l_req_seq = l_req_seq - 1; else l_ack_seq = l_ack_seq - 1;
    if ((req ? l_req_seq : l_ack_seq) != 0) begin
      send68(ctl68(4'd1, 4'd3, 1'b0, 4'd0, 4'd0, 4'd0, 64'd0), 1'b0);                // RETRY.Frame
    end else if (req) begin
      pay = 64'd0;
      pay[7:0]   = l_eseq[7:0];
      pay[20:16] = l_nretry[4:0];
      l_last_nr = l_nretry;
      l_lrsm = 2;
      l_flush = 0;
      l_nretry = (l_nretry + 1) % 32;
      send68(ctl68(4'd1, 4'd1, 1'b0, 4'd0, 4'd0, 4'd0, pay), 1'b0);                  // RETRY.Req (Eseq, NUM_RETRY)
    end else begin
      n = (l_wr + LLR_SIZE - (l_replay_from % LLR_SIZE)) % LLR_SIZE;
      es = (fault == 8'd54) ? (l_replay_from[7:0] + 8'd1) : l_replay_from[7:0];
      pay = 64'd0;
      pay[0]      = (n == 0);
      pay[1]      = l_viral && fault != 8'd56;
      pay[7:3]    = l_peer_nr[4:0];
      pay[15:8]   = l_wr[7:0];
      pay[23:16]  = es;
      pay[31:24]  = l_free[7:0];
      l_rd = l_replay_from % LLR_SIZE;
      l_replay_left = n;
      send68(ctl68(4'd1, 4'd2, 1'b0, 4'd0, 4'd0, 4'd0, pay), 1'b0);                  // RETRY.Ack
    end
  end
endtask

// credit fields: M2S Req (class "req"), M2S RwD (class "data"); the response field is unused by M2S
task automatic credit_fields68;
  integer n;
  begin
    l_fq = 4'd0; l_fd = 4'd0; l_fr_ = 4'd0;
    if (l_cred_req > 0) begin
      l_fq = crd68_enc(l_cred_req);
      n = crd68_n(l_fq);
      l_cred_req = l_cred_req - n;
    end
    if (l_cred_data > 0) begin
      l_fd = crd68_enc(l_cred_data);
      n = crd68_n(l_fd);
      l_cred_data = l_cred_data - n;
    end
  end
endtask

// the effect of a received message on the device: a read queues its response (data from the written-lines table, a function of the DPA otherwise), a write commits its
// line and queues the NDR; with IDE in Containment mode the effect is held until the MAC of the message's epoch has been verified (cxl_ide68.svh), after a failed check it is dropped
task automatic eff_apply(input k, input [15:0] tg, input [511:0] dat, input [63:0] dp, input dv);
  reg [511:0] ld;
  integer     qj;
  begin
    if (!k) begin
      ld = line_of_dpa(dp);
      for (qj = 0; qj < 64; qj = qj + 1) begin
        if (wval[qj] && wtag[qj] == {dp[63:6], 6'd0}) ld = wdat[qj];
      end
      if (!dv) ld = (fault == 8'd6) ? 512'd0 : {512{1'b1}};
      rsp_k[q % 32]   <= 1'b0;
      rsp_tag[q % 32] <= tg;
      rsp_dat[q % 32] <= ld;
      // a read no decoder decodes: poison when Poison On Decode Error Enable is set (8.2.4.20.2), all ones otherwise
      rsp_poi[q % 32] <= !dv && (PROGRAMMABLE != 0) && r_hglob[0];
      q = q + 1;
    end else begin
      if (dv) begin
        // blocking: a read released in the same clock sees the line
        wtag[wi] = {dp[63:6], 6'd0};
        wval[wi] = 1'b1;
        wdat[wi] = dat;
        wi = (wi + 1) % 64;
      end
      rsp_k[q % 32]   <= 1'b1;
      rsp_tag[q % 32] <= tg;
      rsp_dat[q % 32] <= 512'd0;
      rsp_poi[q % 32] <= 1'b0;
      q = q + 1;
    end
  end
endtask

task automatic ide_release;
  begin
    if (IDE != 0 && i_rx_insecure) begin
      i_ef_h = i_ef_t;
    end else begin
      while (i_ef_h != i_ef_t && i_ef_id[i_ef_h % 64] <= i_rx_ver) begin
        eff_apply(i_ef_k[i_ef_h % 64], i_ef_tag[i_ef_h % 64], i_ef_dat[i_ef_h % 64], i_ef_dp[i_ef_h % 64], i_ef_v[i_ef_h % 64]);
        i_ef_h = i_ef_h + 1;
      end
    end
  end
endtask

task automatic eff_push(input k, input [15:0] tg, input [511:0] dat, input [63:0] dp, input dv);
  begin
    if (IDE == 1 && i_rx_started) begin
      i_ef_id[i_ef_t % 64] = i_rx_epid;
      i_ef_k[i_ef_t % 64] = k;
      i_ef_tag[i_ef_t % 64] = tg;
      i_ef_dat[i_ef_t % 64] = dat;
      i_ef_dp[i_ef_t % 64] = dp;
      i_ef_v[i_ef_t % 64] = dv;
      i_ef_t = i_ef_t + 1;
      ide_release();
    end else if (IDE != 0 && i_rx_insecure) begin
      // nothing is applied once the link is insecure
    end else eff_apply(k, tg, dat, dp, dv);
  end
endtask

// a received protocol message: M2S Req -> read, M2S RwD -> header awaiting data
task automatic rx68_req(input [127:0] sl, input hdr);
  reg [63:0] a;
  reg [64:0] d68;
  reg [63:0] dp;
  begin
    // M2S Req in H5 (Figure 4-13) or G4 (Figure 4-20): Addr[51:5]
    a = {17'd0, hdr ? g68_dn_H5_m0_Addr(sl) : g68_dn_G4_m0_Addr(sl)} << 5;
    d68 = (PROGRAMMABLE != 0) ? hdm_decode_prog(a) : hdm_decode(a);
    dp = (fault == 8'd5) ? (d68[63:0] ^ 64'h40) : d68[63:0];
    eff_push(1'b0, hdr ? g68_dn_H5_m0_Id(sl) : g68_dn_G4_m0_Id(sl), 512'd0, dp, d68[64]);
    l_cred_req = l_cred_req + 1;
  end
endtask

task automatic rx68_rwd(input [127:0] sl, input hdr);
  begin
    // M2S RwD in H4 (Figure 4-12) or G5 (Figure 4-21): Addr[51:6]; four data chunks follow
    l_dq_hpa[l_dq_t % 8] = {18'd0, hdr ? g68_dn_H4_m0_Addr(sl) : g68_dn_G5_m0_Addr(sl)} << 6;
    l_dq_tag[l_dq_t % 8] = hdr ? g68_dn_H4_m0_Id(sl) : g68_dn_G5_m0_Id(sl);
    l_dq_t = l_dq_t + 1;
    l_rxroll = l_rxroll + 4;
  end
endtask

task automatic rx68_chunk(input [127:0] c);
  reg [64:0] d68;
  reg [63:0] dp;
  begin
    if (l_dq_h != l_dq_t) begin
      l_wbuf[128*l_wchunk +: 128] = c;
      l_wchunk = l_wchunk + 1;
      if (l_rxroll > 0) l_rxroll = l_rxroll - 1;
      if (l_wchunk == 4) begin
        d68 = (PROGRAMMABLE != 0) ? hdm_decode_prog(l_dq_hpa[l_dq_h % 8]) : hdm_decode(l_dq_hpa[l_dq_h % 8]);
        dp = (fault == 8'd5) ? (d68[63:0] ^ 64'h40) : d68[63:0];
        eff_push(1'b1, l_dq_tag[l_dq_h % 8], l_wbuf, dp, d68[64]);
        l_cred_data = l_cred_data + 1;
        l_dq_h = l_dq_h + 1;
        l_wchunk = 0;
      end
    end
  end
endtask

task automatic rx68_retryable;
  begin
    l_eseq = (l_eseq + 1) % (l_wrap_peer + 1);
    l_numack = l_numack + 1;
    if (l_lrsm == 0) l_nretry = 0;
  end
endtask

// a frame with a good CRC arrives (`img`: flit and CRC)
task automatic rx68_good(input [527:0] img);
  reg [511:0] f;
  reg [7:0]   b4;
  reg [3:0]   llc, sub;
  reg [63:0]  p;
  reg [2:0]   sf;
  integer     rs, acks;
  begin
    f = img[511:0];
    l_saw_rx = 1'b1;
    if (l_lrsm == 0 && l_rxroll >= 4) begin
      // an all-data flit: four chunks
      rx68_retryable();
      if (IDE != 0 && i_rx_started) begin
        i_rx_unprotect(f, 1'b1, 1'b0);
        if (i_rx_insecure) i_rx_fail();
      end
      for (rs = 0; rs < 4; rs = rs + 1) rx68_chunk(f[128*rs +: 128]);
    end else if (f[0]) begin
      b4  = f[8*4 +: 8];
      llc = b4[3:0];
      sub = b4[7:4];
      p   = f[8*8 +: 64];
      if (llc == 4'd1 && sub == 4'd3) begin
        l_prev_frame = 1'b1;                                          // RETRY.Frame
      end else if (llc == 4'd1 && sub == 4'd1 && l_prev_frame) begin
        l_prev_frame = 1'b0;                                          // RETRY.Req: the peer asks for a replay from Eseq
        l_peer_nr = p[20:16];
        l_replay_from = p[7:0];
        l_rrsm_ack = 1'b1;
      end else if (llc == 4'd1 && sub == 4'd2 && l_prev_frame) begin
        l_prev_frame = 1'b0;                                          // RETRY.Ack answering our RETRY.Req
        if (l_lrsm == 2 && p[7:3] == l_last_nr[4:0]) begin
          l_lrsm = 0;
          if (p[0]) l_nretry = 0;
        end
      end else if (llc == 4'd1 && sub == 4'd0) begin
        l_prev_frame = 1'b0;
      end else begin
        l_prev_frame = 1'b0;
        if (l_lrsm == 0) begin
          rx68_retryable();
          if (llc == 4'd12 && sub == 4'd8) begin
            l_init_rx = 1'b1;
            l_wrap_peer = p[31:24];
            l_eseq = 1 % (l_wrap_peer + 1);
          end else if (IDE != 0 && llc == 4'd2 && sub == 4'd1) begin
            i_rx_on_start();                                              // IDE.Start
          end else if (IDE != 0 && llc == 4'd2 && sub == 4'd2) begin
            i_rx_on_mac(i_le2be({f[8*8 +: 64], f[8*5 +: 24], f[8*3 +: 8]}), 1'b1);   // IDE.TMAC
            ide_release();
          end else if (llc == 4'd0 && sub == 4'd1) begin
            acks = (p[7:0] & 8'hF7) + (f[2] ? 8 : 0);
            l_free = (l_free + acks > LLR_SIZE) ? LLR_SIZE : l_free + acks;
            l_k = crd68_n(f[8*3 + 4 +: 4]);
            if (f[8*3 + 4 + 3]) ldrs = ldrs + l_k;                      // DataCrd with CXL.mem: S2M DRS credits
            l_k = crd68_n(f[8*2 + 4 +: 4]);
            if (f[8*2 + 4 + 3]) lndr = lndr + l_k;                      // RspCrd with CXL.mem: S2M NDR credits
          end
        end
      end
    end else begin
      l_prev_frame = 1'b0;
      if (l_lrsm == 0 && l_init_rx) begin
        // a protocol flit: header (Table 4-1) then four slots; slot formats Slot0 [7:5] of byte 0, Slot1 [2:0] / Slot2 [5:3] / Slot3 [7:6] of byte 1 and bit 0 of byte 2
        rx68_retryable();
        if (IDE != 0 && i_rx_started) begin
          // slot 0 format 6 is the MAC header: the MAC belongs to the epoch before this flit
          if (f[7:5] == 3'd6) i_rx_on_mac(i_le2be(f[32 +: 96]), 1'b0);
          i_rx_unprotect(f, 1'b0, f[7:5] == 3'd6);
          ide_release();
        end
        if (f[2]) l_free = (l_free + 8 > LLR_SIZE) ? LLR_SIZE : l_free + 8;
        l_k = crd68_n(f[8*3 + 4 +: 4]);
        if (f[8*3 + 4 + 3]) ldrs = ldrs + l_k;
        l_k = crd68_n(f[8*2 + 4 +: 4]);
        if (f[8*2 + 4 + 3]) lndr = lndr + l_k;
        for (l_s = 0; l_s < 4; l_s = l_s + 1) begin
          case (l_s)
            0: sf = f[7:5];
            1: sf = f[10:8];
            2: sf = f[13:11];
            default: sf = {f[16], f[15:14]};
          endcase
          l_slot = f[128*l_s +: 128];
          if (l_s != 0 && sf == 3'd0) begin
            rx68_chunk(f[128*l_s +: 128]);                                 // G0: a data chunk
          end else if (l_s == 0 && sf == 3'd5) begin if (g68_dn_H5_m0_Val(l_slot)) rx68_req(l_slot, 1'b1); end   // H5: M2S Req
          else if (l_s == 0 && sf == 3'd4) begin if (g68_dn_H4_m0_Val(l_slot)) rx68_rwd(l_slot, 1'b1); end       // H4: M2S RwD
          else if (l_s != 0 && sf == 3'd4 && g68_dn_G4_m0_Val(l_slot)) rx68_req(l_slot, 1'b0);  // G4: M2S Req + H2D Data Header
          else if (l_s != 0 && sf == 3'd5 && g68_dn_G5_m0_Val(l_slot)) rx68_rwd(l_slot, 1'b0);  // G5: M2S RwD + H2D Rsp
        end
      end
    end
  end
endtask

// a frame with a bad CRC (or an unusable one)
task automatic rx68_bad;
  begin
    l_prev_frame = 1'b0;
    if (l_lrsm == 0) l_lrsm = 1;
  end
endtask

// the transmit decision of the 68B link layer (one flit): returns through txw / txbusy; `l68_sent` tells whether a flit was started
logic l68_sent;

task automatic tx68_step;
  reg [511:0] fl;
  reg [63:0]  pay;
  integer     ack_full, rd_idx, nmsg;
  reg         llcrd_only, ak_possible, frc, work, drs, i_macfl;
  begin
    l68_sent = 1'b0;
    if (l_req_seq > 0 || l_ack_seq > 0) begin
      send_retry_seq();
      l68_sent = 1'b1;
    end else if (l_txroll >= 4) begin
      fl = {l_roll[3], l_roll[2], l_roll[1], l_roll[0]};
      l_txroll = l_txroll - 4;
      i_protect(fl, 1'b1, 1'b0);
      send68(fl, 1'b1);
      l68_sent = 1'b1;
    end else if (l_rrsm_ack) begin
      l_rrsm_ack = 1'b0;
      l_ack_seq = 6;
      send_retry_seq();
      l68_sent = 1'b1;
    end else if (l_lrsm == 1) begin
      l_req_seq = 6;
      send_retry_seq();
      l68_sent = 1'b1;
    end else if (l_lrsm == 2 || l_lrsm == 3) begin
      send68(ctl68(4'd1, 4'd0, 1'b0, 4'd0, 4'd0, 4'd0, 64'd0), 1'b0);            // RETRY.Idle while waiting for the RETRY.Ack
      l68_sent = 1'b1;
    end else if (l_initst == 0 && fault != 8'd51) begin
      if (!l_saw_rx) begin
        send68(ctl68(4'd1, 4'd0, 1'b0, 4'd0, 4'd0, 4'd0, 64'd0), 1'b0);          // RETRY.Idle until a good flit has been received
        l68_sent = 1'b1;
      end else l_initst = 1;
    end
    if (!l68_sent && l_initst == 1) begin
      l_initst = 2;
      pay = 64'd0;
      pay[3:0] = 4'd2;
      pay[31:24] = 8'(LLR_SIZE - 1);
      send68(ctl68(4'd12, 4'd8, 1'b0, 4'd0, 4'd0, 4'd0, pay), 1'b1);              // INIT.Param (version 2, LLR Wrap Value)
      l68_sent = 1'b1;
    end
    if (!l68_sent && fault == 8'd50 && l_initst == 2 && !l_init2_sent) begin
      l_init2_sent = 1'b1;
      pay = 64'd0;
      pay[3:0] = 4'd2;
      pay[31:24] = 8'(LLR_SIZE - 1);
      send68(ctl68(4'd12, 4'd8, 1'b0, 4'd0, 4'd0, 4'd0, pay), 1'b1);              // a second INIT.Param (LL3)
      l68_sent = 1'b1;
    end
    if (!l68_sent && l_initst == 2 && l_init_rx) l_initst = 3;
    if (!l68_sent && (l_initst == 3 || fault == 8'd51)) begin
      if (l_replay_left > 0) begin
        put68(llrb[l_rd % LLR_SIZE], 16'h5555);
        l_rd = (l_rd + 1) % LLR_SIZE;
        l_replay_left = l_replay_left - 1;
        l68_sent = 1'b1;
      end else begin
        i_sent = 1'b0;
        if (IDE != 0 && l_free > 2) begin
          drs = (rsp_tail != lh) && (rsp_k[lh % 32] == 1'b0);
          ide_ctl((l_txroll > 0) || ((rsp_tail != lh) && ((drs && ldrs != 6'd0) || (!drs && lndr != 6'd0))));
          if (i_sent) l68_sent = 1'b1;
        end
        if (!l68_sent && l_free > 1) begin
        drs = (rsp_tail != lh) && (rsp_k[lh % 32] == 1'b0);
        work = (l_txroll > 0) || ((rsp_tail != lh) && ((drs && ldrs != 6'd0) || (!drs && lndr != 6'd0))) || (IDE != 0 && i_tx_act && i_tx_idle == 0 && i_mq_h != i_mq_t);
        ak_possible = (l_numack >= 8) || (fault == 8'd52 && l_numack >= 1);
        frc = (l_numack >= 16) || (l_flush >= 8 && (l_cred_req > 0 || l_cred_data > 0 || l_numack > 1));
        if (l_free == 2 && !ak_possible) begin
          // only a flit that returns at least one Ack may be sent
          if (l_numack > 0) begin
            ack_full = (l_numack > 255) ? 255 : l_numack;
            l_numack = l_numack - ack_full;
            credit_fields68();
            send68(ctl68(4'd0, 4'd1, ack_full[3], l_fr_, l_fq, l_fd, {56'd0, 8'(ack_full) & 8'hF7}), 1'b1);
            l68_sent = 1'b1;
          end
        end else if (!work) begin
          if (frc || (l_numack >= 1 && l_free == 2)) begin
            ack_full = (l_numack > 255) ? 255 : l_numack;
            l_numack = l_numack - ack_full;
            credit_fields68();
            if (ack_full != 0 || l_fq != 4'd0 || l_fd != 4'd0) begin
              l_flush = 0;
              send68(ctl68(4'd0, 4'd1, ack_full[3], l_fr_, l_fq, l_fd, {56'd0, 8'(ack_full) & 8'hF7}), 1'b1);
              l68_sent = 1'b1;
            end
          end else if (l_cred_req > 0 || l_cred_data > 0 || l_numack > 1) l_flush = l_flush + 1;
          else l_flush = 0;
        end else begin
          // a protocol flit: header, one message (S2M DRS in H3 with data chunks, or S2M NDR in H4), credit return, Ak
          fl = 512'd0;
          nmsg = 0;
          // empty slot formats: H0 for slot 0 and G1 for the others; a data chunk slot is G0 (format 0)
          fl[7:5] = 3'd0; fl[10:8] = 3'd1; fl[13:11] = 3'd1; fl[16:14] = 3'd1;
          nmsg = (l_txroll > 3) ? 3 : l_txroll;
          for (l_s = 1; l_s <= nmsg; l_s = l_s + 1) begin
            fl[128*l_s +: 128] = l_roll[l_s - 1];
            case (l_s)
              1: fl[10:8] = 3'd0;
              2: fl[13:11] = 3'd0;
              default: fl[16:14] = 3'd0;
            endcase
          end
          for (l_k = 0; l_k < 4; l_k = l_k + 1) l_roll[l_k] = (l_k + nmsg < 4) ? l_roll[l_k + nmsg] : 128'd0;
          l_txroll = l_txroll - nmsg;
          i_macfl = 1'b0;
          if (IDE != 0 && nmsg == 0 && l_txroll == 0 && i_tx_act && i_tx_idle == 0 && i_mq_h != i_mq_t) begin
            // the MAC header of a finished epoch: slot 0 format 6 (H6), no message in this flit
            fl[7:5] = 3'd6;
            fl[32 +: 96] = i_be2le(i_mq[i_mq_h % 16]);
            i_mq_h = i_mq_h + 1;
            i_macfl = 1'b1;
          end else if (nmsg == 0 && l_txroll == 0 && (rsp_tail != lh)) begin
            if (rsp_k[lh % 32] == 1'b0 && ldrs != 6'd0) begin
              // S2M DRS in H3 [S2mDrs, S2mNdr] (Figure 4-25 message 0); data chunks in the free slots, the rest rolls over
              fl[7:5] = 3'd3;
              simg = p68_up_H3_m0_Val(1'b1) | p68_up_H3_m0_Id((fault == 8'd7) ? (rsp_tag[lh % 32] + 16'd1000) : rsp_tag[lh % 32]) | p68_up_H3_m0_Poison(rsp_poi[lh % 32]);
              fl[127:32] = fl[127:32] | simg[127:32];
              fl[4] = 1'b1;                                                   // Sz: 64 B of data
              for (l_s = 0; l_s < 4; l_s = l_s + 1) begin
                if (l_s < 3) begin
                  fl[128*(l_s + 1) +: 128] = rsp_dat[lh % 32][128*l_s +: 128];
                  case (l_s)
                    0: fl[10:8] = 3'd0;
                    1: fl[13:11] = 3'd0;
                    default: fl[16:14] = 3'd0;
                  endcase
                end else begin
                  l_roll[0] = rsp_dat[lh % 32][128*3 +: 128];
                  l_txroll = 1;
                end
              end
              ldrs = ldrs - 6'd1;
              lh = lh + 1;
              nmsg = 1;
            end else if (rsp_k[lh % 32] == 1'b1 && lndr != 6'd0) begin
              // S2M NDR in H4 [S2mNdr, S2mNdr] (Figure 4-26 message 0)
              fl[7:5] = 3'd4;
              simg = p68_up_H4_m0_Val(1'b1) | p68_up_H4_m0_Op((fault == 8'd8) ? 3'd5 : 3'd0) | p68_up_H4_m0_Id((fault == 8'd7) ? (rsp_tag[lh % 32] + 16'd1000) : rsp_tag[lh % 32]);
              fl[127:32] = fl[127:32] | simg[127:32];
              lndr = lndr - 6'd1;
              lh = lh + 1;
              nmsg = 1;
            end
          end
          if (fault == 8'd57 && fl[16:14] == 3'd1) fl[8*63 + 7] = 1'b1;      // the RSVD bit of the last byte of slot 3 (format G1) set (CXL-FL14)
          credit_fields68();
          fl[8*3 +: 4] = l_fq;
          fl[8*3 + 4 +: 4] = l_fd;
          fl[8*2 + 4 +: 4] = l_fr_;
          if (l_numack >= 8 || (fault == 8'd52 && l_numack >= 1)) begin
            fl[2] = 1'b1;
            l_numack = (l_numack >= 8) ? l_numack - 8 : 0;
          end
          l_flush = 0;
          i_protect(fl, 1'b0, i_macfl);
          send68(fl, 1'b1);
          l68_sent = 1'b1;
        end
        end
      end
    end
    if (!l68_sent && l_viral_pend && l_initst == 3 && l_lrsm == 0 && l_replay_left == 0 && l_free > 1) begin
      // no traffic: an LLCRD flit with a CRC error
      send68(ctl68(4'd0, 4'd1, 1'b0, 4'd0, 4'd0, 4'd0, 64'd0), 1'b1);
      l68_sent = 1'b1;
    end
  end
endtask

task automatic ll68_reset;
  integer ri2;
  begin
    l_wr = 0; l_rd = 0; l_free = LLR_SIZE; l_replay_left = 0; l_replay_from = 0; l_req_seq = 0; l_ack_seq = 0;
    l_eseq = 0; l_wrap_peer = LLR_SIZE - 1; l_numack = 0; l_initst = 0; l_lrsm = 0; l_nretry = 0; l_last_nr = 0; l_peer_nr = 0; l_rxroll = 0; l_txroll = 0; l_flush = 0;
    l_viral = 1'b0; l_viral_pend = 1'b0;
    l_saw_rx = 1'b0; l_init_rx = 1'b0; l_prev_frame = 1'b0; l_rrsm_ack = 1'b0; l_init2_sent = 1'b0;
    l_cred_req = 16; l_cred_data = 16;
    l_dq_h = 0; l_dq_t = 0; l_wchunk = 0;
    for (ri2 = 0; ri2 < 22; ri2 = ri2 + 1) llrb[ri2] = 528'd0;
    if (IDE != 0) ide_reset();
  end
endtask
