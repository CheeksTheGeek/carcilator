// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// 256B flit coding of the CXL reference device, written from the PCI Express Base Specification 6.0 (4.2.3.4.3 CRC Bytes in Flit, 4.2.3.4.4 ECC Bytes in Flit, Appendix J.2 /
// J.3 ECC sample RTL, Appendix K.2 pci_sig_8B_crc) and the CXL specification 4.0 (6.2.3.1 Standard 256B Flit, 6.2.3.1.2 Latency-Optimized flit, 6.2.3.1.2.1 6-byte CRC).
// Included into a module body; independent of crates/cxl/src/phy256.rs (the two meet on the link interface).
//
// A flit is a 2048-bit vector, byte i at [8 i +: 8]; the logical body (header, slots, CRD: 242 bytes) is a 1936-bit vector.
// Standard: bytes 0..241 body, 242..249 CRC (byte 242 + j = coefficient of x^j), 250..255 FEC.
// Latency-Optimized: 0..121 body, 122..127 CRC (even half), 128..137 slot 8 (first 10 B), 138..143 last 6 B of slot 7 (body 122..127), 144..239 body, 240..241 CRD,
// 242..243 last 2 B of slot 8 (body 138..139), 244..249 FEC, 250..255 CRC (odd half); body bytes 140..143 are not sent.

