// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Link IDE for CXL.cachemem in 68B Flit mode (CXL 4.0 11.3) in the reference device (parameter IDE: 1 Containment mode, 2 Skid mode; 0 off), written from the specification text
// independently of crates/cxl/src/ide.rs: AES-256-GCM of cxl_gcm.svh; Aggregation Flit Count 5 (Containment) / 128 (Skid) (11.3.5); of every protocol flit the four header bytes
// are the additional authenticated data and the other 60 bytes the plaintext, of an all-data flit all 64 bytes are plaintext, of a flit whose slot 0 is the MAC header (H6, format 6)
// the 12 MAC bytes (4..15) are neither encrypted nor protected; one GCM invocation per MAC epoch (A = the headers in order, P = the plaintexts in order), the 96-bit MAC is
// the leading 12 bytes of the tag; IV = 1000b in bits 95:92, zero up to bit 64, the invocation counter in bits 63:0 (1 for the first epoch after a key). Encryption comes
// before the retry buffer and the link CRC (a replay repeats the ciphertext). "Defined here": the test keys of the run (no key exchange: 11.4 is not modelled), the MAC
// header goes in a flit of its own whose slots 1 to 3 are empty, IDE.Start is sent once after the INIT.Param exchange followed by 6 IDE.Idle flits, a partial epoch is closed by
// IDE.TMAC when there is nothing to send, a key refresh after +IDE_REFRESH=n flits (IDE.TMAC for a partial epoch, IDE.Start, 6 IDE.Idle).
// Receiver: flits that passed the CRC are decrypted, the MAC of each epoch checked when its header (H6 or IDE.TMAC) arrives; a mismatch, a MAC later than six protocol flits after the
// end of its epoch, a MAC without a finished epoch or IDE.Start in the middle of an epoch make the link insecure: nothing is applied afterwards. In Containment mode the effect of
// a message (a read's response, a write's commit) is held until the MAC of its epoch has been verified (11.3.5.3); in Skid mode it is applied at once.
// RTL faults: 85 a bit of the MAC of the first epoch is flipped (CXL-ID1), 86 an IDE.TMAC flit with no epoch under way (ID2), 87 no MAC from the second epoch on (ID3), 88 no IDE.Idle
// flits after the IDE.Start of a key refresh (ID4), 89 IDE.Start in the middle of an epoch (ID4); 88 and 89 need +IDE_REFRESH=n.

