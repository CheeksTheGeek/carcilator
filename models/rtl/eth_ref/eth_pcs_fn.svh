// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// 64B/66B block encoding and decoding of IEEE 802.3-2022 49.2.4 (Figure 49-7, Table 49-1), included INSIDE a module (eth_pcs_tx.sv, eth_pcs_rx.sv). A block is {hdr[1:0], payload[63:0]}
// with the sync header bit 0 first transmitted: a data block is hdr = 2'b10 (`01` on the wire), a control block hdr = 2'b01 (`10`). The XGMII side is a 64-bit column: lane k in
// d[8k+7:8k], c[k] set for a control character.
//
// pcs_enc: ENCODE (T_BLOCK_TYPE classification, an unclassifiable column becomes the error block). pcs_dec: DECODE (R_BLOCK_TYPE, an invalid block becomes eight Error characters);
// pcs_dec returns {valid, c[7:0], d[63:0]}. Only the characters of Table 49-1 are handled: Idle 07, Error FE, Start FB, Terminate FD, Sequence 9C and the six reserved codes.

function automatic [6:0] pcs_cc(input [7:0] x);   // 7-bit control code of an XGMII control character (7'h7F: not in the table)
  case (x)
    8'h07: pcs_cc = 7'h00;
    8'hFE: pcs_cc = 7'h1E;
    8'h1C: pcs_cc = 7'h2D;
    8'h3C: pcs_cc = 7'h33;
    8'h7C: pcs_cc = 7'h4B;
    8'hBC: pcs_cc = 7'h55;
    8'hDC: pcs_cc = 7'h66;
    8'hF7: pcs_cc = 7'h78;
    default: pcs_cc = 7'h7F;
  endcase
endfunction

function automatic [7:0] pcs_xc(input [6:0] x);   // XGMII control character of a 7-bit control code (8'h00: not in the table)
  case (x)
    7'h00: pcs_xc = 8'h07;
    7'h1E: pcs_xc = 8'hFE;
    7'h2D: pcs_xc = 8'h1C;
    7'h33: pcs_xc = 8'h3C;
    7'h4B: pcs_xc = 8'h7C;
    7'h55: pcs_xc = 8'hBC;
    7'h66: pcs_xc = 8'hDC;
    7'h78: pcs_xc = 8'hF7;
    default: pcs_xc = 8'h00;
  endcase
endfunction

