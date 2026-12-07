// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// AES-256-GCM (FIPS 197, NIST SP 800-38D) for the link IDE of the reference device, written in SystemVerilog independently of crates/cxl/src/aesgcm.rs: the S-box is
// built at start-up by brute-force search for the multiplicative inverse (the Rust model uses the generator walk), the key schedule follows the word recurrence of FIPS 197
// 5.2, the state is a 128-bit vector with byte 0 in the top byte. Included into a module body (cxl_dev.sv and tb_gcmkat.sv).
//
// Two key slots (`sel` 0 / 1: transmit / receive of the IDE link layer, or slot 0 only in the known-answer bench). Epoch buffers per slot: the additional authenticated data
// (up to 512 bytes: 4 header bytes of up to 128 flits) and the ciphertext (up to 8192 bytes: 64 bytes of up to 128 flits), stored by byte index in `gx_ea` / `gx_ec` at
// the slot base. The tag of an epoch is computed from the buffers by `gx_tag` (96-bit IV only: CXL IDE constructs a 96-bit IV; the known-answer bench uses the CAVP
// vectors of IV length 96).

reg [7:0]   gx_sb [0:255];
reg [127:0] gx_rk [0:29];            // round keys of slot sel: gx_rk[15*sel + r]
reg [127:0] gx_h  [0:1];             // hash subkey of slot sel
reg [7:0]   gx_ea [0:1023];          // AAD bytes, slot base 512 * sel
reg [7:0]   gx_ec [0:16383];         // ciphertext bytes, slot base 8192 * sel
reg [127:0] gx_cb [0:1];             // cached keystream block of slot sel
integer     gx_cbi [0:1];            // its block index (-1: none)