`include "cxl_gcm.svh"

localparam integer I_N   = (IDE == 2) ? 128 : 5;
localparam integer I_WIN = 6;
localparam integer I_IDLE = 6;

// transmit
logic         i_tx_act, i_start_sent, i_refresh_req, i_tmac_done, i_sent;
integer       i_tx_idle, i_tx_n, i_tx_na, i_tx_nc, i_tx_gen, i_tx_nep, i_cm_frames, i_refresh_after;
logic [63:0]  i_tx_ctr;
logic [95:0]  i_mq [0:15];                 // MACs of finished epochs, tag byte 0 in the top byte
integer       i_mq_h, i_mq_t;
// receive
logic         i_rx_started, i_rx_insecure;
integer       i_rx_gen, i_rx_n, i_rx_na, i_rx_nc, i_rx_cur, i_rx_epid, i_rx_ver;
logic [63:0]  i_rx_ctr;
logic [95:0]  i_wq_tag [0:15];            // expected MACs of closed epochs awaiting their MAC header
integer       i_wq_id [0:15];
integer       i_wq_cnt [0:15];
integer       i_wq_h, i_wq_t;
// held effects (Containment): id, kind (0 read, 1 write), tag, data, DPA, decoded
integer       i_ef_id [0:63];
logic         i_ef_k [0:63];
logic [15:0]  i_ef_tag [0:63];
logic [511:0] i_ef_dat [0:63];
logic [63:0]  i_ef_dp [0:63];
logic         i_ef_v [0:63];
integer       i_ef_h, i_ef_t;

initial begin
  if (!$value$plusargs("IDE_REFRESH=%d", i_refresh_after)) i_refresh_after = 0;
end

function automatic [255:0] i_key(input integer dir, input integer gen);
  reg [255:0] k;
  integer     b;
  begin
    k = 256'd0;
    for (b = 0; b < 32; b = b + 1) k[255 - 8*b -: 8] = 8'(b * 7 + 8'h30 + 17 * dir + 5 * gen);
    i_key = k;
  end
endfunction

function automatic [95:0] i_iv(input [63:0] ctr);
  i_iv = {8'h80, 24'd0, ctr};
endfunction

// MAC bytes: be = tag byte 0 on top; le = tag byte k at bits [8k +: 8] (the order of the flit bytes)
function automatic [95:0] i_be2le(input [95:0] be);
  integer k;
  reg [95:0] o;
  begin
    for (k = 0; k < 12; k = k + 1) o[8*k +: 8] = be[95 - 8*k -: 8];
    i_be2le = o;
  end
endfunction

function automatic [95:0] i_le2be(input [95:0] le);
  integer k;
  reg [95:0] o;
  begin
    for (k = 0; k < 12; k = k + 1) o[95 - 8*k -: 8] = le[8*k +: 8];
    i_le2be = o;
  end
endfunction

task automatic i_tx_setkey;
  begin
    gx_setkey(0, i_key(1, i_tx_gen));
    gx_sethash(0);
  end
endtask

task automatic i_rx_setkey;
  begin
    gx_setkey(1, i_key(0, i_rx_gen));
    gx_sethash(1);
  end
endtask

task automatic ide_reset;
  begin
    gx_init();
    i_tx_act = 1'b0; i_start_sent = 1'b0; i_refresh_req = 1'b0; i_tmac_done = 1'b0; i_sent = 1'b0;
    i_tx_idle = 0; i_tx_n = 0; i_tx_na = 0; i_tx_nc = 0; i_tx_gen = 0; i_tx_nep = 0; i_cm_frames = 0; i_tx_ctr = 64'd1;
    i_mq_h = 0; i_mq_t = 0;
    i_rx_started = 1'b0; i_rx_insecure = 1'b0;
    i_rx_gen = 0; i_rx_n = 0; i_rx_na = 0; i_rx_nc = 0; i_rx_cur = 1; i_rx_epid = 1; i_rx_ver = 0; i_rx_ctr = 64'd1;
    i_wq_h = 0; i_wq_t = 0; i_ef_h = 0; i_ef_t = 0;
    i_tx_setkey();
    i_rx_setkey();
  end
endtask

// ---------------------------------------------------------------------------------------------------------------------------------
// transmitter
// ---------------------------------------------------------------------------------------------------------------------------------

task automatic i_tx_next_epoch;
  begin
    i_tx_ctr = i_tx_ctr + 64'd1;
    i_tx_n = 0; i_tx_na = 0; i_tx_nc = 0;
    gx_ks_reset(0);
  end
endtask

// the MAC (tag byte order) of the epoch under way
task automatic i_tx_mac(output [95:0] mac);
  reg [127:0] t;
  begin
    gx_tag(0, i_iv(i_tx_ctr), i_tx_na, i_tx_nc, t);
    mac = t[127:32];
    if (fault == 8'd85 && i_tx_nep == 0) mac[88] = ~mac[88];
    i_tx_nep = i_tx_nep + 1;
  end
endtask

task automatic i_tx_finish;
  reg [95:0] m;
  begin
    i_tx_mac(m);
    if (!(fault == 8'd87 && i_tx_nep > 1)) begin
      i_mq[i_mq_t % 16] = m;
      i_mq_t = i_mq_t + 1;
    end
    i_tx_next_epoch();
  end
endtask

// protect a new protocol flit (adf: all-data; macfl: slot 0 is the MAC header): encrypt, account it in the epoch
task automatic i_protect(inout [511:0] fl, input adf, input macfl);
  integer k, lo;
  reg [7:0] ks, c;
  begin
    if (IDE != 0 && i_tx_act && i_tx_idle == 0) begin
      if (!adf) begin
        for (k = 0; k < 4; k = k + 1) gx_ea[i_tx_na + k] = fl[8*k +: 8];
        i_tx_na = i_tx_na + 4;
      end
      lo = adf ? 0 : (macfl ? 16 : 4);
      for (k = lo; k < 64; k = k + 1) begin
        gx_ksb(0, i_iv(i_tx_ctr), i_tx_nc, ks);
        c = fl[8*k +: 8] ^ ks;
        fl[8*k +: 8] = c;
        gx_ec[i_tx_nc] = c;
        i_tx_nc = i_tx_nc + 1;
      end
      i_tx_n = i_tx_n + 1;
      if (i_tx_n >= I_N) i_tx_finish();
    end
  end
endtask

// the IDE control flit: b0 = 21h (control, format 1), b3 = MAC byte 0, b4 = {sub, LLCTRL 2}, b5..7 = MAC bytes 1..3, b8..15 = MAC bytes 4..11
function automatic [511:0] i_ctl(input [3:0] sub, input [95:0] be);
  reg [511:0] b;
  reg [95:0]  le;
  begin
    le = i_be2le(be);
    b = 512'd0;
    b[7:0] = 8'h21;
    b[8*3 +: 8]  = le[7:0];
    b[8*4 +: 8]  = {sub, 4'd2};
    b[8*5 +: 24] = le[31:8];
    b[8*8 +: 64] = le[95:32];
    i_ctl = b;
  end
endfunction

// IDE.TMAC: the MAC of the partial epoch (more than 0, fewer than N flits) once finished epochs' MACs are out
task automatic i_truncate(output ok, output [95:0] mac);
  begin
    ok = 1'b0;
    mac = 96'd0;
    if (!(i_tx_n == 0 || i_tx_n >= I_N || i_mq_h != i_mq_t)) begin
      if (fault == 8'd87 && i_tx_nep >= 1) i_tx_next_epoch();
      else begin
        i_tx_mac(mac);
        i_tx_next_epoch();
        ok = 1'b1;
      end
    end
  end
endtask

task automatic i_new_key;
  begin
    i_tx_gen = i_tx_gen + 1;
    i_tx_ctr = 64'd1;
    i_tx_n = 0; i_tx_na = 0; i_tx_nc = 0;
    i_tx_setkey();
    i_tx_idle = (fault == 8'd88) ? 0 : I_IDLE;
  end
endtask

// IDE control flits ahead of the protocol flits (called when NumFreeBuf > 2): sets i_sent when one was sent
task automatic ide_ctl(input work);
  reg ok;
  reg [95:0] m;
  begin
    i_sent = 1'b0;
    if (!i_tx_act && !i_start_sent) begin
      i_start_sent = 1'b1;
      i_tx_act = 1'b1;
      i_tx_idle = I_IDLE;
      send68(i_ctl(4'd1, 96'd0), 1'b1);
      i_sent = 1'b1;
    end else if (i_refresh_req && i_tx_act && !(i_tx_n > 0 && fault != 8'd89 && i_mq_h != i_mq_t)) begin
      ok = 1'b0;
      if (i_tx_n > 0 && fault != 8'd89) i_truncate(ok, m);
      if (ok) begin
        send68(i_ctl(4'd2, m), 1'b1);
        i_sent = 1'b1;
      end else begin
        i_refresh_req = 1'b0;
        i_new_key();
        send68(i_ctl(4'd1, 96'd0), 1'b1);
        i_sent = 1'b1;
      end
    end else if (fault == 8'd86 && i_tx_act && i_tx_idle == 0 && i_tx_n == 0 && !i_tmac_done) begin
      i_tmac_done = 1'b1;
      send68(i_ctl(4'd2, {12{8'hAA}}), 1'b1);
      i_sent = 1'b1;
    end else if (i_tx_act && i_tx_idle > 0) begin
      i_tx_idle = i_tx_idle - 1;
      send68(i_ctl(4'd0, 96'd0), 1'b1);
      i_sent = 1'b1;
    end else if (i_tx_act && !work && i_tx_n > 0) begin
      i_truncate(ok, m);
      if (ok) begin
        send68(i_ctl(4'd2, m), 1'b1);
        i_sent = 1'b1;
      end
    end
  end
endtask

// ---------------------------------------------------------------------------------------------------------------------------------
// receiver
// ---------------------------------------------------------------------------------------------------------------------------------

task automatic i_rx_fail;
  begin
    i_rx_insecure = 1'b1;
  end
endtask

// a response / write commit of a message: applied by eff_apply (cxl_ll68.svh); held until verified in Containment mode
task automatic i_rx_close;
  reg [127:0] t;
  begin
    gx_tag(1, i_iv(i_rx_ctr), i_rx_na, i_rx_nc, t);
    i_wq_tag[i_wq_t % 16] = t[127:32];
    i_wq_id[i_wq_t % 16] = i_rx_cur;
    i_wq_cnt[i_wq_t % 16] = 0;
    i_wq_t = i_wq_t + 1;
    i_rx_ctr = i_rx_ctr + 64'd1;
    i_rx_cur = i_rx_cur + 1;
    i_rx_n = 0; i_rx_na = 0; i_rx_nc = 0;
    gx_ks_reset(1);
  end
endtask

task automatic i_rx_unprotect(inout [511:0] fl, input adf, input macfl);
  integer k, lo, w;
  reg [7:0] ks, c;
  begin
    for (w = i_wq_h; w < i_wq_t; w = w + 1) begin
      i_wq_cnt[w % 16] = i_wq_cnt[w % 16] + 1;
      if (i_wq_cnt[w % 16] > I_WIN) i_rx_fail();
    end
    if (!adf) begin
      for (k = 0; k < 4; k = k + 1) gx_ea[512 + i_rx_na + k] = fl[8*k +: 8];
      i_rx_na = i_rx_na + 4;
    end
    lo = adf ? 0 : (macfl ? 16 : 4);
    for (k = lo; k < 64; k = k + 1) begin
      c = fl[8*k +: 8];
      gx_ec[8192 + i_rx_nc] = c;
      gx_ksb(1, i_iv(i_rx_ctr), i_rx_nc, ks);
      fl[8*k +: 8] = c ^ ks;
      i_rx_nc = i_rx_nc + 1;
    end
    i_rx_epid = i_rx_cur;
    i_rx_n = i_rx_n + 1;
    if (i_rx_n >= I_N) i_rx_close();
  end
endtask

// a MAC header (H6 slot, trunc = 0) or IDE.TMAC (trunc = 1) arrived; be: MAC in tag byte order
task automatic i_rx_on_mac(input [95:0] be, input trunc);
  logic bail;
  begin
    bail = 1'b0;
    if (trunc) begin
      if (i_rx_n == 0 || i_rx_n >= I_N) begin
        i_rx_fail();
        bail = 1'b1;
      end else i_rx_close();
    end
    if (!bail) begin
      if (i_wq_h == i_wq_t) begin
        i_rx_fail();
        if (i_rx_n == 0) bail = 1'b1;
        else i_rx_close();
      end
      if (!bail) begin
        if (i_wq_tag[i_wq_h % 16] == be) i_rx_ver = i_wq_id[i_wq_h % 16];
        else i_rx_fail();
        i_wq_h = i_wq_h + 1;
      end
    end
  end
endtask

task automatic i_rx_on_start;
  begin
    if (!i_rx_started) i_rx_started = 1'b1;
    else if (i_rx_n > 0) i_rx_fail();
    else begin
      i_rx_gen = i_rx_gen + 1;
      i_rx_ctr = 64'd1;
      i_rx_setkey();
    end
  end
endtask
