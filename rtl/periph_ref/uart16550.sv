// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// uart16550: a 16550-compatible UART written from the TL16C550D datasheet (SLLS597E): 16-byte transmit and receive FIFOs (FCR0 = 1) or
// single holding registers (16450 mode), FCR trigger levels 1/4/8/14 and FIFO resets, IER, IIR with the priorities of Table 5 (line
// status, received data available, character time-out, THRE, modem status), LCR (5-8 bits, parity incl. stick, 1/1.5/2 stop, break
// control, DLAB), MCR with loopback, LSR (DR OE PE FE BI THRE TEMT and the FIFO error bit), MSR with the delta bits, scratch register,
// the baud generator (a 16x tick every `divisor` clk cycles), and the THRE interrupt delay rule ("FIFO interrupt mode operation").
// The register-level model of this device is periph::uart::U16550 (crates/periph/src/uart/u16550.rs); its choices are copied here:
//   * modem pins are logical (HIGH = asserted), not the active-low pins of the part;
//   * the FIFO "becomes empty" when its last byte moves into the shift register; the interrupt is delayed (FIFO mode, no two bytes in
//     the FIFO at once since it was empty, not the first one after FCR0 changed) by frame time minus one bit time;
//   * a write within one bit time of a write to an idle transmitter counts as "two bytes at once";
//   * the register bus is synchronous: wr / rd for one cycle with addr and wdata; rdata is valid from the next cycle (read side effects
//     happen at that clock edge);
//   * only the first stop bit is checked by the receiver, which waits for a HIGH line after a framing error or break.
//
// fault (simulation only, selected by the testbench with +FAULT=n):
//   1  the THRE interrupt is not delayed in FIFO mode (checker UART-S4)
//   2  the THRE interrupt comes 8 times too late (UART-S5)
//   3  IIR priority: received data available above line status (UART-S6, when both are pending)
//   4  the MSR delta CTS bit is never set (UART-S7)
//   5  the trigger level 4 acts as 8 (UART-S6: INTRPT missing)
//   6  an overrun does not set LSR bit 1 (UART-S7)
//   7  RBR returns data bit 0 inverted (scoreboard)
//   8  no character time-out interrupt (UART-S6)
//   9  the transmitter's last stop bit is half a bit short (line checker UART-R4)
//   10 the transmitter's bit time is one extra clock per tick (line checker UART-R3)
//   11 the THRE interrupt is delayed by a whole character time instead of one character minus the last stop bit (UART-S5: one bit late)
//   12 the THRE interrupt is delayed by one character time minus two bit times (UART-S4: one bit early)

