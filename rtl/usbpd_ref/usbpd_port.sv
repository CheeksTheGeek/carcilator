// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A USB Type-C + USB PD port for the E2E runs (the reference device under test): the Type-C state machine of a Source, a Sink or a DRP (Rp / Rd terminations, CC debounce, VBUS /
// VCONN supply), the BMC physical layer (preamble, 4b5b, CRC-32, SOP / Hard Reset ordered sets; a transmitter and a receiver that decodes the line transitions), the protocol layer
// (MessageID, GoodCRC, retries, duplicates) and a policy engine for contract negotiation (Source: Source_Capabilities, Accept, PS_RDY; Sink: Request), Hard Reset, Soft Reset, DR_Swap,
// VCONN_Swap, Discover Identity, Get_Source_Cap / Get_Sink_Cap and BIST carrier mode. The analog side of CC is the digital interface defined in docs/ref/usbpd/README.md section 3:
// the terminations and the strong driver out (rp[1:0], rd, ra, oe, tx per pin), what the pin senses in (snk / src / line), VBUS in mV, VCONN per pin. The clock period is 333333 ps:
// three clocks are a microsecond, ten a BMC unit interval (3.333 us). All internal state is updated with blocking assignments in one process; only the outputs are registered.
//
// +fault codes (input `fault`), each one defect that exactly one rule of crates/usbpd reports (once = the first occurrence only):
//   1 VBUS 20 ms after the Sink's Rd (UPD-C7)   2 no VBUS (UPD-C8)   3 VBUS stays after the Sink is gone (UPD-C9)   4 VCONN on the connected pin (UPD-C11)   5 VCONN 3 ms late (UPD-C10)
//   6 VCONN stays after the Sink is gone (UPD-C12)   7 Sink presents Rp on CC2 (UPD-C2)   8 DRP sources 80 % of tDRP (UPD-C5)   9 DRP period 120 ms (UPD-C4)   10 DRP role gap 3 ms (UPD-C6)
//   11 bad CRC, once (UPD-P7)   13 unit interval 4 us, once (UPD-P1)   14 line released 40 us late, once (UPD-P10)   15 the Accept follows the GoodCRC after 10 us, once (UPD-P12)
//   16 GoodCRC 400 us late, once (UPD-L1)   17 GoodCRC with the wrong MessageID, once (UPD-L3)   18 MessageID jumps by two once (UPD-L5)   19 wrong power role bit (UPD-L12)
//   21 first Source_Capabilities 400 ms late (UPD-E1)   22 Source_Capabilities with a repeated voltage (UPD-E2)   23 Accept 16 ms late (UPD-E4)   24 PS_RDY 10 ms after the Accept (UPD-E7)
//   25 Request for object position 9 (UPD-E5)   26 Request 28 ms late (UPD-E9)   27 no Hard Reset after the PS_RDY timeout (UPD-E10)   28 Soft_Reset with MessageID 1 (UPD-L9)
//   29 no Not_Supported for a reserved message (UPD-E23)   31 VBUS not removed at a Hard Reset (UPD-E11)   32 VBUS back 300 ms after vSafe0V at a Hard Reset (UPD-E12)
//   33 Discover Identity ACK 40 ms late (UPD-V1)   34 Discover Identity ACK with one VDO (UPD-V3)   35 a response to a BIST with a deprecated mode (UPD-B2)   36 BIST carrier of 70 ms (UPD-B4)
//   37 a duplicate message processed again (UPD-L11)   40 DR_Swap response 16 ms late (UPD-E14)   41 Request with Maximum Operating Current changed (UPD-E5)
//   power role swap: 50 old Source PS_RDY 700 ms after the Accept (UPD-E15)   51 old Source PS_RDY with VBUS still on (UPD-E16)   52 new Source applies VBUS before the PS_RDY of the old Source (UPD-E17)
//   53 new Source PS_RDY 300 ms after the old one (UPD-E18)   54 Source_Capabilities 10 ms after the new Source's PS_RDY (UPD-E19)   55 old Source discharges VBUS in 680 ms (UPD-E28)
//   56 old Source asserts Rd after its PS_RDY (UPD-E29)   57 no ErrorRecovery when the old Source's PS_RDY does not come (UPD-E30)   58 no ErrorRecovery when the new Source's PS_RDY does not come (UPD-E31)
//   59 PR_Swap Accept 16 ms late (UPD-E14)
//   Fast Role Swap: 60 FRS signal of 130 us (UPD-F1)   62 New Sink asserts Rd after its PS_RDY (UPD-F5)   63 New Sink PS_RDY 20 ms after the Accept (UPD-F4)   64 no ErrorRecovery without FR_Swap (UPD-F8)
//   65 FR_Swap 20 ms after the detection (UPD-F2)   66 New Source VBUS 300 us late (UPD-F3)   67 no ErrorRecovery when the New Sink's PS_RDY does not come (UPD-E30)
//   68 New Source asserts Rp after its PS_RDY (UPD-F7)   69 New Source PS_RDY 20 ms after the New Sink's (UPD-F6)
//   Data_Reset: 70 VCONN off 130 ms after the Accept (UPD-D2)   71 VCONN back 5 ms after the drop (UPD-D3)   72 VCONN back 30 ms after the drop (UPD-D4)   73 the UFP's PS_RDY before VCONN is off (UPD-D5)
//   74 Data_Reset_Complete 150 ms after the Accept (UPD-D6)   75 Data_Reset_Complete 260 ms after the Accept (UPD-D6)   76 no Complete and no ErrorRecovery (UPD-D7)   77 the UFP does not enter ErrorRecovery (UPD-D8)
//   78 the DFP cannot complete and recovers (no defect)   79 Data_Reset Accept 16 ms late (UPD-D1)
//   87 preamble of 62 bits, once (UPD-P3)   96 a message or Hard Reset received while the port is not attached is acknowledged and processed (UPD-C15)
//   Alternate Mode: 90 Discover SVIDs ACK without the terminating SVID (UPD-A1)   91 Discover Modes ACK without a Mode VDO (UPD-A2)   92 Enter Mode ACK with another object position (UPD-A3)
//   93 Exit Mode answered BUSY (UPD-A5)   94 the DFP repeats Enter Mode 10 ms after a BUSY (UPD-A4)   95 an SVID-specific command ACKed while no mode is active (UPD-A6)
//   PPS / EPR: 81 Source in PPS Mode sends Hard Reset after 16.5 s (UPD-K2)   82 Sink repeats its PPS Request after 11 s (UPD-K1)   83 EPR_KeepAlive after 600 ms (UPD-K3)   84 EPR_KeepAlive after 100 ms (UPD-K3)
//   85 Source in EPR Mode sends Hard Reset after 1.2 s (UPD-K5)   86 EPR_KeepAlive_Ack 20 ms late (UPD-K4)
`timescale 1ps/1ps

module usbpd_port #(
  parameter integer ROLE = 0                // 0 Source, 1 Sink, 2 DRP
) (
  input  wire        clk,
  input  wire [7:0]  fault,
  input  wire [7:0]  ract,                  // an AMS the port starts after the first contract: 1 Get_Source_Cap 2 Soft_Reset 3 Hard_Reset 4 DR_Swap 5 VCONN_Swap 6 Discover Identity 7 Get_Sink_Cap 8 BIST carrier
  input  wire [15:0] ract_ms,
  input  wire [15:0] snk_mv,                // the highest fixed voltage a Sink asks for (mV)
  input  wire        busy_en,               // the first Enter Mode request is answered BUSY
  input  wire        pps_en,                // PPS: a Source offers the SPR AVS and PPS APDOs, a Sink asks for the PPS APDO (avs_en: the AVS APDO)
  input  wire        avs_en,
  input  wire        epr_en,                // EPR: a Sink enters EPR Mode (ract 14), a Source accepts the entry
  input  wire        frs_en,                // Fast Role Swap enabled: an Initial Sink watches CC for the FRS signal, ract 11 signals one, ract 12 sends FR_Swap without a signal
  input  wire        s1_lo, input wire s2_lo,   // the line is held low by the partner's strong driver (the FRS signal)
  output reg  [1:0]  c1_rp, output reg c1_rd, output reg c1_ra, output reg c1_oe, output reg c1_tx,
  output reg  [1:0]  c2_rp, output reg c2_rd, output reg c2_ra, output reg c2_oe, output reg c2_tx,
  input  wire [1:0]  s1_snk, input wire [1:0] s1_src, input wire s1_line,
  input  wire [1:0]  s2_snk, input wire [1:0] s2_src, input wire s2_line,
  output reg  [15:0] vbus_out,
  input  wire [15:0] l_vbus,
  output reg  [1:0]  vconn_out,
  input  wire [1:0]  l_vconn,
  output reg         ready
);
  localparam [4:0] P_OFF = 0, P_SRC_STARTUP = 1, P_CAPS_SENT = 2, P_WAIT_REQ = 3, P_ACCEPT_SENT = 4, P_TRANS = 5, P_PSRDY_SENT = 6, P_READY = 7, P_SNK_WAIT_CAPS = 8, P_REQ_SENT = 9,
                   P_WAIT_ACCEPT = 10, P_WAIT_PSRDY = 11, P_HR_SENT = 12, P_HR_SRC_WAIT = 13, P_HR_SRC_OFF = 14, P_HR_SRC_ON = 15, P_HR_SNK = 16, P_WAIT_RESP = 17, P_REPLY_SENT = 18,
                   P_SOFT_SENT = 19, P_CAPS_RETRY = 20, P_VC_WAIT = 21, P_VC_PSRDY = 22,
                   P_PRS_OLD_WAIT = 23, P_PRS_PSRDY_SENT = 24, P_PRS_OLD_WAITON = 25, P_PRS_NEW_WAIT = 26, P_PRS_NEW_VBUS = 27, P_PRS_NEW_PSRDY = 28;
  localparam [5:0] P_FRS_WAIT = 32, P_FRS_NS_PSRDY = 33, P_FRS_NS_SENT = 34, P_FRS_NS_WAIT = 35, P_FRS_NSRC_VBUS = 36, P_FRS_NSRC_INIT = 37, P_FRS_NSRC_SENT = 38, P_FRS_NSRC_ACC = 39, P_FRS_NSRC_OFF = 40, P_FRS_NSRC_RP = 41, P_FRS_NSRC_PSRDY = 42, P_DR_RUN = 43, P_EPR_WAIT = 44, P_EPR_CAPS = 45, P_EPR_SRC = 46;
  localparam [2:0] T_USNK = 0, T_AWSNK = 1, T_ASNK = 2, T_USRC = 3, T_AWSRC = 4, T_ASRC = 5, T_GAP = 6;
  localparam integer UI = 10;

  function [4:0] enc5(input [3:0] n);
    case (n)
      4'h0: enc5 = 5'b11110; 4'h1: enc5 = 5'b01001; 4'h2: enc5 = 5'b10100; 4'h3: enc5 = 5'b10101;
      4'h4: enc5 = 5'b01010; 4'h5: enc5 = 5'b01011; 4'h6: enc5 = 5'b01110; 4'h7: enc5 = 5'b01111;
      4'h8: enc5 = 5'b10010; 4'h9: enc5 = 5'b10011; 4'hA: enc5 = 5'b10110; 4'hB: enc5 = 5'b10111;
      4'hC: enc5 = 5'b11010; 4'hD: enc5 = 5'b11011; 4'hE: enc5 = 5'b11100; default: enc5 = 5'b11101;
    endcase
  endfunction

  function [4:0] dec5(input [4:0] s);       // {valid, nibble}
    case (s)
      5'b11110: dec5 = 5'h10; 5'b01001: dec5 = 5'h11; 5'b10100: dec5 = 5'h12; 5'b10101: dec5 = 5'h13;
      5'b01010: dec5 = 5'h14; 5'b01011: dec5 = 5'h15; 5'b01110: dec5 = 5'h16; 5'b01111: dec5 = 5'h17;
      5'b10010: dec5 = 5'h18; 5'b10011: dec5 = 5'h19; 5'b10110: dec5 = 5'h1A; 5'b10111: dec5 = 5'h1B;
      5'b11010: dec5 = 5'h1C; 5'b11011: dec5 = 5'h1D; 5'b11100: dec5 = 5'h1E; 5'b11101: dec5 = 5'h1F;
      default: dec5 = 5'h00;
    endcase
  endfunction

  function [31:0] crc_byte(input [31:0] c0, input [7:0] b);
    reg [31:0] c; integer k;
    begin
      c = c0 ^ {24'd0, b};
      for (k = 0; k < 8; k = k + 1) c = c[0] ? ((c >> 1) ^ 32'hEDB88320) : (c >> 1);
      crc_byte = c;
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------------------
  integer    t3, now;
  // Type-C
  reg [2:0]  tc_st;  reg [2:0] tc_to;  integer tc_t0, tc_since;  reg [3:0] tc_key;
  reg        orient, att, att_src, tc_hold, rp_off, vbus_on, vbus_hr_off, pe_vbus_ovr, vconn_en, vconn_swap_on, vconn_hr_off, vbus_hold_fault;
  integer    vbus_due, vconn_due, off_due, vconn_off_due;
  reg        vbus_pend, vconn_pend, off_pend, vconn_off_pend;
  reg [15:0] pe_vbus_mv;
  reg [1:0]  rp_lvl;
  integer    drp_src_us, drp_snk_us, gap_us, cc_us, n_rd, n_rp, vbus_delay;
  reg        r1, r2, o1, o2, a1, a2;
  reg [15:0] bus;
  // transmitter
  reg        tx_busy, tx_carrier, tx_oe, tx_cur, tx_lvl, tx_reset, tx_done, tx_gc;
  integer    txn, txi, uic, ui_len, tx_hold, carrier_end, tx_end_us;
  reg        txbits [0:1023];
  reg [7:0]  txb [0:79];
  // receiver
  reg        lvl_d, half, rx_act, rx_hi, rx_err, rx_msg, rx_hr;
  integer    ic, idle_c, rsb, rxn, rx_end_us, last_busy_us;
  reg [19:0] win;
  reg [4:0]  rsym;
  reg [3:0]  rx_lo;
  reg [7:0]  rxb [0:79];
  reg [31:0] rcrc;
  // protocol layer
  reg [2:0]  tx_id, rid, gc_id, sent_id;
  reg [4:0]  sent_ty;
  reg        jump_used;
  reg        rid_v, gc_pend, pl_req, pl_sent, pl_ok, pl_fail, ca_wait, fault_used, pm_ext, rm_p, hr_tx_p;
  integer    gc_at, pl_not_before, pl_deadline, pl_retry;
  reg [15:0] pm_hdr, rm_hdr;
  reg [2:0]  pm_ndo;
  reg [31:0] pm_obj [0:6];
  reg [31:0] rm_obj [0:6];
  // policy engine
  reg [5:0]  pe_st;
  integer    lo_cnt, frs_t0, dr_t0, dr_off_at, dr_psgc, last_act, epr_ph, dr_cmpl_at;
  reg        dr_holder, dr_off, dr_on, dr_ps, dr_cmpl, dr_cd, epr_mode, pps_snk, pps_src, ok_apdo;
  integer    ap_mv, alt_at;
  reg [3:0]  alt_seq;
  reg        alt_on, busy_left, alt_wait;
  reg [15:0] alt_svid;
  reg        apdo_sel;
  reg [31:0] sp [0:6];
  reg [31:0] last_rdo, epr_pdo;
  integer    prs_t0, prs_off_at, prs_ps_at, prs_rx_at, er_len;
  reg        prs_a, prs_b, er_act;
  integer    pe_due, caps_n, hr_cnt, ract_at, low_at, bist_at, carrier_len_us;
  reg        pr_src, dfp, have_contract, ract_arm, ract_done, saw_low, bist_td, bist_pend, pe_att_d, low_seen, flip_pend, vc_i_on;
  reg [3:0]  act;
  reg [15:0] c_mv;
  reg [31:0] ob;
  reg [15:0] hdr_t;
  reg [4:0]  rty;
  reg [2:0]  rnd;
  integer    i, k, q;
  reg dbg;
  initial dbg = $test$plusargs("RTLDBG");
  reg [15:0] cand_mv, best_mv;
  reg [3:0]  best_pos;
  reg        ok_rq;
  reg [3:0]  rq_pos;
  reg [9:0]  rq_op, rq_max;
  reg [4:0]  dd;
  reg [31:0] vh;

  initial begin
    t3 = 0; now = 0; tc_st = (ROLE == 0) ? T_USRC : T_USNK; tc_to = 0; tc_t0 = 0; tc_since = 0; tc_key = 4'hf; orient = 0; att = 0; att_src = 0; tc_hold = 0; rp_off = 0; vbus_on = 0;
    vbus_hr_off = 0; pe_vbus_ovr = 0; vconn_en = 0; vconn_swap_on = 0; vconn_hr_off = 0; vbus_pend = 0; vconn_pend = 0; off_pend = 0; vconn_off_pend = 0; pe_vbus_mv = 0; rp_lvl = 3;
    tx_busy = 0; tx_carrier = 0; tx_oe = 0; tx_cur = 0; tx_lvl = 0; tx_reset = 0; tx_done = 0; tx_gc = 0; txn = 0; txi = 0; uic = 0; ui_len = UI; tx_hold = 0; carrier_end = 0; tx_end_us = 0;
    lvl_d = 0; half = 0; rx_act = 0; rx_hi = 0; rx_err = 0; rx_msg = 0; rx_hr = 0; ic = 255; idle_c = 0; rsb = 0; rxn = 0; rx_end_us = 0; last_busy_us = 0; win = 0; rsym = 0; rx_lo = 0; rcrc = 0;
    tx_id = 0; rid = 0; gc_id = 0; sent_id = 0; sent_ty = 0; jump_used = 0; rid_v = 0; gc_pend = 0; pl_req = 0; pl_sent = 0; pl_ok = 0; pl_fail = 0; ca_wait = 0; fault_used = 0; pm_ext = 0; rm_p = 0; hr_tx_p = 0;
    gc_at = 0; pl_not_before = 0; pl_deadline = 0; pl_retry = 0; pm_hdr = 0; rm_hdr = 0; pm_ndo = 0;
    lo_cnt = 0; frs_t0 = 0; dr_t0 = 0; dr_off_at = 0; dr_psgc = 0; last_act = 0; epr_ph = 0; dr_cmpl_at = 0; dr_holder = 0; dr_off = 0; dr_on = 0; dr_ps = 0; dr_cmpl = 0; dr_cd = 0;
    epr_mode = 0; pps_snk = 0; pps_src = 0; alt_at = 0; alt_seq = 0; alt_on = 0; busy_left = 1; alt_wait = 0; alt_svid = 0; ok_apdo = 0; ap_mv = 0; apdo_sel = 0; last_rdo = 0; epr_pdo = 0;
    prs_t0 = 0; prs_off_at = 0; prs_ps_at = 0; prs_rx_at = 0; er_len = 0; prs_a = 0; prs_b = 0; er_act = 0;
    pe_st = P_OFF; pe_due = 0; caps_n = 0; hr_cnt = 0; ract_at = 0; low_at = 0; bist_at = 0; pr_src = 0; dfp = 0; have_contract = 0; ract_arm = 0; ract_done = 0; saw_low = 0; bist_td = 0;
    bist_pend = 0; pe_att_d = 0; low_seen = 0; flip_pend = 0; vc_i_on = 0; act = 0; c_mv = 0;
    for (i = 0; i < 7; i = i + 1) begin pm_obj[i] = 0; rm_obj[i] = 0; end
    c1_rp = 0; c1_rd = 0; c1_ra = 0; c1_oe = 0; c1_tx = 0; c2_rp = 0; c2_rd = 0; c2_ra = 0; c2_oe = 0; c2_tx = 0; vbus_out = 0; vconn_out = 0; ready = 0;
  end

  // ---------------------------------------------------------------------------------------------------------------------------------------------
  task build_tx(input integer n, input reset_sig);
    integer a, b2, s, nb;
    reg [31:0] c;
    reg [4:0] sym;
    begin
      nb = 0;
      for (a = 0; a < ((fault == 8'd87 && !fault_used && !tx_gc && !reset_sig) ? 62 : 64); a = a + 1) begin txbits[nb] = a[0]; nb = nb + 1; end
      for (s = 0; s < 4; s = s + 1) begin
        if (reset_sig) sym = (s == 3) ? 5'b11001 : 5'b00111; else sym = (s == 3) ? 5'b10001 : 5'b11000;
        for (b2 = 0; b2 < 5; b2 = b2 + 1) begin txbits[nb] = sym[b2]; nb = nb + 1; end
      end
      if (!reset_sig) begin
        c = 32'hFFFFFFFF;
        for (a = 0; a < n; a = a + 1) c = crc_byte(c, txb[a]);
        c = ~c;
        txb[n] = c[7:0]; txb[n+1] = c[15:8]; txb[n+2] = c[23:16]; txb[n+3] = c[31:24];
        if (fault == 8'd11 && !fault_used && !tx_gc) txb[n] = txb[n] ^ 8'h10;
        for (a = 0; a < n + 4; a = a + 1) begin
          sym = enc5(txb[a][3:0]);
          for (b2 = 0; b2 < 5; b2 = b2 + 1) begin txbits[nb] = sym[b2]; nb = nb + 1; end
          sym = enc5(txb[a][7:4]);
          for (b2 = 0; b2 < 5; b2 = b2 + 1) begin txbits[nb] = sym[b2]; nb = nb + 1; end
        end
        sym = 5'b01101;
        for (b2 = 0; b2 < 5; b2 = b2 + 1) begin txbits[nb] = sym[b2]; nb = nb + 1; end
      end
      txn = nb;
    end
  endtask

  task start_phy(input integer n, input reset_sig, input is_gc);
    begin
      tx_gc = is_gc;
      build_tx(n, reset_sig);
      tx_busy = 1; tx_carrier = 0; txi = 0; uic = 0; tx_lvl = 0; tx_oe = 1; tx_reset = reset_sig;
      ui_len = (fault == 8'd13 && !fault_used && !is_gc) ? 12 : UI;
      if (!is_gc && !reset_sig && (fault == 8'd11 || fault == 8'd13 || fault == 8'd87) && !fault_used) fault_used = 1;
    end
  endtask

  // the message pm_* with the MessageID and the role bits
  task send_pm;
    reg [15:0] h;
    integer qq;
    begin
      h = pm_hdr;
      sent_id = tx_id; sent_ty = pm_hdr[4:0];
      if (fault == 8'd28 && pm_hdr[4:0] == 5'd13) sent_id = 3'd1;
      h[15] = pm_ext; h[14:12] = pm_ndo; h[11:9] = sent_id; h[8] = (fault == 8'd19) ? ~pr_src : pr_src; h[7:6] = 2'd2; h[5] = dfp;
      txb[0] = h[7:0]; txb[1] = h[15:8];
      for (qq = 0; qq < 7; qq = qq + 1) if (qq < pm_ndo) begin
        txb[2 + 4*qq] = pm_obj[qq][7:0]; txb[3 + 4*qq] = pm_obj[qq][15:8]; txb[4 + 4*qq] = pm_obj[qq][23:16]; txb[5 + 4*qq] = pm_obj[qq][31:24];
      end
      start_phy(2 + 4 * pm_ndo, 1'b0, 1'b0);
    end
  endtask

  task pe_msg(input [4:0] ty, input [2:0] ndo, input [31:0] o0, input [31:0] o1, input [31:0] o2, input [31:0] o3, input ams, input integer delay_us);
    begin
      pm_hdr = {11'd0, ty}; pm_ndo = ndo; pm_ext = 0;
      pm_obj[0] = o0; pm_obj[1] = o1; pm_obj[2] = o2; pm_obj[3] = o3;
      pl_req = 1; pl_retry = 0; pl_sent = 0; pl_not_before = now + delay_us; ca_wait = ams;
    end
  endtask

  task pe_reset_link;
    begin
      tx_id = 0; rid_v = 0; pl_req = 0; pl_sent = 0; gc_pend = 0; have_contract = 0; ready = 0; act = 0; ract_arm = 0; epr_mode = 0; pps_snk = 0; pps_src = 0; alt_on = 0; alt_seq = 0; alt_wait = 0;
    end
  endtask

  // ErrorRecovery (TC 4.5.2.2.2): both terminations off for tErrorRecovery (25 ms, 240 ms after VCONN was supplied), then the port starts over
  task enter_er;
    begin
      er_act = 1; er_len = (vconn_en || vconn_swap_on) ? 240100 : 25100;
      att = 0; vbus_pend = 0; vconn_pend = 0; vbus_on = 0; pe_vbus_ovr = 0; vbus_hr_off = 0;
      if (vconn_en || vconn_swap_on) begin vconn_off_pend = 1; vconn_off_due = now + 20000; end
      tc_st = T_GAP; tc_to = (ROLE == 2) ? T_USNK : (ROLE == 0 ? T_USRC : T_USNK); tc_t0 = now;
    end
  endtask

  // the Accept of a PR_Swap has been acknowledged: the timers and the swap start here
  task prs_begin;
    begin
      prs_t0 = now; prs_a = 0; prs_b = 0; tc_hold = 1; rid_v = 0;
      if (pr_src) begin
        pe_st = P_PRS_OLD_WAIT;
        prs_off_at = now + ((fault == 8'd55) ? 680000 : (fault == 8'd50) ? 100000 : (fault == 8'd51) ? 200000 : 30000);
        prs_ps_at  = now + ((fault == 8'd55) ? 685000 : (fault == 8'd50) ? 700000 : (fault == 8'd51) ? 40000 : 30000);
      end else begin
        pe_st = P_PRS_NEW_WAIT; pe_due = now + ((fault == 8'd57) ? 100000000 : 835000);
      end
    end
  endtask

  // the Accept of a Data_Reset has been acknowledged: the VCONN power cycle and the reset of the data connection start here (PD 7.1.2, 4.6)
  task dr_begin;
    begin
      alt_on = 0; dr_t0 = now; dr_off = 0; dr_on = 0; dr_ps = 0; dr_cmpl = 0; dr_psgc = 0; rid_v = 0;
      dr_holder = (vconn_en || vconn_swap_on);
      dr_cmpl_at = (fault == 8'd74) ? 150000 : (fault == 8'd75) ? 260000 : 225000;
      pe_st = P_DR_RUN;
    end
  endtask

  // an extended message of one data object (the extended header in the low half, two data bytes above it)
  task send_ext1(input [4:0] ty, input [31:0] o0, input integer delay_us);
    begin
      pm_hdr = {11'd0, ty}; pm_ndo = 3'd1; pm_ext = 1; pm_obj[0] = o0;
      pl_req = 1; pl_retry = 0; pl_sent = 0; pl_not_before = now + delay_us; ca_wait = 0;
    end
  endtask

  // Fast Role Swap, Initial Source: discard the messages, stop sourcing VBUS and pull CC low for tFRSwapTx (PD 10.3)
  task frs_signal;
    begin
      pl_req = 0; pl_sent = 0; gc_pend = 0; tc_hold = 1; vbus_on = 0; pe_vbus_ovr = 0; prs_b = 0;
      tx_gc = 1; tx_busy = 0; tx_oe = 1; tx_lvl = 0; tx_hold = (fault == 8'd60) ? 390 : 270;
      pe_st = P_FRS_WAIT; pe_due = now + ((fault == 8'd64) ? 100000000 : 50100);
    end
  endtask

  task send_hard_reset;
    begin
      if (hr_cnt >= 2) begin pe_st = P_OFF; end
      else begin
        hr_cnt = hr_cnt + 1; pl_req = 0; pl_sent = 0; gc_pend = 0;
        start_phy(0, 1'b1, 1'b0);
        pe_st = P_HR_SENT;
      end
    end
  endtask

  task hr_event;
    begin
      pe_reset_link;
      bist_td = 0;
      if (pr_src) begin pe_st = P_HR_SRC_WAIT; pe_due = now + 30000; end
      else begin tc_hold = 1; saw_low = 0; pe_st = P_HR_SNK; pe_due = now + 3000000; end
    end
  endtask

  task pe_start_src;
    begin
      pe_reset_link; pe_st = P_SRC_STARTUP; pe_due = now + ((fault == 8'd21) ? 400000 : 40000); caps_n = 0;
    end
  endtask

  task send_caps;
    reg [31:0] p3;
    begin
      p3 = (400 << 10) | 325;
      if (fault == 8'd22) p3 = (300 << 10) | 300;
      pe_msg(5'd1, pps_en ? 3'd6 : 3'd4, (100 << 10) | 300, (180 << 10) | 300, (300 << 10) | 300, p3, 1'b0, 0);
      pm_obj[4] = 32'hE0000000 | (300 << 10) | 325;
      pm_obj[5] = 32'hC0000000 | (210 << 17) | (33 << 8) | 60;
      caps_n = caps_n + 1; pe_st = P_CAPS_SENT;
    end
  endtask

  task send_request(input [3:0] pos, input [9:0] op);
    reg [31:0] rdo;
    begin
      rdo = ({28'd0, pos} << 28) | ({22'd0, op} << 10) | ((fault == 8'd41) ? op + 1 : op);
      pe_msg(5'd2, 3'd1, rdo, 0, 0, 0, 1'b0, (fault == 8'd26) ? 28000 : 0);
    end
  endtask

  // ---------------------------------------------------------------------------------------------------------------------------------------------
  always @(posedge clk) begin
    // ---- time ----------------------------------------------------------------------------------------------------------------------------------
    t3 = t3 + 1;
    if (t3 == 3) begin t3 = 0; now = now + 1; end
    tx_done = 0; pl_ok = 0; pl_fail = 0; rm_p = 0; rx_msg = 0; rx_hr = 0; hr_tx_p = 0;
    if (tx_busy || tx_oe || rx_act) last_act = now;
    r1 = (s1_src == 2); r2 = (s2_src == 2); o1 = (s1_src == 0); o2 = (s2_src == 0); a1 = (s1_src == 1); a2 = (s2_src == 1);
    bus = (vbus_out > l_vbus) ? vbus_out : l_vbus;

    // ---- PHY transmitter -----------------------------------------------------------------------------------------------------------------------
    if (tx_busy) begin
      if (uic == 0) begin tx_cur = tx_carrier ? txi[0] : txbits[txi]; tx_lvl = ~tx_lvl; end
      else if (uic == (ui_len / 2) && tx_cur) tx_lvl = ~tx_lvl;
      uic = uic + 1;
      if (uic == ui_len) begin
        uic = 0; txi = txi + 1;
        if (tx_carrier ? (now >= carrier_end) : (txi >= txn)) begin
          tx_busy = 0; tx_hold = (fault == 8'd14 && !fault_used && !tx_gc && !tx_carrier) ? 120 : 15;
          if (fault == 8'd14 && !tx_gc && !tx_carrier) fault_used = 1;
        end
      end
    end else if (tx_oe) begin
      if (tx_hold == 0) begin tx_oe = 0; tx_lvl = 0; tx_done = 1; tx_end_us = now; last_busy_us = now; end
      else tx_hold = tx_hold - 1;
    end

    // ---- PHY receiver ----------------------------------------------------------------------------------------------------------------------------
    if (tx_oe) begin
      half = 0; rx_act = 0; win = 0; ic = 0; lvl_d = (orient ? s2_line : s1_line); idle_c = 0; last_busy_us = now;
    end else begin
      if (ic < 255) ic = ic + 1;
      if ((orient ? s2_line : s1_line) != lvl_d) begin
        lvl_d = orient ? s2_line : s1_line; idle_c = 0; last_busy_us = now;
        if (ic < 8) begin
          if (half) begin half = 0; push_bit(1'b1); end else half = 1;
        end else begin half = 0; push_bit(1'b0); end
        ic = 0;
      end else begin
        if (idle_c < 255) idle_c = idle_c + 1;
        // the last cell of a transmission has no edge after it: a mid-cell edge waits at most half a unit interval for its partner, a cell without one is a 0
        if (half && idle_c == 7) begin half = 0; push_bit(1'b1); end
        if (rx_act && !half && idle_c == 12) push_bit(1'b0);
        if (idle_c == 70) begin rx_act = 0; half = 0; win = 0; end
      end
    end

    // ---- protocol layer ------------------------------------------------------------------------------------------------------------------------
    // USB PD is permitted only in Attached.SNK / Attached.SRC (TC Table 4-18): a message or a Hard Reset received while the port is not attached is neither acknowledged nor processed
    // (fault 96 receives it anyway, the defect of a port that does not look at its Type-C state)
    if (!att && fault != 8'd96) begin rx_hr = 0; rx_msg = 0; end
    if (rx_hr) begin hr_event; end
    if (rx_msg) begin
      hdr_t = {rxb[1], rxb[0]};
      if (dbg) $display("RTL %0d us rx hdr=%h pl_sent=%0d tx_id=%0d pe_st=%0d", now, hdr_t, pl_sent, tx_id, pe_st);
      if (hdr_t[15] == 0 && hdr_t[14:12] == 0 && hdr_t[4:0] == 5'd1) begin
        if (pl_sent && hdr_t[11:9] == sent_id) begin
          pl_sent = 0; pl_ok = 1;
          tx_id = (fault == 8'd28 && sent_ty == 5'd13) ? 3'd1 : sent_id + 1;
          if (fault == 8'd18 && !jump_used) begin tx_id = tx_id + 1; jump_used = 1; end
        end
      end else begin
        gc_pend = 1; gc_at = rx_end_us + ((fault == 8'd16 && !fault_used) ? 400 : 40); gc_id = hdr_t[11:9];
        if (fault == 8'd16) fault_used = 1;
        if (fault == 8'd17 && !fault_used) begin gc_id = gc_id + 1; fault_used = 1; end
        if (!(rid_v && rid == hdr_t[11:9] && !(hdr_t[4:0] == 5'd13 && hdr_t[14:12] == 0)) || fault == 8'd37) begin
          rid_v = 1; rid = hdr_t[11:9];
          rm_hdr = hdr_t; rm_p = 1;
          for (q = 0; q < 7; q = q + 1) rm_obj[q] = {rxb[5 + 4*q], rxb[4 + 4*q], rxb[3 + 4*q], rxb[2 + 4*q]};
        end
      end
    end
    if (tx_done) begin
      if (tx_reset) hr_tx_p = 1;
      else if (!tx_gc) begin pl_sent = 1; pl_deadline = tx_end_us + 1000; end
    end
    if (gc_pend && now >= gc_at && !tx_busy && !tx_oe && (now - last_busy_us) >= 5) begin
      gc_pend = 0;
      hdr_t = 16'd1; hdr_t[11:9] = gc_id; hdr_t[8] = pr_src; hdr_t[7:6] = 2'd2; hdr_t[5] = dfp;
      txb[0] = hdr_t[7:0]; txb[1] = hdr_t[15:8];
      start_phy(2, 1'b0, 1'b1);
    end else if (pl_req && !pl_sent && !gc_pend && now >= pl_not_before && !tx_busy && !tx_oe && !rx_act && (now - last_busy_us) >= ((fault == 8'd15 && !fault_used && pm_hdr[4:0] == 5'd3) ? 10 : 30)
                 && !(bist_td) && !(ca_wait && !pr_src && att && !pr_src && (orient ? s2_snk : s1_snk) != 3)) begin
      if (fault == 8'd15 && pm_hdr[4:0] == 5'd3) fault_used = 1;
      pl_req = 0;
      send_pm;
    end
    if (pl_sent && now >= pl_deadline) begin
      if (pl_retry < 2) begin pl_retry = pl_retry + 1; pl_sent = 0; pl_req = 1; pl_not_before = now + 50; ca_wait = 0; end
      else begin pl_sent = 0; tx_id = sent_id + 1; pl_fail = 1; end
    end

    // ---- policy engine ---------------------------------------------------------------------------------------------------------------------------
    if (att && !pe_att_d) begin
      pr_src = att_src; dfp = att_src; hr_cnt = 0; ract_done = 0; ract_arm = 0; saw_low = 0; vconn_swap_on = 0;
      pe_reset_link;   // PE_SRC_Startup / PE_SNK_Startup (PD 9.2.3.1, 9.2.4.1): the protocol layer starts over (stored MessageID, MessageIDCounter, retry counter)
      if (att_src) pe_st = P_OFF; else begin pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000; end
    end
    if (!att && pe_att_d) begin pe_reset_link; pe_st = P_OFF; tc_hold = 0; vbus_hr_off = 0; vconn_hr_off = 0; rp_off = 0; pe_vbus_ovr = 0; end
    pe_att_d = att;
    ready = (pe_st == P_READY);
    if (att_src && att && pe_st == P_OFF && bus >= 4750 && vbus_out != 0) pe_start_src;

    // Fast Role Swap, Initial Sink: the line held low for 40 us is the FRS signal; a sink with a contract does not take the loss of VBUS for a disconnect
    if (frs_en && att && !att_src && !pr_src && have_contract && tc_st == T_ASNK) begin
      tc_hold = 1;
      if (pe_st == P_READY) begin
        if (orient ? s2_lo : s1_lo) begin if (lo_cnt < 1000) lo_cnt = lo_cnt + 1; end else lo_cnt = 0;
        if (lo_cnt == 120) begin
          frs_t0 = now; pl_req = 0; pl_sent = 0; gc_pend = 0; ca_wait = 0;
          pe_st = P_FRS_NSRC_VBUS; pe_due = now + ((fault == 8'd66) ? 300 : 0);
        end
      end
    end else lo_cnt = 0;

    case (pe_st)
      P_SRC_STARTUP: if (now >= pe_due) send_caps;
      P_CAPS_SENT: begin
        if (pl_ok) begin pe_st = P_WAIT_REQ; pe_due = now + 30000; end
        else if (pl_fail) begin if (caps_n < 50) begin pe_st = P_CAPS_RETRY; pe_due = now + 150000; end else pe_st = P_OFF; end
      end
      P_CAPS_RETRY: if (now >= pe_due) send_caps;
      P_WAIT_REQ: if (now >= pe_due && !rm_p) send_hard_reset;
      P_ACCEPT_SENT: if (pl_ok) begin pe_st = P_TRANS; pe_due = now + ((fault == 8'd24) ? 10000 : 30000); end
      P_TRANS: if (now >= pe_due) begin
        pe_vbus_ovr = 1; pe_vbus_mv = c_mv;
        pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_PSRDY_SENT;
      end
      P_PSRDY_SENT: if (pl_ok) begin have_contract = 1; pe_st = P_READY; ract_arm = 0; end
      P_SNK_WAIT_CAPS: if (now >= pe_due && !rm_p) send_hard_reset;
      P_REQ_SENT: if (pl_ok) begin pe_st = P_WAIT_ACCEPT; pe_due = now + 30000; end else if (pl_fail) begin pe_st = P_READY; end
      P_WAIT_ACCEPT: if (now >= pe_due && !rm_p) send_hard_reset;
      P_WAIT_PSRDY: if (now >= pe_due && !rm_p) begin if (fault == 8'd27) pe_due = now + 100000000; else send_hard_reset; end
      P_HR_SENT: if (hr_tx_p) hr_event;
      P_HR_SRC_WAIT: if (now >= pe_due) begin
        if (vconn_out != 0) begin vconn_hr_off = 1; rp_off = 1; end
        if (fault != 8'd31) vbus_hr_off = 1;
        pe_st = P_HR_SRC_OFF; low_seen = 0;
      end
      P_HR_SRC_OFF: begin
        if (bus <= 800 || fault == 8'd31) begin
          if (!low_seen) begin low_seen = 1; low_at = now; end
          if (now - low_at >= ((fault == 8'd32) ? 300000 : 800000)) begin
            pe_vbus_ovr = 0; vbus_hr_off = 0; vconn_hr_off = 0; rp_off = 0; pe_st = P_HR_SRC_ON;
          end
        end
      end
      P_HR_SRC_ON: if (bus >= 4750) begin hr_cnt = 0; pe_start_src; end
      P_HR_SNK: begin
        if (bus <= 800) saw_low = 1;
        if (saw_low && bus >= 4750) begin tc_hold = 0; pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000; end
        else if (now >= pe_due) tc_hold = 0;
      end
      P_SOFT_SENT: if (pl_ok) begin pe_due = now + 30000; end
      P_REPLY_SENT: if (pl_ok) begin
        case (act)
          1: begin pe_st = P_READY; end
          2: begin pe_start_src_or_wait; end
          3: begin dfp = ~dfp; pe_st = P_READY; end
          4: begin
            // VCONN_Swap, responder: the one that is not the VCONN Source turns VCONN on and sends PS_RDY, the other waits for it
            if (vconn_en || vconn_swap_on) begin pe_st = P_VC_WAIT; pe_due = now + 150000; end
            else begin vconn_swap_on = 1; vc_i_on = 1; pe_st = P_VC_PSRDY; pe_due = now + 3000; end
          end
          5: begin pe_st = P_TRANS; pe_due = now + ((fault == 8'd24) ? 10000 : 30000); end
          6: begin prs_begin; end
          8: begin pe_st = P_FRS_NS_PSRDY; pe_due = now + ((fault == 8'd63) ? 20000 : 3000); end
          10: begin dr_begin; end
          11: begin pe_st = P_EPR_SRC; epr_ph = 0; pe_due = now + 20000; end
          default: pe_st = P_READY;
        endcase
        act = 0;
      end else if (pl_fail) pe_st = P_READY;
      P_PRS_OLD_WAIT: begin
        // old Source: wait tSrcTransition, discharge VBUS (Swap Standby), change Rp to Rd, then PS_RDY (PD 4.3.3)
        if (!prs_a && now >= prs_off_at) begin prs_a = 1; vbus_on = 0; pe_vbus_ovr = 0; end
        if (!prs_b && (fault == 8'd51 || (prs_a && bus <= 800)) && fault != 8'd56) begin prs_b = 1; tc_st = T_ASNK; att_src = 0; end
        if (now >= prs_ps_at && !pl_req && !pl_sent && (prs_b || fault == 8'd56) && (prs_a || fault == 8'd51)) begin
          pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_PRS_PSRDY_SENT; prs_ps_at = now;
        end
      end
      P_PRS_PSRDY_SENT: begin
        if (fault == 8'd56 && !prs_b && now >= prs_ps_at + 1000) begin prs_b = 1; tc_st = T_ASNK; att_src = 0; end
        if (pl_ok) begin pe_st = P_PRS_OLD_WAITON; pe_due = now + ((fault == 8'd58) ? 100000000 : 435000); end
        else if (pl_fail) enter_er;
      end
      P_PRS_OLD_WAITON: if (now >= pe_due && !rm_p) enter_er;
      P_PRS_NEW_WAIT: begin
        // fault 52: VBUS (and Rp) before the PS_RDY of the old Source, a little after the Accept was acknowledged
        if (fault == 8'd52 && !prs_a && now >= prs_t0 + 20) begin tc_st = T_ASRC; att_src = 1; rp_lvl = 3; vbus_on = 1; pe_vbus_ovr = 0; prs_a = 1; end
        if (now >= pe_due && !rm_p) enter_er;
      end
      P_PRS_NEW_VBUS: begin
        // new Source: the old Source's PS_RDY is in; wait for VBUS to be gone, assert Rp, supply vSafe5V, then PS_RDY
        if (!prs_a && bus <= 800 && !gc_pend && !tx_busy && !tx_oe && now >= prs_rx_at + ((fault == 8'd53) ? 300000 : 0)) begin
          prs_a = 1; tc_st = T_ASRC; att_src = 1; rp_lvl = 3; vbus_on = 1; pe_vbus_ovr = 0;
        end
        if (prs_a && bus >= 4750 && !pl_req && !pl_sent) begin
          pr_src = 1; pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_PRS_NEW_PSRDY;
        end
      end
      P_PRS_NEW_PSRDY: begin
        if (pl_ok) begin
          tc_hold = 0; have_contract = 0; ready = 0; caps_n = 0; pe_st = P_SRC_STARTUP; pe_due = now + ((fault == 8'd54) ? 10000 : 30000);
        end else if (pl_fail) enter_er;
      end
      P_FRS_WAIT: if (now >= pe_due && !rm_p) enter_er;
      P_FRS_NS_PSRDY: if (now >= pe_due && !pl_req && !pl_sent) begin
        if (fault != 8'd62) begin tc_st = T_ASNK; att_src = 0; end
        pr_src = 0; pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_FRS_NS_SENT; prs_ps_at = now;
      end
      P_FRS_NS_SENT: begin
        if (fault == 8'd62 && !prs_b && now >= prs_ps_at + 1000) begin prs_b = 1; tc_st = T_ASNK; att_src = 0; end
        if (pl_ok) begin pe_st = P_FRS_NS_WAIT; pe_due = now + 480000; end else if (pl_fail) enter_er;
      end
      P_FRS_NS_WAIT: if (now >= pe_due && !rm_p) enter_er;
      P_FRS_NSRC_VBUS: if (now >= pe_due && bus <= 5500) begin
        vbus_on = 1; pe_vbus_ovr = 0; pe_st = P_FRS_NSRC_INIT; pe_due = frs_t0 + ((fault == 8'd65) ? 20000 : 2000);
      end
      P_FRS_NSRC_INIT: if (now >= pe_due && !pl_req && !pl_sent) begin pe_msg(5'd19, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_FRS_NSRC_SENT; end
      P_FRS_NSRC_SENT: begin
        if (pl_ok) begin pe_st = P_FRS_NSRC_ACC; pe_due = now + 30000; end else if (pl_fail) enter_er;
      end
      P_FRS_NSRC_ACC: if (now >= pe_due && !rm_p) enter_er;
      P_FRS_NSRC_OFF: if (now >= pe_due && !rm_p) enter_er;
      P_FRS_NSRC_RP: if (now >= pe_due && !pl_req && !pl_sent) begin
        if (fault != 8'd68) begin tc_st = T_ASRC; att_src = 1; rp_lvl = 3; end
        pr_src = 1; pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); pe_st = P_FRS_NSRC_PSRDY; prs_ps_at = now; prs_b = 0;
      end
      P_FRS_NSRC_PSRDY: begin
        if (fault == 8'd68 && !prs_b && now >= prs_ps_at + 1000) begin prs_b = 1; tc_st = T_ASRC; att_src = 1; rp_lvl = 3; end
        if (pl_ok) begin tc_hold = 0; have_contract = 0; ready = 0; caps_n = 0; pe_st = P_SRC_STARTUP; pe_due = now + 30000; end
        else if (pl_fail) enter_er;
      end
      P_DR_RUN: begin
        if (dr_holder && !dr_off && now >= dr_t0 + ((fault == 8'd70) ? 130000 : 20000)) begin dr_off = 1; dr_off_at = now; vconn_en = 0; vconn_swap_on = 0; end
        if (!dfp && fault == 8'd73 && dr_holder && !dr_ps && now >= dr_t0 + 5000 && !pl_req && !pl_sent) begin dr_ps = 1; pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); end
        if (dr_holder && dr_off && !dfp && !dr_ps && now >= dr_off_at + 2000 && !pl_req && !pl_sent) begin dr_ps = 1; pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); end
        if (dr_holder && dr_off && dfp && !dr_on && now >= dr_off_at + ((fault == 8'd71) ? 5000 : (fault == 8'd72) ? 30000 : 15000)) begin dr_on = 1; vconn_swap_on = 1; end
        if (!dr_holder && dfp && dr_psgc != 0 && !dr_on && now >= dr_psgc + ((fault == 8'd71) ? 5000 : (fault == 8'd72) ? 30000 : 15000)) begin dr_on = 1; vconn_swap_on = 1; end
        dr_cd = dr_holder ? (dr_on || !dfp) : (dr_on || (dr_psgc == 0 && now >= dr_t0 + 100000));
        if (dfp && !dr_cmpl && dr_cd && now >= dr_t0 + dr_cmpl_at && !pl_req && !pl_sent && fault != 8'd76 && fault != 8'd78) begin dr_cmpl = 1; pe_msg(5'd15, 3'd0, 0, 0, 0, 0, 1'b0, 0); end
        if (dfp && dr_cmpl && pl_ok) pe_st = P_READY;
        if (dfp && !dr_cmpl && now >= dr_t0 + 350000 && fault != 8'd76) enter_er;
        if (!dfp && now >= dr_t0 + 500000 && fault != 8'd77) enter_er;
      end
      P_EPR_WAIT: if (now >= pe_due && !rm_p) pe_st = P_READY;
      P_EPR_CAPS: if (now >= pe_due && !rm_p) pe_st = P_READY;
      P_EPR_SRC: begin
        // Source: Enter Succeeded, then the EPR_Source_Capabilities (chunk 0; chunk 1 follows the chunk request)
        case (epr_ph)
          0: if (now >= pe_due && !pl_req && !pl_sent) begin pe_msg(5'd10, 3'd1, 32'h03000000, 0, 0, 0, 1'b0, 0); epr_ph = 1; end
          1: if (pl_ok) begin epr_mode = 1; epr_ph = 2; pe_due = now + 10000; end
          2: if (now >= pe_due && !pl_req && !pl_sent) begin
            pm_hdr = {11'd0, 5'd17}; pm_ndo = 3'd7; pm_ext = 1;
            sp[0] = (100 << 10) | 300; sp[1] = (180 << 10) | 300; sp[2] = (300 << 10) | 300; sp[3] = (400 << 10) | 325;
            sp[4] = pps_en ? (32'hE0000000 | (300 << 10) | 325) : 32'd0;
            sp[5] = pps_en ? (32'hC0000000 | (210 << 17) | (33 << 8) | 60) : 32'd0;
            sp[6] = 32'd0;
            pm_obj[0] = {sp[0][15:0], 16'h8024};
            for (i = 1; i < 7; i = i + 1) pm_obj[i] = {sp[i][15:0], sp[i-1][31:16]};
            pl_req = 1; pl_retry = 0; pl_sent = 0; pl_not_before = now; ca_wait = 0; epr_ph = 3;
          end
          3: if (pl_ok) epr_ph = 4;
          default: begin end
        endcase
      end
      P_VC_PSRDY: if (now >= pe_due && vc_i_on) begin pe_msg(5'd6, 3'd0, 0, 0, 0, 0, 1'b0, 0); vc_i_on = 0; end else if (!vc_i_on && pl_ok) pe_st = P_READY;
      P_VC_WAIT: if (now >= pe_due) pe_st = P_READY;
      P_WAIT_RESP: if (now >= pe_due && !rm_p) pe_st = P_READY;
      P_READY: begin
        // keep alive: a Sink in PPS Mode repeats its Request, a Sink in EPR Mode sends EPR_KeepAlive, the Source times the silence out (PD 7.31.16, 7.31.18)
        if (have_contract && !pl_req && !pl_sent && !tx_busy && !rx_act && !gc_pend) begin
          if (!pr_src && pps_snk && now - last_act >= ((fault == 8'd82) ? 11000000 : 9000000)) begin
            pe_msg(5'd2, 3'd1, last_rdo, 0, 0, 0, 1'b0, 0); pe_st = P_REQ_SENT; last_act = now;
          end else if (!pr_src && epr_mode && now - last_act >= ((fault == 8'd83) ? 600000 : (fault == 8'd84) ? 100000 : 375000)) begin
            send_ext1(5'd16, 32'h00038002, 0); last_act = now;
          end else if (pr_src && pps_src && now - last_act >= ((fault == 8'd81) ? 16500000 : 13500000)) send_hard_reset;
          else if (pr_src && epr_mode && now - last_act >= ((fault == 8'd85) ? 1200000 : 875000)) send_hard_reset;
        end
        if (alt_seq != 0 && !alt_wait && !pl_req && !pl_sent && now >= alt_at && have_contract && dfp && !bist_td) begin
          // Alternate Mode sequence of the DFP: Discover SVIDs, Discover Modes, Enter Mode (BUSY: again after tVDMBusy), SVID-specific Status Update, Exit Mode
          case (alt_seq)
            4'd1: pe_msg(5'd15, 3'd1, 32'hFF00A802, 0, 0, 0, 1'b1, pr_src ? 18000 : 0);
            4'd2: pe_msg(5'd15, 3'd1, 32'hFF01A803, 0, 0, 0, 1'b1, pr_src ? 18000 : 0);
            4'd3: pe_msg(5'd15, 3'd1, 32'hFF01A904, 0, 0, 0, 1'b1, pr_src ? 18000 : 0);
            4'd4: pe_msg(5'd15, 3'd2, 32'hFF01A910, 32'h00000001, 0, 0, 1'b1, pr_src ? 18000 : 0);
            4'd5: pe_msg(5'd15, 3'd1, 32'hFF01A905, 0, 0, 0, 1'b1, pr_src ? 18000 : 0);
            default: alt_seq = 0;
          endcase
          if (alt_seq != 0 && alt_seq <= 5) begin alt_wait = 1; if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
        end
        if (!ract_arm) begin ract_arm = 1; ract_at = now + 1000 * ract_ms; end
        if (!pl_req && !pl_sent && ract != 0 && !ract_done && now >= ract_at && have_contract && !bist_td) begin
          ract_done = 1;
          case (ract)
            1: begin pe_msg(5'd7, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            2: begin pe_msg(5'd13, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; tx_id = 3'd0; rid_v = 0; pe_st = P_SOFT_SENT; pe_due = now + 2000000; end
            3: send_hard_reset;
            4: begin pe_msg(5'd9, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; act = 3; end
            5: begin pe_msg(5'd11, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; act = 4; end
            6: begin pe_msg(5'd15, 3'd1, 32'hFF00A801, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            7: begin pe_msg(5'd8, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            8: begin pe_msg(5'd3, 3'd1, 32'h50000000, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            11: begin frs_signal; end
            13: begin pe_msg(5'd14, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; act = 9; end
            15: begin alt_seq = 1; alt_at = now; end
            14: begin pe_msg(5'd10, 3'd1, (32'd1 << 24) | (32'd60 << 16), 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_EPR_WAIT; pe_due = now + 2000000; end
            12: begin pe_msg(5'd19, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            10: begin pe_msg(5'd10, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; act = 7; end
            9: begin pe_msg(5'd7, 3'd0, 0, 0, 0, 0, 1'b1, pr_src ? 18000 : 0); if (pr_src) rp_lvl = 2; pe_st = P_WAIT_RESP; pe_due = now + 2000000; end
            default: begin end
          endcase
        end
        if (rp_lvl == 2 && !pl_req && !pl_sent && !tx_busy && pe_st == P_READY && ract_done && now > ract_at + 100000) rp_lvl = 3;
      end
      default: begin end
    endcase

    // received messages
    if (rm_p) rx_dispatch;

    // BIST carrier
    if (bist_pend && now >= bist_at && !tx_busy && !tx_oe && !gc_pend) begin
      bist_pend = 0; tx_carrier = 1; tx_busy = 1; tx_oe = 1; txi = 0; uic = 0; tx_lvl = 0; ui_len = UI; tx_gc = 0; tx_reset = 0;
      carrier_end = now + ((fault == 8'd36) ? 70000 : 45000);
    end

    // ---- Type-C ------------------------------------------------------------------------------------------------------------------------------------
    drp_snk_us = (fault == 8'd9) ? 60000 : (fault == 8'd8 ? 15000 : 37500);
    drp_src_us = (fault == 8'd9) ? 60000 : (fault == 8'd8 ? 60000 : 37500);
    gap_us = (fault == 8'd10) ? 3000 : 100;
    cc_us = (fault == 8'd1) ? 30000 : 150000;
    n_rd = r1 + r2; n_rp = snk_rp_n(s1_snk) + snk_rp_n(s2_snk);
    case (tc_st)
      T_USNK: begin
        if (n_rp > 0) begin tc_st = T_AWSNK; tc_since = now; tc_key = 4'hf; end
        else if (ROLE == 2 && now - tc_t0 >= drp_snk_us) begin tc_st = T_GAP; tc_to = T_USRC; tc_t0 = now; end
      end
      T_AWSNK: begin
        if ({2'b0, n_rp[1:0]} != tc_key) begin tc_key = {2'b0, n_rp[1:0]}; tc_since = now; end
        if (n_rp == 0 && now - tc_since >= 15000) begin if (ROLE == 2) begin tc_st = T_GAP; tc_to = T_USRC; tc_t0 = now; end else begin tc_st = T_USNK; tc_t0 = now; end end
        else if (n_rp == 1 && now - tc_since >= cc_us && bus >= 4000) begin
          orient = (snk_rp_n(s2_snk) != 0); tc_st = T_ASNK; att = 1; att_src = 0; tc_hold = 0;
        end
      end
      T_ASNK: begin
        if (bus < 3670 && !tc_hold) begin att = 0; tc_st = T_USNK; tc_t0 = now; end
      end
      T_USRC: begin
        if (n_rd > 0) begin tc_st = T_AWSRC; tc_since = now; tc_key = 4'hf; end
        else if (ROLE == 2 && now - tc_t0 >= drp_src_us) begin tc_st = T_GAP; tc_to = T_USNK; tc_t0 = now; end
      end
      T_AWSRC: begin
        if ({s2_src, s1_src} != tc_key) begin tc_key = {s2_src, s1_src}; tc_since = now; end
        if ((o1 && o2) || (o1 && a2) || (a1 && o2)) begin
          if (now - tc_since >= 10000) begin if (ROLE == 2) begin tc_st = T_GAP; tc_to = T_USNK; tc_t0 = now; end else begin tc_st = T_USRC; tc_t0 = now; end end
        end else if (n_rd == 1 && bus <= 800 && now - tc_since >= cc_us) begin
          orient = r2; tc_st = T_ASRC; att = 1; att_src = 1;
          vbus_pend = 1; vbus_due = now + ((fault == 8'd1) ? 20000 : 100000); tc_since = now;
        end
      end
      T_ASRC: begin
        if (((orient ? s2_src : s1_src) == 0) && !rp_off) begin
          if ({s2_src, s1_src} != tc_key) begin tc_key = {s2_src, s1_src}; tc_since = now; end
          if (now - tc_since >= 10000 && att) begin
            att = 0; vbus_pend = 0; vconn_pend = 0;
            if (fault != 8'd3) begin off_pend = 1; off_due = now + 200000; end
            if (fault != 8'd6) begin vconn_off_pend = 1; vconn_off_due = now + 20000; end
            if (ROLE == 2) begin tc_st = T_GAP; tc_to = T_USNK; tc_t0 = now; end else begin tc_st = T_USRC; tc_t0 = now; end
          end
        end else tc_key = 4'hf;
      end
      T_GAP: if (now - tc_t0 >= (er_act ? er_len : gap_us)) begin tc_st = tc_to; tc_t0 = now; er_act = 0; end
      default: begin end
    endcase
    if (vbus_pend && now >= vbus_due) begin
      vbus_pend = 0; if (fault != 8'd2) vbus_on = 1;
      vconn_pend = 1; vconn_due = now + ((fault == 8'd5) ? 3000 : 1000);
    end
    if (vconn_pend && now >= vconn_due) begin vconn_pend = 0; vconn_en = 1; end
    if (off_pend && now >= off_due) begin off_pend = 0; vbus_on = 0; pe_vbus_ovr = 0; end
    if (vconn_off_pend && now >= vconn_off_due) begin vconn_off_pend = 0; vconn_en = 0; vconn_swap_on = 0; end

    // ---- outputs ---------------------------------------------------------------------------------------------------------------------------------
    c1_rp <= 0; c1_rd <= 0; c1_ra <= 0; c2_rp <= 0; c2_rd <= 0; c2_ra <= 0;
    case (tc_st)
      T_USNK, T_AWSNK: begin c1_rd <= 1; c2_rd <= 1; end
      T_USRC, T_AWSRC: begin c1_rp <= 3; c2_rp <= 3; end
      T_ASNK: begin if (!orient) c1_rd <= 1; else c2_rd <= 1; end
      T_ASRC: begin if (!rp_off) begin if (!orient) c1_rp <= rp_lvl; else c2_rp <= rp_lvl; end end
      default: begin end
    endcase
    if (fault == 8'd7 && tc_st == T_ASNK) begin c2_rp <= 3; end
    c1_oe <= tx_oe && !orient; c2_oe <= tx_oe && orient; c1_tx <= tx_lvl; c2_tx <= tx_lvl;
    vbus_out <= (vbus_on && !vbus_hr_off) ? (pe_vbus_ovr ? pe_vbus_mv : 16'd5000) : 16'd0;
    vconn_out <= ((vconn_en || vconn_swap_on) && !vconn_hr_off) ? ((fault == 8'd4) ? (orient ? 2'b10 : 2'b01) : (orient ? 2'b01 : 2'b10)) : 2'b00;
  end

  function integer snk_rp_n(input [1:0] s);
    snk_rp_n = (s != 0) ? 1 : 0;
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------------------------
  task push_bit(input b);
    begin
      win = {b, win[19:1]};
      if (rx_act) begin
        rsym = {b, rsym[4:1]};
        rsb = rsb + 1;
        if (rsb == 5) begin
          rsb = 0;
          if (dbg) $display("RTL %0d us sym %b rxn=%0d", now, rsym, rxn);
          if (rsym == 5'b01101) begin
            if (dbg) $display("RTL %0d us eop err=%0d hi=%0d n=%0d crc=%h", now, rx_err, rx_hi, rxn, rcrc);
            if (!rx_err && !rx_hi && rxn >= 6 && rcrc == 32'hDEBB20E3) begin rx_msg = 1; rx_end_us = now; end
            rx_act = 0; win = 0;
          end else begin
            dd = dec5(rsym);
            if (!dd[4] || rxn >= 70) rx_err = 1;
            else if (!rx_hi) begin rx_lo = dd[3:0]; rx_hi = 1; end
            else begin rxb[rxn] = {dd[3:0], rx_lo}; rxn = rxn + 1; rx_hi = 0; rcrc = crc_byte(rcrc, {dd[3:0], rx_lo}); end
          end
        end
      end else if (win == {5'b10001, 5'b11000, 5'b11000, 5'b11000}) begin
        if (dbg) $display("RTL %0d us sop", now);
        rx_act = 1; rsb = 0; rxn = 0; rx_hi = 0; rx_err = 0; rcrc = 32'hFFFFFFFF; win = 0;
      end else if (win == {5'b11001, 5'b00111, 5'b00111, 5'b00111}) begin
        rx_hr = 1; rx_end_us = now; win = 0;
      end
    end
  endtask

  // after a Soft_Reset the MessageID counters go on from the Accept (the Soft_Reset and its Accept carry 0)
  task pe_start_src_or_wait;
    begin
      if (pr_src) begin pe_st = P_SRC_STARTUP; pe_due = now + 40000; caps_n = 0; have_contract = 0; ready = 0; end
      else begin pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000; end
    end
  endtask

  // the PE reacts to a message
  task rx_dispatch;
    reg [4:0] ty;
    reg [2:0] nd;
    reg       ex;
    reg [31:0] o0;
    reg [3:0] cp;
    begin
      ty = rm_hdr[4:0]; nd = rm_hdr[14:12]; ex = rm_hdr[15]; o0 = rm_obj[0];
      if (ex) begin
        if (ty == 5'd17 && !pr_src && epr_mode && !o0[10] && o0[14:11] == 4'd0 && o0[8:0] == 9'd36 && pe_st == P_EPR_CAPS) begin
          send_ext1(5'd17, 32'h00008C00, 0);                       // chunk request for chunk 1
        end else if (ty == 5'd17 && !pr_src && epr_mode && !o0[10] && o0[14:11] == 4'd1 && pe_st == P_EPR_CAPS) begin
          // chunk 1: PDO 8 (object 1) is the 28 V fixed supply, PDO 9 (object 2) the EPR AVS APDO
          if (avs_en) begin
            pe_msg(5'd9, 3'd2, (32'd9 << 28) | (32'd1 << 22) | (32'd800 << 9) | 32'd40, rm_obj[2], 0, 0, 1'b0, 0); c_mv = 20000;
          end else begin
            pe_msg(5'd9, 3'd2, (32'd8 << 28) | (32'd1 << 22) | (32'd100 << 10) | 32'd100, rm_obj[1], 0, 0, 1'b0, 0); c_mv = 28000;
          end
          last_rdo = pm_obj[0]; pe_st = P_REQ_SENT;
        end else if (ty == 5'd17 && pr_src && epr_mode && o0[10] && o0[14:11] == 4'd1 && (pe_st == P_EPR_SRC)) begin
          // chunk 1 of the EPR_Source_Capabilities: PDO 6 high half, PDO 7 (28 V, 5 A), PDO 8 (EPR AVS 15 .. 28 V, 140 W)
          pm_hdr = {11'd0, 5'd17}; pm_ndo = 3'd3; pm_ext = 1;
          pm_obj[0] = {16'd0, 16'h8824}; pm_obj[1] = (560 << 10) | 500; pm_obj[2] = 32'hC0000000 | (32'd1 << 28) | (280 << 17) | (150 << 8) | 140;
          pl_req = 1; pl_retry = 0; pl_sent = 0; pl_not_before = now; ca_wait = 0;
        end else if (ty == 5'd16 && pr_src && epr_mode && o0[23:16] == 8'd3) begin
          send_ext1(5'd16, 32'h00048002, (fault == 8'd86) ? 20000 : 0);        // EPR_KeepAlive_Ack
        end else if (ty == 5'd16 && !pr_src && o0[23:16] == 8'd4) begin
        end else pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
      end else if (nd == 0) begin
        case (ty)
          5'd3: begin  // Accept
            if (pe_st == P_WAIT_ACCEPT) begin pe_st = P_WAIT_PSRDY; pe_due = now + 500000; end
            else if (pe_st == P_SOFT_SENT) begin rid_v = 0; pe_start_src_or_wait; end
            else if (pe_st == P_WAIT_RESP && act == 3) begin dfp = ~dfp; act = 0; pe_st = P_READY; end
            else if (pe_st == P_WAIT_RESP && act == 7) begin act = 0; prs_begin; end
            else if (pe_st == P_WAIT_RESP && act == 9) begin act = 0; dr_begin; end
            else if (pe_st == P_FRS_NSRC_ACC) begin pe_st = P_FRS_NSRC_OFF; pe_due = now + ((fault == 8'd67) ? 100000000 : 835000); end
            else if (pe_st == P_WAIT_RESP && act == 4) begin
              act = 0;
              if (vconn_en || vconn_swap_on) begin pe_st = P_VC_WAIT; pe_due = now + 150000; end
              else begin vconn_swap_on = 1; vc_i_on = 1; pe_st = P_VC_PSRDY; pe_due = now + 3000; end
            end
          end
          5'd4, 5'd12, 5'd16: begin  // Reject, Wait, Not_Supported
            if (pe_st == P_WAIT_ACCEPT) begin if (have_contract) pe_st = P_READY; else begin pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000; end end
            else if (pe_st == P_WAIT_RESP) begin act = 0; pe_st = P_READY; end
          end
          5'd6: begin  // PS_RDY
            if (pe_st == P_WAIT_PSRDY) begin have_contract = 1; pe_st = P_READY; end
            else if (pe_st == P_VC_WAIT) begin vconn_en = 0; vconn_swap_on = 0; pe_st = P_READY; end
            else if (pe_st == P_PRS_OLD_WAITON) begin
              // the new Source is up: this port is the Sink now
              pr_src = 0; att_src = 0; tc_hold = 0; rid_v = 0; have_contract = 0; ready = 0; pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000;
            end
            else if (pe_st == P_DR_RUN) begin dr_psgc = now + 1; end
            else if (pe_st == P_FRS_NS_WAIT) begin
              // the New Source is up: this port is the Sink now
              tc_hold = 0; rid_v = 0; have_contract = 0; ready = 0; pe_st = P_SNK_WAIT_CAPS; pe_due = now + 465000;
            end
            else if (pe_st == P_FRS_NSRC_OFF) begin rid_v = 0; pe_st = P_FRS_NSRC_RP; pe_due = now + ((fault == 8'd69) ? 20000 : 3000); end
            else if (pe_st == P_PRS_NEW_WAIT) begin rid_v = 0; prs_a = (fault == 8'd52); prs_rx_at = now; pe_st = P_PRS_NEW_VBUS; end
          end
          5'd7: begin  // Get_Source_Cap
            if (pr_src || ROLE == 2) begin send_caps; pe_st = P_READY; caps_n = 0; end else pe_msg(5'd4, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          5'd8: begin  // Get_Sink_Cap
            if (ROLE != 0) pe_msg(5'd4, 3'd3, (100 << 10) | 90, (180 << 10) | 200, (400 << 10) | 300, 0, 1'b0, 0);
            else pe_msg(5'd4, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          5'd9: begin  // DR_Swap
            pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, (fault == 8'd40) ? 16000 : 0); act = 3; act = 3; flip_pend = 1; pe_st = P_REPLY_SENT;
          end
          5'd11: begin  // VCONN_Swap
            pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 4; pe_st = P_REPLY_SENT;
          end
          5'd13: begin  // Soft_Reset
            tx_id = 0; rid_v = 1; rid = 0; pl_req = 0; pl_sent = 0; have_contract = 0; pe_vbus_ovr = pe_vbus_ovr;
            pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 2; pe_st = P_REPLY_SENT;
          end
          5'd14: begin  // Data_Reset
            if (have_contract && pe_st == P_READY) begin pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, (fault == 8'd79) ? 16000 : 0); act = 10; pe_st = P_REPLY_SENT; end
            else pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          5'd15: begin  // Data_Reset_Complete
            if (pe_st == P_DR_RUN && !dfp) pe_st = P_READY;
          end
          5'd19: begin  // FR_Swap: only the Initial Source that signalled expects it
            if (pe_st == P_FRS_WAIT) begin pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 8; pe_st = P_REPLY_SENT; end
            else pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          5'd10: begin  // PR_Swap: a DRP with a contract accepts, the roles swap after the Accept's GoodCRC
            if (ROLE == 2 && have_contract && pe_st == P_READY) begin pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, (fault == 8'd59) ? 16000 : 0); act = 6; pe_st = P_REPLY_SENT; end
            else pe_msg(5'd4, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          default: begin
            if (!(fault == 8'd29)) pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
        endcase
      end else begin
        case (ty)
          5'd1: begin  // Source_Capabilities
            if (!pr_src && (pe_st == P_SNK_WAIT_CAPS || pe_st == P_READY || pe_st == P_WAIT_RESP)) begin
              best_mv = 0; best_pos = 0; pps_snk = 0; apdo_sel = 0;
              for (k = 0; k < 7; k = k + 1) if (k < nd && pps_en && rm_obj[k][31:28] == (avs_en ? 4'b1110 : 4'b1100)) begin
                // the PPS (9 V, 2 A) or SPR AVS (9 V, 2 A) APDO
                best_pos = k + 1; apdo_sel = 1; pps_snk = !avs_en;
              end
              if (apdo_sel) begin
                c_mv = 9000; last_rdo = (best_pos << 28) | (avs_en ? (32'd360 << 9) : (32'd450 << 9)) | 32'd40;
                pe_msg(5'd2, 3'd1, last_rdo, 0, 0, 0, 1'b0, 0); pe_st = P_REQ_SENT;
              end else begin
              for (k = 0; k < 7; k = k + 1) if (k < nd && rm_obj[k][31:30] == 2'b00) begin
                cand_mv = rm_obj[k][19:10] * 50;
                if (cand_mv <= snk_mv && cand_mv > best_mv) begin best_mv = cand_mv; best_pos = k + 1; end
              end
              if (fault == 8'd25) best_pos = 9;
              c_mv = best_mv;
              send_request(best_pos, 10'd100);
              pe_st = P_REQ_SENT;
              end
            end else pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
          end
          5'd2: begin  // Request
            rq_pos = o0[31:28]; rq_op = o0[19:10]; rq_max = o0[9:0];
            ok_apdo = 0; ap_mv = 0;
            if (pps_en && rq_pos == 4'd5) begin   // SPR AVS: 25 mV units, bits 10..9 zero (100 mV steps), 9 .. 20 V
              ap_mv = o0[20:9] * 25;
              ok_apdo = (ap_mv >= 9000 && ap_mv <= 20000 && o0[10:9] == 2'b00 && o0[6:0] * 50 <= ((ap_mv <= 15000) ? 3000 : 3250));
            end
            if (pps_en && rq_pos == 4'd6) begin   // PPS: 20 mV units, 3.3 .. 21 V, 3 A
              ap_mv = o0[20:9] * 20;
              ok_apdo = (ap_mv >= 3300 && ap_mv <= 21000 && o0[6:0] <= 7'd60);
            end
            ok_rq = pr_src && (ok_apdo || (rq_pos >= 1 && rq_pos <= 4 && rq_op == rq_max && rq_op <= ((rq_pos == 4) ? 325 : 300)));
            if (ok_rq) begin
              pps_src = (rq_pos == 4'd6) && ok_apdo;
              if (ok_apdo) c_mv = ap_mv;
              else c_mv = (rq_pos == 1) ? 5000 : (rq_pos == 2) ? 9000 : (rq_pos == 3) ? 15000 : 20000;
              pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, (fault == 8'd23) ? 16000 : 0); act = 5; pe_st = P_REPLY_SENT;
            end else begin
              pe_msg(5'd4, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 1; pe_st = have_contract ? P_REPLY_SENT : P_WAIT_REQ;
              if (!have_contract) pe_due = now + 100000000;
            end
          end
          5'd9: begin  // EPR_Request: the RDO and a copy of the PDO
            rq_pos = o0[31:28]; rq_op = o0[19:10]; rq_max = o0[9:0];
            ok_apdo = 0; ap_mv = o0[20:9] * 25;
            if (rq_pos == 4'd9) ok_apdo = (ap_mv >= 15000 && ap_mv <= 28000 && o0[10:9] == 2'b00 && (o0[6:0] * 50 * ap_mv) <= 140000000);
            ok_rq = pr_src && epr_mode && (ok_apdo || (rq_pos == 4'd8 && rq_op == rq_max && rq_op <= 500) || (rq_pos >= 1 && rq_pos <= 4 && rq_op == rq_max && rq_op <= ((rq_pos == 4) ? 325 : 300)));
            if (ok_rq) begin
              pps_src = 0;
              c_mv = ok_apdo ? ap_mv : (rq_pos == 8) ? 28000 : (rq_pos == 1) ? 5000 : (rq_pos == 2) ? 9000 : (rq_pos == 3) ? 15000 : 20000;
              pe_msg(5'd3, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 5; pe_st = P_REPLY_SENT;
            end else begin
              pe_msg(5'd4, 3'd0, 0, 0, 0, 0, 1'b0, 0); act = 1; pe_st = have_contract ? P_REPLY_SENT : P_WAIT_REQ;
              if (!have_contract) pe_due = now + 100000000;
            end
          end
          5'd10: begin  // EPR_Mode
            case (o0[31:24])
              8'd1: begin  // Enter: a Source with EPR acknowledges, then enters
                if (pr_src && epr_en && have_contract && pe_st == P_READY) begin pe_msg(5'd10, 3'd1, 32'h02000000, 0, 0, 0, 1'b0, 0); act = 11; pe_st = P_REPLY_SENT; end
                else pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
              end
              8'd3: begin if (!pr_src && pe_st == P_EPR_WAIT) begin epr_mode = 1; pe_st = P_EPR_CAPS; pe_due = now + 600000; end end
              8'd4: begin if (!pr_src && pe_st == P_EPR_WAIT) pe_st = P_READY; end
              default: begin end
            endcase
          end
          5'd15: begin  // Vendor_Defined
            vh = o0;
            if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd1) begin
              if (fault == 8'd34) pe_msg(5'd15, 3'd2, {vh[31:16], 16'hA840} | 5'd1, 32'h600018d1, 0, 0, 1'b0, 0);
              else pe_msg(5'd15, 3'd4, {vh[31:16], 16'hA840} | 5'd1, 32'h600018d1, 32'h0, 32'h00010000, 1'b0, (fault == 8'd33) ? 40000 : 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd2) begin   // Discover SVIDs
              if (fault == 8'd90) pe_msg(5'd15, 3'd2, {vh[31:16], 16'hA840} | 5'd2, 32'hFF011234, 0, 0, 1'b0, 0);
              else pe_msg(5'd15, 3'd3, {vh[31:16], 16'hA840} | 5'd2, 32'hFF011234, 32'h0, 0, 1'b0, 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd3) begin   // Discover Modes
              if (vh[31:16] == 16'hFF01) begin
                if (fault == 8'd91) pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA840} | 5'd3, 0, 0, 0, 1'b0, 0);
                else pe_msg(5'd15, 3'd3, {vh[31:16], 16'hA840} | 5'd3, 32'h00000c05, 32'h00000c06, 0, 1'b0, 0);
              end else pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA880} | 5'd3, 0, 0, 0, 1'b0, 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd4) begin   // Enter Mode
              if (vh[31:16] == 16'hFF01 && (vh[10:8] == 3'd1 || vh[10:8] == 3'd2)) begin
                if (busy_en && busy_left) begin busy_left = 0; pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA8C0} | (({29'd0, vh[10:8]} << 8) | 32'd4), 0, 0, 0, 1'b0, 0); end
                else begin
                  alt_on = 1; alt_svid = vh[31:16];
                  pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA840} | (({29'd0, (fault == 8'd92) ? (vh[10:8] + 3'd1) : vh[10:8]} << 8) | 32'd4), 0, 0, 0, 1'b0, 0);
                end
              end else pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA880} | (({29'd0, vh[10:8]} << 8) | 32'd4), 0, 0, 0, 1'b0, 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd5) begin   // Exit Mode
              if (alt_on && alt_svid == vh[31:16]) begin
                alt_on = 0;
                if (fault == 8'd93) pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA8C0} | (({29'd0, vh[10:8]} << 8) | 32'd5), 0, 0, 0, 1'b0, 0);
                else pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA840} | (({29'd0, vh[10:8]} << 8) | 32'd5), 0, 0, 0, 1'b0, 0);
              end else pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA880} | (({29'd0, vh[10:8]} << 8) | 32'd5), 0, 0, 0, 1'b0, 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] == 5'd6) begin   // Attention: no response
            end else if (vh[15] && vh[7:6] == 2'b00 && !dfp && vh[4:0] >= 5'd16) begin  // SVID-specific commands (the DisplayPort Status Update and Configure)
              if ((alt_on && alt_svid == vh[31:16]) || fault == 8'd95) pe_msg(5'd15, 3'd2, {vh[31:16], 16'hA840} | (({29'd0, vh[10:8]} << 8) | {27'd0, vh[4:0]}), rm_obj[1], 0, 0, 1'b0, 0);
              else pe_msg(5'd15, 3'd1, {vh[31:16], 16'hA880} | (({29'd0, vh[10:8]} << 8) | {27'd0, vh[4:0]}), 0, 0, 0, 1'b0, 0);
              act = 1; pe_st = P_REPLY_SENT;
            end else if (vh[15] && vh[7:6] == 2'b00) pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
            else if (vh[15]) begin
              // the response to a request of this port (the DFP sequence of ract 15)
              if (pe_st == P_WAIT_RESP) pe_st = P_READY;
              if (alt_wait) begin
                alt_wait = 0;
                if (vh[7:6] == 2'b11 && vh[4:0] == 5'd4) alt_at = now + ((fault == 8'd94) ? 10000 : 55000);
                else begin alt_seq = alt_seq + 1; alt_at = now + 30000; end
              end
            end
          end
          5'd3: begin  // BIST
            case (o0[31:28])
              4'd5: begin bist_pend = 1; bist_at = now + 20000; end
              4'd8: bist_td = 1;
              default: begin if (fault == 8'd35) pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0); end
            endcase
          end
          default: pe_msg(5'd16, 3'd0, 0, 0, 0, 0, 1'b0, 0);
        endcase
      end
    end
  endtask
endmodule
