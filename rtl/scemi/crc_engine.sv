// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The DUT of the SCE-MI pipe example: a message checksum engine. It takes one 32-bit word per clock (in_valid) and, at the word that
// carries in_last, reports for the message: the CRC-32 (IEEE 802.3, reflected, init and final xor 0xFFFFFFFF, over the little endian
// bytes of the words), the number of words and the 32-bit sum of the words. One result strobe (out_valid) per message.
`timescale 1ps/1ps

module crc_engine (
  input  logic        clk,
  input  logic        rst,
  input  logic        in_valid,
  input  logic [31:0] in_data,
  input  logic        in_last,
  output logic        out_valid,
  output logic [31:0] out_crc,
  output logic [31:0] out_len,
  output logic [31:0] out_sum
);
  function automatic logic [31:0] crc_word(input logic [31:0] c, input logic [31:0] w);
    logic [31:0] r;
    logic fb;
    r = c;
    for (int i = 0; i < 32; i++) begin
      fb = r[0] ^ w[i];
      r = (r >> 1) ^ (fb ? 32'hEDB88320 : 32'h0);
    end
    return r;
  endfunction

  logic [31:0] crc, len, sum;

  // +SCEMI_RTLFAULT=1: the engine reports a wrong CRC for messages whose length is a multiple of 4 (the host scoreboard must catch it)
  int rtlfault = 0;
  initial begin
    if (!$value$plusargs("SCEMI_RTLFAULT=%d", rtlfault)) rtlfault = 0;
  end

  always_ff @(posedge clk) begin
    out_valid <= 1'b0;
    if (rst) begin
      crc <= 32'hFFFFFFFF;
      len <= 32'd0;
      sum <= 32'd0;
    end else if (in_valid) begin
      if (in_last) begin
        out_valid <= 1'b1;
        out_crc <= ~crc_word(crc, in_data) ^ ((rtlfault == 1 && len[1:0] == 2'd3) ? 32'h8 : 32'h0);
        out_len <= len + 32'd1;
        out_sum <= sum + in_data;
        crc <= 32'hFFFFFFFF;
        len <= 32'd0;
        sum <= 32'd0;
      end else begin
        crc <= crc_word(crc, in_data);
        len <= len + 32'd1;
        sum <= sum + in_data;
      end
    end
  end
endmodule
