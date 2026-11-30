// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// The function-based example (SCE-MI 2.4 5.6): a transactor whose interface is DPI-C functions, in the SV-Connect pairing of 5.6.3.
//
//   inbound  (C -> HDL, export):  xa_put(word, last)   pairs with HVL svc_xa_put(scope, word, last)       -> bit accepted
//                                 xa_credit(n)         pairs with HVL svc_xa_credit(scope, n)
//   outbound (HDL -> C, import):  xa_result(crc, len, sum)  pairs with HVL svc_xa_result(scope, crc, len, sum)
//                                 xa_note(x)           (only when +SCEMI_DEEP=1: calls from inside xa_put, a third level of nesting)
//
// A message is a stream of xa_put calls (the last one with last = 1). The words go through a 4 entry FIFO to the checksum engine,
// one word per clock; xa_put returns 0 when the FIFO is full (the C side retries). When the engine reports a message the transactor
// calls xa_result; the C side answers from inside the import with the export xa_credit (the two levels of nesting of 5.6.2.3).
//
// svc_register runs at elaboration in the scope of the instance (the scope definition of 5.6.2.4). svc_poll is the context import
// chain's root: Carcilator reaches the exports only from inside an import, so the C side's calls (outside any import chain, the
// extension of 4.10) run here, at every clock edge, in the scope of this instance.
//
// Every DPI type is in Table 5.3: int unsigned, bit, longint unsigned.

`timescale 1ps/1ps

module func_xactor #(
  parameter int ID = 0
) (
  input logic clk,
  input logic rst
);
  import "DPI-C" context function void svc_register(input int id);
  import "DPI-C" context function void svc_poll(input longint unsigned t);
  import "DPI-C" context function void xa_result(input int unsigned crc, input int unsigned len, input int unsigned sum);
  import "DPI-C" context function void xa_note(input int unsigned x);
  export "DPI-C" function xa_put;
  export "DPI-C" function xa_credit;

  // FIFO between the exported function and the engine
  logic [31:0] fifo_d [0:3];
  logic        fifo_l [0:3];
  int unsigned rd = 0, wr = 0;
  int unsigned credits = 0;
  int deep = 0;
  int unsigned notes = 0;
  int trace = 0;

  logic        in_valid = 1'b0;
  logic [31:0] in_data;
  logic        in_last;
  logic        out_valid;
  logic [31:0] out_crc, out_len, out_sum;
  crc_engine eng (.clk(clk), .rst(rst), .in_valid(in_valid), .in_data(in_data), .in_last(in_last), .out_valid(out_valid),
                  .out_crc(out_crc), .out_len(out_len), .out_sum(out_sum));

  function bit xa_put(input int unsigned word, input bit last);
    if (trace != 0) $display("SCEMI FUNC TRACE %m xa_put word=%h last=%b wr=%0d rd=%0d", word, last, wr, rd);
    if (rst || wr - rd >= 4) return 1'b0;   // not ready in reset or with the FIFO full: the C side retries
    fifo_d[wr % 4] = word;
    fifo_l[wr % 4] = last;
    wr = wr + 1;
    if (deep != 0 && last) begin
      notes = notes + 1;
      xa_note(word);   // import -> export -> import: three levels deep (SCEMI-F-NEST, undefined in SCE-MI 2)
    end
    return 1'b1;
  endfunction

  function void xa_credit(input int unsigned n);
    credits = credits + n;
  endfunction

  initial begin
    void'($value$plusargs("SCEMI_DEEP=%d", deep));
    trace = $test$plusargs("SCEMI_FUNC_TRACE");
    svc_register(ID);
  end

  always @(posedge clk) begin
    svc_poll($time);
    if (rd != wr) begin
      in_valid <= 1'b1;
      in_data  <= fifo_d[rd % 4];
      in_last  <= fifo_l[rd % 4];
      rd = rd + 1;
    end else begin
      in_valid <= 1'b0;
    end
    if (trace != 0 && (in_valid || out_valid)) $display("SCEMI FUNC TRACE %m t=%0t in_valid=%b last=%b out_valid=%b", $time, in_valid, in_last, out_valid);
    if (out_valid) xa_result(out_crc, out_len, out_sum);
  end
endmodule
