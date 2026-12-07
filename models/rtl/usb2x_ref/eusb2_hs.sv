// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// The high-speed side of eUSB2: an HS repeater that forwards a packet (consumes SYNC bits, adds EOP dribble), the eUSB2 V2.0 HSx
// transmitter (40-bit SYNC, LFSR scrambling, bit stuffing, inter-packet delay) and a high bandwidth isochronous IN device (DATA PID
// sequence). The RTL twin of the Rust `HsDev` (crates/usb/src/eusb2_hs.rs). One tick = half an HS UI (TICK_PS = 1042; the bench computes
// its time as n * 3125 / 3 ps); a symbol lasts two ticks.
//   a (bench -> RTL): [1:0] input symbol (0 idle 1 J 2 K 3 SE0) [3:2] mode (0 repeater 1 HSx 2 isochronous IN) [4] start
//                     [11:8] count (HSx packets, iso transactions) [23:16] payload length [31:24] PID
//   b (RTL -> bench): [1:0] symbol [2] valid [3] new UI (HSx) [4] dribble [5] transaction [8:6] DATA PID [11:9] bcdUSB (2: 0220H)
//                     [31:16] size
// fault: repeater 1 consumes 7 SYNC bits (EUSB-24), 2 first forwarded bit a partial J (EUSB-24), 3 dribble of 10 ticks (EUSB-25),
//        4 SE0 in the dribble (EUSB-25); HSx 1 the next packet after 31 bit times (EUSB-29), 2 third byte not scrambled (EUSB-28),
//        3 SYNC of 23 K (EUSB-27), 4 no stuffed 0 (EUSB-28); iso 1 seven transactions, 2 sequence 2 1 0 2 for four, 3 a non-last
//        packet of 1000 bytes, 4 bcdUSB 0200H (all EUSB-26).
`timescale 1ps/1ps

module eusb2_hs #(
  parameter int TICK_PS = 1042
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam logic [1:0] H_IDLE = 2'd0, H_WAIT = 2'd1, H_FWD = 2'd2, H_DRIB = 2'd3;

  wire [1:0] i_sym = a[1:0];
  wire [1:0] i_mode = a[3:2];
  wire i_start = a[4];
  wire [3:0] i_count = a[11:8];
  wire [7:0] i_len = a[23:16];
  wire [7:0] i_pid = a[31:24];

  // repeater
  logic [1:0] hst;
  int hj, hcnt;
  // HSx
  logic tx, phase, pending, ended;
  int pkt, npk, ui, gap, lb, ones;
  logic [15:0] lfsr;
  logic [1:0] cur, symo;
  logic [7:0] plen, ppid;
  // iso
  logic iso_on;
  int iso_i, iso_n;

  logic [1:0] n_hst;
  int n_hj, n_hcnt;
  logic n_tx, n_phase, n_pending, n_ended, n_iso_on;
  int n_pkt, n_npk, n_ui, n_gap, n_lb, n_ones, n_iso_i, n_iso_n;
  logic [15:0] n_lfsr;
  logic [1:0] n_cur;
  logic [7:0] n_plen, n_ppid;
  logic [1:0] o_sym;
  logic o_valid, o_ui, o_dribble, o_txn;
  logic [2:0] o_pid, o_bcd;
  logic [15:0] o_size;
  int s, d, ipg, k, n, nb, bytei, bitq;
  logic out_b, lbit;
  logic [7:0] pbyte;

  function automatic logic [1:0] sync_sym(input int idx, input logic [3:0] f);
    int lim;
    begin
      lim = (f == 4'd3) ? 23 : 24;
      if (idx < lim) sync_sym = 2'd2;
      else if (f == 4'd3 && idx == 23) sync_sym = 2'd1;
      else if (idx < 38) sync_sym = ((idx - 24) % 2 == 0) ? 2'd2 : 2'd1;
      else sync_sym = 2'd2;
    end
  endfunction

  always_comb begin
    n_hst = hst; n_hj = hj; n_hcnt = hcnt;
    n_tx = tx; n_phase = phase; n_pending = pending; n_ended = ended; n_iso_on = iso_on;
    n_pkt = pkt; n_npk = npk; n_ui = ui; n_gap = gap; n_lb = lb; n_ones = ones; n_iso_i = iso_i; n_iso_n = iso_n;
    n_lfsr = lfsr; n_cur = cur; n_plen = plen; n_ppid = ppid;
    o_sym = 2'd0; o_valid = 1'b0; o_ui = 1'b0; o_dribble = 1'b0; o_txn = 1'b0; o_pid = 3'd0; o_bcd = 3'd0; o_size = 16'd0;
    s = 0; d = 0; ipg = 0; k = 0; n = 0; nb = 0; bytei = 0; bitq = 0; out_b = 1'b0; lbit = 1'b0; pbyte = 8'd0;

    if (i_mode == 2'd0) begin
      s = (fault == 4'd1) ? 13 : (fault == 4'd2) ? 7 : 5;
      case (hst)
        H_IDLE: begin
          if (i_sym != 2'd0 && i_sym != 2'd3) begin n_hst = H_WAIT; n_hj = 0; end
        end
        H_WAIT, H_FWD: begin
          n_hj = hj + 1;
          if (n_hj >= s) begin
            n_hst = H_FWD;
            o_sym = i_sym;
            o_valid = 1'b1;
            if (i_sym == 2'd3) begin n_hst = H_DRIB; n_hcnt = 0; o_sym = 2'd0; end
          end
        end
        default: ;
      endcase
      if (n_hst == H_DRIB) begin
        d = (fault == 4'd3) ? 10 : 4;
        o_valid = 1'b1;
        o_dribble = (n_hcnt < d);
        if (n_hcnt < d) begin
          if (fault == 4'd4 && n_hcnt < 2) o_sym = 2'd3;
          else if ((n_hcnt / 2) % 2 == 0) o_sym = 2'd1;
          else o_sym = 2'd2;
        end else begin
          o_sym = 2'd3;
          if (i_sym != 2'd3) begin n_hst = H_IDLE; o_sym = 2'd0; o_valid = 1'b0; end
        end
        n_hcnt = n_hcnt + 1;
      end
    end else if (i_mode == 2'd1) begin
      if (i_start && !tx) begin
        n_tx = 1'b1; n_pkt = 0; n_npk = (i_count == 4'd0) ? 1 : i_count; n_ui = 0; n_phase = 1'b0; n_gap = 0;
        n_plen = i_len; n_ppid = i_pid; n_lb = 0; n_ones = 1; n_lfsr = 16'hFFFF; n_cur = 2'd2; n_pending = 1'b0; n_ended = 1'b0;
      end
      if (n_tx) begin
        if (!n_ended) begin
          // the symbol of UI `n_ui`
          o_valid = 1'b1;
          o_sym = (n_ui < 40) ? sync_sym(n_ui, fault) : n_cur;
          o_ui = !n_phase;
          if (n_phase) begin
            // advance to the next symbol at the end of this one
            n_ui = n_ui + 1;
            if (n_ui >= 40) begin
              if (n_ui == 40) begin n_lb = 0; n_ones = 1; n_cur = 2'd2; n_pending = 1'b0; n_lfsr = 16'hFFFF; end
              // the next symbol of the stream
              if (n_pending) begin
                n_cur = (n_cur == 2'd2) ? 2'd1 : 2'd2; n_ones = 0; n_pending = 1'b0;
              end else if (n_lb < 8 + 8 * n_plen) begin
                if (n_lb < 8) lbit = n_ppid[n_lb];
                else begin
                  nb = n_lb - 8;
                  bytei = nb / 8;
                  bitq = nb % 8;
                  pbyte = (bytei * 7 + 3) & 255;
                  out_b = n_lfsr[15];
                  lbit = pbyte[bitq] ^ out_b;
                  if (!(fault == 4'd2 && bytei == 2)) n_lfsr = {n_lfsr[14:0], 1'b0} ^ (out_b ? 16'h0039 : 16'h0000);
                end
                if (!lbit) n_cur = (n_cur == 2'd2) ? 2'd1 : 2'd2;
                if (lbit) begin
                  n_ones = n_ones + 1;
                  if (n_ones == 6) begin n_ones = 0; if (fault != 4'd4) n_pending = 1'b1; end
                end else n_ones = 0;
                n_lb = n_lb + 1;
              end else n_ended = 1'b1;
            end
          end
          n_phase = !n_phase;
        end else begin
          ipg = (fault == 4'd1) ? 31 : 32;
          n_gap = gap + 1;
          if (n_gap >= 2 * ipg) begin
            n_pkt = pkt + 1; n_gap = 0; n_ui = 0; n_phase = 1'b0; n_ended = 1'b0;
            n_lb = 0; n_ones = 1; n_cur = 2'd2; n_pending = 1'b0; n_lfsr = 16'hFFFF;
            if (n_pkt >= npk) n_tx = 1'b0;
          end
        end
      end
    end else begin
      if (i_start && !iso_on) begin
        n_iso_on = 1'b1; n_iso_i = 0; n_iso_n = (fault == 4'd1) ? 7 : i_count;
      end
      o_bcd = (fault == 4'd4) ? 3'd0 : 3'd2;
      if (n_iso_on) begin
        n = n_iso_n;
        k = n_iso_i;
        o_txn = 1'b1;
        if (fault == 4'd2 && n == 4 && k == 3) o_pid = 3'd2;
        else if (n <= 3) o_pid = n - 1 - k;
        else if (k < 3) o_pid = 2 - k;
        else o_pid = (n - 1 - k) % 3;
        o_size = (k + 1 == n) ? 16'd100 : (fault == 4'd3) ? 16'd1000 : 16'd1024;
        n_iso_i = n_iso_i + 1;
        if (n_iso_i >= n) n_iso_on = 1'b0;
      end
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      hst <= H_IDLE; hj <= 0; hcnt <= 0; tx <= 1'b0; phase <= 1'b0; pending <= 1'b0; ended <= 1'b0; iso_on <= 1'b0;
      pkt <= 0; npk <= 0; ui <= 0; gap <= 0; lb <= 0; ones <= 0; iso_i <= 0; iso_n <= 0;
      lfsr <= 16'hFFFF; cur <= 2'd2; plen <= 8'd0; ppid <= 8'd0;
      b <= 32'd0;
    end else begin
      hst <= n_hst; hj <= n_hj; hcnt <= n_hcnt; tx <= n_tx; phase <= n_phase; pending <= n_pending; ended <= n_ended;
      iso_on <= n_iso_on; pkt <= n_pkt; npk <= n_npk; ui <= n_ui; gap <= n_gap; lb <= n_lb; ones <= n_ones;
      iso_i <= n_iso_i; iso_n <= n_iso_n; lfsr <= n_lfsr; cur <= n_cur; plen <= n_plen; ppid <= n_ppid;
      b <= {o_size, 4'd0, o_bcd, o_pid, o_txn, o_dribble, o_ui, o_valid, o_sym};
    end
  end
endmodule
