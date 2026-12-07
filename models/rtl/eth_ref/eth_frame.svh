// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Frame builder of the SystemVerilog reference MAC, included INSIDE a module (eth_mac.sv): fills fb[] with the wire octets of frame i of the schedule
// (tools/eth/sched.txt via eth_sched.svh): 7 preamble octets, the SFD, DA SA [tags] Length/Type client data, pad, FCS. Needs in the including module: `STA` (0: A, 1: B), `fault`
// (input [7:0], the injected defect), sched_load(). Fault numbers (the rule they break, docs/ref/eth/rules.md) are listed in tb_link.sv.
reg [7:0] fb [0:2175];
integer fb_len;
integer fb_prio;
integer fb_body0;
reg fb_ctl;
reg [7:0] fb_ptp;                      // the kind letter of a PTP frame (S T U Q R, peer delay X Y V), else 0
// PTP state: the timestamp point of the last two-step Sync sent, and the Delay_Req received that still wants its Delay_Resp (set by eth_mac.sv)
longint unsigned sync_ts;
longint unsigned job_ts;
longint unsigned rj_ts;                // the receive time of the Delay_Req the Delay_Resp under construction answers
reg job_valid;
reg [15:0] job_seq;
reg [79:0] job_port;
// peer delay (kinds X: Pdelay_Req, Y: Pdelay_Resp, V: Pdelay_Resp_Follow_Up): the responder mode +PDM (1 one-step, 2 two-step with the turnaround in the correctionField of the Follow_Up, 3 two-step with
// the whole nanoseconds of t2 and t3 in the timestamps), the request interval override +PD_GAP (idle octets beyond 12 before a Pdelay_Req), t1 / t3 and the sequenceId answered
integer pdm;
integer pd_gap;
longint unsigned pd_t1, pd_t3;
reg [15:0] rj_seq;
integer seed;                          // +SEED=n (default 0): changes the payload octets (and in the transmitters the gap jitter, the start delay and the pin delays); the Rust side reads the same plusarg
initial begin
  if (!$value$plusargs("SEED=%d", seed)) seed = 0;
  if (!$value$plusargs("PDM=%d", pdm)) pdm = 1;
  if (!$value$plusargs("PD_GAP=%d", pd_gap)) pd_gap = -1;
  pd_t1 = 0; pd_t3 = 0; rj_seq = 0;
end

