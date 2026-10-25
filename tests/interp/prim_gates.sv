// Built-in gates: n-input, buf/not with several outputs, delayed gate, arrays.
module t;
  reg a, b, c;
  wire yand, ynand, yor, ynor, yxor, yxnor, ybuf, ynot, ynot2;
  wire [1:0] arr;
  wire dly;
  and g1 (yand, a, b, c);
  nand g2 (ynand, a, b);
  or g3 (yor, a, b, c);
  nor g4 (ynor, a, b);
  xor g5 (yxor, a, b, c);
  xnor g6 (yxnor, a, b);
  buf g7 (ybuf, a);
  not g8 (ynot, ynot2, a);
  not g9[1:0] (arr, {a, b});
  and #3 g10 (dly, a, b);
  initial begin
    for (int i = 0; i < 8; i++) begin
      {a, b, c} = i[2:0];
      #5;
      $display("%b%b%b: and=%b nand=%b or=%b nor=%b xor=%b xnor=%b buf=%b not=%b%b arr=%b dly=%b",
               a, b, c, yand, ynand, yor, ynor, yxor, yxnor, ybuf, ynot, ynot2, arr, dly);
    end
    {a, b} = 2'b00; #5;
    {a, b} = 2'b11;
    #1 $display("early dly=%b", dly);
    #3 $display("late dly=%b", dly);
    $finish;
  end
endmodule