function automatic [7:0] gx_mul8(input [7:0] a, input [7:0] b);
  reg [7:0] r, x;
  integer   k;
  begin
    r = 8'd0;
    x = a;
    for (k = 0; k < 8; k = k + 1) begin
      if (b[k]) r = r ^ x;
      x = {x[6:0], 1'b0} ^ (x[7] ? 8'h1B : 8'h00);
    end
    gx_mul8 = r;
  end
endfunction

// S-box: inverse by search, then the affine map of FIPS 197 5.1.1
task automatic gx_init;
  integer xi, yi;
  reg [7:0] inv, t;
  begin
    for (xi = 0; xi < 256; xi = xi + 1) begin
      inv = 8'd0;
      for (yi = 1; yi < 256; yi = yi + 1) if (gx_mul8(xi[7:0], yi[7:0]) == 8'd1) inv = yi[7:0];
      t = inv ^ {inv[6:0], inv[7]} ^ {inv[5:0], inv[7:6]} ^ {inv[4:0], inv[7:5]} ^ {inv[3:0], inv[7:4]} ^ 8'h63;
      gx_sb[xi] = t;
    end
    gx_cbi[0] = -1;
    gx_cbi[1] = -1;
  end
endtask

function automatic [31:0] gx_subw(input [31:0] w);
  gx_subw = {gx_sb[w[31:24]], gx_sb[w[23:16]], gx_sb[w[15:8]], gx_sb[w[7:0]]};
endfunction

// key: byte 0 in the top byte
task automatic gx_setkey(input integer sel, input [255:0] key);
  reg [31:0] w [0:59];
  reg [31:0] t;
  reg [7:0]  rc;
  integer    i, r;
  begin
    for (i = 0; i < 8; i = i + 1) w[i] = key[255 - 32*i -: 32];
    rc = 8'h01;
    for (i = 8; i < 60; i = i + 1) begin
      t = w[i-1];
      if (i % 8 == 0) begin
        t = gx_subw({t[23:0], t[31:24]}) ^ {rc, 24'd0};
        rc = {rc[6:0], 1'b0} ^ (rc[7] ? 8'h1B : 8'h00);
      end else if (i % 8 == 4) t = gx_subw(t);
      w[i] = w[i-8] ^ t;
    end
    for (r = 0; r < 15; r = r + 1) gx_rk[15*sel + r] = {w[4*r], w[4*r+1], w[4*r+2], w[4*r+3]};
    gx_h[sel] = 128'd0;
    gx_cbi[sel] = -1;
  end
endtask

function automatic [127:0] gx_enc(input integer sel, input [127:0] blk);
  reg [7:0] s [0:15];
  reg [7:0] n [0:15];
  reg [7:0] a0, a1, a2, a3;
  reg [127:0] o;
  integer   r, c, rw, b;
  begin
    for (b = 0; b < 16; b = b + 1) s[b] = blk[127 - 8*b -: 8] ^ gx_rk[15*sel][127 - 8*b -: 8];
    for (r = 1; r < 15; r = r + 1) begin
      // SubBytes and ShiftRows
      for (c = 0; c < 4; c = c + 1)
        for (rw = 0; rw < 4; rw = rw + 1) n[4*c + rw] = gx_sb[s[4*((c + rw) % 4) + rw]];
      if (r < 14) begin
        for (c = 0; c < 4; c = c + 1) begin
          a0 = n[4*c]; a1 = n[4*c+1]; a2 = n[4*c+2]; a3 = n[4*c+3];
          s[4*c]   = gx_mul8(a0, 8'd2) ^ gx_mul8(a1, 8'd3) ^ a2 ^ a3;
          s[4*c+1] = a0 ^ gx_mul8(a1, 8'd2) ^ gx_mul8(a2, 8'd3) ^ a3;
          s[4*c+2] = a0 ^ a1 ^ gx_mul8(a2, 8'd2) ^ gx_mul8(a3, 8'd3);
          s[4*c+3] = gx_mul8(a0, 8'd3) ^ a1 ^ a2 ^ gx_mul8(a3, 8'd2);
        end
      end else begin
        for (b = 0; b < 16; b = b + 1) s[b] = n[b];
      end
      for (b = 0; b < 16; b = b + 1) s[b] = s[b] ^ gx_rk[15*sel + r][127 - 8*b -: 8];
    end
    for (b = 0; b < 16; b = b + 1) o[127 - 8*b -: 8] = s[b];
    gx_enc = o;
  end
endfunction

// the hash subkey of the key in slot sel: H = E(K, 0^128)
task automatic gx_sethash(input integer sel);
  begin
    gx_h[sel] = gx_enc(sel, 128'd0);
  end
endtask

// multiplication in GF(2^128) with the bit order of SP 800-38D 6.3 (bit 0 of a block is the top bit of the vector)
function automatic [127:0] gx_gf(input [127:0] x, input [127:0] y);
  reg [127:0] z, v;
  integer     k;
  begin
    z = 128'd0;
    v = y;
    for (k = 0; k < 128; k = k + 1) begin
      if (x[127 - k]) z = z ^ v;
      if (v[0]) v = {1'b0, v[127:1]} ^ {8'hE1, 120'd0};
      else v = {1'b0, v[127:1]};
    end
    gx_gf = z;
  end
endfunction

// keystream byte at offset `off` of the CTR stream that follows J0 = IV || 0^31 || 1: block off/16 uses the counter block IV || (off/16 + 2)
task automatic gx_ksb(input integer sel, input [95:0] iv, input integer off, output [7:0] ks);
  reg [127:0] blk;
  integer     bi;
  begin
    bi = off / 16;
    if (gx_cbi[sel] != bi) begin
      blk = gx_enc(sel, {iv, 32'(bi + 2)});
      gx_cb[sel] = blk;
      gx_cbi[sel] = bi;
    end
    ks = gx_cb[sel][127 - 8*(off % 16) -: 8];
  end
endtask

// the cached keystream block belongs to one IV: callers invalidate it when the IV (or key) changes
task automatic gx_ks_reset(input integer sel);
  begin
    gx_cbi[sel] = -1;
  end
endtask

// GCM tag (128 bit) over the AAD gx_ea[512*sel ..+na) and the ciphertext gx_ec[8192*sel ..+nc) with the 96-bit IV
task automatic gx_tag(input integer sel, input [95:0] iv, input integer na, input integer nc, output [127:0] tag);
  reg [127:0] g, blk;
  integer     i, k;
  begin
    g = 128'd0;
    for (i = 0; i < na; i = i + 16) begin
      blk = 128'd0;
      for (k = 0; k < 16; k = k + 1) if (i + k < na) blk[127 - 8*k -: 8] = gx_ea[512*sel + i + k];
      g = gx_gf(g ^ blk, gx_h[sel]);
    end
    for (i = 0; i < nc; i = i + 16) begin
      blk = 128'd0;
      for (k = 0; k < 16; k = k + 1) if (i + k < nc) blk[127 - 8*k -: 8] = gx_ec[8192*sel + i + k];
      g = gx_gf(g ^ blk, gx_h[sel]);
    end
    blk = {32'd0, 32'(na * 8), 32'd0, 32'(nc * 8)};
    g = gx_gf(g ^ blk, gx_h[sel]);
    tag = g ^ gx_enc(sel, {iv, 32'd1});
  end
endtask
