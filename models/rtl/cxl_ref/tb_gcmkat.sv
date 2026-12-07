// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Known-answer bench of the SystemVerilog AES-256-GCM (cxl_gcm.svh) against the NIST CAVP GCM vectors with a 96-bit IV (gcmEncryptExtIV256, gcmDecrypt256: 2625 vectors each, every
// plaintext / AAD length and tag length 32 .. 128; the decrypt vectors include the authentication failures). The vectors are rtl/cxl_ref/nist_gcm96.mem, generated from the
// committed .rsp files by tools/cxl/gen_nist_sv.py (record layout in that script). Plusarg +GCMVEC=<path of nist_gcm96.mem>.
// Output: "CXL E2E PASS [kat] vectors=N encrypt=E decrypt=D auth_fail=F" or "CXL E2E FAIL [kat] ...". (No CXL RULES line: the bench judges no link.)
`timescale 1ps/1ps

module tb;
  parameter integer NVEC = 5250;

  `include "cxl_gcm.svh"

  reg [2335:0] vec [0:NVEC-1];
  reg [8*256-1:0] fname;

  integer vi, k, ok_enc, ok_dec, n_fail, bad, na, nd, tl, off;
  reg [255:0] key;
  reg [95:0]  iv;
  reg [127:0] tag, gtag;
  reg [15:0]  flags;
  reg [7:0]   ks, b;
  reg         match, want_fail;
  reg [127:0] mask;

  initial begin
    if (!$value$plusargs("GCMVEC=%s", fname)) begin
      $display("CXL E2E FAIL [kat]: no +GCMVEC");
      $finish;
    end
    $readmemh(fname, vec);
    gx_init();
    ok_enc = 0; ok_dec = 0; n_fail = 0; bad = 0;
    for (vi = 0; vi < NVEC; vi = vi + 1) begin
      key = vec[vi][2335 -: 256];
      iv  = vec[vi][2079 -: 96];
      tag = vec[vi][1983 -: 128];
      na  = vec[vi][1855 -: 16];
      nd  = vec[vi][1839 -: 16];
      tl  = vec[vi][1823 -: 16];
      flags = vec[vi][1807 -: 16];
      gx_setkey(0, key);
      gx_sethash(0);
      gx_ks_reset(0);
      for (k = 0; k < na; k = k + 1) gx_ea[k] = vec[vi][1791 - 8*k -: 8];
      mask = ~128'd0 << (128 - tl);
      if (!flags[0]) begin
        // encrypt: plaintext in, ciphertext and tag out
        match = 1'b1;
        for (k = 0; k < nd; k = k + 1) begin
          gx_ksb(0, iv, k, ks);
          b = vec[vi][1023 - 8*k -: 8] ^ ks;
          gx_ec[k] = b;
          if (b != vec[vi][511 - 8*k -: 8]) match = 1'b0;
        end
        gx_tag(0, iv, na, nd, gtag);
        if ((gtag & mask) != (tag & mask)) match = 1'b0;
        if (match) ok_enc = ok_enc + 1; else bad = bad + 1;
      end else begin
        // decrypt: ciphertext and tag in; the tag decides, the plaintext is only checked for a valid tag
        want_fail = flags[1];
        for (k = 0; k < nd; k = k + 1) gx_ec[k] = vec[vi][511 - 8*k -: 8];
        gx_tag(0, iv, na, nd, gtag);
        match = ((gtag & mask) == (tag & mask));
        if (match == want_fail) bad = bad + 1;
        else begin
          if (want_fail) n_fail = n_fail + 1;
          else begin
            for (k = 0; k < nd; k = k + 1) begin
              gx_ksb(0, iv, k, ks);
              if ((gx_ec[k] ^ ks) != vec[vi][1023 - 8*k -: 8]) match = 1'b0;
            end
            if (!match) bad = bad + 1;
          end
          if (match || want_fail) ok_dec = ok_dec + 1;
        end
      end
    end
    if (bad == 0 && ok_enc + ok_dec == NVEC) $display("CXL E2E PASS [kat] vectors=%0d encrypt=%0d decrypt=%0d auth_fail=%0d", NVEC, ok_enc, ok_dec, n_fail);
    else $display("CXL E2E FAIL [kat]: %0d bad of %0d (encrypt ok %0d, decrypt ok %0d)", bad, NVEC, ok_enc, ok_dec);
    $finish;
  end
endmodule
