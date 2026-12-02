// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// HSIC peripheral link controller (HSIC 1.0, its ECN, the Disconnect Supplement): the RTL twin of the Rust `HsicDevice`
// (crates/usb/src/hsic_sim.rs), a Moore machine. One tick = TICK_PS: 2083 ps (a bit time, configuration hsic_ns) or 1 us (hsic_ms).
// It waits for IDLE from an enabled host, signals CONNECT (STROBE low, DATA high) for 2 strobe periods plus a tick, drives IDLE for 2
// strobe periods plus a tick, answers every received packet with a 41-bit packet, suspends after 3.1 ms of IDLE, drives a remote wake
// of 10 ms after 5.1 ms of IDLE when asked, and disconnects on the rising edge of AUX; the bring-up needs AUX asserted again.
//   a (bench -> RTL): [8] bus_s [9] bus_d (the resolved bus) [11] aux [12] wake_req
//   b (RTL -> bench): [0] oe [1] s [2] d [3] connected [4] suspended [5] rx_active [6] weak driver (slow edges)
// fault: 1 CONNECT of one tick (HSIC-2), 2 CONNECT before any IDLE (HSIC-1), 3 IDLE hold of 3 ticks (HSIC-3), 4 wake K of 0.5 ms
//        (HSIC-11), 5 wake after 4 ms of IDLE (HSIC-12), 6 DATA still high 3 ticks after the last STROBE edge (HSIC-5),
//        7 suspend after 2 ms of IDLE (HSIC-13), 8 a weak driver: edges of 700 ps from 30 % to 70 % (HSIC-19).
`timescale 1ps/1ps

module hsic_dev #(
  parameter int TICK_PS = 2083
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  function automatic longint tk(input longint ps);
    longint r;
    r = (ps + TICK_PS - 1) / TICK_PS;
    return (r < 1) ? 1 : r;
  endfunction
  function automatic longint msx(input longint m);
    return (m * 1000000000 + TICK_PS - 1) / TICK_PS;
  endfunction

  localparam longint MARGIN = (TICK_PS < 100000) ? 1 : 0;
  localparam longint TPP = tk(4167) + 6;
  localparam longint CONN_N = tk(8334) + MARGIN;
  localparam longint SUSP_N = msx(3) + msx(1) / 10;
  localparam longint WAKE_IDLE_N = msx(5) + msx(1) / 10;
  localparam longint WAKE_N = msx(10);
  localparam longint REPLY_BITS = 41;

  localparam logic [2:0] PWR = 3'd0, CONN = 3'd1, HOLD = 3'd2, UP = 3'd3, TXW = 3'd4, TX = 3'd5, WAKE = 3'd6;

  wire bus_s = a[8];
  wire bus_d = a[9];
  wire aux = a[11];
  wire wake_req = a[12];
  wire idle = bus_s && !bus_d;

  logic [2:0] st;
  longint cnt, idle_cnt, rx_idle, low_cnt, pwr_cnt;
  logic prev_idle, rx_active, need_aux, susp, prev_aux, aux_low_seen;

  // next-state variables
  logic [2:0] n_st;
  longint n_cnt, n_idle_cnt, n_rx_idle, n_low_cnt, n_pwr_cnt;
  logic n_prev_idle, n_rx_active, n_need_aux, n_susp, n_aux_low_seen;
  logic o_oe, o_s, o_d;
  longint hold_n, conn_n, wake_n, susp_n, wake_idle_n, j, tail;
  logic go;

  function automatic logic pattern(input longint jj);
    return (((jj / 3) % 2) == 1) || ((jj % 2) == 0);
  endfunction

  always_comb begin
    hold_n = (fault == 4'd3) ? 3 : CONN_N;
    conn_n = (fault == 4'd1) ? 1 : CONN_N;
    wake_n = (fault == 4'd4) ? msx(1) / 2 : WAKE_N;
    susp_n = (fault == 4'd7) ? msx(2) : SUSP_N;
    wake_idle_n = (fault == 4'd5) ? msx(4) : WAKE_IDLE_N;
    n_st = st; n_cnt = cnt; n_rx_idle = rx_idle; n_low_cnt = low_cnt; n_pwr_cnt = pwr_cnt;
    n_prev_idle = prev_idle; n_rx_active = rx_active; n_need_aux = need_aux; n_susp = susp; n_aux_low_seen = aux_low_seen;
    n_idle_cnt = idle ? idle_cnt + 1 : 0;
    go = 1'b0; j = cnt; tail = 0;
    // Moore output of the current state
    o_oe = 1'b0; o_s = 1'b0; o_d = 1'b0;
    case (st)
      CONN: begin o_oe = 1'b1; o_s = 1'b0; o_d = 1'b1; end
      HOLD: begin o_oe = 1'b1; o_s = 1'b1; o_d = 1'b0; end
      WAKE: begin o_oe = 1'b1; o_s = 1'b0; o_d = 1'b1; end
      TX: begin
        o_oe = 1'b1;
        if (j == 0) begin o_s = 1'b0; o_d = 1'b0; end
        else if (j <= REPLY_BITS) begin o_s = (j % 2) == 1; o_d = pattern(j); end
        else begin o_s = 1'b1; o_d = (fault == 4'd6) && ((j - REPLY_BITS) <= 3); end
      end
      default: ;
    endcase
    // next state
    case (st)
      PWR: begin
        n_pwr_cnt = pwr_cnt + 1;
        if (!aux) n_aux_low_seen = 1'b1;
        go = (n_idle_cnt >= TPP && (!need_aux || (aux && n_aux_low_seen))) || (fault == 4'd2 && n_pwr_cnt >= 4 && !need_aux);
        if (go) begin n_st = CONN; n_cnt = 0; end
      end
      CONN: begin
        n_cnt = cnt + 1;
        if (n_cnt >= conn_n) begin n_st = HOLD; n_cnt = 0; end
      end
      HOLD: begin
        n_cnt = cnt + 1;
        if (n_cnt >= hold_n) begin n_st = UP; n_cnt = 0; n_prev_idle = 1'b1; n_rx_active = 1'b0; end
      end
      UP: begin
        if (aux && !prev_aux) begin
          n_st = PWR; n_need_aux = 1'b1; n_aux_low_seen = 1'b0; n_pwr_cnt = 0; n_rx_active = 1'b0; n_susp = 1'b0;
        end else begin
          if (!rx_active && prev_idle && !bus_s && !bus_d) begin
            n_rx_active = 1'b1; n_rx_idle = 0; n_low_cnt = 1;
          end else if (rx_active) begin
            n_low_cnt = (!bus_s && !bus_d) ? low_cnt + 1 : 0;
            n_rx_idle = idle ? rx_idle + 1 : 0;
            if (n_low_cnt >= 3) n_rx_active = 1'b0;
            else if (n_rx_idle >= TPP) begin n_rx_active = 1'b0; n_st = TXW; n_cnt = 0; end
          end
          if (idle && n_idle_cnt >= susp_n) n_susp = 1'b1;
          else if (!idle) n_susp = 1'b0;
          if (n_st == UP && wake_req && n_susp && n_idle_cnt >= wake_idle_n) begin n_st = WAKE; n_cnt = 0; end
        end
        n_prev_idle = idle;
      end
      TXW: begin
        n_cnt = cnt + 1;
        if (n_cnt >= 4) begin n_st = TX; n_cnt = 0; end
      end
      TX: begin
        n_cnt = cnt + 1;
        tail = (fault == 4'd6) ? 8 : hold_n;
        if (n_cnt > REPLY_BITS + tail) begin n_st = UP; n_cnt = 0; n_prev_idle = 1'b1; end
      end
      WAKE: begin
        n_cnt = cnt + 1;
        if (n_cnt >= wake_n) begin n_st = HOLD; n_cnt = 0; n_susp = 1'b0; end
      end
      default: ;
    endcase
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      st <= PWR; cnt <= 0; idle_cnt <= 0; rx_idle <= 0; low_cnt <= 0; pwr_cnt <= 0;
      prev_idle <= 1'b0; rx_active <= 1'b0; need_aux <= 1'b0; susp <= 1'b0; prev_aux <= 1'b0; aux_low_seen <= 1'b0;
      b <= 32'd0;
    end else begin
      st <= n_st; cnt <= n_cnt; idle_cnt <= n_idle_cnt; rx_idle <= n_rx_idle; low_cnt <= n_low_cnt; pwr_cnt <= n_pwr_cnt;
      prev_idle <= n_prev_idle; rx_active <= n_rx_active; need_aux <= n_need_aux; susp <= n_susp; prev_aux <= aux;
      aux_low_seen <= n_aux_low_seen;
      b <= {25'd0, (fault == 4'd8), rx_active, susp, (st == UP || st == TXW || st == TX || st == WAKE), o_d, o_s, o_oe};
    end
  end
endmodule