function automatic [31:0] crc_upd(input [31:0] c, input [7:0] b);
  integer k;
  reg [31:0] x;
  begin
    x = c ^ {24'd0, b};
    for (k = 0; k < 8; k = k + 1) x = x[0] ? ((x >> 1) ^ 32'hEDB88320) : (x >> 1);
    crc_upd = x;
  end
endfunction

task put(input [7:0] b);
  begin
    fb[fb_len] = b;
    fb_len = fb_len + 1;
  end
endtask

task put16(input [15:0] v);
  begin
    put(v[15:8]);
    put(v[7:0]);
  end
endtask

task put_tag(input [15:0] tpid, input integer pcp, input integer vid);
  begin
    put16(tpid);
    put16({pcp[2:0], 1'b0, vid[11:0]});
  end
endtask

// Patch the time dependent fields of a PTP frame once its timestamp point is known, and redo the FCS: a one-step Sync carries originTimestamp (whole ns) and the sub-ns remainder
// in the correctionField (ns x 2^16); a Follow_Up the time of the two-step Sync before it; a Delay_Resp the time its Delay_Req passed the timestamp point here.
// Patch a peer delay message once its timestamp point (t1 of a request, t3 of a response) is known, and redo the FCS: the one-step Pdelay_Resp carries the turnaround t3 - t2 in the
// correctionField, a two-step Pdelay_Resp_Follow_Up (Option A, +PDM=2) the same; with +PDM=3 the Pdelay_Resp carries t2 and the Follow_Up t3 in whole nanoseconds and the fractions in the
// correctionFields (requestReceiptTimestamp = t2 - fraction with the correctionField - fraction, responseOriginTimestamp = t3 - fraction with + fraction).
task pd_patch(input longint unsigned ts_ps);
  longint signed cv;
  longint unsigned tv;
  integer base, j;
  reg [47:0] sec;
  reg [31:0] ns;
  reg [31:0] crc;
  reg setts;
  begin
    base = fb_body0 + 14;
    cv = 0; tv = 0; setts = 1'b0;
    if (fb_ptp == "X") pd_t1 = ts_ps;
    if (fb_ptp == "Y") begin
      pd_t3 = ts_ps;
      if (pdm == 1) cv = (((ts_ps - rj_ts) + ((fault == 8'd201) ? 5000 : 0)) * 65536 + 500) / 1000;
      if (pdm == 3) begin cv = -(((rj_ts % 1000) * 65536 + 500) / 1000); tv = rj_ts - (rj_ts % 1000); setts = 1'b1; end
    end
    if (fb_ptp == "V") begin
      if (pdm == 2) cv = (((pd_t3 - rj_ts) + ((fault == 8'd201) ? 5000 : 0)) * 65536 + 500) / 1000;
      if (pdm == 3) begin cv = ((pd_t3 % 1000) * 65536 + 500) / 1000; tv = pd_t3 - (pd_t3 % 1000); setts = 1'b1; end
    end
    for (j = 0; j < 8; j = j + 1) fb[base + 8 + j] = cv[63 - 8 * j -: 8];
    if (setts) begin
      sec = tv / 1000000000000;
      ns = (tv / 1000) % 1000000000;
      for (j = 0; j < 6; j = j + 1) fb[base + 34 + j] = sec[47 - 8 * j -: 8];
      for (j = 0; j < 4; j = j + 1) fb[base + 40 + j] = ns[31 - 8 * j -: 8];
    end
    crc = 32'hFFFFFFFF;
    for (j = fb_body0; j < fb_len - 4; j = j + 1) crc = crc_upd(crc, fb[j]);
    crc = ~crc;
    fb[fb_len - 4] = crc[7:0];
    fb[fb_len - 3] = crc[15:8];
    fb[fb_len - 2] = crc[23:16];
    fb[fb_len - 1] = crc[31:24];
  end
endtask

task ptp_patch(input longint unsigned ts_ps);
  begin
    if (fb_ptp == "X" || fb_ptp == "Y" || fb_ptp == "V") pd_patch(ts_ps);
    else ptp_patch_msg(ts_ps);
  end
endtask

task ptp_patch_msg(input longint unsigned ts_ps);
  longint unsigned v;
  integer base, j, ns;
  reg [47:0] sec;
  reg [31:0] fr;
  reg [31:0] crc;
  reg doit;
  begin
    doit = 1'b1;
    v = ts_ps;
    case (fb_ptp)
      "S": v = ts_ps + ((fault == 8'd60) ? 5000 : 0);
      "T": begin sync_ts = ts_ps; doit = 1'b0; end
      "U": v = sync_ts + ((fault == 8'd61) ? 5000 : 0);
      "R": v = rj_ts + ((fault == 8'd63) ? 7000 : 0);
      "Q": begin v = 0; end
      default: doit = 1'b0;
    endcase
    if (doit) begin
      base = fb_body0 + 14;
      sec = v / 1000000000000;
      ns = (v / 1000) % 1000000000;
      fr = ((v % 1000) * 65536) / 1000;
      if (fb_ptp == "Q" && STA == 1 && fault == 8'd64) ns = 1000000000;
      if (fb_ptp != "Q") begin
        for (j = 0; j < 6; j = j + 1) fb[base + 34 + j] = sec[47 - 8 * j -: 8];
        fb[base + 8 + 6] = fr[15:8];
        fb[base + 8 + 7] = fr[7:0];
      end
      for (j = 0; j < 4; j = j + 1) fb[base + 40 + j] = ns[31 - 8 * j -: 8];
      crc = 32'hFFFFFFFF;
      for (j = fb_body0; j < fb_len - 4; j = j + 1) crc = crc_upd(crc, fb[j]);
      crc = ~crc;
      fb[fb_len - 4] = crc[7:0];
      fb[fb_len - 3] = crc[15:8];
      fb[fb_len - 2] = crc[23:16];
      fb[fb_len - 1] = crc[31:24];
    end
  end
endtask

task build_frame(input integer i);
  integer j, n, tg, pcp, vid, salt, body0, target;
  reg [7:0] kind;
  reg [31:0] crc;
  reg [47:0] da, sa;
  reg [15:0] lt;
  reg is_a, is_b;
  begin
    kind = s_kind[i];
    tg = s_tags[i];
    n = s_len[i];
    is_a = (STA == 0);
    is_b = (STA == 1);
    salt = is_a ? 10 : 11;
    sa = {40'h0200000000, is_a ? 8'h0A : 8'h0B};
    da = {40'h0200000000, is_a ? 8'h0B : 8'h0A};
    pcp = i % 8;
    vid = 100 + i;
    fb_len = 0;
    for (j = 0; j < 7; j = j + 1) put(8'h55);
    put(8'hD5);
    if (is_a && fault == 8'd2 && i == 1) fb[3] = 8'h54;
    if (is_a && fault == 8'd3 && i == 2) fb[7] = 8'hD4;
    body0 = fb_len;
    fb_body0 = fb_len;
    fb_ctl = (kind == "P" || kind == "F");
    fb_ptp = (kind == "S" || kind == "T" || kind == "U" || kind == "Q" || kind == "R" || (kind == "X" || kind == "Y" || kind == "V")) ? kind : 8'h00;
    if (fb_ctl) da = 48'h0180C2000001;
    if (fb_ptp != 0) da = (kind == "X" || kind == "Y" || kind == "V") ? ((is_b && kind == "Y" && fault == 8'd207) ? 48'h011B19000000 : 48'h0180C200000E) : ((is_a && fault == 8'd67) ? 48'h0180C200000E : 48'h011B19000000);
    if (is_b && fault == 8'd13 && kind == "P") da = {40'h0200000000, 8'h0A};
    for (j = 0; j < 6; j = j + 1) put(da[47 - 8 * j -: 8]);
    for (j = 0; j < 6; j = j + 1) put(sa[47 - 8 * j -: 8]);
    // VLAN tags
    fb_prio = (tg == 0) ? 0 : (tg == 1 ? pcp : (pcp ^ 1) % 8);
    if (tg == 1) begin
      put_tag(16'h8100, pcp, (is_a && fault == 8'd17 && i == 3) ? 4095 : vid);
    end else if (tg == 2) begin
      if (is_a && fault == 8'd18 && i == 4) begin
        put_tag(16'h8100, pcp, vid);
        put_tag(16'h88A8, pcp ^ 1, 200 + i);
      end else begin
        put_tag(16'h88A8, pcp ^ 1, 200 + i);
        put_tag(16'h8100, pcp, vid);
      end
    end
    // Length/Type and client data
    if (fb_ptp != 0) begin
      // PTP over Ethernet (1588-2019 Annex E): EtherType 88F7, the message is the client data (header of Table 35, then the timestamp(s) of Tables 44 .. 46)
      put16(16'h88F7);
      put({4'h0, (kind == "X") ? 4'h2 : ((kind == "Y") ? 4'h3 : ((kind == "V") ? 4'hA : ((kind == "U") ? 4'h8 : ((kind == "Q") ? 4'h1 : ((kind == "R") ? 4'h9 : 4'h0)))))});
      put((is_a && fault == 8'd66) ? 8'h13 : 8'h12);
      put16((kind == "R") ? 16'd54 : ((kind == "X" || kind == "Y" || kind == "V") ? ((is_b && kind == "Y" && fault == 8'd208) ? 16'd55 : 16'd54) : ((is_a && fault == 8'd65) ? 16'd45 : 16'd44)));
      put(8'h00); put(8'h00);
      put((kind == "T" || (kind == "Y" && pdm >= 2)) ? 8'h02 : 8'h00); put(8'h00);
      for (j = 0; j < 8; j = j + 1) put(8'h00);
      for (j = 0; j < 4; j = j + 1) put(8'h00);
      for (j = 0; j < 7; j = j + 1) put(j == 0 ? 8'h00 : (j == 1 ? 8'h1B : (j == 2 ? 8'h19 : (j == 3 ? 8'hFF : (j == 4 ? 8'hFE : 8'h00)))));
      put(((is_a || kind == "R") ? 8'h01 : 8'h02));
      put16(16'h0001);
      put16((kind == "Y" || kind == "V") ? ((is_b && kind == "Y" && fault == 8'd200) ? rj_seq + 16'd1 : rj_seq) : ((kind == "U") ? (i - 1) : ((kind == "R") ? job_seq : i)));
      put((is_a && fault == 8'd68) ? 8'h01 : 8'h00);
      put((kind == "Q" || (kind == "X" || kind == "Y" || kind == "V")) ? 8'h7F : 8'h00);
      for (j = 0; j < 10; j = j + 1) put(8'h00);
      if (kind == "R" || kind == "Y" || kind == "V") begin
        for (j = 0; j < 10; j = j + 1) put((is_b && kind == "Y" && fault == 8'd203 && j == 9) ? ~job_port[7:0] : job_port[79 - 8 * j -: 8]);
      end else if (kind == "X") for (j = 0; j < 10; j = j + 1) put(8'h00);
    end else if (kind == "P") begin
      put16(16'h8808);
      put16((is_b && fault == 8'd12) ? 16'h0007 : 16'h0001);
      put16(n[15:0]);
    end else if (kind == "F") begin
      put16(16'h8808);
      put16(16'h0101);
      put((is_b && fault == 8'd14) ? 8'h01 : 8'h00);
      put(n[7:0]);
      for (j = 0; j < 8; j = j + 1) put16(16 * (j + 1));
    end else begin
      lt = (kind == "L") ? n[15:0] : (kind == "G" ? 16'h88F7 : 16'h0800);
      if (is_a && fault == 8'd7 && i == 0) lt = 16'd1501;
      if (is_a && fault == 8'd8 && i == 6) lt = 16'd150;
      put16(lt);
      if (is_a && fault == 8'd4 && i == 0) n = n - 6;
      if (is_a && fault == 8'd5 && i == 5) n = n + 1;
      for (j = 0; j < n; j = j + 1) put((i * 37 + j * 11 + salt + seed * 53) & 8'hFF);
    end
    // pad to minFrameSize - 4, except for the runt fault; the faults that over-pad
    target = 60;
    if (is_b && fault == 8'd10 && kind == "P") target = 66;
    if (is_a && fault == 8'd9 && i == 7) target = 70;
    if (!(is_a && fault == 8'd4 && i == 0)) while (fb_len - body0 < target) put(8'h00);
    if (is_b && fault == 8'd11 && kind == "P") fb[fb_len - 1] = 8'h01;
    // FCS over DA .. end
    crc = 32'hFFFFFFFF;
    for (j = body0; j < fb_len; j = j + 1) crc = crc_upd(crc, fb[j]);
    crc = ~crc;
    if (is_a && fault == 8'd1 && i == 1) crc = crc ^ 32'h00000100;
    put(crc[7:0]);
    put(crc[15:8]);
    put(crc[23:16]);
    put(crc[31:24]);
  end
endtask
