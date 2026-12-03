// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OTG A-device (OTG and EH Supplement 3.0 revision 1.1, sections 6.1 - 6.4, with the USB 2.0 A-device states of OTG 2.0 version 1.1a 7.1):
// the USB 2.0 state s2 and the USB 3.0 state s3 of the A-device, its timers, the B-connect debouncer (OTG 2.0 5.2.3), the application's release
// of a_bus_req and the Role Swap Protocol actions. The RTL twin of the Rust `ADevice` (crates/usb/src/otg_a_sim.rs); written from the
// supplement, not from the Rust: the checker's reference function is `usb::otg_a::next`. One tick = 1 us (TICK_PS).
//   a (bench -> RTL): [7] write enable [6] value [5:0] input index; the input bits are in `usb::otg_a::i` (a register file of 41 bits)
//   b (RTL -> bench): [3:0] s2 [8:4] s3 [9] drv_vbus [10] conn_stat [11] super_speed [12] loc_conn [13] loc_sof [14] b_conn [15] a_bus_req
//                     [16] a3_set_b3_rsp_en [27:17] timeout flags (POLL RXDET REC CNF ACK WRST VRISE VFALL BCON AIDL BIDL) [28] SET_FEATURE
//                     (NTF_HOST_REL) sent [29] Device Notification CONFIRM sent [30] warm reset issued [31] bus reset generated
// fault: 1 a_suspend with a_bus_req goes to a_wait_bcon (OTG-20), 2 a3_ds_host ignores a3_port_cfg_error (OTG-21), 3 a3_us_rsp with a
//        warm reset and NTF_HOST_REL goes to a3_us_disconnected (OTG-22), 4 a_bus_drop does not end the SuperSpeed state at once (OTG-23),
//        5 conn_stat in a3_ds_training (OTG-24), 6 a_wait_vrise_tmr of 90 ms (OTG-25), 7 short debounce of 2 us (OTG-26), 8 long debounce
//        of 99 ms (OTG-26), 9 SET_FEATURE 2.1 s after the notification (OTG-27), 10 SET_FEATURE enabling RSP after 2.1 s (OTG-27),
//        11 CONFIRM 120 ms after the SET_FEATURE (OTG-27), 12 warm reset 120 ms after the CONFIRM (OTG-27), 13 bus reset 31 s after the
//        connect (OTG-27), 14 a_bidl_adis_tmr of 210 ms (OTG-25).
`timescale 1ps/1ps

module otg_a #(
  parameter int TICK_PS = 1000000
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  function automatic longint ms(input longint m);
    return (m * 1000000000 + TICK_PS - 1) / TICK_PS;
  endfunction

  localparam logic [3:0] AIDLE = 4'd0, WVRISE = 4'd1, WBCON = 4'd2, HOST = 4'd3, SUSP = 4'd4, PERIPH = 4'd5, VERR = 4'd6, WVFALL = 4'd7, BIDLE = 4'd8;
  localparam logic [4:0] NONE = 5'd0, DSDIS = 5'd1, DSDISC = 5'd2, DSTRAIN = 5'd3, DSHOST = 5'd4, DSRSP = 5'd5, DSSWAP = 5'd6, DSCOMP = 5'd7,
                         DSLOOP = 5'd8, DSRESET = 5'd9, DSERR = 5'd10, USDISC = 5'd11, USTRAIN = 5'd12, USPER = 5'd13, USRSP = 5'd14,
                         USSWAP = 5'd15, USERR = 5'd16;
  // input bits
  localparam int I_ID = 0, I_DROP = 1, I_REQ = 2, I_SRP = 3, I_ADP = 4, I_PWR = 5, I_VLD = 6, I_BPU = 7, I_SRPINIT = 8, I_HNP = 9, I_CLR = 10,
                 I_BHRST = 11, I_RXTERM = 12, I_BWRST = 13, I_COMPL = 14, I_TRAINOK = 15, I_HOTRST = 16, I_LOOPX = 17, I_LOOPE = 18,
                 I_LOOPS = 19, I_NTFA = 20, I_CFGERR = 21, I_RSTDONE = 22, I_SSDIS = 23, I_U1U2 = 24, I_USOK = 25, I_WARM = 26,
                 I_WRSPDONE = 27, I_NTFB = 28, I_REL = 29, I_RXLIM = 30, I_OTG = 31, I_EH = 32, I_SSHOST = 33, I_PS0 = 34, I_PS1 = 35,
                 I_RS0 = 36, I_RS1 = 37, I_CONF = 38, I_CFG = 39, I_RECOV = 40;
  // timeout flag bits
  localparam int T_POLL = 0, T_RXDET = 1, T_REC = 2, T_CNF = 3, T_ACK = 4, T_WRST = 5, T_VRISE = 6, T_VFALL = 7, T_BCON = 8, T_AIDL = 9, T_BIDL = 10;

  logic [3:0]  s2;
  logic [4:0]  s3;
  logic [63:0] inr;
  logic [10:0] tm;
  logic b_conn, req, rsp_en, released, hnp_cap, armed, lock_long, pu_late, pu_prev, cfg_prev, init_prev, rel_prev, act_prev;
  longint c2, c3, c_bcon, c_rec, db, rel_cnt, cfg_cnt, sf_cnt, conf_cnt, brst_cnt;
  logic o_sf, o_conf, o_wr, o_br;

  logic [3:0]  n2;
  logic [4:0]  n3;
  logic [10:0] n_tm;
  logic n_b_conn, n_req, n_rsp_en, n_released, n_hnp_cap, n_armed, n_lock_long, n_pu_late, n_act;
  longint n_c2, n_c3, n_c_bcon, n_c_rec, n_db, n_rel_cnt, n_cfg_cnt, n_sf_cnt, n_conf_cnt, n_brst_cnt;
  logic n_sf, n_conf, n_wr, n_br;
  logic otg, eh, leave, ovc, held, act, runs, pu, nd_ok, short_ok;
  longint nd, dur, count;
  logic [10:0] fl;
  int k;

  function automatic logic ss_active(input logic [4:0] x);
    return (x != NONE) && (x != DSDIS);
  endfunction

  // the timeout of timer `kk` in ticks (inputs: the sub-state selectors)
  function automatic longint tmo(input int kk, input logic [63:0] r, input logic [3:0] f);
    longint v;
    v = 0;
    case (kk)
      T_POLL:  v = (!r[I_PS1] && !r[I_PS0]) ? ms(360) : (!r[I_PS1] && r[I_PS0]) ? ms(12) : ms(2);
      T_RXDET: v = ms(150);
      T_REC:   v = (!r[I_RS1] && !r[I_RS0]) ? ms(12) : (!r[I_RS1] && r[I_RS0]) ? ms(6) : ms(2);
      T_CNF:   v = ms(175);
      T_ACK:   v = ms(2750);
      T_WRST:  v = ms(175);
      T_VRISE: v = (f == 4'd6) ? ms(90) : ms(100);
      T_VFALL: v = ms(1000);
      T_BCON:  v = ms(1200);
      T_AIDL:  v = ms(250);
      T_BIDL:  v = (f == 4'd14) ? ms(210) : ms(170);
      default: v = 0;
    endcase
    return v;
  endfunction

  always_comb begin
    otg = inr[I_OTG]; eh = inr[I_EH];
    leave = (otg && inr[I_ID]) || inr[I_DROP];
    ovc = !inr[I_VLD];
    held = ss_active(s3);
    // ---- the USB 2.0 / common state
    n2 = s2;
    case (s2)
      AIDLE: begin
        if (otg && inr[I_ID]) n2 = BIDLE;
        else if (!inr[I_DROP] && (inr[I_REQ] || inr[I_SRP] || inr[I_ADP] || inr[I_PWR])) n2 = WVRISE;
      end
      WVRISE: begin
        if (leave || tm[T_VRISE]) n2 = WVFALL;
        else if (!ovc) n2 = WBCON;
      end
      WBCON: begin
        if (leave || (tm[T_BCON] && !held)) n2 = WVFALL;
        else if (ovc) n2 = VERR;
        else if (b_conn && !held) n2 = HOST;
      end
      HOST: begin
        if (leave) n2 = WVFALL;
        else if (ovc) n2 = VERR;
        else if (!b_conn) n2 = WBCON;
        else if (!req) n2 = SUSP;
      end
      SUSP: begin
        if (leave || (tm[T_AIDL] && !eh)) n2 = WVFALL;
        else if (ovc) n2 = VERR;
        else if (!b_conn && inr[I_HNP] && !eh) n2 = PERIPH;
        else if (req) n2 = (fault == 4'd1) ? WBCON : HOST;
        else if (!b_conn) n2 = WBCON;
      end
      PERIPH: begin
        if (leave) n2 = WVFALL;
        else if (ovc) n2 = VERR;
        else if (tm[T_BIDL]) n2 = WBCON;
      end
      VERR: begin
        if (leave || inr[I_CLR]) n2 = WVFALL;
      end
      WVFALL: begin
        if (tm[T_VFALL]) n2 = AIDLE;
      end
      BIDLE: begin
        if (otg && !inr[I_ID]) n2 = AIDLE;
      end
      default: ;
    endcase
    // ---- the USB 3.0 state
    n3 = s3;
    if (n2 == WVFALL || n2 == VERR || n2 == AIDLE || n2 == BIDLE || n2 == WVRISE) begin
      n3 = NONE;
      // fault 4: the SuperSpeed state outlives the first cycle of the a_wait_vfall entry
      if (fault == 4'd4 && s3 != NONE && s2 != WVFALL && n2 == WVFALL) n3 = s3;
    end else if (s3 == NONE) begin
      if (s2 == WVRISE && n2 == WBCON && inr[I_SSHOST]) n3 = inr[I_SSDIS] ? DSDIS : DSDISC;
    end else if (inr[I_SSDIS] && s3 != DSDIS) begin
      n3 = DSDIS;
    end else if (s3 >= DSDIS && s3 <= DSERR && s3 != DSSWAP && s3 != DSDIS && (inr[I_WARM] || (inr[I_HOTRST] && (s3 == DSHOST || s3 == DSRSP)))) begin
      n3 = DSRESET;
    end else begin
      case (s3)
        DSDIS: if (!inr[I_SSDIS]) n3 = DSDISC;
        DSDISC: if (inr[I_RXTERM]) n3 = DSTRAIN;
        DSTRAIN: begin
          if (inr[I_TRAINOK]) n3 = DSHOST;
          else if (inr[I_LOOPS]) n3 = DSLOOP;
          else if (tm[T_POLL]) n3 = DSDISC;
          else if (inr[I_COMPL]) n3 = DSCOMP;
        end
        DSHOST: begin
          if (inr[I_CFGERR] && fault != 4'd2) n3 = DSERR;
          else if (tm[T_REC] || inr[I_U1U2]) n3 = DSERR;
          else if (otg && rsp_en && inr[I_NTFB]) n3 = DSRSP;
        end
        DSRSP: begin
          if (tm[T_REC] || tm[T_CNF]) n3 = DSERR;
          else if (!req) n3 = DSSWAP;
        end
        DSSWAP: if (inr[I_WRSPDONE]) n3 = USDISC;
        DSLOOP: begin
          if (inr[I_LOOPX]) n3 = DSDISC;
          else if (inr[I_LOOPE]) n3 = DSERR;
        end
        DSRESET: begin
          if (tm[T_POLL] || tm[T_RXDET]) n3 = DSDISC;
          else if (inr[I_RSTDONE]) n3 = DSHOST;
        end
        USDISC: begin
          if (inr[I_RXTERM]) n3 = USTRAIN;
          else if (inr[I_RXLIM]) n3 = USERR;
        end
        USTRAIN: begin
          if (inr[I_USOK]) n3 = USPER;
          else if (tm[T_POLL]) n3 = USERR;
        end
        USPER: begin
          if (inr[I_NTFA] || inr[I_REL]) n3 = USRSP;
          else if (tm[T_REC] || inr[I_CFGERR] || inr[I_U1U2]) n3 = USERR;
          else if (inr[I_BHRST]) n3 = USPER;
          else if (inr[I_BWRST]) n3 = USDISC;
        end
        USRSP: begin
          if (tm[T_ACK] || tm[T_WRST]) n3 = USERR;
          else if (inr[I_BHRST] || tm[T_REC]) n3 = USRSP;
          else if (inr[I_BWRST]) n3 = inr[I_REL] ? ((fault == 4'd3) ? USDISC : USSWAP) : USDISC;
        end
        USSWAP: if (inr[I_WRSPDONE]) n3 = DSDISC;
        USERR: if (inr[I_BWRST]) n3 = USDISC;
        default: ;
      endcase
    end
    // ---- counters of the new state
    n_c2 = (n2 != s2) ? 0 : c2 + 1;
    n_c3 = (n3 != s3) ? 0 : c3 + 1;
    n_hnp_cap = hnp_cap;
    if (n2 != s2 && n2 == SUSP) n_hnp_cap = inr[I_HNP];
    n_act = ss_active(n3);
    n_c_bcon = (n2 != s2 || n_act != act_prev) ? 0 : c_bcon + 1;
    n_c_rec = inr[I_RECOV] ? c_rec + 1 : 0;
    if (n3 != s3) n_c_rec = inr[I_RECOV] ? 1 : 0;
    // ---- RSP actions
    n_wr = (n3 == DSSWAP) && (s3 != DSSWAP);
    n_sf = 1'b0; n_conf = 1'b0; n_br = 1'b0;
    n_rsp_en = rsp_en;
    n_cfg_cnt = cfg_cnt;
    if (inr[I_CFG] && !cfg_prev) n_cfg_cnt = 0;
    if (n_cfg_cnt >= 0 && (inr[I_CFG] && !cfg_prev || cfg_cnt >= 0)) begin
      dur = (fault == 4'd10) ? 2100000 : ms(500);
      if (n_cfg_cnt + 1 >= dur) begin n_rsp_en = 1'b1; n_cfg_cnt = -1; end
      else n_cfg_cnt = n_cfg_cnt + 1;
    end
    if (n3 == NONE) begin n_rsp_en = 1'b0; n_cfg_cnt = -1; end
    n_sf_cnt = sf_cnt;
    if (inr[I_NTFB] && !init_prev && s3 == DSHOST) n_sf_cnt = 0;
    if (n_sf_cnt >= 0 && (sf_cnt >= 0 || (inr[I_NTFB] && !init_prev && s3 == DSHOST))) begin
      dur = (fault == 4'd9) ? 2100000 : ms(5);
      if (n_sf_cnt + 1 >= dur) begin n_sf = 1'b1; n_sf_cnt = -1; end
      else n_sf_cnt = n_sf_cnt + 1;
    end
    n_conf_cnt = conf_cnt;
    if (inr[I_REL] && !rel_prev && s3 == USPER) n_conf_cnt = 0;
    if (n_conf_cnt >= 0 && (conf_cnt >= 0 || (inr[I_REL] && !rel_prev && s3 == USPER))) begin
      dur = (fault == 4'd11) ? 120000 : ms(5);
      if (n_conf_cnt + 1 >= dur) begin n_conf = 1'b1; n_conf_cnt = -1; end
      else n_conf_cnt = n_conf_cnt + 1;
    end
    // the application releases a_bus_req after the CONFIRM
    n_released = released;
    n_rel_cnt = rel_cnt;
    if (s3 == DSRSP && inr[I_CONF] && !released) begin
      dur = (fault == 4'd12) ? 120000 : ms(5);
      n_rel_cnt = rel_cnt + 1;
      if (n_rel_cnt >= dur) n_released = 1'b1;
    end
    if (n3 != DSRSP && s3 != DSRSP) begin n_released = 1'b0; n_rel_cnt = 0; end
    n_req = inr[I_REQ] && !n_released;
    // the bus reset after the B-connect
    n_brst_cnt = brst_cnt;
    if (n2 == HOST && s2 != HOST) n_brst_cnt = 0;
    if (n_brst_cnt >= 0 && (n2 == HOST && s2 != HOST || brst_cnt >= 0)) begin
      dur = (fault == 4'd13) ? 31000000 : ms(20);
      if (n_brst_cnt + 1 >= dur) begin n_br = 1'b1; n_brst_cnt = -1; end
      else n_brst_cnt = n_brst_cnt + 1;
    end
    if (n2 != HOST) n_brst_cnt = -1;
    // ---- the B-connect debouncer
    pu = inr[I_BPU];
    n_pu_late = pu_late;
    if (n2 == WBCON && s2 != WBCON) n_pu_late = 1'b0;
    if (pu && !pu_prev) n_pu_late = (s2 == WBCON) && (c2 > ms(100));
    n_armed = armed; n_db = db; n_lock_long = lock_long; n_b_conn = b_conn;
    if (!pu) begin
      n_armed = 1'b0; n_db = 0; n_b_conn = 1'b0;
    end else begin
      if (!armed && s2 == WBCON) begin
        n_armed = 1'b1; n_db = 0; n_lock_long = inr[I_SRPINIT] || n_pu_late;
      end
      if (n_armed) n_db = n_db + 1;
    end
    nd = n_lock_long ? ((fault == 4'd8) ? 99000 : ms(100)) : ((fault == 4'd7) ? 2 : 3);
    if (n_armed && n_db >= nd) n_b_conn = 1'b1;
    // ---- the timeout flags of the new state
    n_tm = 11'd0;
    for (k = 0; k < 11; k++) begin
      runs = 1'b0; count = 0;
      case (k)
        T_VRISE: begin runs = (n2 == WVRISE); count = n_c2; end
        T_VFALL: begin runs = (n2 == WVFALL); count = n_c2; end
        T_BCON:  begin runs = (n2 == WBCON) && !n_act; count = n_c_bcon; end
        T_AIDL:  begin runs = (n2 == SUSP) && n_hnp_cap; count = n_c2; end
        T_BIDL:  begin runs = (n2 == PERIPH); count = n_c2; end
        T_POLL:  begin runs = (n3 == DSTRAIN) || (n3 == USTRAIN) || (n3 == DSRESET); count = n_c3; end
        T_RXDET: begin runs = (n3 == DSRESET); count = n_c3; end
        T_REC:   begin runs = (n3 == DSHOST || n3 == DSRSP || n3 == USPER || n3 == USRSP) && inr[I_RECOV]; count = n_c_rec; end
        T_CNF:   begin runs = (n3 == DSRSP); count = n_c3; end
        T_ACK:   begin runs = (n3 == USRSP); count = n_c3; end
        T_WRST:  begin runs = (n3 == USRSP); count = n_c3; end
        default: ;
      endcase
      if (runs && count >= tmo(k, inr, fault)) n_tm[k] = 1'b1;
    end
  end

  logic o_cs;
  logic [3:0]  o_s2;
  logic [4:0]  o_s3;
  logic o_dv, o_ss;

  always_comb begin
    o_s2 = n2; o_s3 = n3;
    o_dv = (n3 != NONE) || (n2 == WVRISE) || (n2 == WBCON) || (n2 == HOST) || (n2 == SUSP) || (n2 == PERIPH);
    o_ss = (n3 != NONE) && (n3 != DSDIS);
    case (n3)
      DSHOST, DSRSP, DSSWAP, USPER, USRSP: o_cs = 1'b1;
      DSTRAIN: o_cs = (fault == 4'd5);
      default: o_cs = 1'b0;
    endcase
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      s2 <= AIDLE; s3 <= NONE; inr <= 64'd0; tm <= 11'd0;
      b_conn <= 1'b0; req <= 1'b0; rsp_en <= 1'b0; released <= 1'b0; hnp_cap <= 1'b0; armed <= 1'b0; lock_long <= 1'b0; pu_late <= 1'b0;
      pu_prev <= 1'b0; cfg_prev <= 1'b0; init_prev <= 1'b0; rel_prev <= 1'b0; act_prev <= 1'b0;
      c2 <= 0; c3 <= 0; c_bcon <= 0; c_rec <= 0; db <= 0; rel_cnt <= 0; cfg_cnt <= -1; sf_cnt <= -1; conf_cnt <= -1; brst_cnt <= -1;
      o_sf <= 1'b0; o_conf <= 1'b0; o_wr <= 1'b0; o_br <= 1'b0;
      b <= 32'd0;
    end else begin
      s2 <= n2; s3 <= n3; tm <= n_tm;
      b_conn <= n_b_conn; req <= n_req; rsp_en <= n_rsp_en; released <= n_released; hnp_cap <= n_hnp_cap; armed <= n_armed;
      lock_long <= n_lock_long; pu_late <= n_pu_late;
      pu_prev <= pu; cfg_prev <= inr[I_CFG]; init_prev <= inr[I_NTFB]; rel_prev <= inr[I_REL]; act_prev <= n_act;
      c2 <= n_c2; c3 <= n_c3; c_bcon <= n_c_bcon; c_rec <= n_c_rec; db <= n_db; rel_cnt <= n_rel_cnt;
      cfg_cnt <= n_cfg_cnt; sf_cnt <= n_sf_cnt; conf_cnt <= n_conf_cnt; brst_cnt <= n_brst_cnt;
      if (a[7]) inr[a[5:0]] <= a[6];
      b <= {n_br, n_wr, n_conf, n_sf, n_tm, n_rsp_en, n_req, n_b_conn, (n2 == HOST), (n2 == PERIPH), o_ss, o_cs, o_dv, o_s3, o_s2};
    end
  end
endmodule
