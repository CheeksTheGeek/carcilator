// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Data buffer testbench: the foreign data buffer (db_dev) behind a BCOM script player (exact ps times), the read-path delay of the model
// (`<= #(dly)`, tPDM_RD) and the independent monitor (db_mon). Plusargs: +SCRIPT=<file> (`<t ps> bck|brst|bcs|bcom|bcomx|end <a> ..`),
// +DB_FAULT=<name>, +DB_DLY=<ps>; parameter TCK_PS. Output: `MOD VIOLATION` / `MOD SUMMARY` lines and "MOD E2E DONE".
`timescale 1ps/1ps

module tb;
  parameter int TCK_PS = 416;

  logic bck = 1'b0, bcs_n = 1'b1, brst_n = 1'b0;
  logic [2:0] bcom = 3'd7;
  wire [63:0] po0, po1;
  logic [63:0] do0 = 64'd0, do1 = 64'd0;
  wire [31:0] viol;
  wire [31:0] dly = po1[47:16];

  db_dev #(.TCK_PS(TCK_PS)) dev (.bck(bck), .bcs_n(bcs_n), .bcom(bcom), .brst_n(brst_n), .po0(po0), .po1(po1));

  always @(po0) do0 <= #(dly) po0;
  always @(po1) do1 <= #(dly) po1;

  db_mon #(.TCK_PS(TCK_PS)) mon (.bck(bck), .bcs_n(bcs_n), .bcom(bcom), .brst_n(brst_n), .po0(po0), .po1(po1), .do0(do0), .do1(do1), .viol(viol));

  // the clock: segments (`<first rising edge ps> <cycles> <period ps>`, +CLKSEG=<file>) generated here, so the pin script holds no clock events
  string cfile;
  integer cfd, cn;
  longint cstart;
  integer ccount, cper;
  initial begin
    if ($value$plusargs("CLKSEG=%s", cfile)) begin
      cfd = $fopen(cfile, "r");
      cn = $fscanf(cfd, "%d %d %d\n", cstart, ccount, cper);
      while (cn == 3) begin
        if (cstart > $time) #(cstart - $time);
        repeat (ccount) begin
          bck = 1'b1;
          #(cper / 2);
          bck = 1'b0;
          #(cper - cper / 2);
        end
        cn = $fscanf(cfd, "%d %d %d\n", cstart, ccount, cper);
      end
    end
  end

  string sfile;
  integer fd, n;
  longint t;
  string kind;
  integer a, b, c;
  longint events = 0;
  initial begin
    if (!$value$plusargs("SCRIPT=%s", sfile)) begin
      $display("MOD E2E FAIL: no +SCRIPT");
      $finish;
    end
    fd = $fopen(sfile, "r");
    if (fd == 0) begin
      $display("MOD E2E FAIL: cannot open %s", sfile);
      $finish;
    end
    forever begin
      n = $fscanf(fd, "%d %s %d %d %d\n", t, kind, a, b, c);
      if (n != 5) begin
        $display("MOD E2E FAIL: script parse (%0d fields) after %0d events", n, events);
        $finish;
      end
      if (t > $time) #(t - $time);
      events = events + 1;
      case (kind)
        "bck":   bck = a[0];
        "brst":  brst_n = a[0];
        "bcs":   bcs_n = a[0];
        "bcom":  bcom = a[2:0];
        "bcomx": bcom = 3'bx;
        "end": begin
          #(4 * TCK_PS + 8000);
          $display("MOD E2E DONE events=%0d", events);
          $finish;
        end
        default: begin
          $display("MOD E2E FAIL: unknown script event %s", kind);
          $finish;
        end
      endcase
    end
  end
endmodule
