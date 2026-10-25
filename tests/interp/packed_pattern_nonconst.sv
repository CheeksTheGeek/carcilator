// Assignment patterns of packed types with non-constant elements (Vortex fpnew).
module packed_pattern_nonconst;
  typedef struct packed { logic sign; logic [2:0] exponent; logic [3:0] mantissa; } fp_t;
  logic [7:0] r;
  logic [3:0] a;
  logic [2:0] w [1:0];
  fp_t sp, sq;
  logic s0, s1;
  initial begin
    s0 = 1'b1; s1 = 1'b0;
    a = 4'b0110;
    sp = '{sign: s0 ^ s1, exponent: '1, mantissa: a};
    sq = '{s1, 3'd2, {s0, a[2:0]}};
    r = s0 ? '{default: s1} : 8'hAA;
    r = (a[1] ? '{default: s0} : 8'h00);
    $display("%b %b %b", sp, sq, r);
    r = '{default: a[0]};
    $display("%b", r);
    $finish;
  end
endmodule
