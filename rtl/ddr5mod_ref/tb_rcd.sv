// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// RCD testbench: the foreign RCD model (rcd_dev) behind a script player that drives the host pins at exact picosecond times, the output
// delay of the model (the shell's `<= #(dly)`, tPDM) and the independent output monitor (rcd_mon). Selected by parameters and plusargs:
//   GEN, TCK_PS            RCD generation (0..5 = RCD01..06) and the host clock period
//   +SCRIPT=<file>         the pin script (tools/ddr5mod d5mtool rcd ...): `<t ps> clk|drst|cs|dca|dpar|derr|sb|end <a> <b> <c>`
//   +RCD_FAULT=<name>      a device defect of the RCD model (a fault run)
//   +RCD_DLY=<ps>          propagation delay override
// Output: the model / monitor lines `MOD VIOLATION [..] <rule id> ..`, `MOD SUMMARY [..]`, and "MOD E2E DONE" when the script ended.
`timescale 1ps/1ps

module tb;
  parameter int GEN = 0;
  parameter int TCK_PS = 416;

  logic dck = 1'b0, drst_n = 1'b0, dpar_a = 1'b1, dpar_b = 1'b1, derr_n = 1'b1, sb_c = 1'b0;
  logic [1:0] dcs_a = 2'b00, dcs_b = 2'b00;
  logic [6:0] dca_a = 7'h7f, dca_b = 7'h7f;
  logic [31:0] sb_seq = 32'd0;
  logic [7:0] sb_rw = 8'd0, sb_op = 8'd0;
  wire [63:0] po0, po1, po2;
  logic [63:0] do0 = 64'd0, do1 = 64'd0, do2 = 64'd0;
  wire [31:0] viol;
  wire [31:0] dly = po2[55:24];

  rcd_dev #(.GEN(GEN), .TCK_PS(TCK_PS)) dev (
    .dck(dck), .drst_n(drst_n), .dcs_a(dcs_a), .dcs_b(dcs_b), .dca_a(dca_a), .dca_b(dca_b), .dpar_a(dpar_a), .dpar_b(dpar_b),
    .derr_n(derr_n), .sb_seq(sb_seq), .sb_c(sb_c), .sb_rw(sb_rw), .sb_op(sb_op), .po0(po0), .po1(po1), .po2(po2));

  always @(po0) do0 <= #(dly) po0;
  always @(po1) do1 <= #(dly) po1;
  always @(po2) do2 <= #(dly) po2;

  rcd_mon #(.GEN(GEN), .TCK_PS(TCK_PS)) mon (
    .dck(dck), .drst_n(drst_n), .dcs_a(dcs_a), .dcs_b(dcs_b), .dca_a(dca_a), .dca_b(dca_b), .dpar_a(dpar_a), .dpar_b(dpar_b),
    .derr_n(derr_n), .sb_seq(sb_seq), .sb_c(sb_c), .sb_rw(sb_rw), .sb_op(sb_op),
    .po0(po0), .po1(po1), .po2(po2), .do0(do0), .do1(do1), .do2(do2), .viol(viol));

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
          dck = 1'b1;
          #(cper / 2);
          dck = 1'b0;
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
        "clk":  dck = a[0];
        "drst": drst_n = a[0];
        "cs":   if (a == 0) dcs_a = b[1:0]; else dcs_b = b[1:0];
        "dca": begin
          if (a == 0) dca_a = (c != 0) ? 7'bx : b[6:0]; else dca_b = (c != 0) ? 7'bx : b[6:0];
          if (c != 0 && c != 127) begin end
        end
        "dpar": if (a == 0) dpar_a = (c != 0) ? 1'bx : b[0]; else dpar_b = (c != 0) ? 1'bx : b[0];
        "derr": derr_n = ~a[0];
        "sb": begin sb_c = a[0]; sb_rw = b[7:0]; sb_op = c[7:0]; sb_seq = sb_seq + 1; end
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
