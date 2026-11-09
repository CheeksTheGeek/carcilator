`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
primitive dff (q, d, clk);
  output q; reg q; input d, clk;
  initial q = 1'b0;
  table
    0 (01) : ? : 0;
    1 (01) : ? : 1;
  endtable
endprimitive
module t;
  reg d = 1, clk = 0; wire q;
  dff u (q, d, clk);
  initial begin
    #1;
    `CHK("29.7.initial-statement-sets-q", q === 1'b0)
    $finish;
  end
endmodule
