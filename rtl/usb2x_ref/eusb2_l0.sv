// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// eUSB2 LS / FS signalling in L0 (eUSB2 1.2 4.2.3 and 3.3.3): three independent blocks, the RTL twin of the Rust `L0Dev`
// (crates/usb/src/eusb2_l0_bench.rs). One tick = a twelfth of a FS UI (TICK_PS = 6944; the bench computes its time as n * 62500 / 9 ps).
//   block A, the digital ping of eUSPn: a[0] eD+ (the EOP line, driven by the host), a[1] eD- (unused); the ping on eD- is b[0]; it starts
//            at the first falling edge of the EOP and ends after the second rising edge.
//   block B, the repeater mapping of D+ (a[2]) / D- (a[3]) to eD+ (b[1]) / eD- (b[2]): a crossover SE0 is mapped to an eD+ pulse of its
//            width, an SE0 longer than TFST becomes an EOP of 1 - 2 UI (12 - 24 ticks); after each pulse eD+ is driven low for 4 ticks
//            (27.8 ns, TeSE0_DR_LSFS 20 - 70 ns): b[3].
//   block C, the glitch filtering receiver: a[4] eD+, a[5] eD-; it declares EOP (b[4]) 3 ticks (20.8 ns, more than TFST 14 ns) into a pulse and
//            reports the toggles of eD- as data bits (b[5]) except those inside an EOP window.
// fault: 1 the ping starts 3 ticks late (EUSB-38), 2 it starts with the first rising edge of the EOP (EUSB-38), 3 it ends 3 ticks after its
//        start (EUSB-39), 4 it ends 25 ticks after the second rising edge (EUSB-39), 5 no ping (EUSB-40), 6 the repeater's EOP pulse is
//        5 ticks (EUSB-42), 7 it is 36 ticks (EUSB-42), 8 the receiver declares EOP one tick into a pulse (EUSB-43), 9 it declares only after
//        40 ticks, i.e. never for an EOP (EUSB-44), 10 it reports the toggles inside the EOP window (EUSB-44).
`timescale 1ps/1ps

module eusb2_l0 #(
  parameter int TICK_PS = 6944
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  // block A
  logic pe_prev, ping, n_pe_prev, n_ping;
  logic [1:0] a_st, n_a_st;
  int end_cnt, st_cnt, n_end, n_st;
  // block B
  logic se0_prev, ep, in_eop, n_ep, n_in_eop, se0, em, release_b, drv_out, o_ep;
  int se0_cnt, eop_age, drv, n_se0_cnt, n_age, n_drv, minw, maxw;
  // block C
  logic rp_prev, rm_prev, in_rx, pend, n_in_rx, n_pend, o_eop, o_bit, toggle, rise, fall, hp, dp, dm, rp, rm;
  int rx_cnt, n_rx_cnt, thr;

  always_comb begin
    hp = a[0]; dp = a[2]; dm = a[3]; rp = a[4]; rm = a[5];
    // ---- block A
    rise = hp && !pe_prev;
    fall = !hp && pe_prev;
    n_pe_prev = hp;
    n_a_st = a_st; n_ping = ping; n_end = end_cnt; n_st = st_cnt;
    if (rise) begin
      if (a_st == 2'd2) begin
        n_a_st = 2'd3;
        if (fault != 4'd5) n_end = (fault == 4'd4) ? 25 : (fault == 4'd3) ? -1 : 3;
      end else begin
        n_a_st = 2'd1;
        if (fault == 4'd2) n_ping = 1'b1;
      end
    end
    if (fall) begin
      if (a_st == 2'd1) begin
        n_a_st = 2'd2;
        if (fault != 4'd5 && fault != 4'd2) begin
          if (fault == 4'd1) n_st = 3;
          else begin
            n_ping = 1'b1;
            if (fault == 4'd3) n_end = 3;
          end
        end
      end else if (a_st == 2'd3) n_a_st = 2'd0;
    end
    if (n_st >= 0) begin
      if (n_st == 0) begin n_ping = 1'b1; n_st = -1; end
      else n_st = n_st - 1;
    end
    if (n_end >= 0) begin
      if (n_end == 0) begin n_ping = 1'b0; n_end = -1; end
      else n_end = n_end - 1;
    end
    // ---- block B
    se0 = !dp && !dm;
    n_se0_cnt = se0 ? (se0_prev ? se0_cnt + 1 : 1) : 0;
    n_ep = ep; n_in_eop = in_eop; n_age = eop_age; n_drv = drv;
    minw = (fault == 4'd6) ? 6 : 12;
    maxw = 24;
    if (se0 && !se0_prev) begin n_ep = 1'b1; n_in_eop = 1'b0; n_age = 0; end
    release_b = 1'b0;
    if (n_ep) begin
      n_age = n_age + 1;
      if (se0 && n_se0_cnt >= 3) n_in_eop = 1'b1;
      if (fault == 4'd7 && n_in_eop) release_b = (n_age > 36);
      else if (n_in_eop) release_b = (!se0 && n_age > minw) || (n_age > maxw);
      else release_b = !se0;
      if (release_b) begin n_ep = 1'b0; n_drv = 4; n_in_eop = 1'b0; end
      if (fault == 4'd6 && n_in_eop && n_age >= 6) begin n_ep = 1'b0; n_drv = 4; n_in_eop = 1'b0; end
    end
    o_ep = n_ep;
    em = !dp && dm;
    drv_out = 1'b0;
    if (!n_ep && n_drv > 0) begin drv_out = 1'b1; n_drv = n_drv - 1; end
    // ---- block C
    toggle = (rm != rm_prev);
    n_rx_cnt = rx_cnt; n_in_rx = in_rx; n_pend = pend; o_eop = 1'b0; o_bit = 1'b0;
    thr = (fault == 4'd8) ? 1 : (fault == 4'd9) ? 40 : 3;
    if (rp) begin
      n_rx_cnt = rx_cnt + 1;
      if (n_rx_cnt == thr) begin
        o_eop = 1'b1; n_in_rx = 1'b1;
        if (fault != 4'd10) n_pend = 1'b0;
      end
      if (toggle) begin
        if (n_in_rx && fault != 4'd10) begin
          // ignored: inside the EOP window
        end else if (fault == 4'd10 && n_in_rx) o_bit = 1'b1;
        else n_pend = 1'b1;
      end
    end else begin
      if (rp_prev && pend && !in_rx) o_bit = 1'b1;
      n_pend = 1'b0; n_rx_cnt = 0; n_in_rx = 1'b0;
      if (toggle && !rp_prev) o_bit = 1'b1;
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      pe_prev <= 1'b0; ping <= 1'b0; a_st <= 2'd0; end_cnt <= -1; st_cnt <= -1;
      se0_prev <= 1'b0; ep <= 1'b0; in_eop <= 1'b0; se0_cnt <= 0; eop_age <= 0; drv <= 0;
      rp_prev <= 1'b0; rm_prev <= 1'b0; in_rx <= 1'b0; pend <= 1'b0; rx_cnt <= 0;
      b <= 32'd0;
    end else begin
      pe_prev <= n_pe_prev; ping <= n_ping; a_st <= n_a_st; end_cnt <= n_end; st_cnt <= n_st;
      se0_prev <= se0; ep <= n_ep; in_eop <= n_in_eop; se0_cnt <= n_se0_cnt; eop_age <= n_age; drv <= n_drv;
      rp_prev <= rp; rm_prev <= rm; in_rx <= n_in_rx; pend <= n_pend; rx_cnt <= n_rx_cnt;
      b <= {26'd0, o_bit, o_eop, drv_out, em, o_ep, n_ping};
    end
  end
endmodule
