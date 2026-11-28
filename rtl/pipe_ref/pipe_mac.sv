// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pipe_mac: a minimal PIPE MAC written in SystemVerilog for the PIPE shell's end-to-end test (docs/ref/pipe, Intel PIPE Rev 7.1).
// One lane, PCLK 500 MHz, PCIe mode, original PIPE architecture (8b/10b), PCLK as PHY input or output. The MAC itself works on one symbol
// per symbol time; WSYM = 2 or 4 only changes what it tells the PHY (the Width encoding) and aligns the electrical idle ordered set to
// a word boundary (PIPE 8.19); a width adapter (pipe_width_adapter.sv) packs / unpacks the symbols into 16 / 32-bit words.
//
//   * reset, receiver detect, power-up (Rev 7.1 sections 8.2, 8.3.1, 8.7),
//   * the LTSSM of the PCIe Base Specification as a downstream port: Polling.Active/Configuration, Configuration (link number 0,
//     lane number 0), Config.Idle, L0; Recovery with a speed change to 5.0 GT/s when the link partner asks, through the PIPE rate
//     change (TxElecIdle + RxStandby, Rate, PhyStatus, section 8.4.1) with the PclkChangeOk/PclkChangeAck handshake,
//   * the scrambler (PIPE puts it in the MAC), SKP ordered sets, TLP / DLLP framing with LCRC and DLLP CRC,
//   * the data link layer: InitFC1/InitFC2 for P/NP/Cpl, Ack, one memory write and one memory read with its completion,
//   * a message-bus exercise (write TxDeemph, read it back).
//
// TxDataValid cadence: 2.5 GT/s = 1 in 2 PCLKs, 5.0 GT/s = every PCLK (Rev 7.1 Table 3-1 rows 500 MHz x 8 bit).
// `fault` selects a deliberate PIPE violation for the checker's fault runs (0 = none, see the list at the bottom).
module pipe_mac #(parameter MAX_RATE = 1, parameter WSYM = 1)
(
  input             pclk,
  output reg        reset_n,
  output reg  [7:0] tx_data,
  output reg        tx_data_k,
  output reg        tx_data_valid,
  output reg        tx_elec_idle,
  output reg        tx_detect_rx,
  output reg        tx_compliance,
  output reg  [3:0] power_down,
  output reg  [3:0] rate,
  output      [2:0] width,
  output      [4:0] pclk_rate,
  output reg        rx_standby,
  output            rx_termination,
  output reg  [7:0] m2p_message_bus,
  output reg        pclk_change_ack,
  input       [7:0] rx_data,
  input             rx_data_k,
  input             rx_valid,
  input             rx_data_valid,
  input       [2:0] rx_status,
  input             rx_elec_idle,
  input             phy_status,
  input             rx_standby_status,
  input       [7:0] p2m_message_bus,
  input             pclk_change_ok,
  input       [7:0] fault,
  output reg        done,
  output reg        l0_seen,
  output reg  [7:0] final_rate,
  output reg        mb_ok
);
  assign width = (WSYM == 1) ? 3'd0 : (WSYM == 2) ? 3'd1 : 3'd2;   // 8 / 16 / 32-bit data path
  assign pclk_rate = 5'd3;           // 500 MHz
  assign rx_termination = 1'b1;

  // ------------------------------------------------------------------ constants
  localparam [7:0] K_COM = 8'hbc, K_STP = 8'hfb, K_SDP = 8'h5c, K_END = 8'hfd, K_PAD = 8'hf7, K_SKP = 8'h1c, K_IDL = 8'h7c;
  localparam [7:0] TS1 = 8'h4a, TS2 = 8'h45;
  localparam [4:0] S_RSTA = 0, S_RSTW = 1, S_QUIET = 2, S_DETA = 3, S_PWRUP = 4, S_POLLA = 5, S_POLLC = 6, S_LWS = 7, S_LWA = 8,
                   S_CCOMP = 9, S_CIDLE = 10, S_L0 = 11, S_RLOCK = 12, S_RCFG = 13, S_RSPD = 14, S_RIDLE = 15;
  localparam [2:0] U_NONE = 0, U_TS = 1, U_SKP = 2, U_EIOS = 3, U_IDLE = 4, U_PKT = 5;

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
  reg [2:0]  sub;
  reg        rate_cur;                   // 0 = 2.5 GT/s, 1 = 5.0 GT/s
  reg        ps_prev;
  // shadows of the outputs (blocking updates inside the block, driven out at its end)
  reg        s_reset, s_idle, s_detect, s_standby, s_comp, s_valid;
  reg [3:0]  s_power, s_rate;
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
  // training bookkeeping
  reg [15:0] tcnt1, tcnt2, sent_ts, idle_rx, idle_tx;
  reg        first_rx_ts2, speed_change, peer_speed, l0_ts1;
  reg [3:0]  new_rate;
  // receive
  reg        r_prev_com, r_ts_on, r_os_on;
  reg [4:0]  r_ts_idx;
  reg [7:0]  r_link, r_lane, r_rate, r_id;
  reg [1:0]  r_os_left;
  reg        rp_active, rp_tlp;
  reg [7:0]  rb [0:47];
  reg [5:0]  rb_len;
  reg [31:0] rxcrc32;
  reg [15:0] rxcrc16;
  reg        ack_pend;
  reg [11:0] ack_seq;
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
  reg [1:0]  mb_decode_left;
  reg [3:0]  mb_decode_cmd;
  reg [15:0] cycle;
  reg        prev_idle;
  integer    i;
  reg        strobe, ps_edge, rx_now, sending;
  reg [7:0]  cur_b, key, d;
  reg        cur_k, cur_scr;

  initial begin
    reset_n = 1'b0; tx_data = 8'h0; tx_data_k = 1'b0; tx_data_valid = 1'b1; tx_elec_idle = 1'b1; tx_detect_rx = 1'b0;
    tx_compliance = 1'b0; power_down = 4'd2; rate = 4'd0; rx_standby = 1'b1; m2p_message_bus = 8'h0; pclk_change_ack = 1'b0;
    done = 1'b0; l0_seen = 1'b0; final_rate = 8'h0; mb_ok = 1'b0;
    st = S_RSTA; cnt = 0; waitc = 0; cad = 0; sub = 0; rate_cur = 0; ps_prev = 0;
    s_reset = 0; s_idle = 1; s_detect = 0; s_standby = 1; s_comp = 0; s_valid = 1; s_power = 4'd2; s_rate = 0;
    u_kind = U_NONE; u_idx = 0; u_len = 0; u_id = 0; u_link_pad = 1; u_lane_pad = 1; u_speed = 0;
    sympos = 0; eios_pend = 0;
    tx_lfsr = 16'hffff; rx_lfsr = 16'hffff; pb_len = 0; pb_tlp = 0; txcrc32 = 0; txcrc16 = 0;
    tcnt1 = 0; tcnt2 = 0; sent_ts = 0; idle_rx = 0; idle_tx = 0; first_rx_ts2 = 0; speed_change = 0; peer_speed = 0; l0_ts1 = 0;
    new_rate = 0; r_prev_com = 0; r_ts_on = 0; r_os_on = 0; r_ts_idx = 0; r_link = 0; r_lane = 0; r_rate = 0; r_id = 0; r_os_left = 0;
    rp_active = 0; rp_tlp = 0; rb_len = 0; rxcrc32 = 0; rxcrc16 = 0; ack_pend = 0; ack_seq = 0;
    fc1_rx = 0; fc2_rx = 0; fc_sent1 = 0; fc_sent2 = 0; dll_active = 0; next_seq = 0; skp_timer = 0; mem_wait = 0; mem_state = 0;
    ack_seen = 0; cpl_seen = 0; cpl_data = 0; mb_len = 0; mb_pos = 0; mb_state = 0; mb_ack = 0; mb_cpl = 0; mb_cpl_data = 0;
    mb_decode_left = 0; mb_decode_cmd = 0; cycle = 0; prev_idle = 1;
    for (i = 0; i < 32; i = i + 1) pb[i] = 8'h0;
    for (i = 0; i < 48; i = i + 1) rb[i] = 8'h0;
    for (i = 0; i < 16; i = i + 1) mb_buf[i] = 8'h0;
  end

  task goto_state(input [4:0] n);
    begin
      st = n; cnt = 0; sent_ts = 0; first_rx_ts2 = 0; idle_rx = 0; idle_tx = 0; tcnt1 = 0; tcnt2 = 0; sub = 0; waitc = 0;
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
          end else if (skp_timer >= 1180) begin
            skp_timer = 0; u_kind = U_SKP; u_len = 4;
          end else if (!dll_active) begin
            if (fc1_rx == 3'b111 && fc_sent1 >= 3 && fc2_rx != 3'b111) begin
              send_initfc(8'hc0 + 8'h10 * (fc_sent2 % 3)); fc_sent2 = fc_sent2 + 1;
            end else if (fc1_rx == 3'b111 && fc2_rx == 3'b111 && fc_sent2 >= 3) begin
              dll_active = 1; u_kind = U_IDLE; u_len = 1;
            end else begin
              send_initfc(8'h40 + 8'h10 * (fc_sent1 % 3)); fc_sent1 = fc_sent1 + 1;
            end
          end else if (mem_state == 0 && mem_wait > 40 && (MAX_RATE == 0 || rate_cur)) begin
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

  // ------------------------------------------------------------------ the clocked block
  always @(posedge pclk) begin
    cycle = cycle + 1;
    ps_edge = phy_status & ~ps_prev;
    ps_prev = phy_status;
    strobe = rate_cur ? 1'b1 : ~cad[0];
    cad = cad + 1;
    s_comp = 1'b0;

    // ---- message bus from the PHY (decode write_ack 5, read completion 4)
    if (mb_decode_left != 0) begin
      mb_decode_left = mb_decode_left - 1;
      if (mb_decode_cmd == 4'h4 && mb_decode_left == 0) begin mb_cpl = 1; mb_cpl_data = p2m_message_bus; end
    end else if (p2m_message_bus != 8'h0) begin
      if (p2m_message_bus[7:4] == 4'h5) mb_ack = 1;
      else if (p2m_message_bus[7:4] == 4'h4) begin mb_decode_cmd = 4'h4; mb_decode_left = 1; end
      else if (p2m_message_bus[7:4] == 4'h1 || p2m_message_bus[7:4] == 4'h2) begin mb_decode_cmd = p2m_message_bus[7:4]; mb_decode_left = 2; end
      else if (p2m_message_bus[7:4] == 4'h3) begin mb_decode_cmd = 4'h3; mb_decode_left = 1; end
    end
    // ---- message-bus exercise (in the Polling states)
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
      m2p_message_bus <= mb_buf[mb_pos]; mb_pos = mb_pos + 1;
    end else m2p_message_bus <= 8'h00;

    // ---- receive: one symbol when the PHY says it is valid (every PCLK at 5.0 GT/s, RxDataValid at 2.5 GT/s)
    rx_now = rx_valid & (rate_cur | rx_data_valid);
    if (rx_now) begin
      d = rx_data;
      key = bitrev8(rx_lfsr[15:8]);
      if (rx_data_k && rx_data == K_COM) begin
        r_prev_com = 1; r_ts_on = 0; r_os_on = 0; r_os_left = 0;
      end else if (r_prev_com) begin
        r_prev_com = 0;
        if (!rx_data_k || rx_data == K_PAD) begin r_ts_on = 1; r_ts_idx = 0; end
        else begin r_os_on = 1; r_os_left = 2; end
      end else if (r_os_on) begin
        if (r_os_left != 0) r_os_left = r_os_left - 1;
        if (r_os_left == 0) r_os_on = 0;
      end
      if (r_ts_on && !(rx_data_k && rx_data == K_COM)) begin
        // training sequence symbols (not scrambled): index 0 = link, 1 = lane, 3 = rate, 14 = identifier
        case (r_ts_idx)
          0: r_link = rx_data_k ? 8'hff : rx_data;
          1: r_lane = rx_data_k ? 8'hff : rx_data;
          3: r_rate = rx_data;
          14: r_id = rx_data;
          default: ;
        endcase
        if (r_ts_idx == 14) begin
          r_ts_on = 0;
          if (r_id == TS1 || r_id == TS2) begin
            if (st == S_L0 && r_id == TS1) l0_ts1 = 1;
            if (r_id == TS2 && (st == S_POLLC || st == S_CCOMP || st == S_RCFG)) first_rx_ts2 = 1;
            if (r_rate[7] && (st == S_RLOCK || st == S_RCFG)) peer_speed = 1;
            case (st)
              S_POLLA: begin if (r_link == 8'hff && r_lane == 8'hff) begin if (r_id == TS1) tcnt1 = tcnt1 + 1; else tcnt2 = tcnt2 + 1; end end
              S_POLLC: if (r_id == TS2 && r_link == 8'hff && r_lane == 8'hff) tcnt2 = tcnt2 + 1;
              S_LWS:   if (r_id == TS1 && r_link == 0 && r_lane == 8'hff) tcnt1 = tcnt1 + 1; else if (r_id == TS1) tcnt1 = 0;
              S_LWA:   if (r_id == TS1 && r_link == 0 && r_lane == 0) tcnt1 = tcnt1 + 1; else if (r_id == TS1) tcnt1 = 0;
              S_CCOMP: if (r_id == TS2 && r_link == 0 && r_lane == 0) tcnt2 = tcnt2 + 1; else if (r_id == TS2) tcnt2 = 0;
              S_RLOCK: if (r_id == TS1 && r_link == 0 && r_lane == 0) tcnt1 = tcnt1 + 1; else if (r_id == TS1) tcnt1 = 0;
              S_RCFG:  if (r_id == TS2 && r_link == 0 && r_lane == 0) tcnt2 = tcnt2 + 1; else if (r_id == TS2) tcnt2 = 0;
              default: ;
            endcase
          end
        end else r_ts_idx = r_ts_idx + 1;
      end else if (!(rx_data_k && rx_data == K_COM)) begin
        // data symbols are descrambled; K symbols are not
        if (!rx_data_k) d = rx_data ^ key;
        if (rx_data_k) begin
          if (rx_data == K_STP) begin rp_active = 1; rp_tlp = 1; rb_len = 0; end
          else if (rx_data == K_SDP) begin rp_active = 1; rp_tlp = 0; rb_len = 0; end
          else if (rx_data == K_END && rp_active) begin
            rp_active = 0;
`ifdef PIPE_DEBUG
            $display("MAC rx pkt tlp=%0d len=%0d: %02x %02x %02x %02x %02x %02x", rp_tlp, rb_len, rb[0], rb[1], rb[2], rb[3], rb[4], rb[5]);
`endif
            if (!rp_tlp) begin
              if (rb_len == 6) begin
                rxcrc16 = 16'hffff;
                for (i = 0; i < 4; i = i + 1) rxcrc16 = crc16b(rxcrc16, rb[i]);
                if (((bitrev8(rxcrc16[15:8]) ^ 8'hff) == rb[4]) && ((bitrev8(rxcrc16[7:0]) ^ 8'hff) == rb[5])) begin
                  if (rb[0] == 8'h40) fc1_rx[0] = 1; else if (rb[0] == 8'h50) fc1_rx[1] = 1; else if (rb[0] == 8'h60) fc1_rx[2] = 1;
                  else if (rb[0] == 8'hc0) fc2_rx[0] = 1; else if (rb[0] == 8'hd0) fc2_rx[1] = 1; else if (rb[0] == 8'he0) fc2_rx[2] = 1;
                  else if (rb[0] == 8'h00) ack_seen = 1;
                end
              end
            end else if (rb_len >= 18) begin
              rxcrc32 = 32'hffffffff;
              for (i = 0; i < 44; i = i + 1) if (i < rb_len - 4) rxcrc32 = crc32b(rxcrc32, rb[i]);
              if ({bitrev8(rxcrc32[31:24]) ^ 8'hff, bitrev8(rxcrc32[23:16]) ^ 8'hff, bitrev8(rxcrc32[15:8]) ^ 8'hff, bitrev8(rxcrc32[7:0]) ^ 8'hff}
                  == {rb[rb_len - 4], rb[rb_len - 3], rb[rb_len - 2], rb[rb_len - 1]}) begin
                ack_pend = 1; ack_seq = {rb[0][3:0], rb[1]};
                if (rb[2] == 8'h4a) begin cpl_seen = 1; cpl_data = {rb[rb_len - 8], rb[rb_len - 7], rb[rb_len - 6], rb[rb_len - 5]}; end
              end
            end
          end else if (rx_data == 8'hfe) rp_active = 0;   // EDB
        end else if (rp_active) begin
          if (rb_len < 47) begin rb[rb_len] = d; rb_len = rb_len + 1; end
        end else if (d == 8'h00) idle_rx = idle_rx + 1;
      end
      // the receive scrambler: COM resets, SKP holds
      if (rx_data_k && rx_data == K_COM) rx_lfsr = 16'hffff;
      else if (!(rx_data_k && rx_data == K_SKP)) rx_lfsr = scr_next(rx_lfsr);
    end

    // ---- PIPE-level control (every PCLK)
    case (st)
      S_RSTA: begin
        cnt = cnt + 1;
        if (fault == 11) s_power = 4'd0;      // wrong reset values
        if (cnt > 20) begin
          s_reset = 1; goto_state(S_RSTW);
          if (fault == 12) s_power = 4'd0;    // operate before PhyStatus deasserts
        end
      end
      S_RSTW: if (!phy_status) goto_state(S_QUIET);
      S_QUIET: begin
        cnt = cnt + 1;
        if (fault == 5 && cnt >= 2 && cnt < 8 && strobe) s_idle = 0;         // TxElecIdle=0 in P1
        if (fault == 13 && cnt == 3) s_comp = 1;                              // TxCompliance in P1
        if (cnt > 40) begin
          s_idle = 1;
          if (fault == 7) s_idle = 0;                                          // detect without TxElecIdle
          s_detect = 1; goto_state(S_DETA);
        end
      end
      S_DETA: begin
        cnt = cnt + 1;
        if (fault == 8 && cnt == 3) s_detect = 0;                              // drop TxDetectRx before PhyStatus
        if (ps_edge) begin
          s_detect = 0; s_idle = 1;
          if (rx_status == 3'd3) begin s_power = (fault == 6) ? 4'd3 : 4'd0; goto_state(S_PWRUP); end
          else goto_state(S_QUIET);
        end
      end
      S_PWRUP: begin
        cnt = cnt + 1;
        if (fault == 14 && cnt == 2) s_power = 4'd2;                           // a second power request while one is pending
        if (ps_edge) waitc = 1;
        if (waitc == 1 && strobe) begin s_standby = 0; s_idle = 0; goto_state(S_POLLA); end
      end
      S_RSPD: begin
        case (sub)
          0: if (u_kind == U_NONE && strobe) begin s_idle = 1; s_standby = 1; sub = 1; waitc = 0; end
          1: begin
            waitc = waitc + 1;
            if (waitc > 8 && strobe) begin
              if (fault == 2) s_idle = 0;                                        // rate change with TxElecIdle low
              s_rate = (fault == 1) ? 4'd9 : {3'b0, new_rate[0]};                // reserved rate encoding
              sub = 2; waitc = 0;
            end
          end
          2: begin
            if (fault == 4 && waitc == 0) s_rate = 4'd0;                         // a second Rate request before PhyStatus
            if (fault == 3 && waitc >= 2 && strobe) s_idle = 0;                  // TxElecIdle low before the rate change's PhyStatus
            waitc = waitc + 1;
            if (ps_edge || (fault == 1 && waitc > 60) || (fault == 4 && waitc > 60)) begin
              rate_cur = new_rate[0]; cad = 0; sub = 3; waitc = 0;
            end
          end
          3: begin
            waitc = waitc + 1;
            if (waitc > 600 && strobe) begin
              s_idle = 0; s_standby = 0; tx_lfsr = 16'hffff; rx_lfsr = 16'hffff; r_prev_com = 0; r_ts_on = 0; r_os_on = 0;
              speed_change = 0; goto_state(S_RLOCK);
            end
          end
          default: ;
        endcase
      end
      default: ;
    endcase

    // ---- one symbol time: transitions, then the next transmit symbol
    if (strobe) begin
      case (st)
        S_POLLA: if (sent_ts >= 16 && (tcnt1 + tcnt2) >= 8) goto_state(S_POLLC);
        S_POLLC: if (tcnt2 >= 8 && sent_ts >= 16) goto_state(S_LWS);
        S_LWS:   if (tcnt1 >= 2) goto_state(S_LWA);
        S_LWA:   if (tcnt1 >= 2) goto_state(S_CCOMP);
        S_CCOMP: if (tcnt2 >= 8 && sent_ts >= 16) goto_state(S_CIDLE);
        S_CIDLE: if ((idle_rx >= 8 && idle_tx >= 16) || rp_active) begin goto_state(S_L0); l0_seen = 1; final_rate = {7'b0, rate_cur}; end
        S_L0:    if (l0_ts1) begin l0_ts1 = 0; peer_speed = 0; goto_state(S_RLOCK); end
        S_RLOCK: begin
          if (peer_speed && MAX_RATE >= 1 && !rate_cur) speed_change = 1;
          if (tcnt1 >= 8) begin cnt = 0; sent_ts = 0; tcnt1 = 0; tcnt2 = 0; first_rx_ts2 = 0; st = S_RCFG; end
        end
        S_RCFG: begin
          if (peer_speed && MAX_RATE >= 1 && !rate_cur) speed_change = 1;
          if (tcnt2 >= 8 && sent_ts >= 16) begin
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
      // the symbol
      cur_b = 8'h00; cur_k = 1'b0; cur_scr = 1'b0;
      if (u_idx < u_len && (sending || st == S_RSPD)) begin
        case (u_kind)
          U_TS: begin
            case (u_idx)
              0: begin cur_b = K_COM; cur_k = 1; end
              1: begin if (u_link_pad) begin cur_b = K_PAD; cur_k = 1; end else cur_b = 8'h00; end
              2: begin if (u_lane_pad) begin cur_b = K_PAD; cur_k = 1; end else cur_b = 8'h00; end
              3: cur_b = 8'h40;
              4: cur_b = ((MAX_RATE >= 1) ? 8'h06 : 8'h02) | (u_speed ? 8'h80 : 8'h00);
              5: cur_b = 8'h00;
              default: cur_b = u_id;
            endcase
          end
          U_SKP:  begin cur_b = (u_idx == 0) ? K_COM : K_SKP; cur_k = 1; end
          U_EIOS: begin cur_b = (u_idx == 0) ? K_COM : K_IDL; cur_k = 1; end
          U_IDLE: begin cur_b = 8'h00; cur_scr = 1; end
          U_PKT: begin
            if (u_idx == 0) begin cur_b = pb_tlp ? K_STP : K_SDP; cur_k = 1; end
            else if (u_idx <= pb_len) begin
              cur_b = pb[u_idx - 1]; cur_scr = 1;
              if (pb_tlp) txcrc32 = crc32b(txcrc32, cur_b); else txcrc16 = crc16b(txcrc16, cur_b);
            end else if (u_idx < u_len - 1) begin
              cur_scr = 1;
              if (pb_tlp) begin
                case (u_idx - pb_len)
                  1: cur_b = bitrev8(txcrc32[31:24]) ^ 8'hff;
                  2: cur_b = bitrev8(txcrc32[23:16]) ^ 8'hff;
                  3: cur_b = bitrev8(txcrc32[15:8]) ^ 8'hff;
                  default: cur_b = bitrev8(txcrc32[7:0]) ^ 8'hff;
                endcase
              end else begin
                cur_b = (u_idx - pb_len == 1) ? (bitrev8(txcrc16[15:8]) ^ 8'hff) : (bitrev8(txcrc16[7:0]) ^ 8'hff);
              end
            end else begin cur_b = K_END; cur_k = 1; end
          end
          default: ;
        endcase
        u_idx = u_idx + 1;
        if (u_idx >= u_len && st == S_RSPD && !eios_pend) u_kind = U_NONE;
        // transmit scrambler: COM resets, SKP holds, everything else advances
        key = bitrev8(tx_lfsr[15:8]);
        if (cur_scr && !cur_k) cur_b = cur_b ^ key;
        if (cur_k && cur_b == K_COM) tx_lfsr = 16'hffff;
        else if (!(cur_k && cur_b == K_SKP)) tx_lfsr = scr_next(tx_lfsr);
      end
      tx_data <= cur_b; tx_data_k <= cur_k;
      sympos = s_reset ? sympos + 2'd1 : 2'd0;
      skp_timer = skp_timer + 1;
    end

    // ---- TxDataValid and the output registers
    s_valid = rate_cur ? 1'b1 : strobe;
    if (fault == 9 && !rate_cur && (cycle % 11) == 0) s_valid = ~s_valid;                 // wrong cadence
    if (fault == 10 && !rate_cur && s_idle != prev_idle) s_valid = 1'b0;                  // TxElecIdle toggles without TxDataValid
    prev_idle = s_idle;
    tx_data_valid <= s_valid;
    reset_n <= s_reset; tx_elec_idle <= s_idle; tx_detect_rx <= s_detect; rx_standby <= s_standby; tx_compliance <= s_comp;
    power_down <= s_power; rate <= s_rate; pclk_change_ack <= pclk_change_ok;
  end

  // power: S_RSTW onwards the reset values are the defaults; the P0 request after detect is made by the detect state above
  // (s_power = 0), which is also the PowerDown change the PHY completes with PhyStatus.
endmodule