// multiplication in GF(2^8) of primitive polynomial `poly` (9 bits: 12Bh for the CRC, 11Dh for the FEC)
function automatic [7:0] gmul(input [7:0] a, input [7:0] b, input [8:0] poly);
  reg [8:0] x;
  reg [7:0] y;
  reg [7:0] r;
  integer   gi;
  begin
    x = {1'b0, a};
    y = b;
    r = 8'd0;
    for (gi = 0; gi < 8; gi = gi + 1) begin
      if (y[0]) r = r ^ x[7:0];
      x = {x[7:0], 1'b0};
      if (x[8]) x = x ^ poly;
      y = y >> 1;
    end
    gmul = r;
  end
endfunction

// alpha^k
function automatic [7:0] apow(input integer k, input [8:0] poly);
  reg [7:0] r;
  integer   pi;
  begin
    r = 8'd1;
    for (pi = 0; pi < (k % 255); pi = pi + 1) r = gmul(r, 8'd2, poly);
    apow = r;
  end
endfunction

// the CRC register of 242 bytes (4.2.3.4.3: remainder of a(x) x^8 mod g(x), byte 0 the highest degree); byte j of the result = coefficient of x^(7 - j)
function automatic [63:0] crc8_reg(input [1935:0] data);
  reg [63:0] g;       // g[j+1] (coefficient of x^(7-j)): alpha^172, 116, 186, 172, 195, 134, 199, 36
  reg [63:0] r;
  reg [7:0]  f;
  integer    ci, cj;
  begin
    g[0 +: 8]  = apow(172, 9'h12B);
    g[8 +: 8]  = apow(116, 9'h12B);
    g[16 +: 8] = apow(186, 9'h12B);
    g[24 +: 8] = apow(172, 9'h12B);
    g[32 +: 8] = apow(195, 9'h12B);
    g[40 +: 8] = apow(134, 9'h12B);
    g[48 +: 8] = apow(199, 9'h12B);
    g[56 +: 8] = apow(36, 9'h12B);
    r = 64'd0;
    for (ci = 0; ci < 242; ci = ci + 1) begin
      f = data[8*ci +: 8] ^ r[7:0];
      r = r >> 8;
      for (cj = 0; cj < 8; cj = cj + 1) r[8*cj +: 8] = r[8*cj +: 8] ^ gmul(f, g[8*cj +: 8], 9'h12B);
    end
    crc8_reg = r;
  end
endfunction

// the 8 CRC bytes as sent (byte j = coefficient of x^j)
function automatic [63:0] crc8_bytes(input [1935:0] data);
  reg [63:0] r;
  integer    bi;
  begin
    r = crc8_reg(data);
    for (bi = 0; bi < 8; bi = bi + 1) crc8_bytes[8*bi +: 8] = r[8*(7 - bi) +: 8];
  end
endfunction

// the 6-byte CRC of a 122-byte flit half (6.2.3.1.2.1): the PCIe 8-byte CRC logic over the half placed at input byte 114 (Table 6-8), converted with the equation of the text
function automatic [47:0] crc6_bytes(input [975:0] half);
  reg [1935:0] inp;
  reg [63:0]   r;
  reg [7:0]    r6, r7, rk;
  integer      ki;
  reg [7:0]    p6, p7;
  begin
    inp = 1936'd0;
    inp[8*114 +: 976] = half;
    r  = crc8_reg(inp);
    r7 = r[7:0];     // coefficient of x^7
    r6 = r[15:8];    // coefficient of x^6
    for (ki = 0; ki < 6; ki = ki + 1) begin
      case (ki)
        0: begin p6 = apow(21, 9'h12B);  p7 = apow(168, 9'h12B); end
        1: begin p6 = apow(161, 9'h12B); p7 = apow(147, 9'h12B); end
        2: begin p6 = apow(114, 9'h12B); p7 = apow(63, 9'h12B);  end
        3: begin p6 = apow(250, 9'h12B); p7 = apow(41, 9'h12B);  end
        4: begin p6 = apow(107, 9'h12B); p7 = apow(202, 9'h12B); end
        default: begin p6 = apow(147, 9'h12B); p7 = apow(90, 9'h12B); end
      endcase
      rk = r[8*(7 - ki) +: 8];
      crc6_bytes[8*ki +: 8] = rk ^ gmul(p6, r6, 9'h12B) ^ gmul(p7, r7, 9'h12B);
    end
  end
endfunction

// {check, parity} of one ECC group of 84 bytes: P = sum B_i, C = sum B_i alpha^(84 - i). `w` holds the 250 non-FEC bytes of the flit; group g takes bytes g, g + 3, ... (a missing byte is 0)
function automatic [15:0] ecc_group(input [1999:0] w, input integer g);
  reg [7:0] c, p, pw, b;
  integer   ei, n;
  begin
    c = 8'd0;
    p = 8'd0;
    pw = apow(1, 9'h11D);                 // alpha^(84 - 83)
    for (ei = 83; ei >= 0; ei = ei - 1) begin
      n = 3 * ei + g;
      b = (n < 250) ? w[8*n +: 8] : 8'd0;
      p = p ^ b;
      c = c ^ gmul(b, pw, 9'h11D);
      pw = gmul(pw, 8'd2, 9'h11D);
    end
    ecc_group = {c, p};
  end
endfunction

// the six FEC bytes: checks of groups 1, 2, 0 then parities of groups 1, 2, 0 (J.3)
function automatic [47:0] fec_bytes(input [1999:0] w);
  reg [15:0] e0, e1, e2;
  begin
    e0 = ecc_group(w, 0);
    e1 = ecc_group(w, 1);
    e2 = ecc_group(w, 2);
    fec_bytes = {e0[7:0], e2[7:0], e1[7:0], e0[15:8], e2[15:8], e1[15:8]};
  end
endfunction

// logical body -> 256 wire bytes (CRC, then FEC); `dmg`: bit 0 flips a bit of the first CRC byte (the FEC covers it), bit 1 flips a bit of the first FEC byte
function automatic [2047:0] phy_tx(input [1935:0] body, input lopt, input [1:0] dmg);
  reg [2047:0] w;
  reg [1999:0] pre;
  reg [975:0]  half;
  reg [47:0]   c6, f6;
  reg [63:0]   c8;
  integer      ti;
  begin
    w = 2048'd0;
    if (!lopt) begin
      w[1935:0] = body;
      c8 = crc8_bytes(body);
      w[8*242 +: 64] = c8;
      if (dmg[0]) w[8*242] = ~w[8*242];
      pre = w[1999:0];
      f6 = fec_bytes(pre);
      w[8*250 +: 48] = f6;
      if (dmg[1]) w[8*250] = ~w[8*250];
    end else begin
      for (ti = 0; ti < 122; ti = ti + 1) w[8*ti +: 8] = body[8*ti +: 8];
      for (ti = 128; ti < 138; ti = ti + 1) w[8*ti +: 8] = body[8*ti +: 8];
      for (ti = 0; ti < 6; ti = ti + 1) w[8*(138 + ti) +: 8] = body[8*(122 + ti) +: 8];
      for (ti = 144; ti < 242; ti = ti + 1) w[8*ti +: 8] = body[8*ti +: 8];
      w[8*242 +: 16] = body[8*138 +: 16];
      half = 976'd0;
      half[0 +: 976] = w[975:0];
      c6 = crc6_bytes(half);
      w[8*122 +: 48] = c6;
      if (dmg[0]) w[8*122] = ~w[8*122];
      half = 976'd0;
      half[0 +: 928] = w[8*128 +: 928];
      c6 = crc6_bytes(half);
      w[8*250 +: 48] = c6;
      pre = 2000'd0;
      pre[0 +: 1952] = w[1951:0];
      pre[8*244 +: 48] = w[8*250 +: 48];
      f6 = fec_bytes(pre);
      w[8*244 +: 48] = f6;
      if (dmg[1]) w[8*244] = ~w[8*244];
    end
    phy_tx = w;
  end
endfunction

// does the CRC of the physical flit match? bit 0 even half (or the whole flit), bit 1 odd half
function automatic [1:0] crc_good(input [2047:0] w, input lopt);
  reg [975:0] half;
  reg [1935:0] b;
  begin
    if (!lopt) begin
      b = w[1935:0];
      crc_good = (crc8_bytes(b) == w[8*242 +: 64]) ? 2'b11 : 2'b00;
    end else begin
      half = 976'd0;
      half[0 +: 976] = w[975:0];
      crc_good[0] = (crc6_bytes(half) == w[8*122 +: 48]);
      half = 976'd0;
      half[0 +: 928] = w[8*128 +: 928];
      crc_good[1] = (crc6_bytes(half) == w[8*250 +: 48]);
    end
  end
endfunction

// receive: CRC check, FEC correction when a CRC fails, CRC again. Returns {status (0 good, 1 corrected, 2 bad), logical body}
function automatic [1937:0] phy_rx(input [2047:0] w0, input lopt);
  reg [2047:0] w;
  reg [1999:0] pre;
  reg [47:0]   rf, cf;
  reg [1:0]    st;
  reg [7:0]    sc, sp, e;
  reg [1:0]    stt;
  integer      gi, pos, idx;
  reg [1935:0] body;
  begin
    w = w0;
    stt = 2'd0;
    st = crc_good(w, lopt);
    if (st != 2'b11) begin
      pre = w[1999:0];
      if (lopt) begin
        pre = 2000'd0;
        pre[0 +: 1952] = w[1951:0];
        pre[8*244 +: 48] = w[8*250 +: 48];
        rf = w[8*244 +: 48];
      end else begin
        rf = w[8*250 +: 48];
      end
      // received checks / parities: rf bytes: check g1, check g2, check g0, parity g1, parity g2, parity g0
      for (gi = 0; gi < 3; gi = gi + 1) begin
        cf = ecc_group(pre, gi);
        case (gi)
          0: begin sc = cf[15:8] ^ rf[23:16]; sp = cf[7:0] ^ rf[47:40]; end
          1: begin sc = cf[15:8] ^ rf[7:0];   sp = cf[7:0] ^ rf[31:24]; end
          default: begin sc = cf[15:8] ^ rf[15:8]; sp = cf[7:0] ^ rf[39:32]; end
        endcase
        if (sc != 8'd0 && sp != 8'd0) begin
          // log(sc) - log(sp): find k with sp * alpha^k == sc
          idx = -1;
          for (pos = 1; pos <= 84; pos = pos + 1) begin
            if (idx < 0 && gmul(sp, apow(pos, 9'h11D), 9'h11D) == sc) idx = pos;
          end
          if (idx < 0) stt = 2'd2;
          else if (3 * (84 - idx) + gi >= 250) stt = 2'd2;
          else begin
            e = sp;
            pre[8*(3 * (84 - idx) + gi) +: 8] = pre[8*(3 * (84 - idx) + gi) +: 8] ^ e;
            stt = (stt == 2'd2) ? 2'd2 : 2'd1;
          end
        end else if (sc != 8'd0 || sp != 8'd0) begin
          // the error is in a FEC byte
          stt = (stt == 2'd2) ? 2'd2 : 2'd1;
        end
      end
      if (stt != 2'd2) begin
        if (lopt) begin
          w[1951:0] = pre[0 +: 1952];
          w[8*250 +: 48] = pre[8*244 +: 48];
        end else begin
          w[1999:0] = pre;
        end
        st = crc_good(w, lopt);
        if (st != 2'b11) stt = 2'd2;
        else if (stt == 2'd0) stt = 2'd2;   // a CRC failure with a clean FEC cannot be repaired
      end
    end
    body = 1936'd0;
    if (!lopt) body = w[1935:0];
    else begin
      body[0 +: 976] = w[0 +: 976];
      body[8*128 +: 80] = w[8*128 +: 80];
      body[8*122 +: 48] = w[8*138 +: 48];
      body[8*144 +: 784] = w[8*144 +: 784];
      body[8*138 +: 16] = w[8*242 +: 16];
    end
    phy_rx = {stt, body};
  end
endfunction