module uart16550 (
  input  logic       clk,
  input  logic       rst_n,
  input  logic [2:0] addr,
  input  logic       wr,
  input  logic       rd,
  input  logic [7:0] wdata,
  output logic [7:0] rdata,
  input  logic       sin,
  input  logic       cts,
  input  logic       dsr,
  input  logic       ri,
  input  logic       dcd,
  output logic       sout,
  output logic       rts,
  output logic       dtr,
  output logic       out1,
  output logic       out2,
  output logic       intr,
  input  logic [3:0] fault
);
  // ---- registers
  logic [3:0] ier;
  logic       fifo_en;
  logic [1:0] trig_sel;
  logic [7:0] lcr, scr, dll, dlm;
  logic [4:0] mcr;
  wire        dlab = lcr[7];
  wire        lb = mcr[4];
  wire [15:0] divisor = {dlm, dll};
  wire [4:0]  nb = 5'd5 + {3'b0, lcr[1:0]};
  wire        par_en = lcr[3];
  wire [9:0]  stop_ticks = !lcr[2] ? 10'd16 : ((lcr[1:0] == 2'd0) ? 10'd24 : 10'd32);
  wire [9:0]  frame_ticks = 10'd16 * ({5'd0, nb} + 10'd1 + {9'd0, par_en}) + stop_ticks;
  wire [9:0]  tx_end = frame_ticks - ((fault == 4'd9) ? 10'd8 : 10'd0);
  wire [7:0]  dmask = 8'((9'd1 << nb) - 9'd1);
  wire [4:0]  trig_lvl = (trig_sel == 2'd0) ? 5'd1 : (trig_sel == 2'd1) ? ((fault == 4'd5) ? 5'd8 : 5'd4) : (trig_sel == 2'd2) ? 5'd8 : 5'd14;

  function automatic logic pbit(input logic [7:0] d, input logic [1:0] kind);
    logic x;
    x = ^d;
    case (kind)
      2'b00: pbit = ~x;      // odd
      2'b01: pbit = x;       // even
      2'b10: pbit = 1'b1;    // mark
      default: pbit = 1'b0;  // space
    endcase
  endfunction

  // ---- baud generator: a tick every `divisor` clk cycles (the transmitter's tick can be slowed by fault 10)
  logic [15:0] dcnt, dcnt_t;
  logic        tick, ttick;

  // ---- FIFOs and shift registers
  logic [7:0] txf [16];
  logic [7:0] rxf [16];
  logic [2:0] rxe [16];     // {bi, fe, pe}
  int         tcnt, twp, trp, rcnt, rwp, rrp;
  logic       tx_busy;
  logic [9:0] tx_t;
  logic [7:0] tsh;
  logic [4:1] lsr_l;        // latched {BI, FE, PE, OE}
  logic [3:0] msr_d;        // {DDCD, TERI, DDSR, DCTS}
  logic [7:0] last_rbr;
  logic       thre_int, thre_pend, two_seen, first_after_fcr, timeout;
  logic [11:0] thre_cnt;
  logic [5:0] idle_win;
  logic [15:0] to_cnt;

  // ---- transmitter output
  logic       tx_level;
  always_comb begin
    logic [5:0] pos;
    pos = tx_t[9:4];
    if (!tx_busy) tx_level = 1'b1;
    else if (pos == 6'd0) tx_level = 1'b0;
    else if (pos <= {1'b0, nb}) tx_level = tsh[pos - 6'd1];
    else if (par_en && pos == {1'b0, nb} + 6'd1) tx_level = pbit(tsh, {lcr[5], lcr[4]});
    else tx_level = 1'b1;
  end
  assign sout = lb ? 1'b1 : (tx_level && !lcr[6]);
  assign rts = !lb && mcr[1];
  assign dtr = !lb && mcr[0];
  assign out1 = !lb && mcr[2];
  assign out2 = !lb && mcr[3];

  // ---- modem status levels
  logic [3:0] mpin;       // synchronised pins {dcd, ri, dsr, cts}
  logic [3:0] mpin_q;
  logic [3:0] mlvl, mlvl_q;
  assign mlvl = lb ? {mcr[3], mcr[2], mcr[0], mcr[1]} : mpin_q;

  // ---- receiver sync
  logic [1:0] rxs;
  wire        rx_line = lb ? tx_level : sin;
  wire        rx_in = rxs[1];
  typedef enum logic [1:0] {R_IDLE, R_SAMP, R_MARK} rst_t;
  rst_t       rs;
  logic [3:0] rtk;
  logic [4:0] ridx;
  logic [7:0] rsh;
  logic       rpar;

  // ---- status
  logic       fifo_err;
  always_comb begin
    fifo_err = 1'b0;
    for (int i = 0; i < 16; i++) begin
      if (i < rcnt && rxe[(rrp + i) % 16] != 3'd0) fifo_err = 1'b1;
    end
  end
  wire [7:0] lsr_now = {fifo_en && fifo_err, tcnt == 0 && !tx_busy, tcnt == 0, lsr_l[4], lsr_l[3], lsr_l[2], lsr_l[1], rcnt != 0};
  wire       rda = fifo_en ? (rcnt >= int'(trig_lvl)) : (rcnt != 0);
  wire       ls_p = ier[2] && (lsr_l != 4'd0);
  wire       rd_p = ier[0] && rda;
  wire       to_p = ier[0] && fifo_en && timeout;
  wire       th_p = ier[1] && thre_int;
  wire       ms_p = ier[3] && (msr_d != 4'd0);
  logic [3:0] iid;
  always_comb begin
    if (fault == 4'd3 && rd_p) iid = 4'h4;
    else if (ls_p) iid = 4'h6;
    else if (rd_p) iid = 4'h4;
    else if (to_p) iid = 4'hC;
    else if (th_p) iid = 4'h2;
    else if (ms_p) iid = 4'h0;
    else iid = 4'h1;
  end
  wire [7:0] iir_now = {fifo_en, fifo_en, 2'b00, iid};
  assign intr = iid[0] == 1'b0;

  wire [7:0] rbr_now = (rcnt != 0) ? rxf[rrp] : last_rbr;

  always_ff @(posedge clk) begin : main
    int n_t, n_r, twp_n, trp_n, rwp_n, rrp_n;
    logic [4:1] lsr_n;
    logic [3:0] msr_n;
    logic thre_n, pend_n, two_n, first_n, to_n;
    logic [11:0] thc_n;
    logic [5:0] idle_n;
    logic [15:0] toc_n;
    logic [2:0] e;
    logic brk, pe_raw;
    logic [11:0] dly;
    logic [7:0] rd_v;
    logic [3:0] mdelta;
    if (!rst_n) begin
      ier <= 0; fifo_en <= 0; trig_sel <= 0; lcr <= 0; scr <= 0; dll <= 0; dlm <= 0; mcr <= 0;
      dcnt <= 0; dcnt_t <= 0; tick <= 0; ttick <= 0;
      tcnt <= 0; twp <= 0; trp <= 0; rcnt <= 0; rwp <= 0; rrp <= 0;
      tx_busy <= 0; tx_t <= 0; tsh <= 0;
      lsr_l <= 0; msr_d <= 0; last_rbr <= 0;
      thre_int <= 0; thre_pend <= 0; two_seen <= 0; first_after_fcr <= 0; timeout <= 0; thre_cnt <= 0; idle_win <= 0; to_cnt <= 0;
      rxs <= 2'b11; rs <= R_IDLE; rtk <= 0; ridx <= 0; rsh <= 0; rpar <= 0;
      mpin <= {dcd, ri, dsr, cts}; mpin_q <= {dcd, ri, dsr, cts}; mlvl_q <= {dcd, ri, dsr, cts};
      rdata <= 0;
    end else begin
      n_t = tcnt; n_r = rcnt; twp_n = twp; trp_n = trp; rwp_n = rwp; rrp_n = rrp;
      lsr_n = lsr_l; msr_n = msr_d; thre_n = thre_int; pend_n = thre_pend; two_n = two_seen; first_n = first_after_fcr;
      to_n = timeout; thc_n = thre_cnt; idle_n = idle_win; toc_n = to_cnt;
      // baud ticks
      if (divisor == 16'd0) begin
        dcnt <= 0; tick <= 0;
      end else if (dcnt + 16'd1 >= divisor) begin
        dcnt <= 0; tick <= 1'b1;
      end else begin
        dcnt <= dcnt + 16'd1; tick <= 1'b0;
      end
      if (divisor == 16'd0) begin
        dcnt_t <= 0; ttick <= 0;
      end else if (dcnt_t + 16'd1 >= divisor + ((fault == 4'd10) ? 16'd1 : 16'd0)) begin
        dcnt_t <= 0; ttick <= 1'b1;
      end else begin
        dcnt_t <= dcnt_t + 16'd1; ttick <= 1'b0;
      end
      // modem inputs (two stages) and the delta bits
      mpin <= {dcd, ri, dsr, cts};
      mpin_q <= mpin;
      mlvl_q <= mlvl;
      mdelta = 4'd0;
      if (mlvl[0] != mlvl_q[0] && fault != 4'd4) mdelta[0] = 1'b1;
      if (mlvl[1] != mlvl_q[1]) mdelta[1] = 1'b1;
      if (mlvl_q[2] && !mlvl[2]) mdelta[2] = 1'b1;
      if (mlvl[3] != mlvl_q[3]) mdelta[3] = 1'b1;
      msr_n = msr_n | mdelta;
      // receiver line synchroniser
      rxs <= {rxs[0], rx_line};

      // ---- transmitter (shift register, FIFO empty event)
      if (ttick) begin
        if (idle_n != 0) idle_n = idle_n - 6'd1;
        if (pend_n) begin
          if (thc_n <= 12'd1) begin thre_n = 1'b1; pend_n = 1'b0; end
          else thc_n = thc_n - 12'd1;
        end
        if (tx_busy && tx_t + 10'd1 < tx_end) tx_t <= tx_t + 10'd1;
        else if (n_t > 0) begin
          tsh <= txf[trp_n] & dmask;
          trp_n = (trp_n == 15) ? 0 : trp_n + 1;
          n_t = n_t - 1;
          tx_busy <= 1'b1;
          tx_t <= 0;
          if (n_t == 0) begin
            // the FIFO / THR has just emptied: the THRE interrupt condition
            if (fifo_en && !two_n && !first_n && fault != 4'd1) begin
              dly = {2'd0, frame_ticks} - 12'd16;
              if (fault == 4'd2) dly = dly * 12'd8;
              if (fault == 4'd11) dly = dly + 12'd16;
              if (fault == 4'd12) dly = dly - 12'd16;
              pend_n = 1'b1;
              thc_n = dly;
            end else thre_n = 1'b1;
            first_n = 1'b0;
            two_n = 1'b0;
          end
        end else tx_busy <= 1'b0;
      end

      // ---- receiver (16x oversampling, mid-bit sampling)
      if (tick) begin
        if (toc_n != 16'hFFFF) toc_n = toc_n + 16'd1;
        if (fifo_en && rcnt != 0 && !to_n && fault != 4'd8 && (toc_n + 16'd1 >= 16'd4 * {6'd0, frame_ticks})) to_n = 1'b1;
        case (rs)
          R_IDLE: if (!rx_in) begin
            rs <= R_SAMP; rtk <= 0; ridx <= 0; rsh <= 0;
          end
          R_MARK: if (rx_in) rs <= R_IDLE;
          R_SAMP: begin
            if (rtk == ((ridx == 0) ? 4'd7 : 4'd15)) begin
              rtk <= 0;
              if (ridx == 0) begin
                if (rx_in) rs <= R_IDLE; else ridx <= 5'd1;
              end else if (ridx <= nb) begin
                rsh[ridx - 5'd1] <= rx_in;
                ridx <= ridx + 5'd1;
              end else if (par_en && ridx == nb + 5'd1) begin
                rpar <= rx_in;
                ridx <= ridx + 5'd1;
              end else begin
                // the stop bit
                brk = !rx_in && rsh == 8'd0 && (!par_en || !rpar);
                pe_raw = par_en && (pbit(rsh, {lcr[5], lcr[4]}) != rpar);
                e = {brk, !rx_in && !brk, pe_raw && !brk};
                rs <= rx_in ? R_IDLE : R_MARK;
                if (n_r >= (fifo_en ? 16 : 1)) begin
                  if (fault != 4'd6) lsr_n[1] = 1'b1;
                end else begin
                  rxf[rwp_n] <= rsh;
                  rxe[rwp_n] <= e;
                  rwp_n = (rwp_n == 15) ? 0 : rwp_n + 1;
                  if (n_r == 0) lsr_n = lsr_n | {e[2], e[1], e[0], 1'b0};
                  n_r = n_r + 1;
                  toc_n = 16'd0;
                  to_n = 1'b0;
                end
              end
            end else rtk <= rtk + 4'd1;
          end
          default: rs <= R_IDLE;
        endcase
      end

      // ---- register bus
      if (wr) begin
        case ({dlab, addr})
          4'b1_000: dll <= wdata;
          4'b1_001: dlm <= wdata;
          4'b0_000: begin
            // THR
            if (fifo_en) begin
              if (n_t != 0 || idle_n != 0) two_n = 1'b1;
              else if (!tx_busy) idle_n = 6'd16;
            end
            if (n_t >= (fifo_en ? 16 : 1)) begin
              if (!fifo_en) begin
                // the single holding register is overwritten
                txf[(trp_n + n_t - 1) % 16] <= wdata;
              end
            end else begin
              txf[(trp_n + n_t) % 16] <= wdata;
              n_t = n_t + 1;
            end
            thre_n = 1'b0;
            pend_n = 1'b0;
          end
          4'b0_001: begin
            if (!ier[1] && wdata[1] && n_t == 0) begin
              thre_n = 1'b1;
              first_n = 1'b0;
            end
            ier <= wdata[3:0];
          end
          4'b0_010, 4'b1_010: begin
            if (wdata[0] != fifo_en) begin
              fifo_en <= wdata[0];
              n_r = 0; rwp_n = 0; rrp_n = 0;
              n_t = 0; twp_n = 0; trp_n = 0;
              to_n = 1'b0;
              first_n = 1'b1; two_n = 1'b0; pend_n = 1'b0; idle_n = 6'd0;
            end
            if (wdata[0]) begin
              if (wdata[1]) begin n_r = 0; rwp_n = 0; rrp_n = 0; to_n = 1'b0; end
              if (wdata[2] && n_t != 0) begin
                n_t = 0; twp_n = 0; trp_n = 0; thre_n = 1'b1; two_n = 1'b0;
              end
              trig_sel <= wdata[7:6];
            end
          end
          4'b0_011, 4'b1_011: lcr <= wdata;
          4'b0_100, 4'b1_100: mcr <= wdata[4:0];
          4'b0_111, 4'b1_111: scr <= wdata;
          default: ;
        endcase
        // the write pointer of the TX FIFO: derived from the read pointer and the count
      end
      twp_n = (trp_n + n_t) % 16;

      rd_v = 8'd0;
      if (rd) begin
        case ({dlab, addr})
          4'b1_000: rd_v = dll;
          4'b1_001: rd_v = dlm;
          4'b0_000: begin
            rd_v = rbr_now ^ ((fault == 4'd7) ? 8'h01 : 8'h00);
            if (rcnt != 0) begin
              last_rbr <= rxf[rrp];
              rrp_n = (rrp == 15) ? 0 : rrp + 1;
              n_r = n_r - 1;
              to_n = 1'b0;
              toc_n = 16'd0;
              if (rcnt > 1) lsr_n = lsr_n | {rxe[(rrp + 1) % 16][2], rxe[(rrp + 1) % 16][1], rxe[(rrp + 1) % 16][0], 1'b0};
            end
          end
          4'b0_001: rd_v = {4'd0, ier};
          4'b0_010, 4'b1_010: begin
            rd_v = iir_now;
            if (iid == 4'h2) thre_n = 1'b0;
          end
          4'b0_011, 4'b1_011: rd_v = lcr;
          4'b0_100, 4'b1_100: rd_v = {3'd0, mcr};
          4'b0_101, 4'b1_101: begin
            rd_v = lsr_now;
            lsr_n = 4'd0;
          end
          4'b0_110, 4'b1_110: begin
            rd_v = {mlvl[3], mlvl[2], mlvl[1], mlvl[0], msr_d};
            msr_n = mdelta;
          end
          default: rd_v = scr;
        endcase
        rdata <= rd_v;
      end

      tcnt <= n_t; rcnt <= n_r; twp <= twp_n; trp <= trp_n; rwp <= rwp_n; rrp <= rrp_n;
      lsr_l <= lsr_n; msr_d <= msr_n; thre_int <= thre_n; thre_pend <= pend_n; two_seen <= two_n; first_after_fcr <= first_n;
      timeout <= to_n; thre_cnt <= thc_n; idle_win <= idle_n; to_cnt <= toc_n;
    end
  end
endmodule