function automatic pcs_vc(input [7:0] d, input c);   // a valid control character other than /S/ /T/ and an ordered set
  pcs_vc = c && (pcs_cc(d) != 7'h7F);
endfunction

function automatic [65:0] pcs_eblock(input integer unused);
  integer i;
  reg [63:0] p;
  begin
    p = 64'h1E;
    for (i = 0; i < 8; i = i + 1) p[8 + 7 * i +: 7] = 7'h1E;
    pcs_eblock = {2'b01, p};
  end
endfunction

function automatic [65:0] pcs_enc(input [63:0] d, input [7:0] c);
  integer i, t;
  reg [63:0] p;
  reg okk, found;
  begin
    p = 64'h0;
    pcs_enc = pcs_eblock(0);
    if (c == 8'h00) pcs_enc = {2'b10, d};
    else begin
      // all control characters: 0x1E
      okk = 1'b1;
      for (i = 0; i < 8; i = i + 1) if (!pcs_vc(d[8 * i +: 8], c[i])) okk = 1'b0;
      if (okk) begin
        p[7:0] = 8'h1E;
        for (i = 0; i < 8; i = i + 1) p[8 + 7 * i +: 7] = pcs_cc(d[8 * i +: 8]);
        pcs_enc = {2'b01, p};
      end else if (c[0] && d[7:0] == 8'h9C && c[3:1] == 3'b000 && c[7:4] == 4'hF && pcs_vc(d[39:32], 1'b1) && pcs_vc(d[47:40], 1'b1) && pcs_vc(d[55:48], 1'b1) && pcs_vc(d[63:56], 1'b1)) begin
        // O0 D1 D2 D3 C4 C5 C6 C7: 0x4B
        p[7:0] = 8'h4B;
        p[31:8] = d[31:8];
        p[35:32] = 4'h0;
        for (i = 4; i < 8; i = i + 1) p[36 + 7 * (i - 4) +: 7] = pcs_cc(d[8 * i +: 8]);
        pcs_enc = {2'b01, p};
      end else if (c[3:0] == 4'hF && c[4] && d[39:32] == 8'h9C && c[7:5] == 3'b000 && pcs_vc(d[7:0], 1'b1) && pcs_vc(d[15:8], 1'b1) && pcs_vc(d[23:16], 1'b1) && pcs_vc(d[31:24], 1'b1)) begin
        // C0 C1 C2 C3 O4 D5 D6 D7: 0x2D
        p[7:0] = 8'h2D;
        for (i = 0; i < 4; i = i + 1) p[8 + 7 * i +: 7] = pcs_cc(d[8 * i +: 8]);
        p[39:36] = 4'h0;
        p[63:40] = d[63:40];
        pcs_enc = {2'b01, p};
      end else if (c[0] && d[7:0] == 8'h9C && c[3:1] == 3'b000 && c[4] && d[39:32] == 8'h9C && c[7:5] == 3'b000) begin
        // O0 D1 D2 D3 O4 D5 D6 D7: 0x55
        p[7:0] = 8'h55;
        p[31:8] = d[31:8];
        p[35:32] = 4'h0;
        p[39:36] = 4'h0;
        p[63:40] = d[63:40];
        pcs_enc = {2'b01, p};
      end else if (c[0] && d[7:0] == 8'hFB && c[7:1] == 7'h00) begin
        // S0 D1..D7: 0x78
        p[7:0] = 8'h78;
        p[63:8] = d[63:8];
        pcs_enc = {2'b01, p};
      end else if (c[0] && d[7:0] == 8'h9C && c[3:1] == 3'b000 && c[4] && d[39:32] == 8'hFB && c[7:5] == 3'b000) begin
        // O0 D1 D2 D3 S4 D5 D6 D7: 0x66
        p[7:0] = 8'h66;
        p[31:8] = d[31:8];
        p[35:32] = 4'h0;
        p[39:36] = 4'h0;
        p[63:40] = d[63:40];
        pcs_enc = {2'b01, p};
      end else if (c[3:0] == 4'hF && c[4] && d[39:32] == 8'hFB && c[7:5] == 3'b000 && pcs_vc(d[7:0], 1'b1) && pcs_vc(d[15:8], 1'b1) && pcs_vc(d[23:16], 1'b1) && pcs_vc(d[31:24], 1'b1)) begin
        // C0 C1 C2 C3 S4 D5 D6 D7: 0x33
        p[7:0] = 8'h33;
        for (i = 0; i < 4; i = i + 1) p[8 + 7 * i +: 7] = pcs_cc(d[8 * i +: 8]);
        p[39:36] = 4'h0;
        p[63:40] = d[63:40];
        pcs_enc = {2'b01, p};
      end else begin
        // a Terminate character with data before it and valid control characters after it
        found = 1'b0;
        t = 0;
        for (i = 0; i < 8; i = i + 1) if (!found && c[i]) begin found = 1'b1; t = i; end
        if (found && d[8 * t +: 8] == 8'hFD) begin
          okk = 1'b1;
          for (i = t + 1; i < 8; i = i + 1) if (!pcs_vc(d[8 * i +: 8], c[i])) okk = 1'b0;
          if (okk) begin
            case (t)
              0: p[7:0] = 8'h87;
              1: p[7:0] = 8'h99;
              2: p[7:0] = 8'hAA;
              3: p[7:0] = 8'hB4;
              4: p[7:0] = 8'hCC;
              5: p[7:0] = 8'hD2;
              6: p[7:0] = 8'hE1;
              default: p[7:0] = 8'hFF;
            endcase
            for (i = 0; i < t; i = i + 1) p[8 + 8 * i +: 8] = d[8 * i +: 8];
            for (i = t + 1; i < 8; i = i + 1) p[8 + 8 * t + (7 - t) + 7 * (i - t - 1) +: 7] = pcs_cc(d[8 * i +: 8]);
            pcs_enc = {2'b01, p};
          end
        end
      end
    end
  end
endfunction

function automatic [72:0] pcs_dec(input [1:0] hdr, input [63:0] p);
  integer i, t;
  reg [63:0] d;
  reg [7:0] c;
  reg ok;
  reg [7:0] bt;
  reg [7:0] x;
  begin
    d = 64'h0;
    c = 8'hFF;
    ok = 1'b1;
    bt = p[7:0];
    if (hdr == 2'b10) begin
      d = p;
      c = 8'h00;
    end else if (hdr != 2'b01) ok = 1'b0;
    else begin
      case (bt)
        8'h1E: begin
          for (i = 0; i < 8; i = i + 1) begin
            x = pcs_xc(p[8 + 7 * i +: 7]);
            if (x == 8'h00 || x == 8'hFE) ok = 1'b0;
            d[8 * i +: 8] = x;
          end
        end
        8'h2D: begin
          for (i = 0; i < 4; i = i + 1) begin
            x = pcs_xc(p[8 + 7 * i +: 7]);
            if (x == 8'h00 || x == 8'hFE) ok = 1'b0;
            d[8 * i +: 8] = x;
          end
          if (p[39:36] != 4'h0) ok = 1'b0;
          d[39:32] = 8'h9C;
          d[63:40] = p[63:40];
          c = 8'h1F;
        end
        8'h4B: begin
          if (p[35:32] != 4'h0) ok = 1'b0;
          d[7:0] = 8'h9C;
          d[31:8] = p[31:8];
          for (i = 4; i < 8; i = i + 1) begin
            x = pcs_xc(p[36 + 7 * (i - 4) +: 7]);
            if (x == 8'h00 || x == 8'hFE) ok = 1'b0;
            d[8 * i +: 8] = x;
          end
          c = 8'hF1;
        end
        8'h55: begin
          if (p[35:32] != 4'h0 || p[39:36] != 4'h0) ok = 1'b0;
          d[7:0] = 8'h9C;
          d[31:8] = p[31:8];
          d[39:32] = 8'h9C;
          d[63:40] = p[63:40];
          c = 8'h11;
        end
        8'h33: begin
          for (i = 0; i < 4; i = i + 1) begin
            x = pcs_xc(p[8 + 7 * i +: 7]);
            if (x == 8'h00 || x == 8'hFE) ok = 1'b0;
            d[8 * i +: 8] = x;
          end
          d[39:32] = 8'hFB;
          d[63:40] = p[63:40];
          c = 8'h1F;
        end
        8'h66: begin
          if (p[35:32] != 4'h0) ok = 1'b0;
          d[7:0] = 8'h9C;
          d[31:8] = p[31:8];
          d[39:32] = 8'hFB;
          d[63:40] = p[63:40];
          c = 8'h11;
        end
        8'h78: begin
          d[7:0] = 8'hFB;
          d[63:8] = p[63:8];
          c = 8'h01;
        end
        8'h87, 8'h99, 8'hAA, 8'hB4, 8'hCC, 8'hD2, 8'hE1, 8'hFF: begin
          case (bt)
            8'h87: t = 0;
            8'h99: t = 1;
            8'hAA: t = 2;
            8'hB4: t = 3;
            8'hCC: t = 4;
            8'hD2: t = 5;
            8'hE1: t = 6;
            default: t = 7;
          endcase
          c = 8'h00;
          for (i = 0; i < t; i = i + 1) d[8 * i +: 8] = p[8 + 8 * i +: 8];
          d[8 * t +: 8] = 8'hFD;
          c[t] = 1'b1;
          for (i = t + 1; i < 8; i = i + 1) begin
            x = pcs_xc(p[8 + 8 * t + (7 - t) + 7 * (i - t - 1) +: 7]);
            if (x == 8'h00 || x == 8'hFE) ok = 1'b0;
            d[8 * i +: 8] = x;
            c[i] = 1'b1;
          end
        end
        default: ok = 1'b0;
      endcase
    end
    if (!ok) begin
      d = {8{8'hFE}};
      c = 8'hFF;
    end
    pcs_dec = {ok, c, d};
  end
endfunction
