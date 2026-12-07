// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// DDR5CKD01 testbench: the foreign clock driver model (ckd_dev) behind a script player that drives its pins at exact picosecond times and
// the independent output monitor (ckd_mon), which judges the four QCK outputs when `chk` toggles (5 ps after every script event, with every
// signal settled). Plusargs: +SCRIPT=<file> (d5mtool ckd: `<t ps> dck <i> <v> | drst <v> 0 | sb <rw> <op> | end 0 0`), +CKD_FAULT=<name>.
// Output: the `MOD VIOLATION [..] <rule id>` lines and "MOD E2E DONE" when the script ended.
`timescale 1ps/1ps

module tb;
  logic dck0a = 1'b0, dck1a = 1'b0, dck0b = 1'b0, dck1b = 1'b0, drst_n = 1'b0, chk = 1'b0;
  logic [31:0] sb_seq = 32'd0;
  logic [7:0] sb_rw = 8'd0, sb_op = 8'd0;
  wire [3:0] q_val, q_unk;
  wire [3:0] qck;
  wire [31:0] mviol;
  genvar gi;
  generate for (gi = 0; gi < 4; gi = gi + 1) begin : g_q
    assign qck[gi] = q_unk[gi] ? 1'bx : q_val[gi];
  end endgenerate

  ckd_dev dev (.dck0a(dck0a), .dck1a(dck1a), .dck0b(dck0b), .dck1b(dck1b), .drst_n(drst_n), .sb_seq(sb_seq), .sb_rw(sb_rw), .sb_op(sb_op),
               .q_val(q_val), .q_unk(q_unk));
  ckd_mon mon (.dck0a(dck0a), .dck1a(dck1a), .dck0b(dck0b), .dck1b(dck1b), .drst_n(drst_n), .sb_seq(sb_seq), .sb_rw(sb_rw), .sb_op(sb_op),
               .qck(qck), .chk(chk), .viol(mviol));

  string sfile;
  integer fd, n;
  longint t;
  string kind;
  integer a, b;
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
      n = $fscanf(fd, "%d %s %d %d\n", t, kind, a, b);
      if (n != 4) begin
        $display("MOD E2E FAIL: script parse (%0d fields) after %0d events", n, events);
        $finish;
      end
      if (t > $time) #(t - $time);
      events = events + 1;
      case (kind)
        "dck": case (a)
          0: dck0a = b[0];
          1: dck1a = b[0];
          2: dck0b = b[0];
          default: dck1b = b[0];
        endcase
        "drst": drst_n = a[0];
        "sb": begin sb_rw = a[7:0]; sb_op = b[7:0]; sb_seq = sb_seq + 1; end
        "end": begin
          #20;
          $display("MOD E2E DONE events=%0d", events);
          $finish;
        end
        default: begin
          $display("MOD E2E FAIL: unknown script event %s", kind);
          $finish;
        end
      endcase
      #5 chk = ~chk;
      #5;
    end
  end
endmodule
