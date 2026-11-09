`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  logic clk = 0; always #5 clk = ~clk;
  int fails = 0, passes = 0;
  logic v = 1;
  always @(posedge clk) begin
    a_imm: assert (v) passes++; else fails++;
  end
  a_conc: assert property (@(posedge clk) v) else fails += 100;
  initial begin
    #12;       // two posedges (5, 15?): clk rises at 5; next at 15 -> one edge so far
    v = 0;
    #10;       // edge at 15 with v=0: both fail
    `CHK("20.11.assert-fail-detected", fails == 101)
    $assertoff;
    #10;       // edge at 25 with assertions off: no more failure counts
    `CHK("20.11.assertoff-suppresses", fails == 101)
    $asserton;
    #10;       // edge at 35: failures again
    `CHK("20.11.asserton-reenables", fails == 202)
    $assertoff(0, t.a_imm);
    #10;       // edge at 45: immediate off, concurrent still on
    `CHK("20.11.assertoff-by-scope-selective", fails == 302)
    $asserton(0, t);
    $assertkill;
    #10;
    `CHK("20.11.assertkill", fails == 302)
    $finish;
  end
endmodule
