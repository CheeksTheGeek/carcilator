// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Reference eARC RX (Slave, HDMI 2.1 section 9.5.3) written from the specification text, independently of the Rust models: the Figure 9-23 discovery state machine
// (COMMA ON / OFF cadence, wait for EARC_VALID, lost heartbeat), a biphase-mark packet receiver (edge intervals), the command / data packet layer with BCH(15,10) ECC and
// parity, the eARC Read / Write transactions of Table 9-36, the status / latency registers of Tables 9-37 and 9-39 and the Capabilities Data Structure of section 9.5.3.6.
// Clock 10 MHz: one bit time is BIT = 10 clocks (1 us), a toggle TGL = 5 clocks.
//   `fault` (0 = none): see the table at the end of the file.
`timescale 1ps/1ps

module earc_rx #(
  parameter int CONN_START = 1000000,   // 100 ms
  parameter int ON_CLKS    = 100000,    // 10 ms
  parameter int OFF_CLKS   = 100000,    // 10 ms
  parameter int PAIRS      = 10,
  parameter int TURN       = 100,       // 10 us
  parameter int LOST       = 1250000,   // 125 ms
  parameter int DISC_TO    = 2800000    // 280 ms
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       hpd,
  input  logic       line,
  input  logic [7:0] fault,
  input  logic [31:0] seed,
  output logic       s_en,
  output logic       s_lvl,
  output logic [31:0] hb_cnt
);
  localparam int IDLE1 = 0, WAITS = 1, DISC = 2, EARC = 3, IDLE2 = 4;
  integer st, bit_c, tgl_c, dstop_c, conn_c, on_c, off_c, pair_c, disc_c, lost_c, turn_c, ec;
  integer clkc, last_edge, ne;
  integer et [0:63];
  logic lp, hp;
  logic own1, own2;
  logic [7:0] cds [0:255];
  logic [7:0] rx_stat, tx_stat, lat, lat_req;
  integer ph, dev, off, idx;
  logic rd;
  // transmit
  logic [31:0] tbits;
  integer tn, tcnt, tbi, tphase;
  logic tact, tlvl, comma_on;
  integer tstart_at;
  logic pend;
  logic [7:0] pend_cd_payload;
  logic pend_cd, pend_valid;
  integer pend_at;
  integer resp_n;
  integer pairs_target;
  logic f12_done;
  // legal jitter from +SEED: first COMMA 100 .. 139 ms after HPD, COMMA ON / OFF 9.4 .. 10.6 ms, turnover 8 .. 13 us
  integer j_conn, j_on, j_off, j_turn;
  initial begin
    j_conn = 0; j_on = 0; j_off = 0; j_turn = 0;
  end

  function automatic [4:0] ecc5(input logic cd, input logic rsvd, input logic [7:0] p);
    logic [14:0] r; integer i;
    begin
      r = {cd, rsvd, p, 5'b00000};
      for (i = 14; i >= 5; i = i - 1) if (r[i]) r = r ^ (15'b110101 << (i - 5));
      ecc5 = r[4:0];
    end
  endfunction

  function automatic [7:0] regrd(input integer d, input integer o);
    begin
      regrd = 8'h00;
      if (d == 8'h74) begin
        case (o)
          8'hD0: regrd = rx_stat | 8'h01 | ((fault == 8'd18) ? 8'h20 : 8'h00);
          8'hD1: regrd = tx_stat;
          8'hD2: regrd = lat;
          8'hD3: regrd = lat_req;
          default: regrd = 8'h00;
        endcase
      end else if (d == 8'hA0) regrd = cds[o[7:0]];
    end
  endfunction

  function automatic logic regok(input integer d, input integer o);
    begin regok = (d == 8'hA0) || (d == 8'h74 && o >= 8'hD0 && o <= 8'hD3); end
  endfunction

  // build the response packet bits
  task automatic send(input logic cd, input [7:0] payload);
    logic [4:0] e; logic par; integer i; logic op_cd; logic [7:0] pl;
    begin
      op_cd = cd; pl = payload;
      if (fault == 8'd11 && cd) pl = 8'h03;               // A19: unknown op code
      if (fault == 8'd12 && cd && payload == 8'h04 && clkc > 3000000 && !f12_done) begin pl = 8'h10; f12_done = 1'b1; end  // A20: a Master command from the Slave (once, after 300 ms)
      e = ecc5(op_cd, 1'b0, pl);
      if (fault == 8'd9 && resp_n == 20) e = e ^ 5'b00001;    // A17
      par = op_cd ^ (^pl) ^ (^e);
      if (fault == 8'd10 && resp_n == 20) par = ~par;         // A18
      for (i = 0; i < 6; i = i + 1) tbits[i] = 1'b1;
      for (i = 6; i < 10; i = i + 1) tbits[i] = 1'b0;
      tbits[10] = op_cd; tbits[11] = 1'b0;
      for (i = 0; i < 8; i = i + 1) tbits[12 + i] = pl[7 - i];
      for (i = 0; i < 5; i = i + 1) tbits[20 + i] = e[4 - i];
      tbits[25] = par;
      tn = 26;
      if (fault == 8'd8 && resp_n == 20) begin tbits[26] = 1'b1; tn = 27; end   // A16: a 27th bit
      resp_n = resp_n + 1;
    end
  endtask

  // decode the packet captured in et[0:ne-1]
  task automatic decode_and_handle;
    integer i, nb, iv, iv2, lastbit;
    logic [31:0] b; logic brk; logic ok; logic [4:0] e; logic par;
    logic cd; logic [7:0] pl;
    begin
      i = 0; nb = 0; brk = 1'b0; b = 32'd0; lastbit = 0;
      while (i < ne && nb < 26 && !brk) begin
        if (i + 1 >= ne) begin b[nb] = 1'b0; lastbit = i; nb = nb + 1; i = ne; end
        else begin
          iv = et[i+1] - et[i];
          if (iv >= 7) begin b[nb] = 1'b0; lastbit = i; nb = nb + 1; i = i + 1; end
          else if (i + 2 < ne) begin
            iv2 = et[i+2] - et[i+1];
            if (iv2 >= 7) begin
              if (nb + 1 == 26) begin b[nb] = 1'b1; lastbit = i; nb = nb + 1; end
              brk = 1'b1;
            end else begin b[nb] = 1'b1; lastbit = i; nb = nb + 1; i = i + 2; end
          end else begin b[nb] = 1'b1; lastbit = i; nb = nb + 1; i = ne; end
        end
      end
      ok = (nb == 26) && (b[5:0] == 6'b111111) && (b[9:6] == 4'b0000) && !b[11];
      cd = b[10];
      for (i = 0; i < 8; i = i + 1) pl[7 - i] = b[12 + i];
      for (i = 0; i < 5; i = i + 1) e[4 - i] = b[20 + i];
      par = cd ^ b[11] ^ (^pl) ^ (^e);
      if (ok && e == ecc5(cd, b[11], pl) && par == b[25]) handle(cd, pl, et[lastbit] + 10);
    end
  endtask

  task automatic respond(input logic cd, input [7:0] payload, input integer parity_end);
    begin
      pend = 1'b1; pend_cd = cd; pend_cd_payload = payload;
      pend_at = parity_end + ((fault == 8'd15) ? 60 : (fault == 8'd16) ? 280 : j_turn);
    end
  endtask

  task automatic handle(input logic cd, input [7:0] p, input integer pend_end);
    begin
      if (st == DISC || st == EARC) begin
        if (cd) begin
          case (p)
            8'h01: begin rd = 1'b1; ph = 1; respond(1'b1, 8'h04, pend_end); end
            8'h02: begin rd = 1'b0; ph = 1; respond(1'b1, 8'h04, pend_end); end
            8'h10, 8'h40: if (rd && (ph == 3 || ph == 4)) begin
              if (p == 8'h10) idx = idx + 1;
              ph = 4;
              respond(1'b0, regrd(dev, off + idx - 1), pend_end);
            end
            8'h20: begin ph = 0; respond(1'b1, 8'h04, pend_end); end
            default: ;
          endcase
        end else begin
          if (ph == 1) begin
            dev = p;
            if (p == 8'h74 || p == 8'hA0 || fault == 8'd14) begin ph = 2; respond(1'b1, 8'h04, pend_end); end
            else begin ph = 0; respond(1'b1, 8'h08, pend_end); end
          end else if (ph == 2) begin
            off = p; idx = 0;
            if (regok(dev, p)) begin ph = 3; respond(1'b1, 8'h04, pend_end); end
            else begin ph = 0; respond(1'b1, 8'h08, pend_end); end
          end else if (ph == 3 && !rd) begin
            if (dev == 8'h74) begin
              case (off + idx)
                8'hD1: begin
                  tx_stat = p; hb_cnt <= hb_cnt + 1; lost_c = 0;
                  if (st == DISC && p[7]) begin st = EARC; rx_stat = rx_stat | 8'h08; lat_req = 8'h00; end
                  if (p[3]) rx_stat = rx_stat & ~8'h08;
                  if (p[4]) rx_stat = rx_stat & ~8'h10;
                end
                8'hD3: lat_req = p;
                default: ;
              endcase
            end
            idx = idx + 1;
            respond(1'b1, 8'h04, pend_end);
          end
        end
      end
    end
  endtask

  integer i2;
  initial begin
    for (i2 = 0; i2 < 256; i2 = i2 + 1) cds[i2] = 8'h00;
    s_en = 1'b0; s_lvl = 1'b1; hb_cnt = 32'd0;
  end

  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      j_conn = (seed != 0) ? (seed % 40) * 10000 : 0; j_on = (seed != 0) ? ((seed / 40) % 13) * 100 - 600 : 0; j_off = (seed != 0) ? ((seed / 520) % 13) * 100 - 600 : 0; j_turn = (seed != 0) ? 80 + (seed / 6760) % 51 : TURN;
      st = IDLE1; clkc = 0; last_edge = 0; ne = 0; lp = 1'b1; hp = 1'b0; own1 = 1'b0; own2 = 1'b0; s_en <= 1'b0; s_lvl <= 1'b1;
      rx_stat = 8'h00; tx_stat = 8'h00; lat = 8'd40; lat_req = 8'h00; ph = 0; dev = 0; off = 0; idx = 0; rd = 1'b0;
      tact = 1'b0; pend = 1'b0; resp_n = 0; f12_done = 1'b0; comma_on = 1'b0; pair_c = 0; conn_c = 0; on_c = 0; off_c = 0; disc_c = 0; lost_c = 0; tn = 0; tcnt = 0; hb_cnt <= 32'd0;
      // capabilities data structure: version 1, a CTA data block (id 1, 3 bytes), the audio stream layout block (id 3), end marker
      cds[0] = (fault == 8'd20) ? 8'h02 : 8'h01;
      cds[1] = 8'h01; cds[2] = 8'h03; cds[3] = 8'h09; cds[4] = 8'h07; cds[5] = 8'h07;
      cds[6] = 8'h03; cds[7] = 8'h01; cds[8] = (fault == 8'd22) ? 8'h03 : 8'h01;
      cds[9] = (fault == 8'd21) ? 8'h03 : 8'h00; cds[10] = (fault == 8'd21) ? 8'h01 : 8'h00; cds[11] = (fault == 8'd21) ? 8'h01 : 8'h00; cds[12] = 8'h00;
    end else begin
      clkc = clkc + 1;
      own1 <= s_en; own2 <= own1;
      // ---- edge capture of the Master's packets
      if (s_en || own1 || own2) begin ne = 0; lp = line; end
      else if (line != lp) begin
        lp = line;
        if (ne == 0 || (clkc - last_edge) > 30) begin ne = 1; et[0] = clkc; end
        else if (ne < 62) begin et[ne] = clkc; ne = ne + 1; end
        last_edge = clkc;
      end
      if (ne > 0 && (clkc - last_edge) >= 30 && !tact && !comma_on) begin
        decode_and_handle;
        ne = 0;
      end
      // ---- HPD / state
      if (hpd != hp) begin
        hp = hpd;
        if (hpd) begin st = WAITS; conn_c = 0; end
        else begin st = IDLE1; tact = 1'b0; comma_on = 1'b0; pend = 1'b0; ph = 0; rx_stat = 8'h00; s_en <= 1'b0; end
      end
      case (st)
        WAITS: begin
          conn_c = conn_c + 1;
          if (conn_c >= ((fault == 8'd5) ? 2010000 : CONN_START + j_conn)) begin
            st = DISC; pair_c = 0; on_c = 0; off_c = 0; disc_c = 0; comma_on = 1'b1; tcnt = 0; pairs_target = (fault == 8'd3) ? 12 : PAIRS;
          end
        end
        DISC: begin
          disc_c = disc_c + 1;
          if (disc_c >= DISC_TO) begin st = IDLE2; comma_on = 1'b0; s_en <= 1'b0; end
          else if (comma_on) begin
            on_c = on_c + 1;
            if (on_c >= ((fault == 8'd1) ? ON_CLKS + 20000 : ON_CLKS + j_on)) begin comma_on = 1'b0; s_en <= 1'b0; on_c = 0; off_c = 0; pair_c = pair_c + 1; end
          end else if (pair_c < pairs_target) begin
            off_c = off_c + 1;
            if (off_c >= ((fault == 8'd2) ? OFF_CLKS + 20000 : OFF_CLKS + j_off)) begin comma_on = 1'b1; tcnt = 0; on_c = 0; end
          end
        end
        EARC: begin
          lost_c = lost_c + 1;
          if (lost_c >= ((fault == 8'd19) ? 1100000 : LOST)) begin
            st = DISC; rx_stat = 8'h00; pair_c = 0; on_c = 0; off_c = 0; disc_c = 0; comma_on = 1'b1; tcnt = 0; pairs_target = PAIRS; ph = 0;
          end
        end
        default: ;
      endcase
      // ---- COMMA ON driver: bits 1 0 1 0 ... (A4 fault: 1 1 0 0 ...)
      if (comma_on && st == DISC) begin
        s_en <= 1'b1;
        if (fault == 8'd4) begin
          case (tcnt % 40)
            0, 5, 10, 15: s_lvl <= ~s_lvl;
            20, 30: s_lvl <= ~s_lvl;
            default: ;
          endcase
        end else begin
          case (tcnt % 20)
            0, 5, 10: s_lvl <= ~s_lvl;
            default: ;
          endcase
        end
        tcnt = tcnt + 1;
      end else if (pend && clkc >= pend_at && !tact) begin
        send(pend_cd, pend_cd_payload);
        pend = 1'b0; tact = 1'b1; tcnt = 0; s_lvl <= 1'b1;
      end
      // ---- packet driver
      if (tact) begin
        tbi = tcnt / ((fault == 8'd6) ? 11 : 10);
        tphase = tcnt % ((fault == 8'd6) ? 11 : 10);
        if (tbi < tn) begin
          s_en <= 1'b1;
          if (tphase == 0) s_lvl <= (tcnt == 0) ? 1'b0 : ~s_lvl;
          else if (tphase == ((fault == 8'd7) ? 4 : 5) && tbits[tbi]) s_lvl <= ~s_lvl;
        end else if (tcnt >= tn * ((fault == 8'd6) ? 11 : 10) + ((fault == 8'd17) ? 30 : 10)) begin
          tact = 1'b0; s_en <= 1'b0; s_lvl <= 1'b1;
        end
        tcnt = tcnt + 1;
      end
    end
  end
endmodule

// fault table (`fault`):
//  1 COMMA ON 12 ms (A1)   2 COMMA OFF 12 ms (A2)   3 twelve COMMA intervals (A3)   4 COMMA pattern 1 1 0 0 (A4)   5 first COMMA 201 ms after HPD (A5)
//  6 bit time 1.1 us (A14)  7 toggle time 0.4 us (A15)   8 27 bit packet (A16)   9 wrong ECC (A17)   10 wrong parity (A18)   11 unknown op code (A19)
//  12 Master command from the Slave (A20)   14 ACK of an unsupported Device ID (A22)   15 turnover 6 us (A23)   16 response after 28 us (A24)
//  17 release 3 us after the parity bit (A25)   18 reserved bit set in EARC_RX_STAT (A27)   19 lost heartbeat after 110 ms (A13)
//  20 CDS version 2 (A35)   21 CDS block 3 twice (A36)   22 CDS audio stream layout 3 (A37)
