// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// LFSR data training reference model of the E2E controller: the generator and the lane pipeline of JESD239F 5.4.1.5 (the example RTL modules
// g7_prbs_lookahead, g7_3b2s_enc and g7_data_lane), written here from the specification text and independent of the crate crates/gddr7. Included
// inside module tb. Symbol codes: -1 = 00, 0 = 01, +1 = 11 (Table 4); a lane word is 16 symbols, symbol 0 in bits [1:0].

// the 42 bit lookahead stream: bits [14:0] (PRBS11: [10:0]) are the seed, bit n = bit n-15 ^ bit n-14 (x^15 + x^14 + 1) or bit n-11 ^ bit n-9 (x^11 + x^9 + 1)
function automatic logic [41:0] lf_stream(input logic [14:0] seed, input bit p11);
  logic [41:0] b;
  b = '0;
  if (p11) begin
    b[10:0] = seed[10:0];
    for (int i = 11; i < 42; i++) b[i] = b[i-11] ^ b[i-9];
  end else begin
    b[14:0] = seed;
    for (int i = 15; i < 42; i++) b[i] = b[i-15] ^ b[i-14];
  end
  return b;
endfunction

// Table 5: three bits to two symbols {S1, S0}
function automatic logic [3:0] lf_enc(input logic [2:0] x);
  logic [3:0] r;
  case (x)
    3'b000: r = 4'b0100;
    3'b001: r = 4'b0011;
    3'b010: r = 4'b1100;
    3'b011: r = 4'b0111;
    3'b100: r = 4'b0000;
    3'b101: r = 4'b0001;
    3'b110: r = 4'b1101;
    default: r = 4'b1111;
  endcase
  return r;
endfunction

function automatic logic [55:0] lf_sym56(input logic [41:0] b);
  logic [55:0] s;
  for (int i = 0; i < 14; i++) s[4*i +: 4] = lf_enc(b[3*i +: 3]);
  return s;
endfunction

// one lane: 4:1 symbol shift, inversion (0 stays), lane mask (+1), eye mask {raw[1] & ~eye[1], raw[0] | eye[0]}
function automatic logic [31:0] lf_lane(input logic [55:0] s, input logic [1:0] sh, input bit inv, input bit msk, input logic [1:0] eye);
  logic [31:0] sel, o;
  logic [1:0] r;
  case (sh)
    2'b00: sel = s[31:0];
    2'b01: sel = s[39:8];
    2'b10: sel = s[47:16];
    default: sel = s[55:24];
  endcase
  for (int i = 0; i < 16; i++) begin
    r = sel[2*i +: 2];
    if (inv && r != 2'b01) r = ~r;
    r = r | {2{msk}};
    r = {r[1] & ~eye[1], r[0] | eye[0]};
    o[2*i +: 2] = r;
  end
  return o;
endfunction
