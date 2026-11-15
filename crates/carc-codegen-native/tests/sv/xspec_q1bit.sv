// One-bit logical operators on four-state operands (lane v9-sbody): `&&`, `||`, `!`, `==`, `!=` of single bits are the bitwise plane forms
// in the four-state bodies. Every combination of 0, 1, X and Z on three inputs (64 steps) through a small network, all five operators, a
// reduction of them, and a 1-bit `if` on the result: native must print what the interpreter prints.
module net (
    input a,
    input b,
    input c,
    output y
);
  wire n = !a;
  wire p = a && b;
  wire q = b || c;
  wire e = (a == c);
  wire f = (b != c);
  wire g = (p || q) && !(e && f);
  reg h;
  always @* begin
    if (g && (a != b)) h = n || f;
    else h = e && !q;
  end
  assign y = h ^ g;
endmodule

module tb;
  reg a, b, c;
  wire y;
  reg [6:0] i;
  net u (.a(a), .b(b), .c(c), .y(y));
  function automatic reg pick(input [1:0] k);
    case (k)
      2'd0: pick = 1'b0;
      2'd1: pick = 1'b1;
      2'd2: pick = 1'bx;
      default: pick = 1'bz;
    endcase
  endfunction
  initial begin
    for (i = 0; i < 64; i = i + 1) begin
      a = pick(i[1:0]);
      b = pick(i[3:2]);
      c = pick(i[5:4]);
      #1 $display("%0d abc=%b%b%b y=%b n=%b p=%b q=%b e=%b f=%b g=%b h=%b", i, a, b, c, y, u.n, u.p, u.q, u.e, u.f, u.g, u.h);
    end
    $finish;
  end
endmodule
