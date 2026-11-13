`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  reg [3:0] a = 4'b1100, b = 4'b1010;
  wire [3:0] y_and, y_or, y_not;
  wire s1, s2, s3, s4;
  and ga [3:0] (y_and, a, b);                  // array of gates: one per bit (28.3.5)
  or  (y_or[0], a[0], b[0]), (y_or[1], a[1], b[1]),   // several unnamed instances in one statement
      g_named (y_or[2], a[2], b[2]);
  or  (y_or[3], a[3], b[3]);
  not nb [3:0] (y_not, a);
  nand #(2) (s1, a[0], b[0]);                   // unnamed with delay
  nor (strong1, weak0) g_nor (s2, a[1], b[1]);  // strength given, named
  xor g_x (s3, a[0], b[0], a[1], b[1]);         // multiple inputs
  buf (s4, a[3]);
  wire [1:0] mo; buf gm [1:0] (mo, 2'b11);      // array with scalar input broadcast? each buf drives one output from one input bit
  initial begin
    #5;
    `CHK("28.3.gate-array", y_and === (a & b))
    `CHK("28.3.not-array", y_not === ~a)
    `CHK("28.3.multiple-instances-one-statement", y_or === (a | b))
    `CHK("28.3.unnamed-with-delay", s1 === ~(a[0] & b[0]))
    `CHK("28.3.strength-named", s2 === ~(a[1] | b[1]))
    `CHK("28.3.xor-four-inputs", s3 === (a[0] ^ b[0] ^ a[1] ^ b[1]))
    `CHK("28.3.unnamed-buf", s4 === a[3])
    $finish;
  end
endmodule
