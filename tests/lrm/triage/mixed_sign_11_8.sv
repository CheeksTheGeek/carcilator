// LRM 11.8.1 / 11.8.2: an expression with any unsigned operand is unsigned; operands are extended to the expression's width
// as unsigned values, so a signed operand is zero-extended in a mixed expression.
/* verilator lint_off WIDTHEXPAND */
/* verilator lint_off WIDTHTRUNC */
module t;
  logic [3:0] u = 4'h1;
  logic signed [3:0] s = 4'shF;
  logic [7:0] r;
  logic signed [7:0] sr;
  logic [11:0] w;
  logic c = 1, d = 0;
  initial begin
    r = u + s;  if (r === 8'h10) $display("PASS 11.8-add"); else $display("FAIL 11.8-add %h", r);
    r = u - s;  if (r === 8'hF2) $display("PASS 11.8-sub"); else $display("FAIL 11.8-sub %h", r);
    r = u * s;  if (r === 8'h0F) $display("PASS 11.8-mul"); else $display("FAIL 11.8-mul %h", r);
    r = s / u;  if (r === 8'h0F) $display("PASS 11.8-div"); else $display("FAIL 11.8-div %h", r);
    r = s % 4'd4; if (r === 8'h03) $display("PASS 11.8-mod"); else $display("FAIL 11.8-mod %h", r);
    if (s == 8'h0F) $display("PASS 11.8-eq"); else $display("FAIL 11.8-eq");
    if (s != 8'hFF) $display("PASS 11.8-ne"); else $display("FAIL 11.8-ne");
    if (s < 8'h10 && s > 8'h0E) $display("PASS 11.8-rel"); else $display("FAIL 11.8-rel");
    if ({4'b0, s} == 8'h0F) $display("PASS 11.8-concat-selfdet"); else $display("FAIL 11.8-concat-selfdet");
    r = c ? s : 8'h00; if (r === 8'h0F) $display("PASS 11.8-cond-true"); else $display("FAIL 11.8-cond-true %h", r);
    r = d ? 8'h00 : s; if (r === 8'h0F) $display("PASS 11.8-cond-false"); else $display("FAIL 11.8-cond-false %h", r);
    sr = s; if (sr === 8'shFF) $display("PASS 11.8-signed-assign-extends"); else $display("FAIL 11.8-signed-assign-extends %h", sr);
    r = s + 4'sd1; if (r === 8'h00) $display("PASS 11.8-all-signed-extends"); else $display("FAIL 11.8-all-signed-extends %h", r);
    w = u + s + 12'h000; if (w === 12'h010) $display("PASS 11.8-wide-ctx"); else $display("FAIL 11.8-wide-ctx %h", w);
    r = s >>> 1; if (r === 8'hFF) $display("PASS 11.8-ashr-signed"); else $display("FAIL 11.8-ashr-signed %h", r);
    $finish;
  end
endmodule
