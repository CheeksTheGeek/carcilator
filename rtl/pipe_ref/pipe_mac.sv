// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pipe_mac: a minimal PIPE MAC written in SystemVerilog for the PIPE shell's end-to-end test (docs/ref/pipe, Intel PIPE Rev 7.1).
// NL lanes (1, 4 or 8), PCLK 500 MHz, PCIe mode, original PIPE architecture (8b/10b), PCLK as PHY input or output. The MAC works on one
// row of NL symbols (one per lane) per symbol time; WSYM = 2 or 4 only changes what it tells the PHY (the Width encoding) and aligns the
// electrical idle ordered set to a word boundary (PIPE 8.19); a width adapter per lane (pipe_width_adapter.sv) packs / unpacks the
// symbols into 16 / 32-bit words.
//
//   * reset, receiver detect, power-up (Rev 7.1 sections 8.2, 8.3.1, 8.7),
//   * the LTSSM of the PCIe Base Specification as a downstream port: Polling.Active/Configuration, Configuration (link number 0, lane
//     numbers 0..NL-1), Config.Idle, L0; Recovery with a speed change to 5.0 GT/s when the link partner asks, through the PIPE rate
//     change (TxElecIdle + RxStandby, Rate, PhyStatus, section 8.4.1) with the PclkChangeOk/PclkChangeAck handshake,
//   * lane striping of packets (STP / SDP on lane 0, PAD up to the end of the row) and replication of the ordered sets, with the
//     scrambler (PIPE puts it in the MAC; one key per row, all lanes), SKP ordered sets, TLP / DLLP framing with LCRC and DLLP CRC,
//   * the lane-to-lane de-skew of section 10: a FIFO per lane, rows formed when every lane has a symbol, COM of every lane in one row
//     (a lane with COM waits for the others; symbols before COM on the others are dropped), the SKPs of an ordered set after the first
//     dropped (one lane's elastic buffer may have added or removed one),
//   * RxPolarity: a lane whose training sequences arrive inverted (D21.5 / D26.5 for D10.2 / D5.2) is fixed through that lane's own
//     message bus (write_committed register 3h, bit 1),
//   * the data link layer: InitFC1/InitFC2 for P/NP/Cpl, Ack, one memory write and one memory read with its completion,
//   * a message-bus exercise (write TxDeemph, read it back, broadcast to every lane).
//
// TxDataValid cadence: 2.5 GT/s = 1 in 2 PCLKs, 5.0 GT/s = every PCLK (Rev 7.1 Table 3-1 rows 500 MHz x 8 bit).
// `fault` selects a deliberate PIPE violation for the checker's fault runs (0 = none, see the list at the bottom); `fault_lane` picks the
// lane whose pins show it (255: every lane). The MAC's own state machine is never disturbed: the fault is on the pins of that lane only.
module pipe_mac #(parameter MAX_RATE = 1, parameter WSYM = 1, parameter NL = 1, parameter SKP_INT = 1180)
(
  input                pclk,
  output reg           reset_n,
  output reg [8*NL-1:0] tx_data,
  output reg [NL-1:0]  tx_data_k,
  output reg [NL-1:0]  tx_data_valid,
  output reg [NL-1:0]  tx_elec_idle,
  output reg [NL-1:0]  tx_detect_rx,
  output reg [NL-1:0]  tx_compliance,
  output reg [4*NL-1:0] power_down,
  output reg [4*NL-1:0] rate,
  output reg [3*NL-1:0] width,
  output     [5*NL-1:0] pclk_rate,
  output reg [NL-1:0]  rx_standby,
  output     [NL-1:0]  rx_termination,
  output reg [8*NL-1:0] m2p_message_bus,
  output reg [NL-1:0]  pclk_change_ack,
  input      [8*NL-1:0] rx_data,
  input      [NL-1:0]  rx_data_k,
  input      [NL-1:0]  rx_valid,
  input      [NL-1:0]  rx_data_valid,
  input      [3*NL-1:0] rx_status,
  input      [NL-1:0]  rx_elec_idle,
  input      [NL-1:0]  phy_status,
  input      [NL-1:0]  rx_standby_status,
  input      [8*NL-1:0] p2m_message_bus,
  input      [NL-1:0]  pclk_change_ok,
  input      [7:0]     fault,
  input      [7:0]     fault_lane,
  input                cfg_loopback,         // enter loopback (Rev 7.1 8.16) once the data link is up, leave it with a SKP ordered set
  output reg           done,
  output reg           l0_seen,
  output reg [7:0]     final_rate,
  output reg           mb_ok,
  output reg [31:0]    stat_drops,           // symbols dropped by the de-skew stage to bring the COMs of all lanes into one row
  output reg [8*NL-1:0] stat_depth,          // per lane: symbols queued behind its COM when the lanes first aligned (the skew it absorbed)
  output reg [NL-1:0]  pol_written           // lanes the MAC wrote RxPolarity on
);
  assign pclk_rate = {NL{5'd3}};             // 500 MHz
  assign rx_termination = {NL{1'b1}};

  // ------------------------------------------------------------------ constants
  localparam [7:0] K_COM = 8'hbc, K_STP = 8'hfb, K_SDP = 8'h5c, K_END = 8'hfd, K_PAD = 8'hf7, K_SKP = 8'h1c, K_IDL = 8'h7c;
  localparam [7:0] TS1 = 8'h4a, TS2 = 8'h45;
  localparam [4:0] S_RSTA = 0, S_RSTW = 1, S_QUIET = 2, S_DETA = 3, S_PWRUP = 4, S_POLLA = 5, S_POLLC = 6, S_LWS = 7, S_LWA = 8,
                   S_CCOMP = 9, S_CIDLE = 10, S_L0 = 11, S_RLOCK = 12, S_RCFG = 13, S_RSPD = 14, S_RIDLE = 15;
  localparam [2:0] U_NONE = 0, U_TS = 1, U_SKP = 2, U_EIOS = 3, U_IDLE = 4, U_PKT = 5;
  localparam [4:0] MAX_SKEW = 5'd12;          // symbols a lane's COM may wait for the others (the Rust RefMac's value)

  function [7:0] bitrev8(input [7:0] d);
    integer i;
    begin
      for (i = 0; i < 8; i = i + 1) bitrev8[i] = d[7 - i];
    end
  endfunction

  function [31:0] crc32b(input [31:0] c, input [7:0] d);
    integer i;
    reg [31:0] x;
    reg fb;
    begin
      x = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = x[31] ^ d[i];
        x = {x[30:0], 1'b0} ^ (fb ? 32'h04c11db7 : 32'h0);
      end
      crc32b = x;
    end
  endfunction

  function [15:0] crc16b(input [15:0] c, input [7:0] d);
    integer i;
    reg [15:0] x;
    reg fb;
    begin
      x = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = x[15] ^ d[i];
        x = {x[14:0], 1'b0} ^ (fb ? 16'h100b : 16'h0);
      end
      crc16b = x;
    end
  endfunction

  // the scrambler of Gen1/Gen2 (G(X) = X^16 + X^5 + X^4 + X^3 + 1, seed FFFF; COM resets it, SKP does not advance it)
  function [15:0] scr_next(input [15:0] l);
    reg [15:0] n;
    begin
      n = {l[7:0], l[15:8]};
      n = n ^ ({l[15:8], 8'h0} >> 5) ^ ({l[15:8], 8'h0} >> 4) ^ ({l[15:8], 8'h0} >> 3);
      scr_next = n;
    end
  endfunction

  // ------------------------------------------------------------------ state
  reg [4:0]  st;
  reg [15:0] cnt, waitc, cad;
  reg [31:0] qlong;   // fault 30: PCLKs spent in Detect.Quiet
  reg [31:0] plong;   // fault 31: PCLKs spent in Polling.Active
  reg [2:0]  sub;
  reg        rate_cur;                   // 0 = 2.5 GT/s, 1 = 5.0 GT/s
  reg        ps_prev;
  // shadows of the outputs (blocking updates inside the block, driven out at its end); s_* is what the MAC means, f_* what the pins of
  // the fault lane show (equal unless a fault is active)
  reg        s_reset, s_idle, s_detect, s_standby, s_comp, s_valid;
  reg        f_idle, f_detect, f_comp, f_valid;
  reg [3:0]  s_power, s_rate, f_power, f_rate;
  reg [2:0]  f_width;
  // transmit unit generator
  reg [2:0]  u_kind;
  reg [5:0]  u_idx, u_len;
  reg [7:0]  u_id;
  reg        u_link_pad, u_lane_pad, u_speed;
  reg [15:0] tx_lfsr, rx_lfsr;
  reg [1:0]  sympos;                     // symbols produced since Reset# was released, modulo 4 (the adapter's word position)
  reg        eios_pend;                  // an electrical idle ordered set waits for a word boundary
  // packets to send
  reg [7:0]  pb [0:31];
  reg [5:0]  pb_len;
  reg        pb_tlp;
  reg [31:0] txcrc32;
  reg [15:0] txcrc16;
  // training bookkeeping (per lane where the lanes differ)
  reg [15:0] tcnt1 [0:NL-1];
  reg [15:0] tcnt2 [0:NL-1];
  reg [15:0] sent_ts, idle_rx, idle_tx;
  reg        first_rx_ts2, speed_change, peer_speed, l0_ts1;
  reg [3:0]  new_rate;
  // receive: per-lane ordered-set / training-sequence tracking
  reg        r_prev_com [0:NL-1];
  reg        r_ts_on [0:NL-1];
  reg        r_os_on [0:NL-1];
  reg [4:0]  r_ts_idx [0:NL-1];
  reg [7:0]  r_link [0:NL-1];
  reg [7:0]  r_lane [0:NL-1];
  reg [7:0]  r_rate [0:NL-1];
  reg [7:0]  r_id [0:NL-1];
  reg [1:0]  r_os_left [0:NL-1];
  reg        pol_seen [0:NL-1];
  reg [1:0]  pol_state [0:NL-1];         // 0 idle, 1 write sent (waiting for the ack), 2 done
  reg [1:0]  pol_idx [0:NL-1];
  reg        rp_active, rp_tlp;
  reg [7:0]  rb [0:47];
  reg [5:0]  rb_len;
  reg [31:0] rxcrc32;
  reg [15:0] rxcrc16;
  reg        ack_pend;
  reg [11:0] ack_seq;
  // de-skew stage: a 16-symbol FIFO per lane ({k, data})
  reg [8:0]  lq [0:NL*16-1];
  reg [3:0]  lq_rp [0:NL-1];
  reg [3:0]  lq_wp [0:NL-1];
  reg [4:0]  lq_cnt [0:NL-1];
  reg        drop_skp [0:NL-1];
  reg [8:0]  prev_sym [0:NL-1];
  reg [7:0]  row_d [0:NL-1];
  reg        row_k [0:NL-1];
  reg        row_v, aligned_once;
  reg [1:0]  lb_state;
  reg [15:0] lb_wait;
  // data link layer
  reg [2:0]  fc1_rx, fc2_rx;
  reg [3:0]  fc_sent1, fc_sent2;
  reg        dll_active;
  reg [11:0] next_seq;
  reg [15:0] skp_timer, mem_wait;
  reg [2:0]  mem_state;
  reg        ack_seen, cpl_seen;
  reg [31:0] cpl_data;
  // message bus
  reg [7:0]  mb_buf [0:15];
  reg [4:0]  mb_len, mb_pos;
  reg [2:0]  mb_state;
  reg        mb_ack, mb_cpl;
  reg [7:0]  mb_cpl_data;
  reg [1:0]  mb_dl_left [0:NL-1];
  reg [3:0]  mb_dl_cmd [0:NL-1];
  reg        mb_ack_l [0:NL-1];
  reg        mb_cpl_l [0:NL-1];
  reg [15:0] cycle;
  reg        prev_idle;
  integer    i, ln, jj, ii;
  reg        strobe, ps_edge, sending;
  reg [7:0]  key, d, bcast;
  reg [7:0]  pb8;
  reg        arr_ok, any_drop, all_ne, hit_l, det_all;
  integer    ncom;
  reg        a_t2_8, a_t1_2, a_ts8;
  reg [7:0]  cur_b [0:NL-1];
  reg        cur_k [0:NL-1];
  reg        cur_scr [0:NL-1];
  reg [7:0]  b_out;
  reg        k_out, scr_out;

  initial begin
    reset_n = 1'b0; tx_data = 0; tx_data_k = 0; tx_data_valid = {NL{1'b1}}; tx_elec_idle = {NL{1'b1}}; tx_detect_rx = 0;
    tx_compliance = 0; power_down = {NL{4'd2}}; rate = 0; width = 0; rx_standby = {NL{1'b1}}; m2p_message_bus = 0; pclk_change_ack = 0;
    done = 1'b0; l0_seen = 1'b0; final_rate = 8'h0; mb_ok = 1'b0; stat_drops = 0; stat_depth = 0; pol_written = 0;
    st = S_RSTA; cnt = 0; qlong = 0; plong = 0; waitc = 0; cad = 0; sub = 0; rate_cur = 0; ps_prev = 0;
    s_reset = 0; s_idle = 1; s_detect = 0; s_standby = 1; s_comp = 0; s_valid = 1; s_power = 4'd2; s_rate = 0;
    f_idle = 1; f_detect = 0; f_comp = 0; f_valid = 1; f_power = 4'd2; f_rate = 0; f_width = 0;
    u_kind = U_NONE; u_idx = 0; u_len = 0; u_id = 0; u_link_pad = 1; u_lane_pad = 1; u_speed = 0;
    sympos = 0; eios_pend = 0;
    tx_lfsr = 16'hffff; rx_lfsr = 16'hffff; pb_len = 0; pb_tlp = 0; txcrc32 = 0; txcrc16 = 0;
    sent_ts = 0; idle_rx = 0; idle_tx = 0; first_rx_ts2 = 0; speed_change = 0; peer_speed = 0; l0_ts1 = 0;
    new_rate = 0; rp_active = 0; rp_tlp = 0; rb_len = 0; rxcrc32 = 0; rxcrc16 = 0; ack_pend = 0; ack_seq = 0;
    fc1_rx = 0; fc2_rx = 0; fc_sent1 = 0; fc_sent2 = 0; dll_active = 0; next_seq = 0; skp_timer = 0; mem_wait = 0; mem_state = 0;
    ack_seen = 0; cpl_seen = 0; cpl_data = 0; mb_len = 0; mb_pos = 0; mb_state = 0; mb_ack = 0; mb_cpl = 0; mb_cpl_data = 0;
    cycle = 0; prev_idle = 1; row_v = 0; aligned_once = 0; bcast = 0; lb_state = 0; lb_wait = 0;
    for (i = 0; i < NL; i = i + 1) begin
      tcnt1[i] = 0; tcnt2[i] = 0; r_prev_com[i] = 0; r_ts_on[i] = 0; r_os_on[i] = 0; r_ts_idx[i] = 0; r_link[i] = 0; r_lane[i] = 0;
      r_rate[i] = 0; r_id[i] = 0; r_os_left[i] = 0; pol_seen[i] = 0; pol_state[i] = 0; pol_idx[i] = 0;
      lq_rp[i] = 0; lq_wp[i] = 0; lq_cnt[i] = 0; drop_skp[i] = 0; prev_sym[i] = 0; row_d[i] = 0; row_k[i] = 0;
      cur_b[i] = 0; cur_k[i] = 0; cur_scr[i] = 0; mb_dl_left[i] = 0; mb_dl_cmd[i] = 0; mb_ack_l[i] = 0; mb_cpl_l[i] = 0;
    end
    for (i = 0; i < NL * 16; i = i + 1) lq[i] = 0;
    for (i = 0; i < 32; i = i + 1) pb[i] = 8'h0;
    for (i = 0; i < 48; i = i + 1) rb[i] = 8'h0;
    for (i = 0; i < 16; i = i + 1) mb_buf[i] = 8'h0;
  end

  // legitimate writes of the control shadows move the fault copy along; fault writes touch f_* only
  task w_idle(input v);    begin s_idle = v;    f_idle = v;    end endtask
  task w_detect(input v);  begin s_detect = v;  f_detect = v;  end endtask
  task w_comp(input v);    begin s_comp = v;    f_comp = v;    end endtask
  task w_power(input [3:0] v); begin s_power = v; f_power = v; end endtask
  task w_rate(input [3:0] v);  begin s_rate = v;  f_rate = v;  end endtask

  task goto_state(input [4:0] n);
    begin
      st = n; cnt = 0; sent_ts = 0; first_rx_ts2 = 0; idle_rx = 0; idle_tx = 0; sub = 0; waitc = 0;
      for (ii = 0; ii < NL; ii = ii + 1) begin tcnt1[ii] = 0; tcnt2[ii] = 0; end
    end
  endtask

  // a packet in pb[0..pb_len-1] (seq + TLP, or the 4 DLLP bytes) is sent framed, with its CRC
  task send_pkt(input is_tlp);
    begin
      pb_tlp = is_tlp;
      u_kind = U_PKT; u_idx = 0;
      u_len = 1 + pb_len + (is_tlp ? 4 : 2) + 1;   // STP/SDP + bytes + CRC + END
      txcrc32 = 32'hffffffff; txcrc16 = 16'hffff;
    end
  endtask

  task send_dllp(input [7:0] b0, input [7:0] b1, input [7:0] b2, input [7:0] b3);
    begin
      pb[0] = b0; pb[1] = b1; pb[2] = b2; pb[3] = b3; pb_len = 4; send_pkt(1'b0);
    end
  endtask

  task send_initfc(input [7:0] ty);
    begin
      // 32 header credits (HdrFC 32), 256 data credits (DataFC 256)
      send_dllp(ty, 8'h08, 8'h01, 8'h00);
    end
  endtask

  task mb_put(input [7:0] b);
    begin
      mb_buf[mb_len] = b; mb_len = mb_len + 1;
    end
  endtask

  // choose the next transmit unit for the current state (the Rust reference MAC's refill)
  task pick_unit;
    begin
      u_idx = 0;
      case (st)
        S_POLLA: begin u_kind = U_TS; u_len = 16; u_id = TS1; u_link_pad = 1; u_lane_pad = 1; u_speed = 0; sent_ts = sent_ts + 1; end
        S_POLLC: begin u_kind = U_TS; u_len = 16; u_id = TS2; u_link_pad = 1; u_lane_pad = 1; u_speed = 0;
                       if (first_rx_ts2) sent_ts = sent_ts + 1; end
        S_LWS:   begin u_kind = U_TS; u_len = 16; u_id = TS1; u_link_pad = 0; u_lane_pad = 1; u_speed = 0; end
        S_LWA:   begin u_kind = U_TS; u_len = 16; u_id = TS1; u_link_pad = 0; u_lane_pad = 0; u_speed = 0; end
        S_CCOMP: begin u_kind = U_TS; u_len = 16; u_id = TS2; u_link_pad = 0; u_lane_pad = 0; u_speed = 0;
                       if (first_rx_ts2) sent_ts = sent_ts + 1; end
        S_RLOCK: begin u_kind = U_TS; u_len = 16; u_id = TS1; u_link_pad = 0; u_lane_pad = 0; u_speed = speed_change; end
        S_RCFG:  begin u_kind = U_TS; u_len = 16; u_id = TS2; u_link_pad = 0; u_lane_pad = 0; u_speed = speed_change;
                       if (first_rx_ts2) sent_ts = sent_ts + 1; end
        S_CIDLE, S_RIDLE: begin u_kind = U_IDLE; u_len = 1; idle_tx = idle_tx + 1; end
        S_L0: begin
          if (ack_pend) begin
            ack_pend = 0;
            send_dllp(8'h00, 8'h00, {4'h0, ack_seq[11:8]}, ack_seq[7:0]);
          end else if (skp_timer >= SKP_INT) begin
            skp_timer = 0; u_kind = U_SKP; u_len = 4;
          end else if (!dll_active) begin
            if (fc1_rx == 3'b111 && fc_sent1 >= 3 && fc2_rx != 3'b111) begin
              send_initfc(8'hc0 + 8'h10 * (fc_sent2 % 3)); fc_sent2 = fc_sent2 + 1;
            end else if (fc1_rx == 3'b111 && fc2_rx == 3'b111 && fc_sent2 >= 3) begin
              dll_active = 1; u_kind = U_IDLE; u_len = 1;
            end else begin
              send_initfc(8'h40 + 8'h10 * (fc_sent1 % 3)); fc_sent1 = fc_sent1 + 1;
            end
          end else if (mem_state == 0 && mem_wait > 40 && (MAX_RATE == 0 || rate_cur) && (!cfg_loopback || lb_state == 2)) begin
            // MWr 1 DW to 0x100: seq, header (fmt/type 40h, length 1, requester 0001, tag 0, BE 0f, address), data deadbeef
            pb[0] = {4'h0, next_seq[11:8]}; pb[1] = next_seq[7:0];
            pb[2] = 8'h40; pb[3] = 0; pb[4] = 0; pb[5] = 1; pb[6] = 0; pb[7] = 1; pb[8] = 0; pb[9] = 8'h0f;
            pb[10] = 0; pb[11] = 0; pb[12] = 8'h01; pb[13] = 0; pb[14] = 8'hde; pb[15] = 8'had; pb[16] = 8'hbe; pb[17] = 8'hef;
            pb_len = 18; next_seq = next_seq + 1; send_pkt(1'b1); mem_state = 1; mem_wait = 0;
          end else if (mem_state == 1 && ack_seen && mem_wait > 40) begin
            pb[0] = {4'h0, next_seq[11:8]}; pb[1] = next_seq[7:0];
            pb[2] = 8'h00; pb[3] = 0; pb[4] = 0; pb[5] = 1; pb[6] = 0; pb[7] = 1; pb[8] = 5; pb[9] = 8'h0f;
            pb[10] = 0; pb[11] = 0; pb[12] = 8'h01; pb[13] = 0;
            pb_len = 14; next_seq = next_seq + 1; send_pkt(1'b1); mem_state = 2; mem_wait = 0;
          end else if (mem_state == 2 && cpl_seen) begin
            mem_state = 3;
            u_kind = U_IDLE; u_len = 1;
            if (cpl_data == 32'hdeadbeef) done = 1'b1;
          end else begin
            if (dll_active && mem_state != 3) mem_wait = mem_wait + 1;
            u_kind = U_IDLE; u_len = 1;
          end
        end
        default: begin u_kind = U_NONE; u_len = 0; end
      endcase
    end
  endtask

  // the symbol at position j of the framed packet in pb (STP/SDP, bytes, CRC, END), into b_out / k_out / scr_out; the CRC state advances in
  // position order, so the lanes of a row are asked in lane order
  task pkt_sym(input [5:0] j);
    begin
      b_out = 8'h00; k_out = 1'b0; scr_out = 1'b0;
      if (j >= u_len) begin
        b_out = K_PAD; k_out = 1;
      end else if (j == 0) begin
        b_out = pb_tlp ? K_STP : K_SDP; k_out = 1;
      end else if (j <= pb_len) begin
        b_out = pb[j - 1]; scr_out = 1;
        if (pb_tlp) txcrc32 = crc32b(txcrc32, b_out); else txcrc16 = crc16b(txcrc16, b_out);
      end else if (j < u_len - 1) begin
        scr_out = 1;
        if (pb_tlp) begin
          case (j - pb_len)
            1: b_out = bitrev8(txcrc32[31:24]) ^ 8'hff;
            2: b_out = bitrev8(txcrc32[23:16]) ^ 8'hff;
            3: b_out = bitrev8(txcrc32[15:8]) ^ 8'hff;
            default: b_out = bitrev8(txcrc32[7:0]) ^ 8'hff;
          endcase
        end else begin
          b_out = (j - pb_len == 1) ? (bitrev8(txcrc16[15:8]) ^ 8'hff) : (bitrev8(txcrc16[7:0]) ^ 8'hff);
        end
      end else begin b_out = K_END; k_out = 1; end
    end
  endtask

  // a training sequence of lane `l` just completed (id in r_id): the counters of the state it belongs to
  task ts_count(input integer l);
    begin
      case (st)
        S_POLLA: begin if (r_link[l] == 8'hff && r_lane[l] == 8'hff) begin if (r_id[l] == TS1) tcnt1[l] = tcnt1[l] + 1; else tcnt2[l] = tcnt2[l] + 1; end end
        S_POLLC: if (r_id[l] == TS2 && r_link[l] == 8'hff && r_lane[l] == 8'hff) tcnt2[l] = tcnt2[l] + 1;
        S_LWS:   if (r_id[l] == TS1 && r_link[l] == 0 && r_lane[l] == 8'hff) tcnt1[l] = tcnt1[l] + 1; else if (r_id[l] == TS1) tcnt1[l] = 0;
        S_LWA:   if (r_id[l] == TS1 && r_link[l] == 0 && r_lane[l] == l[7:0]) tcnt1[l] = tcnt1[l] + 1; else if (r_id[l] == TS1) tcnt1[l] = 0;
        S_CCOMP: if (r_id[l] == TS2 && r_link[l] == 0 && r_lane[l] == l[7:0]) tcnt2[l] = tcnt2[l] + 1; else if (r_id[l] == TS2) tcnt2[l] = 0;
        // Recovery.RcvrLock leaves on eight consecutive TS1 or TS2
        S_RLOCK: begin
          if ((r_id[l] == TS1 || r_id[l] == TS2) && r_link[l] == 0 && r_lane[l] == l[7:0]) begin
            if (r_id[l] == TS1) tcnt1[l] = tcnt1[l] + 1; else tcnt2[l] = tcnt2[l] + 1;
          end else if (r_id[l] == TS1) tcnt1[l] = 0;
        end
        S_RCFG:  if (r_id[l] == TS2 && r_link[l] == 0 && r_lane[l] == l[7:0]) tcnt2[l] = tcnt2[l] + 1; else if (r_id[l] == TS2) tcnt2[l] = 0;
        default: ;
      endcase
    end
  endtask

  // one received symbol of lane `l` of the current row: ordered-set / training-sequence tracking, then the packet parser (lane order)
  task rx_sym(input integer l, input [7:0] dd, input kk);
    begin
      d = dd;
      if (kk && dd == K_COM) begin
        r_prev_com[l] = 1; r_ts_on[l] = 0; r_os_on[l] = 0; r_os_left[l] = 0;
      end else if (r_prev_com[l]) begin
        r_prev_com[l] = 0;
        if (!kk || dd == K_PAD) begin r_ts_on[l] = 1; r_ts_idx[l] = 0; end
        else if (dd != K_SKP) begin r_os_on[l] = 1; r_os_left[l] = 2; end    // a SKP ordered set reaches here as COM, SKP
      end else if (r_os_on[l]) begin
        if (r_os_left[l] != 0) r_os_left[l] = r_os_left[l] - 1;
        if (r_os_left[l] == 0) r_os_on[l] = 0;
      end
      if (r_ts_on[l] && !(kk && dd == K_COM)) begin
        // training sequence symbols (not scrambled): index 0 = link, 1 = lane, 3 = rate, 14 = identifier
        case (r_ts_idx[l])
          0: r_link[l] = kk ? 8'hff : dd;
          1: r_lane[l] = kk ? 8'hff : dd;
          3: r_rate[l] = dd;
          14: r_id[l] = dd;
          default: ;
        endcase
        if (r_ts_idx[l] == 14) begin
          r_ts_on[l] = 0;
          if (r_id[l] == TS1 || r_id[l] == TS2) begin
            if (st == S_L0 && r_id[l] == TS1) l0_ts1 = 1;
            if (r_id[l] == TS2 && (st == S_POLLC || st == S_CCOMP || st == S_RCFG)) first_rx_ts2 = 1;
            if (r_rate[l][7] && (st == S_RLOCK || st == S_RCFG)) peer_speed = 1;
            ts_count(l);
          end else if (r_id[l] == 8'hb5 || r_id[l] == 8'hba) begin
            pol_seen[l] = 1;                  // every bit of the identifier inverted: this lane's pair is swapped
          end
        end else r_ts_idx[l] = r_ts_idx[l] + 1;
      end else if (!(kk && dd == K_COM)) begin
        // data symbols are descrambled; K symbols are not
        if (!kk) d = dd ^ key;
        if (kk) begin
          if (dd == K_STP) begin rp_active = 1; rp_tlp = 1; rb_len = 0; end
          else if (dd == K_SDP) begin rp_active = 1; rp_tlp = 0; rb_len = 0; end
          else if (dd == K_END && rp_active) begin
            rp_active = 0;
`ifdef PIPE_DEBUG
            $display("MAC rx pkt tlp=%0d len=%0d: %02x %02x %02x %02x %02x %02x", rp_tlp, rb_len, rb[0], rb[1], rb[2], rb[3], rb[4], rb[5]);
`endif
            if (!rp_tlp) begin
              if (rb_len == 6) begin
                rxcrc16 = 16'hffff;
                for (jj = 0; jj < 4; jj = jj + 1) rxcrc16 = crc16b(rxcrc16, rb[jj]);
                if (((bitrev8(rxcrc16[15:8]) ^ 8'hff) == rb[4]) && ((bitrev8(rxcrc16[7:0]) ^ 8'hff) == rb[5])) begin
                  if (rb[0] == 8'h40) fc1_rx[0] = 1; else if (rb[0] == 8'h50) fc1_rx[1] = 1; else if (rb[0] == 8'h60) fc1_rx[2] = 1;
                  else if (rb[0] == 8'hc0) fc2_rx[0] = 1; else if (rb[0] == 8'hd0) fc2_rx[1] = 1; else if (rb[0] == 8'he0) fc2_rx[2] = 1;
                  else if (rb[0] == 8'h00) ack_seen = 1;
                end
              end
            end else if (rb_len >= 18) begin
              rxcrc32 = 32'hffffffff;
              for (jj = 0; jj < 44; jj = jj + 1) if (jj < rb_len - 4) rxcrc32 = crc32b(rxcrc32, rb[jj]);
              if ({bitrev8(rxcrc32[31:24]) ^ 8'hff, bitrev8(rxcrc32[23:16]) ^ 8'hff, bitrev8(rxcrc32[15:8]) ^ 8'hff, bitrev8(rxcrc32[7:0]) ^ 8'hff}
                  == {rb[rb_len - 4], rb[rb_len - 3], rb[rb_len - 2], rb[rb_len - 1]}) begin
                ack_pend = 1; ack_seq = {rb[0][3:0], rb[1]};
                if (rb[2] == 8'h4a) begin cpl_seen = 1; cpl_data = {rb[rb_len - 8], rb[rb_len - 7], rb[rb_len - 6], rb[rb_len - 5]}; end
              end
            end
          end else if (dd == 8'hfe) rp_active = 0;   // EDB
        end else if (rp_active) begin
          if (rb_len < 47) begin rb[rb_len] = d; rb_len = rb_len + 1; end
        end else if (d == 8'h00 && l == 0) idle_rx = idle_rx + 1;
      end
    end
  endtask

  // ------------------------------------------------------------------ the clocked block
  always @(posedge pclk) begin
    cycle = cycle + 1;
    ps_edge = phy_status[0] & ~ps_prev;
    ps_prev = phy_status[0];
    strobe = rate_cur ? 1'b1 : ~cad[0];
    cad = cad + 1;
    w_comp(1'b0);

    // ---- message bus from the PHY, every lane (decode write_ack 5, read completion 4): the exercise goes on when ALL lanes answered
    for (ln = 0; ln < NL; ln = ln + 1) begin
      pb8 = p2m_message_bus[8 * ln +: 8];
      if (mb_dl_left[ln] != 0) begin
        mb_dl_left[ln] = mb_dl_left[ln] - 1;
        if (mb_dl_cmd[ln] == 4'h4 && mb_dl_left[ln] == 0) begin mb_cpl_l[ln] = 1; if (ln == 0) mb_cpl_data = pb8; end
      end else if (pb8 != 8'h0) begin
        if (pb8[7:4] == 4'h5) mb_ack_l[ln] = 1;
        else if (pb8[7:4] == 4'h4) begin mb_dl_cmd[ln] = 4'h4; mb_dl_left[ln] = 1; end
        else if (pb8[7:4] == 4'h1 || pb8[7:4] == 4'h2) begin mb_dl_cmd[ln] = pb8[7:4]; mb_dl_left[ln] = 2; end
        else if (pb8[7:4] == 4'h3) begin mb_dl_cmd[ln] = 4'h3; mb_dl_left[ln] = 1; end
      end
    end
    mb_ack = 1; mb_cpl = 1;
    for (ln = 0; ln < NL; ln = ln + 1) begin
      if (!mb_ack_l[ln]) mb_ack = 0;
      if (!mb_cpl_l[ln]) mb_cpl = 0;
    end
    // ---- message-bus exercise (in the Polling states), broadcast to every lane
    if (st == S_POLLA || st == S_POLLC) begin
      case (mb_state)
        0: begin   // write_uncommitted TxDeemph[11:6], write_committed TxDeemph[5:0] = 0x15
          mb_len = 0; mb_pos = 0;
          mb_put(8'h14); mb_put(8'h03); mb_put(8'h2a);
          mb_put(8'h24); mb_put(8'h02); mb_put(8'h15);
          mb_state = 1;
        end
        1: if (mb_ack && mb_pos == mb_len) begin mb_len = 0; mb_pos = 0; mb_put(8'h34); mb_put(8'h02); mb_state = 2; end
        2: if (mb_cpl && mb_pos == mb_len) begin mb_ok = (mb_cpl_data == 8'h15); mb_state = 3; end
        default: ;
      endcase
    end
    if (mb_pos < mb_len) begin
      bcast = mb_buf[mb_pos]; mb_pos = mb_pos + 1;
    end else bcast = 8'h00;
    // ---- RxPolarity through each lane's own message bus (once the common exercise is over): write_committed 3h, data 02
    for (ln = 0; ln < NL; ln = ln + 1) begin
      pb8 = p2m_message_bus[8 * ln +: 8];
      if (pb8[7:4] == 4'h5 && pol_state[ln] == 1 && pol_idx[ln] == 3) begin pol_state[ln] = 2; pol_written[ln] <= 1'b1; end
      if (pol_seen[ln] && pol_state[ln] == 0 && mb_state >= 3 && mb_pos == mb_len && (st == S_POLLA || st == S_POLLC)) begin
        pol_state[ln] = 1; pol_idx[ln] = 0;
      end
      if (pol_state[ln] == 1 && pol_idx[ln] < 3) begin
        m2p_message_bus[8 * ln +: 8] <= (pol_idx[ln] == 0) ? 8'h20 : (pol_idx[ln] == 1) ? 8'h03 : 8'h02;
        pol_idx[ln] = pol_idx[ln] + 1;
      end else m2p_message_bus[8 * ln +: 8] <= bcast;
    end

    // ---- receive: the symbols the lanes deliver (every PCLK at 5.0 GT/s, RxDataValid at 2.5 GT/s) go into the de-skew FIFOs
    for (ln = 0; ln < NL; ln = ln + 1) begin
      arr_ok = rx_valid[ln] & (rate_cur | rx_data_valid[ln]);
      if (arr_ok && lq_cnt[ln] < 16) begin
        lq[ln * 16 + lq_wp[ln]] = {rx_data_k[ln], rx_data[8 * ln +: 8]};
        lq_wp[ln] = lq_wp[ln] + 1; lq_cnt[ln] = lq_cnt[ln] + 1;
      end
    end
    // the de-skew stage: one action per PCLK (drop an extra SKP, drop symbols until the COMs meet, or form a row)
    row_v = 0;
    any_drop = 0; all_ne = 1; ncom = 0;
    for (ln = 0; ln < NL; ln = ln + 1) begin
      if (lq_cnt[ln] == 0) all_ne = 0;
      else begin
        if (drop_skp[ln]) begin
          if (lq[ln * 16 + lq_rp[ln]] == {1'b1, K_SKP}) begin
            lq_rp[ln] = lq_rp[ln] + 1; lq_cnt[ln] = lq_cnt[ln] - 1; any_drop = 1;
          end else drop_skp[ln] = 0;
        end
      end
    end
    if (all_ne && !any_drop) begin
      for (ln = 0; ln < NL; ln = ln + 1) if (lq_cnt[ln] != 0 && lq[ln * 16 + lq_rp[ln]] == {1'b1, K_COM}) ncom = ncom + 1;
      if (ncom != 0 && ncom != NL) begin
        // COM on some lanes only: the others are behind (their symbols before COM belong to no row); a COM that waited longer than
        // the skew the MAC accepts is stale
        for (ln = 0; ln < NL; ln = ln + 1) begin
          if (lq[ln * 16 + lq_rp[ln]] != {1'b1, K_COM} || lq_cnt[ln] > MAX_SKEW) begin
            lq_rp[ln] = lq_rp[ln] + 1; lq_cnt[ln] = lq_cnt[ln] - 1; stat_drops = stat_drops + 1;
          end
        end
      end else begin
        row_v = 1;
        for (ln = 0; ln < NL; ln = ln + 1) begin
          {row_k[ln], row_d[ln]} = lq[ln * 16 + lq_rp[ln]];
          if (ncom == NL && !aligned_once) stat_depth[8 * ln +: 8] = lq_cnt[ln] - 5'd1;
          lq_rp[ln] = lq_rp[ln] + 1; lq_cnt[ln] = lq_cnt[ln] - 1;
          if ({row_k[ln], row_d[ln]} == {1'b1, K_SKP} && prev_sym[ln] == {1'b1, K_COM}) drop_skp[ln] = 1;
          prev_sym[ln] = {row_k[ln], row_d[ln]};
        end
        if (ncom == NL) aligned_once = 1;
      end
    end
    if (row_v) begin
      key = bitrev8(rx_lfsr[15:8]);
      for (ln = 0; ln < NL; ln = ln + 1) rx_sym(ln, row_d[ln], row_k[ln]);
      // the receive scrambler: COM resets, SKP holds (lane 0 decides, all lanes carry the same ordered sets)
      if (row_k[0] && row_d[0] == K_COM) rx_lfsr = 16'hffff;
      else if (!(row_k[0] && row_d[0] == K_SKP)) rx_lfsr = scr_next(rx_lfsr);
    end

    // ---- PIPE-level control (every PCLK)
    case (st)
      S_RSTA: begin
        cnt = cnt + 1;
        if (fault == 11) f_power = 4'd0;      // wrong reset values
        if (cnt > 20) begin
          s_reset = 1; goto_state(S_RSTW);
          if (fault == 12) f_power = 4'd0;    // operate before PhyStatus deasserts
        end
      end
      S_RSTW: if (!phy_status[0]) goto_state(S_QUIET);
      S_QUIET: begin
        cnt = cnt + 1;
        qlong = qlong + 1;
        if (fault == 5 && cnt >= 2 && cnt < 8 && strobe) f_idle = 0;         // TxElecIdle=0 in P1
        if (fault == 13 && cnt == 3) f_comp = 1;                              // TxCompliance in P1
        if (cnt > 40 && (fault != 30 || qlong > 32'd15000000)) begin   // fault 30: leave Detect.Quiet after 30 ms (15 M PCLK at 500 MHz)
          w_idle(1);
          if (fault == 7) f_idle = 0;                                          // detect without TxElecIdle
          w_detect(1); goto_state(S_DETA);
        end
      end
      S_DETA: begin
        cnt = cnt + 1;
        if (fault == 8 && cnt == 3) f_detect = 0;                              // drop TxDetectRx before PhyStatus
        if (ps_edge) begin
          w_detect(0); w_idle(1);
          det_all = 1;
          for (ln = 0; ln < NL; ln = ln + 1) if (rx_status[3 * ln +: 3] != 3'd3) det_all = 0;
          if (det_all) begin s_power = 4'd0; f_power = (fault == 6) ? 4'd3 : 4'd0; goto_state(S_PWRUP); end
          else goto_state(S_QUIET);
        end
      end
      S_PWRUP: begin
        cnt = cnt + 1;
        if (fault == 14 && cnt == 2) f_power = 4'd2;                           // a second power request while one is pending
        if (ps_edge) waitc = 1;
        if (waitc == 1 && strobe) begin s_standby = 0; w_idle(0); goto_state(S_POLLA); end
      end
      S_POLLA: begin
        plong = plong + 1;
        // rate and width driven differently on one lane for a couple of cycles (lane-to-lane consistency)
        f_rate = (fault == 15 && (cycle % 97) < 2) ? 4'd1 : s_rate;
        f_width = (fault == 16 && (cycle % 97) < 2) ? 3'd1 : ((WSYM == 1) ? 3'd0 : (WSYM == 2) ? 3'd1 : 3'd2);
      end
      S_L0: if (cfg_loopback) begin
        // loopback: TxDetectRx/Loopback with TxElecIdle low; the PHY sends back what it receives (the MAC's own symbols are ignored)
        case (lb_state)
          0: if (dll_active && mem_state == 0 && mem_wait > 60) begin w_detect(1);   // after the last DLLP has left the pipeline
             lb_state = 1; lb_wait = 0; end
          1: begin
            lb_wait = lb_wait + 1;
            if (fault == 17 && lb_wait >= 300 && strobe) f_idle = 1;             // TxElecIdle while loopback is still asserted
            if (lb_wait > 400) begin
              w_detect(0); f_idle = s_idle; skp_timer = SKP_INT; lb_state = 2;   // resume with a SKP ordered set (the partner's scrambler)
            end
          end
          default: ;
        endcase
      end
      S_RSPD: begin
        case (sub)
          0: if (u_kind == U_NONE && strobe) begin w_idle(1); s_standby = 1; sub = 1; waitc = 0; end
          1: begin
            waitc = waitc + 1;
            if (waitc > 8 && strobe) begin
              if (fault == 2) f_idle = 0;                                        // rate change with TxElecIdle low
              s_rate = {3'b0, new_rate[0]};
              f_rate = (fault == 1) ? 4'd9 : s_rate;                             // reserved rate encoding
              sub = 2; waitc = 0;
            end
          end
          2: begin
            if (fault == 4 && waitc == 0) f_rate = 4'd0;                         // a second Rate request before PhyStatus
            if (fault == 3 && waitc >= 2 && strobe) f_idle = 0;                  // TxElecIdle low before the rate change's PhyStatus
            waitc = waitc + 1;
            if (ps_edge || (fault == 1 && waitc > 60) || (fault == 4 && waitc > 60)) begin
              rate_cur = new_rate[0]; cad = 0; sub = 3; waitc = 0;
            end
          end
          3: begin
            waitc = waitc + 1;
            if (waitc > 600 && strobe) begin
              w_idle(0); s_standby = 0; tx_lfsr = 16'hffff; rx_lfsr = 16'hffff;
              for (ln = 0; ln < NL; ln = ln + 1) begin
                r_prev_com[ln] = 0; r_ts_on[ln] = 0; r_os_on[ln] = 0;
                // whatever the lanes still held of the electrical idle ordered set is not part of the new stream
                lq_rp[ln] = 0; lq_wp[ln] = 0; lq_cnt[ln] = 0; drop_skp[ln] = 0; prev_sym[ln] = 0;
              end
              speed_change = 0; goto_state(S_RLOCK);
            end
          end
          default: ;
        endcase
      end
      default: ;
    endcase

    // ---- one symbol time: transitions, then the next transmit row
    if (strobe) begin
      a_t2_8 = 1; a_t1_2 = 1; a_ts8 = 1;
      for (ln = 0; ln < NL; ln = ln + 1) begin
        if (tcnt2[ln] < 8) a_t2_8 = 0;
        if (tcnt1[ln] < 2) a_t1_2 = 0;
        if (tcnt1[ln] + tcnt2[ln] < 8) a_ts8 = 0;
      end
      case (st)
        S_POLLA: if (sent_ts >= 16 && a_ts8 && (fault != 31 || plong > 32'd15000000)) goto_state(S_POLLC);   // fault 31: leave Polling.Active after 30 ms (15 M PCLK at 500 MHz)
        S_POLLC: if (a_t2_8 && sent_ts >= 16) goto_state(S_LWS);
        S_LWS:   if (tcnt1[0] >= 2) goto_state(S_LWA);
        S_LWA:   if (a_t1_2) goto_state(S_CCOMP);
        S_CCOMP: if (a_t2_8 && sent_ts >= 16) goto_state(S_CIDLE);
        S_CIDLE: if ((idle_rx >= 8 && idle_tx >= 16) || rp_active) begin goto_state(S_L0); l0_seen = 1; final_rate = {7'b0, rate_cur}; end
        S_L0:    if (l0_ts1) begin l0_ts1 = 0; peer_speed = 0; goto_state(S_RLOCK); end
        S_RLOCK: begin
          if (peer_speed && MAX_RATE >= 1 && !rate_cur) speed_change = 1;
          if (a_ts8) begin
            cnt = 0; sent_ts = 0; first_rx_ts2 = 0; st = S_RCFG;
            for (ln = 0; ln < NL; ln = ln + 1) begin tcnt1[ln] = 0; tcnt2[ln] = 0; end
          end
        end
        S_RCFG: begin
          if (peer_speed && MAX_RATE >= 1 && !rate_cur) speed_change = 1;
          if (a_t2_8 && sent_ts >= 16) begin
            if (speed_change && MAX_RATE >= 1 && !rate_cur) begin
              goto_state(S_RSPD); new_rate = 4'd1; eios_pend = 1; u_kind = U_IDLE; u_idx = 0; u_len = 0;
            end else goto_state(S_RIDLE);
          end
        end
        S_RIDLE: if (idle_rx >= 8 && idle_tx >= 16) begin goto_state(S_L0); final_rate = {7'b0, rate_cur}; end
        default: ;
      endcase
      sending = ~s_idle;
      if (u_idx >= u_len && sending && st != S_RSPD) pick_unit;
      // PIPE 8.19: a 16- or 32-bit interface needs COM of the electrical idle ordered set on the low-order lanes: logical idle up to
      // the next word boundary (all of this is a no-op at 8 bits)
      if (st == S_RSPD && eios_pend && u_idx >= u_len) begin
        if ((sympos & (WSYM - 1)) == 0) begin u_kind = U_EIOS; u_idx = 0; u_len = 4; eios_pend = 0; end
        else begin u_kind = U_IDLE; u_idx = 0; u_len = 1; end
      end
      // the row of symbols, one per lane
      for (ln = 0; ln < NL; ln = ln + 1) begin cur_b[ln] = 8'h00; cur_k[ln] = 1'b0; cur_scr[ln] = 1'b0; end
      if (u_idx < u_len && (sending || st == S_RSPD)) begin
        if (u_kind == U_PKT) begin
          // a packet is striped over the lanes: lane l carries framed symbol u_idx + l (PAD after the END)
          for (ln = 0; ln < NL; ln = ln + 1) begin
            pkt_sym(u_idx + ln[5:0]);
            cur_b[ln] = b_out; cur_k[ln] = k_out; cur_scr[ln] = scr_out;
          end
          u_idx = u_idx + NL;
        end else begin
          for (ln = 0; ln < NL; ln = ln + 1) begin
            case (u_kind)
              U_TS: begin
                case (u_idx)
                  0: begin cur_b[ln] = K_COM; cur_k[ln] = 1; end
                  1: begin if (u_link_pad) begin cur_b[ln] = K_PAD; cur_k[ln] = 1; end else cur_b[ln] = 8'h00; end
                  2: begin if (u_lane_pad) begin cur_b[ln] = K_PAD; cur_k[ln] = 1; end else cur_b[ln] = ln[7:0]; end
                  3: cur_b[ln] = 8'h40;
                  4: cur_b[ln] = ((MAX_RATE >= 1) ? 8'h06 : 8'h02) | (u_speed ? 8'h80 : 8'h00);
                  5: cur_b[ln] = 8'h00;
                  default: cur_b[ln] = u_id;
                endcase
              end
              U_SKP:  begin cur_b[ln] = (u_idx == 0) ? K_COM : K_SKP; cur_k[ln] = 1; end
              U_EIOS: begin cur_b[ln] = (u_idx == 0) ? K_COM : K_IDL; cur_k[ln] = 1; end
              U_IDLE: begin cur_b[ln] = 8'h00; cur_scr[ln] = 1; end
              default: ;
            endcase
          end
          u_idx = u_idx + 1;
        end
        if (u_idx >= u_len && st == S_RSPD && !eios_pend) u_kind = U_NONE;
        // transmit scrambler: COM resets, SKP holds, everything else advances (one key per row, every lane)
        key = bitrev8(tx_lfsr[15:8]);
        for (ln = 0; ln < NL; ln = ln + 1) if (cur_scr[ln] && !cur_k[ln]) cur_b[ln] = cur_b[ln] ^ key;
        if (cur_k[0] && cur_b[0] == K_COM) tx_lfsr = 16'hffff;
        else if (!(cur_k[0] && cur_b[0] == K_SKP)) tx_lfsr = scr_next(tx_lfsr);
      end
      for (ln = 0; ln < NL; ln = ln + 1) begin
        tx_data[8 * ln +: 8] <= cur_b[ln]; tx_data_k[ln] <= cur_k[ln];
      end
      sympos = s_reset ? sympos + 2'd1 : 2'd0;
      skp_timer = skp_timer + 1;
    end

    // ---- TxDataValid and the output registers
    s_valid = rate_cur ? 1'b1 : strobe;
    f_valid = s_valid;
    if (fault == 9 && !rate_cur && (cycle % 11) == 0) f_valid = ~s_valid;                 // wrong cadence
    if (fault == 10 && !rate_cur && s_idle != prev_idle) f_valid = 1'b0;                  // TxElecIdle toggles without TxDataValid
    prev_idle = s_idle;
    reset_n <= s_reset;
    for (ln = 0; ln < NL; ln = ln + 1) begin
      hit_l = (fault_lane == 8'hff) || (fault_lane == ln[7:0]);
      tx_data_valid[ln] <= hit_l ? f_valid : s_valid;
      tx_elec_idle[ln] <= hit_l ? f_idle : s_idle;
      tx_detect_rx[ln] <= hit_l ? f_detect : s_detect;
      tx_compliance[ln] <= hit_l ? f_comp : s_comp;
      rx_standby[ln] <= s_standby;
      power_down[4 * ln +: 4] <= hit_l ? f_power : s_power;
      rate[4 * ln +: 4] <= hit_l ? f_rate : s_rate;
      width[3 * ln +: 3] <= (hit_l && (fault == 16) && st == S_POLLA) ? f_width : ((WSYM == 1) ? 3'd0 : (WSYM == 2) ? 3'd1 : 3'd2);
      pclk_change_ack[ln] <= pclk_change_ok[0];
    end
  end

  // power: S_RSTW onwards the reset values are the defaults; the P0 request after detect is made by the detect state above
  // (s_power = 0), which is also the PowerDown change the PHY completes with PhyStatus.
  //
  // faults (+PIPE_MAC_FAULT=n; +PIPE_MAC_FAULT_LANE=k puts them on lane k's pins only):
  //   1 reserved Rate  2 rate change with TxElecIdle low  3 TxElecIdle low before the rate change's PhyStatus  4 second Rate request
  //   5 TxElecIdle low in P1  6 illegal power step  7 detect without TxElecIdle  8 TxDetectRx dropped early  9 wrong TxDataValid cadence
  //   10 TxElecIdle toggles without TxDataValid  11 wrong reset values  12 operate before PhyStatus  13 TxCompliance in P1
  //   14 second power request while one is pending  15 Rate differs on the lane  16 Width differs on the lane
  //   17 TxElecIdle asserted while loopback is still asserted (needs +LOOPBACK=1)
  //   30 Detect.Quiet lasts 30 ms (PIPE-DET-04: legal at Base 1.0, whose timeout is 64 ms; over the 12 ms of 2.0 and later)
  //   31 Polling.Active lasts 30 ms (PIPE-POL-01: legal at Base 1.0, which has no Polling.Active timeout; over the 24 ms of 2.0 and later)
endmodule
