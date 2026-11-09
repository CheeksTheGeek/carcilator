// LRM 6.24.1 / 10.7 / 11.8.2: a cast or an assignment extends a signed operand by its own signedness
// (sign extension); only an operand of a mixed-sign expression is zero-extended.
/* verilator lint_off WIDTHEXPAND */
module t;
  typedef logic [15:0] u16_t;
  logic [7:0] u8 = 8'hfa;
  logic signed [7:0] s8 = 8'shfa;
  logic [15:0] u16 = 16'h0001;
  logic [15:0] r;
  initial begin
    r = u16_t'(signed'(u8)); if (r === 16'hfffa) $display("PASS 6.24-type-cast-of-signed"); else $display("FAIL 6.24-type-cast-of-signed %h", r);
    r = signed'(u8);         if (r === 16'hfffa) $display("PASS 10.7-assign-signed-cast"); else $display("FAIL 10.7-assign-signed-cast %h", r);
    r = s8;                  if (r === 16'hfffa) $display("PASS 10.7-assign-signed-var"); else $display("FAIL 10.7-assign-signed-var %h", r);
    r = 16'(s8);             if (r === 16'hfffa) $display("PASS 6.24-size-cast-signed"); else $display("FAIL 6.24-size-cast-signed %h", r);
    r = u16 + s8;            if (r === 16'h00fb) $display("PASS 11.8-mixed-add-zero-ext"); else $display("FAIL 11.8-mixed-add-zero-ext %h", r);
    $finish;
  end
endmodule
