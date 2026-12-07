// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pipe_blkmac: a PIPE MAC for 8.0 / 16.0 / 32.0 GT/s written in SystemVerilog: the counterpart of the Rust BlockMac (crates/pcie-pipe/src/blockmac.rs), a
// transliteration of the Downstream Port side of the specification LTSSM of crates/pcievhost/src/specphy/train.rs for one lane on the 32-bit
// data path (PIPE Rev 7.1, PCIe mode, original architecture, PCLK as PHY output at 500 MHz):
//   * reset, receiver detect, power-up (sections 8.2, 8.3.1, 8.7),
//   * Polling, Configuration (link 0, lane 0) and L0 at 2.5 GT/s in 8b/10b words (TS1 / TS2, the 16-bit scrambler for the idle data),
//   * the speed change to 8.0 GT/s: Recovery.RcvrLock / RcvrCfg (EQ TS2 carrying the Upstream Port's starting preset in symbol 6), Recovery.Speed
//     (EIOS, TxElecIdle, RxStandby, Rate, PhyStatus, section 8.4.1),
//   * at 8.0 GT/s in 128b/130b blocks (TxStartBlock / TxSyncHeader / RxStartBlock / RxSyncHeader, the 23-bit scrambler of Appendix C.2): EIEOS,
//     Recovery.Equalization phases 1..3 of a Downstream Port (phase 1: EC 01b with FS / LF and the starting preset; phase 2: answer the partner's
//     preset / coefficient requests with the rules a to d of 4.2.4.1, Reject Coefficient Values for an illegal one; phase 3: request presets and
//     wait for them to be reflected), RcvrLock, RcvrCfg, Recovery.Idle (SDS, idle Data Blocks), L0,
//   * the TxDataValid gap of section 8.27: one strobe low after every 16 blocks,
//   * Gen4 / Gen5 (parameter MAX_RATE = 3 / 4): after L0 at 8.0 GT/s the Downstream Port directs the next speed change from a 128b/130b rate
//     (Recovery.RcvrLock with EIEOS and TS1 carrying speed_change, RcvrCfg with the 128b/130b EQ TS2 of symbol 7, Recovery.Speed with an EIOS
//     block), equalizes at every new rate (phases 1..3 as at 8.0 GT/s), uses the EIEOS pattern, the SKP symbol (99h at 32.0 GT/s) and the SDS body
//     (87h at 32.0 GT/s) of the rate, two EIEOS (an EIEOSQ) after a speed change at 32.0 GT/s, and in Recovery.Idle a Control SKP OS before the SDS
//     (16.0 GT/s and above, non-flit, 4.2.7.4.5). The PCLK of the PHY is PCLK_MHZ (500 up to 16.0 GT/s, 1000 for 32.0 GT/s: Table 3-1 on the
//     32-bit path), TxDataValid strobes every N PCLKs with N from the rate.
// Equalization over the PIPE message bus (Rev 7.1 7.1.16, 9.8 .. 9.10; the PHY "requires dynamic preset coefficient updates", +PIPE_MBEQ=1|alt of the
// PHY shell): after Reset# the MAC acknowledges the PHY's LocalFS / LF writes, then reads the coefficients of presets P0..P10 of every rate it trains to
// with GetLocalPresetCoefficients (the answer is Tx Status0/1/2 with LocalFS / LF), keeps them in tab_* / fs_r / lf_r (no table of train.rs is left
// in this file), writes TxDeemph (PHY Tx Control 2 / 3 / 4 as one group) whenever its transmitter setting changes, and evaluates each preset it
// requests in phase 3 with RxEqEval / RxEqInProgress and the PHY's Link Evaluation Feedback (the Figure of Merit picks the better of P7 and P4).
// RxEqInProgress is cleared at the end of phase 3.
// SKP Ordered Sets in L0 at 8.0 GT/s and above (4.2.8.4): after 371 Data Blocks the MAC sends a Data Block with the EDS token and a Standard SKP OS
// (three groups of SKP symbols, SKP_END, Data Parity and LFSR of its scrambler); a +HOLD run stays in L0 for several intervals.
// Simplifications (defined here): TS DC Balance Symbols are not
// generated, idle data at 2.5 GT/s is recognised as "data symbols" without descrambling, one lane, 64.0 GT/s is not trained (the PHY's 64 GT/s
// registers are exercised by the Rust tests). MAX_RATE = 1 builds the 5.0 GT/s hop (2.5 -> 5.0 GT/s, 8b/10b on both sides, no equalization at 5.0 GT/s, Recovery.RcvrLock /
// RcvrCfg / Idle at 5.0 GT/s after the speed change; at 8b/10b a SKP OS (COM + three SKP) every 1316 Symbol Times in Configuration.Idle / Recovery.Idle / L0, 4.2.8.4); with MAX_RATE >= 2 the hop goes straight from 2.5 to 8.0 GT/s like the Rust
// MAC. The InvalidRequest path (7.1.7, Figure 9-14) runs once at the end of phase 3 of every rate: after the preset search a coefficient request that cannot be legal
// (the whole of FS as pre-cursor, cursor 0) is sent; the Link partner reflects it with Reject Coefficient Values, the MAC writes Rx Control3 = RxEqInProgress | InvalidRequest,
// then RxEqEval | RxEqInProgress (InvalidRequest cleared in the same write) for the second evaluation of the last valid setting.
// `fault` selects a deliberate violation for the fault runs (0 = none; 8..11 act at 16.0 GT/s and above): 1 EC skips phase 1 (PHY-EQ-01), 2 Reject set in an EC 01b TS1 (PHY-TS-03),
// 3 Transmitter Precoding On at 8.0 GT/s (PHY-TS-04), 4 Retimer Equalization Extend at 8.0 GT/s (PHY-TS-05), 5 TxElecIdle without an EIOS after L0
// (PHY-EI-01), 6 TxStartBlock inside a block (PIPE-BLK-02a), 7 no TxDataValid gap (PIPE-BLK-01),
// 8 the SDS without the Control SKP OS before it (PHY-SDS-02), 9 the 8.0 GT/s SDS body 55h at 32.0 GT/s (PHY-SDS-01), 10 the 8.0 GT/s EIEOS
// pattern at 16.0 / 32.0 GT/s (PHY-OS-01), 11 a Control SKP OS with a wrong Margin CRC (PHY-SKP-05); with the message bus: 12 RxEqEval without
// RxEqInProgress (PIPE-REG-09), 13 the first write_ack of a PHY write 300 PCLK late (PIPE-REG-12), 14 an illegal TxDeemph (PIPE-REG-08),
// 15 a second GetLocalPresetCoefficients before the answer to the first (PIPE-REG-04), 16 PHY Tx Control3 left out of the TxDeemph group
// (PIPE-REG-05), 17 a reserved LocalPresetIndex (PIPE-REG-07), 18 RxEqInProgress left set after phase 3 (PIPE-REG-11), 19 a second write before the
// write_ack of the first (PIPE-MB-02); 20 a Standard SKP OS with the wrong LFSR (PHY-SKP-02), 21 no SKP OS in L0 (PHY-SKP-04);
// with the 5.0 GT/s hop (MAX_RATE = 1, 8b/10b): 23 RxStandby deasserted before the rate change's PhyStatus (PIPE-RATE-03), 24 the rate changes with TxElecIdle
// low (PIPE-RATE-01), 25 the 8.0 GT/s TxDataValid cadence at 5.0 GT/s (PIPE-DV-01), 26 Retimer Present in the TS2 of a Port at 2.5 GT/s (PHY-RT-04); at 8b/10b (acts at 2.5 and 5.0 GT/s): 27 no SKP OS (PHY-SKP-07), 28 a SKP OS every 100 Symbol Times (PHY-SKP-08), 29 a data symbol in place of the third SKP symbol (PHY-SKP-06).
module pipe_blkmac #(parameter MAX_RATE = 2, parameter PCLK_MHZ = 500) (
  input             pclk,
  output reg        reset_n,
  output reg [31:0] tx_data,
  output reg [3:0]  tx_data_k,
  output reg        tx_data_valid,
  output reg        tx_elec_idle,
  output reg        tx_detect_rx,
  output            tx_compliance,
  output reg [3:0]  power_down,
  output reg [3:0]  rate,
  output     [2:0]  width,
  output     [4:0]  pclk_rate,
  output reg        rx_standby,
  output            rx_termination,
  output     [7:0]  m2p_message_bus,
  output            pclk_change_ack,
  output reg        tx_start_block,
  output reg [3:0]  tx_sync_header,
  input      [31:0] rx_data,
  input      [3:0]  rx_data_k,
  input             rx_valid,
  input             rx_data_valid,
  input      [2:0]  rx_status,
  input             rx_elec_idle,
  input             phy_status,
  input             rx_start_block,
  input      [3:0]  rx_sync_header,
  input      [7:0]  p2m_message_bus,
  input      [7:0]  fault,
  input      [15:0] l0_units,   // 16-symbol units held in L0 at 2.5 GT/s before the speed change (the testbench's +L0UNITS, default 40)
  output reg        done,
  output reg        l0_seen,
  output reg [7:0]  final_rate
);
  assign tx_compliance = 1'b0;
  assign width = 3'd2;
  assign pclk_rate = (PCLK_MHZ >= 1000) ? 5'd4 : 5'd3;
  assign rx_termination = 1'b1;
  reg  [7:0] m2p_r;
  assign m2p_message_bus = m2p_r;
  assign pclk_change_ack = 1'b0;

  localparam [7:0] K_COM = 8'hbc, K_IDL = 8'h7c, K_SKP = 8'h1c, PADB = 8'hf7;
  localparam [3:0] P_RSTA = 0, P_RSTW = 1, P_QUIET = 2, P_DETA = 3, P_PWRUP = 4, P_RUN = 5, P_RATEW = 6, P_RATEA = 7, P_FETCH = 8;
  localparam [4:0] L_POLLA = 0, L_POLLC = 1, L_LWS = 2, L_LWA = 3, L_LNW = 4, L_LNA = 5, L_CMP = 6, L_CIDLE = 7, L_L0 = 8, L_RLOCK = 9,
                   L_RCFG = 10, L_SPEED = 11, L_RLOCK2 = 12, L_EQ1 = 13, L_EQ2 = 14, L_EQ3 = 15, L_RLOCK3 = 16, L_RCFG3 = 17, L_RIDLE = 18, L_L03 = 19,
                   L_RLOCKH = 20, L_RCFGH = 21;
  localparam [3:0] U_EI = 0, U_TS = 1, U_EIOS = 2, U_IDLE = 3, U_EIEOS = 4, U_SDS = 5, U_CSKP = 6, U_EDS = 7, U_SKP = 8;
  localparam [22:0] LFSR_SEED = 23'h1dbfbc;      // lane 0 (Appendix C.2)
  // the rate the Downstream Port directs the speed change from 2.5 GT/s to: 5.0 GT/s (8b/10b, no equalization) when that is the maximum, otherwise
  // 8.0 GT/s (no 5.0 GT/s hop on the way, like the Rust MAC and the rate ladder of train.rs)
  localparam [3:0] TGT1 = (MAX_RATE >= 2) ? 4'd2 : 4'd1;

  // N of Table 3-1 for the 32-bit path: PCLKs per word (TxDataValid / RxDataValid strobe once every N PCLKs); 4 symbols per word
  function [4:0] sn_of(input [3:0] r);
    integer sym;
    begin
      case (r) 4'd0: sym = 250; 4'd1: sym = 500; 4'd2: sym = 1000; 4'd3: sym = 2000; default: sym = 4000; endcase
      sn_of = 5'((PCLK_MHZ * 4 >= sym) ? (PCLK_MHZ * 4 / sym) : 1);
    end
  endfunction
  // Data Rate Identifier (symbol 4) advertising up to rate `r` (Supported Link Speeds, Table 4-25), Flit Mode clear
  function [7:0] rid_of(input [3:0] r);
    begin
      case (r) 4'd0: rid_of = 8'h02; 4'd1: rid_of = 8'h06; 4'd2: rid_of = 8'h0e; 4'd3: rid_of = 8'h1e; default: rid_of = 8'h3e; endcase
    end
  endfunction
  // slots of Recovery.Speed electrical idle after the partner is idle (>= 800 ns of the rate's slot time, 4.2.7.4.3, plus margin)
  function [15:0] sp_need(input [3:0] r);
    begin
      case (r) 4'd0: sp_need = 16'd14; 4'd2: sp_need = 16'd52; 4'd3: sp_need = 16'd104; default: sp_need = 16'd208; endcase
    end
  endfunction
  // the EDS token (Table 4-4: 1Fh 80h 90h 00h), the last DW of the Data Block before an Ordered Set block (4.2.2.3.2)
  function [7:0] eds_byte(input [1:0] i);
    begin
      case (i) 2'd0: eds_byte = 8'h1f; 2'd1: eds_byte = 8'h80; 2'd2: eds_byte = 8'h90; default: eds_byte = 8'h00; endcase
    end
  endfunction
  function [15:0] scr_next(input [15:0] l);
    reg [15:0] n;
    begin
      n = {l[7:0], l[15:8]};
      n = n ^ ({l[15:8], 8'h0} >> 5) ^ ({l[15:8], 8'h0} >> 4) ^ ({l[15:8], 8'h0} >> 3);
      scr_next = n;
    end
  endfunction
  function [7:0] bitrev8(input [7:0] d);
    integer i;
    begin
      for (i = 0; i < 8; i = i + 1) bitrev8[i] = d[7 - i];
    end
  endfunction
  // 23-bit LFSR step over one byte: {next register, keystream byte} (keystream bit i = register bit 22 before the i-th shift)
  function [30:0] lfsr_byte(input [22:0] r);
    integer i;
    reg [22:0] x;
    reg [7:0] ks;
    reg o;
    begin
      x = r;
      ks = 8'h0;
      for (i = 0; i < 8; i = i + 1) begin
        o = x[22];
        ks[i] = o;
        x = {x[21:0], 1'b0};
        if (o) x = x ^ 23'h210125;
      end
      lfsr_byte = {x, ks};
    end
  endfunction
  // what the PHY said about its transmitter (message bus): the coefficients of presets P0..P10 at 8.0 / 16.0 / 32.0 GT/s (index (rate - 2) * 11 + preset),
  // and FS / LF per rate
  reg [5:0] tab_pre  [0:32];
  reg [5:0] tab_cur  [0:32];
  reg [5:0] tab_post [0:32];
  reg [5:0] fs_r [0:2];
  reg [5:0] lf_r [0:2];
  function integer tix(input [3:0] r, input [3:0] p);
    tix = (r - 4'd2) * 11 + p;
  endfunction
  function [5:0] pre_at(input [3:0] r, input [3:0] p);
    pre_at = (r >= 4'd2 && r <= 4'd4 && p <= 4'd10) ? tab_pre[tix(r, p)] : 6'd0;
  endfunction
  function [5:0] cur_at(input [3:0] r, input [3:0] p);
    cur_at = (r >= 4'd2 && r <= 4'd4 && p <= 4'd10) ? tab_cur[tix(r, p)] : 6'd0;
  endfunction
  function [5:0] post_at(input [3:0] r, input [3:0] p);
    post_at = (r >= 4'd2 && r <= 4'd4 && p <= 4'd10) ? tab_post[tix(r, p)] : 6'd0;
  endfunction
  function [5:0] fs_at(input [3:0] r);
    fs_at = (r >= 4'd2 && r <= 4'd4) ? fs_r[r - 4'd2] : 6'd0;
  endfunction
  function [5:0] lf_at(input [3:0] r);
    lf_at = (r >= 4'd2 && r <= 4'd4) ? lf_r[r - 4'd2] : 6'd0;
  endfunction
  // LocalPresetIndex (Table 7-17) of preset p at rate r
  function [5:0] lpi(input [3:0] r, input [3:0] p);
    lpi = (r == 4'd2) ? {2'b00, p} : (r == 4'd3) ? (6'd11 + {2'b00, p}) : (6'd22 + {2'b00, p});
  endfunction
  // TS symbol 9: even parity (bit 7) over symbols 6, 7, 8 and symbol 9 bits 6:0
  function [7:0] ts9(input [7:0] s6, input [7:0] s7, input [7:0] s8, input [7:0] s9);
    begin
      ts9 = {^{s6, s7, s8, s9[6:0]}, s9[6:0]};
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------- state
  reg [3:0]  ps;
  reg [4:0]  ls;
  reg [15:0] cnt;
  reg [3:0]  cur_rate;
  reg [3:0]  new_rate;
  reg        ps_prev;
  reg [4:0]  cad, strobe_n;
  reg        strobe;
  // transmit unit
  reg [3:0]  u_kind;
  // SKP Ordered Sets in L0 (4.2.8.4, Table 4-21): data blocks since the last SKP OS, the SKP OS is due, the Data Parity of the scrambled Data Block payload
  reg [10:0] sk_cnt;
  reg        skp_pend;
  reg        tx_par;
  reg [15:0] n_skp;
  reg [15:0] n_skp25, n_skp50;    // SKP OS sent in L0 at 2.5 / 5.0 GT/s (8b/10b)
  reg [10:0] sk_n8;
  reg [1:0]  u_w;
  reg        u_ts2;
  reg [7:0]  u_link, u_lane, u_rate_id, u_s6, u_s7, u_s8, u_s9;
  reg [15:0] tx_scr;
  reg [22:0] tx_lfsr;
  reg [15:0] wsg;
  reg        in_stream;
  reg [7:0]  ts_since_eieos;
  reg [1:0]  eieos_burst;
  reg [3:0]  rlock2_ts;
  // receive
  reg [22:0] rx_lfsr;
  reg [2:0]  r_w;
  reg        r_open;
  reg [2:0]  r_kind;       // 128b block: 0 none, 1 TS1, 2 TS2, 3 data, 4 EIEOS, 5 SDS, 6 SKP/other, 7 EIOS
  reg        rx_sync;      // 128b receiver: Block alignment and the scrambler are known once an EIEOS block was received (4.2.2.1.1)
  reg        e_ts2;
  reg [1:0]  s_ts, s_eios, s_idle, s_eieos, s_sds, c_ts, c_eios, c_idle, c_eieos, c_sds;
  reg [7:0]  e_link, e_lane, e_rid, e_b6, e_b7, e_b8, e_b9;
  // ltssm counters
  reg [7:0]  run, run2;
  reg [15:0] tx_cnt, sent_after, idle_rx, idle_tx, units;
  reg        first_rx, directed, quiet_seen;
  reg [3:0]  sp;
  reg [15:0] sp_cnt;
  reg        rate_pend;
  // equalization
  reg [3:0]  tx_preset, req_preset;
  reg [5:0]  tx_pre, tx_cur, tx_post;
  reg        refl_use, refl_rej, refl_valid;
  reg [3:0]  refl_preset;
  reg [5:0]  refl_pre, refl_cur, refl_post;
  reg [22:0] last_key, applied_key;
  reg [7:0]  key_run;
  reg        applied_any;
  reg [15:0] req_since, eq_units;
  reg [1:0]  req_n;
  reg [1:0]  inv_sub;
  reg        eq3_sub;
  reg [7:0]  fom_a;
  reg [1:0]  ec_send;
  // scratch (blocking)
  reg [31:0] wd;
  reg [3:0]  wk;
  reg [7:0]  sb, kb;
  reg        sk;
  reg [30:0] lb;
  reg [22:0] lr;
  reg [4:0]  sidx;
  reg [8:0]  us;
  reg [22:0] key;
  reg        ev, ev_ts, ev_ts2, ev_eios, ev_idle, ev_eieos, ev_sds, legal, match_;
  reg [5:0]  rq_pre, rq_cur, rq_post;
  reg [3:0]  rq_preset;
  reg        rq_use;
  reg [1:0]  ec_rx;
  reg        do_word;
  reg [7:0]  kr;
  reg [15:0] scr_t;
  reg        g8, g8n;
  reg [4:0]  ls_q;
  integer    j;

  // the pre-scramble symbol j of the unit: {K, byte}
  function [8:0] unit_sym(input [3:0] kind, input ts2, input [4:0] idx, input [3:0] rt,
                          input [7:0] link, input [7:0] lane, input [7:0] rid, input [7:0] s6, input [7:0] s7, input [7:0] s8, input [7:0] s9,
                          input [7:0] flt);
    reg [7:0] id;
    begin
      id = ts2 ? 8'h45 : 8'h4a;
      unit_sym = 9'h000;
      case (kind)
        U_TS: begin
          if (rt <= 4'd1) begin
            case (idx)
              0: unit_sym = {1'b1, K_COM};
              1: unit_sym = (link == PADB) ? {1'b1, PADB} : {1'b0, link};
              2: unit_sym = (lane == PADB) ? {1'b1, PADB} : {1'b0, lane};
              3: unit_sym = {1'b0, 8'h40};
              4: unit_sym = {1'b0, rid};
              5: unit_sym = {1'b0, (ts2 && flt == 8'd26) ? 8'h10 : 8'h00};
              6: unit_sym = {1'b0, s6};
              default: unit_sym = {1'b0, id};
            endcase
          end else begin
            case (idx)
              0: unit_sym = {1'b0, ts2 ? 8'h2d : 8'h1e};
              1: unit_sym = {1'b0, link};
              2: unit_sym = {1'b0, lane};
              3: unit_sym = {1'b0, 8'h40};
              4: unit_sym = {1'b0, rid};
              5: unit_sym = {1'b0, 8'h00};
              6: unit_sym = {1'b0, ts2 ? 8'h00 : s6};
              7: unit_sym = {1'b0, s7};
              8: unit_sym = {1'b0, ts2 ? 8'h45 : s8};
              9: unit_sym = {1'b0, ts2 ? 8'h45 : ts9(s6, s7, s8, s9)};
              default: unit_sym = {1'b0, id};
            endcase
          end
        end
        U_EIOS: unit_sym = (rt >= 4'd2) ? {1'b0, 8'h66} : (idx == 0) ? {1'b1, K_COM} : {1'b1, K_IDL};
        // EIEOS (Tables 4-35..4-37): 8.0 GT/s 00 FF alternating, 16.0 GT/s 00 00 FF FF, 32.0 GT/s 00 00 00 00 FF FF FF FF
        U_EIEOS: unit_sym = {1'b0, ((rt == 4'd2 || (flt == 8'd10 && rt >= 4'd3)) ? idx[0] : (rt == 4'd3) ? idx[1] : idx[2]) ? 8'hff : 8'h00};
        U_SDS: unit_sym = {1'b0, (idx == 0) ? 8'he1 : (rt == 4'd4 && flt != 8'd9) ? 8'h87 : 8'h55};
        // Control SKP OS (Table 4-53): three groups of SKP symbols, then 78h, {Data Parity, Retimer parities, Margin CRC}, margin bytes (all zero)
        U_CSKP: unit_sym = {1'b0, (idx < 12) ? ((rt == 4'd4) ? 8'h99 : 8'haa) : (idx == 12) ? 8'h78 : (idx == 13) ? ((flt == 8'd11) ? 8'h01 : 8'h00) : 8'h00};
        // at 8b/10b (rt <= 1) a SKP OS is four symbols (4.2.8.1): COM, SKP, SKP, SKP (fault 29: the last one is a data symbol)
        U_SKP: if (rt <= 4'd1) unit_sym = (idx == 0) ? {1'b1, K_COM} : (idx == 3 && flt == 8'd29) ? {1'b0, 8'h00} : {1'b1, K_SKP};
               else unit_sym = {1'b0, (idx < 12) ? ((rt == 4'd4) ? 8'h99 : 8'haa) : (idx == 12) ? 8'he1 : (idx == 13) ? {tx_par, tx_lfsr[22:16]} :
                            (idx == 14) ? ((flt == 8'd20) ? ~tx_lfsr[15:8] : tx_lfsr[15:8]) : tx_lfsr[7:0]};
        default: unit_sym = 9'h000;
      endcase
    end
  endfunction

  always @(posedge pclk) begin
    // -------------------------------------------------------------------------------------------- PIPE sequencer and cadence
    ps_prev <= phy_status;
    strobe = (cad == 4'd0);
    cad <= (cad >= strobe_n - 5'd1) ? 5'd0 : cad + 5'd1;
    tx_data_valid <= strobe;               // 1 in N PCLKs (Table 3-1)
    case (ps)
      P_RSTA: begin
        cnt <= cnt + 16'd1;
        if (cnt > 20) begin reset_n <= 1'b1; ps <= P_RSTW; cnt <= 16'd0; end
      end
      P_RSTW: if (!phy_status) begin ps <= P_FETCH; cnt <= 16'd0; end
      // the presets, FS and LF of every rate are read from the PHY over the message bus before anything else is done
      P_FETCH: if (mb_ready) begin ps <= P_QUIET; cnt <= 16'd0; end
      P_QUIET: begin
        cnt <= cnt + 16'd1;
        if (cnt > 40) begin tx_detect_rx <= 1'b1; ps <= P_DETA; cnt <= 16'd0; end
      end
      P_DETA: if (phy_status && !ps_prev) begin
        tx_detect_rx <= 1'b0;
        if (rx_status == 3'd3) begin power_down <= 4'd0; ps <= P_PWRUP; cnt <= 16'd0; end else begin ps <= P_QUIET; cnt <= 16'd0; end
      end
      P_PWRUP: begin
        if (phy_status && !ps_prev) cnt <= 16'd1;
        if (cnt == 16'd1 && strobe) begin rx_standby <= 1'b0; ps <= P_RUN; cnt <= 16'd0; end
      end
      P_RATEW: begin
        // electrical idle words leave first, then RxStandby and the new Rate (section 8.4.1)
        tx_data_valid <= strobe;
        if (strobe) cnt <= cnt + 16'd1;
        if (fault == 8'd24 && cnt == 16'd12 && strobe) tx_elec_idle <= 1'b0;
        if (cnt > 12 && strobe) begin rx_standby <= 1'b1; rate <= new_rate; ps <= P_RATEA; cnt <= 16'd0; end
      end
      P_RATEA: begin
        // no strobe of the old cadence once the rate pins changed to 5.0 GT/s: the checker takes the first strobe after PhyStatus as the start of the new cadence
        tx_data_valid <= (new_rate >= 4'd2) ? strobe : 1'b0;
        cnt <= cnt + 16'd1;
        if (fault == 8'd23 && cnt == 16'd0) rx_standby <= 1'b0;
        if (phy_status && !ps_prev && cnt > 1) begin
          cur_rate <= new_rate;
          strobe_n <= (fault == 8'd25 && new_rate == 4'd1) ? sn_of(4'd2) : sn_of(new_rate);
          cad <= 5'd0;
          rx_standby <= 1'b0;
          rate_pend <= 1'b0;
          rx_lfsr <= LFSR_SEED;
          tx_lfsr <= LFSR_SEED;
          tx_par <= 1'b0; skp_pend <= 1'b0; sk_cnt <= 11'd0;
          r_open <= 1'b0; r_kind <= 3'd0; rx_sync <= 1'b0;
          u_kind <= U_EI; u_w <= 2'd0;
          ls <= (new_rate <= 4'd1) ? L_RLOCK : L_RLOCK2; units <= 16'd0;
          eieos_burst <= (new_rate == 4'd4) ? 2'd2 : 2'd1; rlock2_ts <= 4'd0; ts_since_eieos <= 8'd0;
          tx_preset <= 4'd4; tx_pre <= pre_at(new_rate, 4'd4); tx_cur <= cur_at(new_rate, 4'd4); tx_post <= post_at(new_rate, 4'd4);
          directed <= 1'b0; run <= 8'd0; run2 <= 8'd0;
          wsg <= 16'd0; in_stream <= 1'b0;
          c_ts <= s_ts; c_eios <= s_eios; c_idle <= s_idle; c_eieos <= s_eieos; c_sds <= s_sds;
          ps <= P_RUN;
        end
      end
      default: ;
    endcase

    // -------------------------------------------------------------------------------------------- receive words
    if (ps == P_RUN && rx_valid && !rx_elec_idle && rx_data_valid) begin
      if (cur_rate <= 4'd1) begin
        if (!r_open) begin
          if (rx_data_k[0] && rx_data[7:0] == K_COM) begin
            if (rx_data_k[1] && rx_data[15:8] == K_SKP) begin
              // SKP ordered set: no event
            end else if (rx_data_k[1] && rx_data[15:8] == K_IDL) s_eios <= s_eios + 2'd1;
            else begin r_open <= 1'b1; r_w <= 3'd1; e_link <= rx_data[15:8]; e_lane <= rx_data[23:16]; end
          end else if (rx_data_k == 4'h0) s_idle <= s_idle + 2'd1;
        end else begin
          if (r_w == 3'd1) begin e_rid <= rx_data[7:0]; e_ts2 <= (rx_data[31:24] == 8'h45); s_ts <= s_ts + 2'd1; end
          r_w <= r_w + 3'd1;
          if (r_w == 3'd3) r_open <= 1'b0;
        end
      end else begin
        // 128b/130b: the keystream of this word's four symbols
        lr = rx_lfsr;
        wd = 32'h0;
        for (j = 0; j < 4; j = j + 1) begin
          lb = lfsr_byte(lr);
          lr = lb[30:8];
          wd[8*j +: 8] = lb[7:0];
        end
        if (rx_start_block && !rx_sync) begin
          // Unaligned: blocks are ignored (and the scrambler stays at its seed) until an EIEOS block shows the alignment
          r_w <= 3'd1;
          if (rx_sync_header[1:0] == 2'b01 && rx_data[7:0] == 8'h00) begin r_kind <= 3'd4; s_eieos <= s_eieos + 2'd1; rx_lfsr <= lr; rx_sync <= 1'b1; end
          else r_kind <= 3'd0;
        end else if (rx_start_block) begin
          r_w <= 3'd1;
          if (rx_sync_header[1:0] == 2'b10) begin r_kind <= 3'd3; s_idle <= s_idle + 2'd1; rx_lfsr <= lr; end
          else if (rx_data[7:0] == 8'h1e) begin r_kind <= 3'd1; e_link <= rx_data[15:8] ^ wd[15:8]; e_lane <= rx_data[23:16] ^ wd[23:16]; rx_lfsr <= lr; end
          else if (rx_data[7:0] == 8'h2d) begin r_kind <= 3'd2; e_link <= rx_data[15:8] ^ wd[15:8]; e_lane <= rx_data[23:16] ^ wd[23:16]; rx_lfsr <= lr; end
          else if (rx_data[7:0] == 8'h00) begin r_kind <= 3'd4; s_eieos <= s_eieos + 2'd1; rx_lfsr <= lr; end
          else if (rx_data[7:0] == 8'he1) begin r_kind <= 3'd5; s_sds <= s_sds + 2'd1; rx_lfsr <= lr; end
          else if (rx_data[7:0] == ((cur_rate == 4'd4) ? 8'h99 : 8'haa)) r_kind <= 3'd6;
          else if (rx_data[7:0] == 8'h66) begin r_kind <= 3'd7; s_eios <= s_eios + 2'd1; rx_lfsr <= lr; end
          else begin r_kind <= 3'd6; rx_lfsr <= lr; end
        end else if (r_kind != 3'd0) begin
          // (words that belong to no block seen from its start are ignored: the keystream only moves with whole blocks)
          r_w <= r_w + 3'd1;
          if (r_kind != 3'd6) rx_lfsr <= lr;
          if (r_kind == 3'd1 || r_kind == 3'd2) begin
            if (r_w == 3'd1) begin e_rid <= rx_data[7:0] ^ wd[7:0]; e_b6 <= rx_data[23:16] ^ wd[23:16]; e_b7 <= rx_data[31:24] ^ wd[31:24]; end
            if (r_w == 3'd2) begin e_b8 <= rx_data[7:0] ^ wd[7:0]; e_b9 <= rx_data[15:8] ^ wd[15:8]; s_ts <= s_ts + 2'd1; e_ts2 <= (r_kind == 3'd2); end
          end
          if (r_kind == 3'd4 && r_w == 3'd3) rx_lfsr <= LFSR_SEED;
        end
      end
    end

    // -------------------------------------------------------------------------------------------- transmit: one word at a strobe
    if (ps == P_RUN && strobe) begin
      do_word = 1'b1;
      if (cur_rate >= 4'd2 && in_stream && wsg >= 16'd64 && fault != 8'd7) begin
        // section 8.27: one TxDataValid gap after every 16 blocks
        tx_data_valid <= 1'b0;
        wsg <= 16'd0;
        do_word = 1'b0;
      end
      if (do_word) begin
        // ---- at a unit boundary: the LTSSM chooses the next unit
        if (u_w == 2'd3 || ((u_kind == U_EIOS || u_kind == U_SKP) && cur_rate <= 4'd1)) begin
          ev_ts = (s_ts != c_ts); ev_ts2 = e_ts2; ev_eios = (s_eios != c_eios); ev_idle = (s_idle != c_idle); ev_eieos = (s_eieos != c_eieos); ev_sds = (s_sds != c_sds);
          ev = ev_ts | ev_eios | ev_idle | ev_eieos | ev_sds;
          c_ts <= s_ts; c_eios <= s_eios; c_idle <= s_idle; c_eieos <= s_eieos; c_sds <= s_sds;
          units <= units + 16'd1;
          // eight consecutive TS seen at any time in this state (the partner may stop sending before our own 16 TS2 are out)
          ls_q <= ls;
          g8n = (ls == ls_q) ? g8 : 1'b0;
          g8 <= g8n | (run >= 8);
          ec_rx = e_b6[1:0];
          // the request / reflection key of an EC 10b / 11b TS (4.2.7.4.2)
          rq_use = e_b6[7]; rq_preset = e_b6[6:3]; rq_pre = e_b7[5:0]; rq_cur = e_b8[5:0]; rq_post = e_b9[5:0];
          key = rq_use ? {1'b1, rq_preset, 18'h0} : {1'b0, 4'h0, rq_pre, rq_cur, rq_post};
          case (ls)
            // ------------------------------------------------------------ 2.5 GT/s: Polling, Configuration, L0
            L_POLLA: begin
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= PADB; u_lane <= PADB; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h4a;
              tx_cnt <= tx_cnt + 16'd1;
              if (ev_ts) run <= (e_link == PADB && e_lane == PADB) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (tx_cnt >= 1024 && run >= 8) begin ls <= L_POLLC; run <= 8'd0; tx_cnt <= 16'd0; first_rx <= 1'b0; sent_after <= 16'd0; end
            end
            L_POLLC: begin
              u_kind <= U_TS; u_ts2 <= 1'b1; u_link <= PADB; u_lane <= PADB; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h45;
              if (ev_ts) run <= (ev_ts2 && e_link == PADB && e_lane == PADB) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (ev_ts2 && !first_rx) first_rx <= 1'b1;
              if (first_rx) sent_after <= sent_after + 16'd1;
              if ((g8n || run >= 8) && sent_after >= 16) begin ls <= L_LWS; run <= 8'd0; end
            end
            L_LWS: begin
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= PADB; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h4a;
              if (ev_ts) run <= (!ev_ts2 && e_link == 8'h00 && e_lane == PADB) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (run >= 2) begin ls <= L_LWA; run <= 8'd0; end
            end
            L_LWA: begin
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h4a;
              if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (run >= 2) begin ls <= L_LNW; run <= 8'd0; end
            end
            L_LNW: begin
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h4a;
              if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (run >= 2) begin ls <= L_LNA; run <= 8'd0; end
            end
            L_LNA: begin
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h4a;
              if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (run >= 2) begin ls <= L_CMP; run <= 8'd0; first_rx <= 1'b0; sent_after <= 16'd0; end
            end
            L_CMP: begin
              u_kind <= U_TS; u_ts2 <= 1'b1; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(MAX_RATE); u_s6 <= 8'h45;
              if (ev_ts) run <= (ev_ts2 && e_link == 8'h00 && e_lane == 8'h00) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (ev_ts2 && !first_rx) first_rx <= 1'b1;
              if (first_rx) sent_after <= sent_after + 16'd1;
              if ((g8n || run >= 8) && sent_after >= 16) begin ls <= L_CIDLE; run <= 8'd0; idle_rx <= 16'd0; idle_tx <= 16'd0; sk_cnt <= 11'd0; end
            end
            L_CIDLE: begin
              // Recovery.Idle / Configuration.Idle: the idle data of the Data Stream, with the same SKP OS schedule as L0 (4.2.8.4 applies in every state)
              u_kind <= U_IDLE;
              idle_tx <= idle_tx + 16'd1;
              if (ev_idle) idle_rx <= idle_rx + 16'd1;
              if (idle_rx >= 1 && idle_tx >= 4) begin ls <= L_L0; units <= 16'd0; end
              sk_n8 = sk_cnt + ((u_kind == U_SKP) ? 11'd4 : 11'd16);
              if (fault != 8'd27 && sk_n8 >= ((fault == 8'd28) ? 11'd100 : 11'd1316)) begin
                u_kind <= U_SKP; sk_cnt <= 11'd0; n_skp <= n_skp + 16'd1;
                if (cur_rate == 4'd0) n_skp25 <= n_skp25 + 16'd1; else n_skp50 <= n_skp50 + 16'd1;
              end else sk_cnt <= (sk_n8 > 11'd1900) ? 11'd1900 : sk_n8;
            end
            L_L0: begin
              u_kind <= U_IDLE;
              l0_seen <= 1'b1;
              // SKP Ordered Sets in L0 at 8b/10b (4.2.8.4 p.540: one scheduled every 1180 to 1538 Symbol Times; here one every 1316, start to start). A unit is 16 symbols,
              // a SKP OS four (the unit boundary above); sk_cnt counts the Symbol Times since the start of the last SKP OS at the start of the next unit.
              // Faults: 27 none is sent (PHY-SKP-07), 28 one every 100 Symbol Times (PHY-SKP-08), 29 the third SKP symbol is a data symbol (PHY-SKP-06).
              sk_n8 = sk_cnt + ((u_kind == U_SKP) ? 11'd4 : 11'd16);
              if (fault != 8'd27 && sk_n8 >= ((fault == 8'd28) ? 11'd100 : 11'd1316)) begin
                u_kind <= U_SKP; sk_cnt <= 11'd0; n_skp <= n_skp + 16'd1;
                if (cur_rate == 4'd0) n_skp25 <= n_skp25 + 16'd1; else n_skp50 <= n_skp50 + 16'd1;
              end else begin
              sk_cnt <= (sk_n8 > 11'd1900) ? 11'd1900 : sk_n8;
              if (cur_rate == MAX_RATE) begin
                // 5.0 GT/s is the last rate of this build (8b/10b, no equalization at 5.0 GT/s)
                done <= 1'b1; final_rate <= {4'd0, cur_rate};
              end else
              // the Downstream Port asks for the next rate after a while in L0 (directed_speed_change)
              if (units >= l0_units) begin directed <= 1'b1; ls <= L_RLOCK; run <= 8'd0; run2 <= 8'd0; end
              end
            end
            L_RLOCK: begin
              // Recovery.RcvrLock at 2.5 GT/s: TS1 with speed_change advertising the target rate; at 5.0 GT/s after the change (8b/10b): no speed_change
              u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_s6 <= 8'h4a;
              u_rate_id <= (cur_rate == 0) ? (8'h80 | rid_of(TGT1)) : rid_of(cur_rate);
              if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00 && (cur_rate != 0 || e_rid[7])) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (run >= 8) begin ls <= L_RCFG; run <= 8'd0; run2 <= 8'd0; first_rx <= 1'b0; sent_after <= 16'd0; end
            end
            L_RCFG: begin
              // at 2.5 GT/s towards 8.0 GT/s: EQ TS2 (symbol 6 bit 7) with the starting preset P7 for the Upstream Port (4.2.7.4.4); towards 5.0 GT/s a plain TS2
              // (no equalization at 5.0 GT/s); at 5.0 GT/s after the change: TS2 without speed_change, then Recovery.Idle
              u_kind <= U_TS; u_ts2 <= 1'b1; u_link <= 8'h00; u_lane <= 8'h00;
              u_rate_id <= (cur_rate == 0) ? (8'h80 | rid_of(TGT1)) : rid_of(cur_rate);
              u_s6 <= (cur_rate == 0 && TGT1 >= 4'd2) ? {1'b1, 4'd7, 3'b000} : 8'h45;
              if (ev_ts) run <= (ev_ts2 && e_link == 8'h00 && e_lane == 8'h00 && (cur_rate != 0 || e_rid[7])) ? run + 8'd1 : 8'd0; else if (ev) run <= 8'd0;
              if (ev_ts2 && (cur_rate != 0 || e_rid[7]) && !first_rx) first_rx <= 1'b1;
              if (first_rx) sent_after <= sent_after + 16'd1;
              if (cur_rate != 0) begin
                if ((g8n || run >= 8) && sent_after >= 16) begin ls <= L_CIDLE; run <= 8'd0; idle_rx <= 16'd0; idle_tx <= 16'd0; sk_cnt <= 11'd0; end
              end else if ((g8n || run >= 8) && (sent_after >= 32 || ev_eios)) begin
                ls <= L_SPEED; sp <= 4'd0; sp_cnt <= 16'd0; quiet_seen <= 1'b0; new_rate <= TGT1;
              end
            end
            L_SPEED: begin
              // Recovery.Speed: EIOS, electrical idle until the partner is idle too and for 800 ns more, then the PIPE rate change
              if (rx_elec_idle) quiet_seen <= 1'b1;
              case (sp)
                4'd0: begin u_kind <= U_EIOS; sp <= 4'd1; end
                4'd1: begin
                  u_kind <= U_EI;
                  if (quiet_seen || ev_eios) sp_cnt <= sp_cnt + 16'd1;
                  if (sp_cnt >= sp_need(cur_rate)) begin rate_pend <= 1'b1; ps <= P_RATEW; cnt <= 16'd0; sp <= 4'd2; end
                end
                default: u_kind <= U_EI;
              endcase
            end
            // ------------------------------------------------------------ 8.0 GT/s: blocks
            L_RLOCK2: begin
              if (eieos_burst != 2'd0 || ts_since_eieos >= 32) begin
                u_kind <= U_EIEOS; eieos_burst <= (eieos_burst != 2'd0) ? eieos_burst - 2'd1 : 2'd0; ts_since_eieos <= 8'd0;
              end else if (rlock2_ts == 0) begin
                // one TS1 with EC 00b before the equalization (4.2.7.4.1: at most two)
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                u_s6 <= {1'b0, tx_preset, 1'b0, 2'b00}; u_s7 <= {2'b0, tx_pre}; u_s8 <= {2'b0, tx_cur}; u_s9 <= {2'b0, tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1; rlock2_ts <= 4'd1;
              end else begin
                ls <= L_EQ1; eq_units <= 16'd0; run <= 8'd0;
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                u_s6 <= {1'b0, tx_preset, 1'b0, (fault == 8'd1) ? 2'b10 : 2'b01};
                u_s7 <= {(fault == 8'd4), (fault == 8'd3), fs_at(cur_rate)};
                u_s8 <= {2'b0, lf_at(cur_rate)};
                u_s9 <= {1'b0, (fault == 8'd2), tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1;
              end
            end
            L_EQ1: begin
              // phase 1: EC 01b with FS / LF and the starting preset; two consecutive TS with EC 01b move on
              eq_units <= eq_units + 16'd1;
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                u_s6 <= {1'b0, tx_preset, 1'b0, 2'b01}; u_s7 <= {2'b0, fs_at(cur_rate)}; u_s8 <= {2'b0, lf_at(cur_rate)}; u_s9 <= {1'b0, 1'b0, tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1;
                if (ev_ts) run <= (!ev_ts2 && ec_rx == 2'b01) ? run + 8'd1 : 8'd0; else if (ev && !ev_eieos) run <= 8'd0;
                if (run >= 2) begin ls <= L_EQ2; run <= 8'd0; refl_valid <= 1'b0; key_run <= 8'd0; applied_any <= 1'b0; last_key <= 23'h7fffff; end
              end
            end
            L_EQ2: begin
              // phase 2: answer the partner's requests (two consecutive TS with the same request), reflect the result
              eq_units <= eq_units + 16'd1;
              if (ev_ts && !ev_ts2 && ec_rx == 2'b10) begin
                kr = (key == last_key) ? (key_run + 8'd1) : 8'd1;
                key_run <= kr;
                last_key <= key;
                if (kr >= 8'd2 && !(applied_any && key == applied_key)) begin
                  applied_any <= 1'b1; applied_key <= key; refl_valid <= 1'b1; refl_use <= rq_use;
                  if (rq_use) begin
                    legal = (rq_preset <= 4'd10);
                    refl_preset <= rq_preset; refl_rej <= !legal;
                    refl_pre <= legal ? pre_at(cur_rate, rq_preset) : pre_at(cur_rate, rq_preset); refl_cur <= cur_at(cur_rate, rq_preset); refl_post <= post_at(cur_rate, rq_preset);
                    if (legal) begin tx_preset <= rq_preset; tx_pre <= pre_at(cur_rate, rq_preset); tx_cur <= cur_at(cur_rate, rq_preset); tx_post <= post_at(cur_rate, rq_preset); end
                  end else begin
                    legal = (rq_pre <= (fs_at(cur_rate) >> 2)) && ((rq_pre + rq_cur + rq_post) == {2'b0, fs_at(cur_rate)}) && ({2'b0, rq_cur} >= {2'b0, rq_pre} + {2'b0, rq_post} + {2'b0, lf_at(cur_rate)});
                    refl_preset <= tx_preset; refl_rej <= !legal;
                    refl_pre <= rq_pre; refl_cur <= rq_cur; refl_post <= rq_post;
                    if (legal) begin tx_pre <= rq_pre; tx_cur <= rq_cur; tx_post <= rq_post; end
                  end
                end
              end
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                u_s6 <= {refl_valid & refl_use, refl_valid ? refl_preset : tx_preset, 1'b0, 2'b10};
                u_s7 <= {2'b0, refl_valid ? refl_pre : tx_pre}; u_s8 <= {2'b0, refl_valid ? refl_cur : tx_cur};
                u_s9 <= {1'b0, refl_valid & refl_rej, refl_valid ? refl_post : tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1;
              end
              if (ev_ts && !ev_ts2 && ec_rx == 2'b11) run2 <= run2 + 8'd1; else if (ev && !ev_eieos) run2 <= 8'd0;
              if (run2 >= 2) begin ls <= L_EQ3; run2 <= 8'd0; req_n <= 2'd0; eq3_sub <= 1'b0; req_preset <= 4'd7; req_since <= 16'd0; end
            end
            L_EQ3: begin
              // phase 3: request presets (7, then 4), each held for at least 1 us and until it is reflected without Reject
              eq_units <= eq_units + 16'd1;
              req_since <= req_since + 16'd1;
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                if (req_n == 2'd3 && inv_sub == 2'd0) begin
                  // the InvalidRequest probe (7.1.7): a coefficient request (use preset 0) that breaks the legality rules of 4.2.4.1: the pre-cursor is the whole of FS
                  // (above FS / 4) and the cursor is 0, so the three do not even add up to FS; the Link partner reflects it with Reject Coefficient Values
                  u_s6 <= {1'b0, 4'd0, 1'b0, 2'b11}; u_s7 <= {2'b0, fs_at(cur_rate)}; u_s8 <= 8'h00; u_s9 <= 8'h00;
                end else begin
                  u_s6 <= {1'b1, req_preset, 1'b0, 2'b11}; u_s7 <= {2'b0, pre_at(cur_rate, req_preset)}; u_s8 <= {2'b0, cur_at(cur_rate, req_preset)}; u_s9 <= {2'b0, post_at(cur_rate, req_preset)};
                end
                ts_since_eieos <= ts_since_eieos + 8'd1;
              end
              if (!eq3_sub) begin
                if (req_n == 2'd3) begin
                  // the coefficient request came back with Reject: InvalidRequest = 1 (Figure 9-14 (4)), then the last valid setting is evaluated a second time
                  if (inv_sub == 2'd0) begin
                    if (ev_ts && !ev_ts2 && ec_rx == 2'b11 && e_b9[6] && req_since >= 63) begin inv_sub <= 2'd1; inv_req <= ~inv_req; end
                  end else if (inv_ack == inv_req) begin
                    if (fault != 8'd22) eval_req <= ~eval_req;      // (fault 22: no second RxEqEval, PIPE-REG-16)
                    eq3_sub <= 1'b1;
                  end
                end else
                // the request is reflected without Reject: the PHY evaluates the partner's transmitter (RxEqEval, Figure of Merit)
                if (ev_ts && !ev_ts2 && ec_rx == 2'b11 && e_b6[6:3] == req_preset && !e_b9[6] && req_since >= 63) begin
                  eq3_sub <= 1'b1; eval_req <= ~eval_req;
                end
              end else if (eval_ack == eval_req) begin
                eq3_sub <= 1'b0;
                if (req_n == 2'd0) begin fom_a <= fom_v; req_n <= 2'd1; req_preset <= 4'd4; req_since <= 16'd0; end
                else if (req_n == 2'd1 && fom_v < fom_a) begin req_n <= 2'd2; req_preset <= 4'd7; req_since <= 16'd0; end
                else if (req_n != 2'd3) begin
                  // the best preset is chosen: probe the InvalidRequest path once with a coefficient request that cannot be legal
                  req_n <= 2'd3; req_since <= 16'd0; inv_sub <= 2'd0;
                end else begin
                  // the better setting is held: P4 unless P7 evaluated better, and phase 3 is over (RxEqInProgress ends)
                  ls <= L_RLOCK3; run <= 8'd0; first_rx <= 1'b0; sent_after <= 16'd0; tx_preset <= req_preset;
                  tx_pre <= pre_at(cur_rate, req_preset); tx_cur <= cur_at(cur_rate, req_preset); tx_post <= post_at(cur_rate, req_preset);
                  prog_req <= ~prog_req;
                end
              end
            end
            L_RLOCK3: begin
              eq_units <= eq_units + 16'd1;
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate);
                u_s6 <= {1'b0, tx_preset, 1'b0, 2'b00}; u_s7 <= {2'b0, tx_pre}; u_s8 <= {2'b0, tx_cur}; u_s9 <= {2'b0, tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1;
                if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00 && !e_rid[7] && (ev_ts2 || ec_rx == 2'b00)) ? run + 8'd1 : 8'd0; else if (ev && !ev_eieos) run <= 8'd0;
                if (run >= 8) begin ls <= L_RCFG3; run <= 8'd0; first_rx <= 1'b0; sent_after <= 16'd0; end
              end
            end
            L_RCFG3: begin
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                u_kind <= U_TS; u_ts2 <= 1'b1; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= rid_of(cur_rate); u_s6 <= 8'h00; u_s7 <= 8'h45;
                ts_since_eieos <= ts_since_eieos + 8'd1;
                if (ev_ts) run <= (ev_ts2 && e_link == 8'h00 && e_lane == 8'h00 && !e_rid[7]) ? run + 8'd1 : 8'd0; else if (ev && !ev_eieos) run <= 8'd0;
                if (ev_ts2 && !first_rx) first_rx <= 1'b1;
                if (first_rx) sent_after <= sent_after + 16'd1;
                if ((g8n || run >= 8) && sent_after >= 16) begin ls <= L_RIDLE; run <= 8'd0; idle_rx <= 16'd0; idle_tx <= 16'd0; sk_cnt <= 11'd0; end
              end
            end
            L_RIDLE: begin
              // Recovery.Idle at 8.0 GT/s: one SDS, then idle Data Blocks; from 16.0 GT/s a Control SKP OS first (4.2.7.4.5)
              idle_tx <= idle_tx + 16'd1;
              sk_cnt <= sk_cnt + 11'd1;     // the Data Blocks since the SDS count towards the first SKP OS interval
              if (cur_rate >= 4'd3) begin
                if (idle_tx == 0) u_kind <= (fault == 8'd8) ? U_SDS : U_CSKP;
                else if (idle_tx == 1) u_kind <= (fault == 8'd8) ? U_IDLE : U_SDS;
                else u_kind <= U_IDLE;
              end else begin
                if (idle_tx == 0) u_kind <= U_SDS; else u_kind <= U_IDLE;
              end
              if (ev_idle) idle_rx <= idle_rx + 16'd1;
              if (idle_rx >= 1 && idle_tx >= ((cur_rate >= 4'd3) ? 16'd3 : 16'd2)) begin ls <= L_L03; units <= 16'd0; skp_pend <= 1'b0; end
            end
            L_L03: begin
              u_kind <= U_IDLE;
              l0_seen <= 1'b1;
              sk_cnt <= sk_cnt + 11'd1;
              if (skp_pend) begin
                u_kind <= U_SKP; skp_pend <= 1'b0; sk_cnt <= 11'd0; n_skp <= n_skp + 16'd1;
              end else if (sk_cnt >= 11'd371 && fault != 8'd21) begin
                // the Data Block before a SKP OS carries the EDS token (4.2.2.3.2); the stream continues after the SKP OS
                u_kind <= U_EDS; skp_pend <= 1'b1;
              end else if (cur_rate == MAX_RATE) begin
                done <= 1'b1;
                final_rate <= {4'd0, cur_rate};
                if (fault == 8'd5 && units > 20) u_kind <= U_EI;
              end else if (units >= 40) begin
                // the Downstream Port directs the next speed change from L0 at a 128b/130b rate (Recovery.RcvrLock)
                u_kind <= U_EDS;      // the last Data Block of the stream carries the EDS token
                directed <= 1'b1; ls <= L_RLOCKH; run <= 8'd0; run2 <= 8'd0; ts_since_eieos <= 8'd0;
                eieos_burst <= (cur_rate + 4'd1 == 4'd4) ? 2'd2 : 2'd1;
              end
            end
            // ------------------------------------------------------------ directed speed change from a 128b/130b rate
            L_RLOCKH: begin
              if (eieos_burst != 2'd0 || ts_since_eieos >= 32) begin
                u_kind <= U_EIEOS; eieos_burst <= (eieos_burst != 2'd0) ? eieos_burst - 2'd1 : 2'd0; ts_since_eieos <= 8'd0;
              end else begin
                // TS1 with speed_change advertising the next rate and the current transmitter setting (EC 00b)
                u_kind <= U_TS; u_ts2 <= 1'b0; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= 8'h80 | rid_of(cur_rate + 4'd1);
                u_s6 <= {1'b0, tx_preset, 1'b0, 2'b00}; u_s7 <= {2'b0, tx_pre}; u_s8 <= {2'b0, tx_cur}; u_s9 <= {2'b0, tx_post};
                ts_since_eieos <= ts_since_eieos + 8'd1;
                if (ev_ts) run <= (e_link == 8'h00 && e_lane == 8'h00 && e_rid[7]) ? run + 8'd1 : 8'd0; else if (ev && !ev_eieos) run <= 8'd0;
                if (run >= 8) begin ls <= L_RCFGH; run <= 8'd0; first_rx <= 1'b0; sent_after <= 16'd0; end
              end
            end
            L_RCFGH: begin
              if (ts_since_eieos >= 32) begin u_kind <= U_EIEOS; ts_since_eieos <= 8'd0; end
              else begin
                // 128b/130b EQ TS2 (symbol 7 bit 7) with the Upstream Port's starting preset P7 (4.2.7.4.4), speed_change set
                u_kind <= U_TS; u_ts2 <= 1'b1; u_link <= 8'h00; u_lane <= 8'h00; u_rate_id <= 8'h80 | rid_of(cur_rate + 4'd1);
                u_s6 <= 8'h00; u_s7 <= {1'b1, 4'd7, 3'b000};
                ts_since_eieos <= ts_since_eieos + 8'd1;
                if (ev_ts) run <= (ev_ts2 && e_link == 8'h00 && e_lane == 8'h00 && e_rid[7]) ? run + 8'd1 : 8'd0; else if (ev && !ev_eieos) run <= 8'd0;
                if (ev_ts2 && e_rid[7] && !first_rx) first_rx <= 1'b1;
                if (first_rx) sent_after <= sent_after + 16'd1;
                // eight consecutive TS2 with speed_change and 128 TS2 sent after the first one (the partner may leave first: its EIOS)
                if ((g8n || run >= 8) && (sent_after >= 128 || ev_eios)) begin
                  ls <= L_SPEED; sp <= 4'd0; sp_cnt <= 16'd0; quiet_seen <= 1'b0; new_rate <= cur_rate + 4'd1;
                end
              end
            end
            default: u_kind <= U_EI;
          endcase
        end
        // ---- the word of the current unit
        begin
          wd = 32'h0; wk = 4'h0;
          if (cur_rate <= 4'd1) begin
            scr_t = tx_scr;
            for (j = 0; j < 4; j = j + 1) begin
              sidx = {1'b0, u_w, 2'b00} + j[4:0];
              us = unit_sym(u_kind, u_ts2, (u_kind == U_EIOS) ? j[4:0] : sidx, cur_rate, u_link, u_lane, u_rate_id, u_s6, u_s7, u_s8, u_s9, fault);
              sk = us[8]; sb = us[7:0];
              kb = sb;
              if (u_kind == U_IDLE && !sk) kb = sb ^ bitrev8(scr_t[15:8]);
              wd[8*j +: 8] = kb; wk[j] = sk;
              if (sk && sb == K_COM) scr_t = 16'hffff;
              else if (!(sk && sb == K_SKP)) scr_t = scr_next(scr_t);
            end
            tx_scr <= scr_t;
          end else begin
            lr = tx_lfsr;
            for (j = 0; j < 4; j = j + 1) begin
              sidx = {1'b0, u_w, 2'b00} + j[4:0];
              us = unit_sym(u_kind, u_ts2, sidx, cur_rate, u_link, u_lane, u_rate_id, u_s6, u_s7, u_s8, u_s9, fault);
              lb = lfsr_byte(lr);
              lr = lb[30:8];
              sb = us[7:0];
              if (u_kind == U_IDLE) kb = lb[7:0];
              else if (u_kind == U_EDS) kb = (sidx >= 5'd12) ? (lb[7:0] ^ eds_byte(sidx[1:0])) : lb[7:0];
              else if (u_kind == U_TS && sidx != 5'd0) kb = sb ^ lb[7:0];
              else kb = sb;
              wd[8*j +: 8] = kb;
            end
            tx_lfsr <= (u_kind == U_EIEOS && u_w == 2'd3) ? LFSR_SEED : (u_kind == U_CSKP || u_kind == U_SKP) ? tx_lfsr : lr;
            // Data Parity (4.2.8.2): even parity of the scrambled Data Block payload since the SDS / the last Control SKP OS / the rate change
            if (u_kind == U_IDLE || u_kind == U_EDS) tx_par <= tx_par ^ (^wd);
            else if (u_kind == U_SDS || u_kind == U_CSKP || (u_kind == U_SKP && cur_rate == 4'd2 && u_w == 2'd3)) tx_par <= 1'b0;   // at 8.0 GT/s a Standard SKP OS initializes the parity too, after it carried it
          end
          tx_data <= wd; tx_data_k <= wk;
          tx_elec_idle <= (u_kind == U_EI);
          tx_start_block <= (cur_rate >= 4'd2) && (u_kind != U_EI) && (u_w == 2'd0 || (fault == 8'd6 && u_w == 2'd1 && units[5:0] == 6'd33));
          tx_sync_header <= (u_kind == U_IDLE || u_kind == U_EDS) ? 4'd2 : 4'd1;
          if (u_kind == U_EI) begin in_stream <= 1'b0; wsg <= 16'd0; end
          else begin in_stream <= 1'b1; wsg <= wsg + 16'd1; end
          u_w <= ((u_kind == U_EIOS || u_kind == U_SKP) && cur_rate <= 4'd1) ? 2'd0 : u_w + 2'd1;
        end
      end
    end
    if (ps != P_RUN && ps != P_RATEW && ps != P_RATEA) begin
      tx_elec_idle <= 1'b1;
      tx_start_block <= 1'b0;
    end
  end

  // ---------------------------------------------------------------------------------------------------- PIPE message bus (7.1.16, 8.29, 9.8 .. 9.10)
  // One 8-bit bus per direction (Table 6-10): write_uncommitted 1 / write_committed 2 (3 cycles), read 3 / read completion 4 (2), write_ack 5 (1).
  // This engine: acknowledges every write_committed of the PHY (LocalFS / LF, coefficients, Link Evaluation Feedback) and files the registers;
  // sends GetLocalPresetCoefficients for every (rate, preset), one at a time (the answer ends in Tx Status2), then TxDeemph, RxEqEval and
  // RxEqInProgress as the LTSSM above asks (eval_req / prog_req toggles, answered by eval_ack / prog_ack).
  localparam [3:0] M_OFF = 0, M_FREQ = 1, M_IDLE = 2, M_EV = 3, M_EVE = 4, M_PE = 5, M_DM = 6, M_INV = 7;
  reg  [7:0]  txb [0:8];
  reg  [3:0]  tx_n, tx_i;
  reg         tx_busy, wr_out;
  reg  [2:0]  rb_need, rb_have;
  reg  [3:0]  rb_cmd;
  reg  [11:0] rb_addr;
  reg  [7:0]  rb_data, rb_b;
  reg         rb_done;
  reg  [11:0] wb_a [0:4];
  reg  [7:0]  wb_d [0:4];
  reg  [2:0]  wb_n;
  reg         ack_pend, ack_late;
  reg  [8:0]  ack_dly;
  reg  [5:0]  st0, st1, st2;
  reg         get_resp, eval_resp, resp_flag;
  reg  [7:0]  fom_v;
  reg  [3:0]  mjs;
  reg  [5:0]  req_cnt, resp_idx;
  reg         mb_ready, rsv_done, dm_dirty;
  reg  [3:0]  dm_rate;
  reg  [5:0]  dm_pre, dm_cur, dm_post;
  reg         eval_req, prog_req, eval_ack, prog_ack, dm_first, inv_req, inv_ack;
  reg  [31:0] n_get, n_eval, n_dm, n_wr, n_acks, n_inv;
  reg  [3:0]  fr, fp;
  reg         can_send;
  integer     mi;
  localparam integer FETCH_N = (MAX_RATE - 1) * 11;
  reg [5:0] FETCH_TOTAL;     // a register, not a constant: with MAX_RATE = 1 (no presets to read) the comparisons would be constant

  always @(posedge pclk) begin
    if (!reset_n) begin
      tx_busy = 1'b0; wr_out = 1'b0; rb_need = 3'd0; wb_n = 3'd0; ack_pend = 1'b0; mjs = M_OFF; req_cnt = 6'd0; resp_idx = 6'd0; m2p_r <= 8'h00;
      mb_ready <= 1'b0; eval_ack <= eval_req; prog_ack <= prog_req; inv_ack <= inv_req;
    end else begin
      // ---- receive: the PHY's transactions
      rb_done = 1'b0;
      rb_b = p2m_message_bus;
      if (rb_need == 3'd0) begin
        if (rb_b != 8'h00) begin
          rb_cmd = rb_b[7:4]; rb_addr = {rb_b[3:0], 8'h00}; rb_have = 3'd1;
          rb_need = (rb_cmd == 4'd1 || rb_cmd == 4'd2) ? 3'd3 : (rb_cmd == 4'd3 || rb_cmd == 4'd4) ? 3'd2 : 3'd1;
          if (rb_need == 3'd1) rb_done = 1'b1;
        end
      end else begin
        if (rb_have == 3'd1) begin if (rb_cmd == 4'd4) rb_data = rb_b; else rb_addr[7:0] = rb_b; end
        if (rb_have == 3'd2) rb_data = rb_b;
        rb_have = rb_have + 3'd1;
        if (rb_have == rb_need) rb_done = 1'b1;
      end
      if (rb_done) begin
        rb_need = 3'd0;
        if (rb_cmd == 4'd1 || rb_cmd == 4'd2) begin
          // the write buffer holds five writes (6.1.4.1: the minimum depth)
          if (wb_n < 3'd5) begin wb_a[wb_n] = rb_addr; wb_d[wb_n] = rb_data; wb_n = wb_n + 3'd1; end
        end
        if (rb_cmd == 4'd2) begin
          // write_committed: every write of the group takes effect now (7.2), then the write_ack
          resp_flag = 1'b0;
          for (mi = 0; mi < 5; mi = mi + 1) begin
            if (mi < wb_n) begin
              case (wb_a[mi])
                12'h400: st0 = wb_d[mi][5:0];
                12'h401: st1 = wb_d[mi][5:0];
                12'h402: begin st2 = wb_d[mi][5:0]; resp_flag = 1'b1; end
                12'h403: fs_r[0] <= wb_d[mi][5:0];
                12'h404: lf_r[0] <= wb_d[mi][5:0];
                12'h405: fs_r[1] <= wb_d[mi][5:0];
                12'h406: lf_r[1] <= wb_d[mi][5:0];
                12'h00c: fs_r[2] <= wb_d[mi][5:0];
                12'h00d: lf_r[2] <= wb_d[mi][5:0];
                12'h00a: fom_v <= wb_d[mi];
                12'h00b: eval_resp = 1'b1;
                default: ;
              endcase
            end
          end
          if (resp_flag && resp_idx < FETCH_TOTAL) begin
            tab_pre[resp_idx] <= st0; tab_cur[resp_idx] <= st1; tab_post[resp_idx] <= st2; resp_idx = resp_idx + 6'd1;
          end
          wb_n = 3'd0; ack_pend = 1'b1; ack_dly = (fault == 8'd13 && !ack_late) ? 9'd300 : 9'd3; ack_late = 1'b1; n_acks <= n_acks + 32'd1;
        end
        if (rb_cmd == 4'd5) wr_out = 1'b0;
      end
      // ---- transmit: acknowledge first, then the jobs
      if (ack_pend && ack_dly != 9'd0) ack_dly = ack_dly - 9'd1;
      if (!tx_busy && ack_pend && ack_dly == 9'd0) begin
        txb[0] = 8'h50; tx_n = 4'd1; tx_i = 4'd0; tx_busy = 1'b1; ack_pend = 1'b0;
      end
      can_send = !tx_busy && (ps == P_FETCH || mb_ready);
      case (mjs)
        M_OFF: if (ps == P_FETCH) mjs = M_FREQ;
        M_FREQ: begin
          // GetLocalPresetCoefficients: one at a time; (fault 15) the next before the answer; (fault 19) the next before the write_ack
          if (req_cnt < FETCH_TOTAL && can_send && ((!wr_out && resp_idx == req_cnt) || (fault == 8'd15 && !wr_out && resp_idx + 6'd1 == req_cnt && req_cnt == 6'd1)
              || (fault == 8'd19 && req_cnt == 6'd1 && wr_out))) begin
            fr = 4'd2 + 4'(req_cnt / 6'd11); fp = 4'(req_cnt % 6'd11);
            txb[0] = 8'h24; txb[1] = 8'h05; txb[2] = {2'b10, lpi(fr, fp)}; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1;
            req_cnt = req_cnt + 6'd1; n_get <= n_get + 32'd1;
          end
          if (req_cnt == FETCH_TOTAL && resp_idx == FETCH_TOTAL && !wr_out && !tx_busy) begin mb_ready <= 1'b1; mjs = M_IDLE; end
        end
        M_IDLE: if (can_send && !wr_out) begin
          if (fault == 8'd17 && !rsv_done) begin
            // a reserved LocalPresetIndex (100010b is not an encoding of Table 7-17): the PHY does not answer
            txb[0] = 8'h24; txb[1] = 8'h05; txb[2] = 8'h80 | 8'h22; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1; rsv_done = 1'b1;
          end else if (inv_req != inv_ack) begin
            // InvalidRequest (Rx Control3 bit 2) with RxEqInProgress, RxEqEval low: the previous feedback was for an invalid request (Figure 9-14 (4))
            txb[0] = 8'h20; txb[1] = 8'h06; txb[2] = 8'h06; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1; mjs = M_INV; n_inv <= n_inv + 32'd1;
          end else if (eval_req != eval_ack) begin
            txb[0] = 8'h20; txb[1] = 8'h06; txb[2] = (fault == 8'd12) ? 8'h01 : 8'h03; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1;
            eval_resp = 1'b0; mjs = M_EV; n_eval <= n_eval + 32'd1;
          end else if (prog_req != prog_ack) begin
            if (fault == 8'd18) prog_ack <= prog_req;       // RxEqInProgress is never cleared
            else begin
              txb[0] = 8'h20; txb[1] = 8'h06; txb[2] = 8'h00; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1; mjs = M_PE;
            end
          end else if (cur_rate >= 4'd2 && (dm_first || dm_rate != cur_rate || dm_pre != tx_pre || dm_cur != tx_cur || dm_post != tx_post)) begin
            // TxDeemph: PHY Tx Control 2 (C-1), 3 (C0), 4 (C+1) as one group (Table 8-9): two write_uncommitted and the write_committed
            dm_first = 1'b0; dm_rate = cur_rate; dm_pre = tx_pre; dm_cur = tx_cur; dm_post = tx_post;
            txb[0] = 8'h14; txb[1] = 8'h02; txb[2] = {2'b00, tx_pre};
            if (fault == 8'd16) begin
              txb[3] = 8'h24; txb[4] = 8'h04; txb[5] = {2'b00, tx_post}; tx_n = 4'd6;
            end else begin
              txb[3] = 8'h14; txb[4] = 8'h03; txb[5] = (fault == 8'd14) ? {2'b00, tx_cur ^ 6'h3f} : {2'b00, tx_cur};
              txb[6] = 8'h24; txb[7] = 8'h04; txb[8] = {2'b00, tx_post}; tx_n = 4'd9;
            end
            tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1; mjs = M_DM; n_dm <= n_dm + 32'd1;
          end
        end
        M_EV: if (!wr_out && eval_resp && !tx_busy) begin
          // the feedback is in: RxEqEval is deasserted (RxEqInProgress stays set until the end of phase 3)
          txb[0] = 8'h20; txb[1] = 8'h06; txb[2] = 8'h02; tx_n = 4'd3; tx_i = 4'd0; tx_busy = 1'b1; wr_out = 1'b1; mjs = M_EVE;
        end
        M_EVE: if (!wr_out) begin eval_ack <= eval_req; mjs = M_IDLE; end
        M_PE: if (!wr_out) begin prog_ack <= prog_req; mjs = M_IDLE; end
        M_INV: if (!wr_out) begin inv_ack <= inv_req; mjs = M_IDLE; end
        M_DM: if (!wr_out) mjs = M_IDLE;
        default: mjs = M_IDLE;
      endcase
      if (tx_busy) begin
        m2p_r <= txb[tx_i]; tx_i = tx_i + 4'd1;
        if (tx_i == tx_n) tx_busy = 1'b0;
        n_wr <= n_wr + 32'd1;
      end else m2p_r <= 8'h00;
    end
  end

  initial begin
    tx_busy = 1'b0; wr_out = 1'b0; rb_need = 3'd0; rb_have = 3'd0; rb_cmd = 4'd0; rb_addr = 12'd0; rb_data = 8'd0; wb_n = 3'd0; ack_pend = 1'b0; ack_late = 1'b0; ack_dly = 9'd0;
    st0 = 6'd0; st1 = 6'd0; st2 = 6'd0; get_resp = 1'b0; eval_resp = 1'b0; resp_flag = 1'b0; fom_v = 8'd0; mjs = M_OFF; req_cnt = 6'd0; resp_idx = 6'd0;
    FETCH_TOTAL = 6'(FETCH_N);
    mb_ready = 1'b0; rsv_done = 1'b0; dm_first = 1'b0; dm_rate = 4'd0; dm_pre = 6'd0; dm_cur = 6'd0; dm_post = 6'd0;
    eval_req = 1'b0; prog_req = 1'b0; eval_ack = 1'b0; prog_ack = 1'b0; n_get = 32'd0; n_eval = 32'd0; n_dm = 32'd0; n_wr = 32'd0; n_acks = 32'd0; n_inv = 32'd0; inv_req = 1'b0; inv_ack = 1'b0; inv_sub = 2'd0;
    m2p_r = 8'h00; tx_n = 4'd0; tx_i = 4'd0; can_send = 1'b0; fr = 4'd0; fp = 4'd0;
    for (mi = 0; mi < 33; mi = mi + 1) begin tab_pre[mi] = 6'd0; tab_cur[mi] = 6'd0; tab_post[mi] = 6'd0; end
    for (mi = 0; mi < 3; mi = mi + 1) begin fs_r[mi] = 6'd0; lf_r[mi] = 6'd0; end
  end

  initial begin
    sk_cnt = 11'd0; skp_pend = 1'b0; tx_par = 1'b0; n_skp = 16'd0; n_skp25 = 16'd0; n_skp50 = 16'd0; sk_n8 = 11'd0;
    reset_n = 1'b0; tx_data = 32'h0; tx_data_k = 4'h0; tx_data_valid = 1'b1; tx_elec_idle = 1'b1; tx_detect_rx = 1'b0; power_down = 4'd2; rate = 4'd0;
    rx_standby = 1'b1; tx_start_block = 1'b0; tx_sync_header = 4'd0; done = 1'b0; l0_seen = 1'b0; final_rate = 8'd0;
    ps = P_RSTA; ls = L_POLLA; cnt = 16'd0; cur_rate = 4'd0; new_rate = 4'd0; ps_prev = 1'b1; cad = 5'd0; strobe_n = (PCLK_MHZ >= 1000) ? 5'd16 : 5'd8;
    u_kind = U_EI; u_w = 2'd0; u_ts2 = 1'b0; u_link = PADB; u_lane = PADB; u_rate_id = 8'h0e; u_s6 = 8'h4a; u_s7 = 8'h0; u_s8 = 8'h0; u_s9 = 8'h0;
    tx_scr = 16'hffff; tx_lfsr = LFSR_SEED; rx_lfsr = LFSR_SEED; wsg = 16'd0; in_stream = 1'b0; ts_since_eieos = 8'd0; eieos_burst = 2'd0; rlock2_ts = 4'd0;
    r_w = 3'd0; r_open = 1'b0; r_kind = 3'd0; rx_sync = 1'b0;
    s_ts = 2'd0; s_eios = 2'd0; s_idle = 2'd0; s_eieos = 2'd0; s_sds = 2'd0; c_ts = 2'd0; c_eios = 2'd0; c_idle = 2'd0; c_eieos = 2'd0; c_sds = 2'd0; e_ts2 = 1'b0; e_link = 8'h0; e_lane = 8'h0; e_rid = 8'h0; e_b6 = 8'h0; e_b7 = 8'h0; e_b8 = 8'h0; e_b9 = 8'h0;
    run = 8'd0; run2 = 8'd0; tx_cnt = 16'd0; sent_after = 16'd0; idle_rx = 16'd0; idle_tx = 16'd0; units = 16'd0; first_rx = 1'b0; directed = 1'b0; quiet_seen = 1'b0;
    sp = 4'd0; sp_cnt = 16'd0; rate_pend = 1'b0; g8 = 1'b0; g8n = 1'b0; ls_q = 5'd0;
    tx_preset = 4'd4; req_preset = 4'd7; tx_pre = 6'd0; tx_cur = 6'd0; tx_post = 6'd0; refl_use = 1'b0; refl_rej = 1'b0; refl_valid = 1'b0; req_n = 2'd0; eq3_sub = 1'b0; fom_a = 8'd0; refl_preset = 4'd4;
    refl_pre = 6'd0; refl_cur = 6'd0; refl_post = 6'd0; last_key = 23'h7fffff; applied_key = 23'h0; key_run = 8'd0; applied_any = 1'b0; req_since = 16'd0; eq_units = 16'd0; ec_send = 2'd0;
  end
endmodule
