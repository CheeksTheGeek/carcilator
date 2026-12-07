// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// pipe_width_adapter: between the one-symbol-per-symbol-time pipe_mac and a 16- (W = 2) or 32-bit (W = 4) PIPE PHY (Rev 7.1 section 3,
// Table 3-1: PCLK 500 MHz gives TxDataValid / RxDataValid one in 2W PCLKs at 2.5 GT/s and one in W at 5.0 GT/s).
//
//   transmit: the MAC's symbols (TxDataValid marks each one; one per 2 PCLKs at 2.5 GT/s, one per PCLK at 5.0 GT/s) are packed W at a
//             time into a word, symbol 0 in the low byte and its K bit in TxDataK[0]; the word goes out with one TxDataValid pulse
//             when it is complete, and TxElecIdle is updated only with that pulse (it is qualified by TxDataValid, section 8.19).
//             The word position counts every MAC symbol from the release of Reset#, so the MAC (which counts the same way) can
//             place COM of an electrical idle ordered set in symbol 0 of a word.
//   receive:  a word (RxDataValid pulse with RxValid) is split into W symbols, one per symbol time (`sp` PCLKs apart: 2 at 2.5 GT/s,
//             1 at 5.0 GT/s, from the MAC's Rate), each presented with RxValid and RxDataValid to the 8-bit MAC.
// Nothing else is touched: power, rate, detect, status, message bus and PCLK handshake go straight from the MAC to the PHY.
`timescale 1ps/1ps

module pipe_width_adapter #(parameter W = 2)
(
  input                  pclk,
  input                  reset_n,
  input                  rate_hi,            // the MAC's Rate (0: 2.5 GT/s, 1: 5.0 GT/s)
  // MAC side (8-bit)
  input  [7:0]           m_tx_data,
  input                  m_tx_data_k,
  input                  m_tx_data_valid,
  input                  m_tx_elec_idle,
  output reg [7:0]       m_rx_data,
  output reg             m_rx_data_k,
  output reg             m_rx_valid,
  output reg             m_rx_data_valid,
  // PHY side (W symbols)
  output reg [8*W-1:0]   p_tx_data,
  output reg [W-1:0]     p_tx_data_k,
  output reg             p_tx_data_valid,
  output reg             p_tx_elec_idle,
  input  [8*W-1:0]       p_rx_data,
  input  [W-1:0]         p_rx_data_k,
  input                  p_rx_valid,
  input                  p_rx_data_valid
);
  integer wpos;
  reg [8*W-1:0] acc;
  reg [W-1:0]   acck;
  integer       left, tmr;
  reg [8*W-1:0] sh;
  reg [W-1:0]   shk;
  reg           v_valid;
  reg [7:0]     v_data;
  reg           v_k;

  initial begin
    wpos = 0; acc = 0; acck = 0; left = 0; tmr = 0; sh = 0; shk = 0;
    p_tx_data = 0; p_tx_data_k = 0; p_tx_data_valid = 0; p_tx_elec_idle = 1'b1;
    m_rx_data = 0; m_rx_data_k = 0; m_rx_valid = 0; m_rx_data_valid = 0;
  end

  always @(posedge pclk) begin
    // ---- transmit
    p_tx_data_valid <= 1'b0;
    if (!reset_n) begin
      wpos = 0;
    end else if (m_tx_data_valid) begin
      acc[8 * wpos +: 8] = m_tx_data;
      acck[wpos] = m_tx_data_k;
      if (wpos == W - 1) begin
        p_tx_data <= acc;
        p_tx_data_k <= acck;
        p_tx_data_valid <= 1'b1;
        p_tx_elec_idle <= m_tx_elec_idle;
        wpos = 0;
      end else wpos = wpos + 1;
    end
    // during reset the idle value is the reset value
    if (!reset_n) p_tx_elec_idle <= 1'b1;

    // ---- receive: emit the next symbol of the current word, then take a newly arrived word (its first symbol follows next cycle)
    v_valid = 1'b0; v_data = 8'h00; v_k = 1'b0;
    if (left != 0) begin
      if (tmr == 0) begin
        v_valid = 1'b1; v_data = sh[7:0]; v_k = shk[0];
        sh = sh >> 8; shk = shk >> 1; left = left - 1; tmr = (rate_hi ? 1 : 2) - 1;
      end else tmr = tmr - 1;
    end
    if (p_rx_valid && p_rx_data_valid) begin
      sh = p_rx_data; shk = p_rx_data_k; left = W; tmr = 0;
    end
    m_rx_valid <= v_valid; m_rx_data_valid <= v_valid;
    if (v_valid) begin m_rx_data <= v_data; m_rx_data_k <= v_k; end
  end
endmodule
