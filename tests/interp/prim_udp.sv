// Combinational and sequential user-defined primitives.
primitive mux2 (o, s, a, b);
  output o; input s, a, b;
  table
    0 1 ? : 1;
    0 0 ? : 0;
    1 ? 1 : 1;
    1 ? 0 : 0;
    x 0 0 : 0;
    x 1 1 : 1;
  endtable
endprimitive

primitive dff (q, clk, d);
  output q; reg q; input clk, d;
  initial q = 1'b1;
  table
    (01) 0 : ? : 0;
    (01) 1 : ? : 1;
    (1?) ? : ? : -;
    ?  (??) : ? : -;
  endtable
endprimitive

primitive latch (q, en, d);
  output q; reg q; input en, d;
  table
    1 0 : ? : 0;
    1 1 : ? : 1;
    0 ? : ? : -;
  endtable
endprimitive

module t;
  reg s, a, b, clk, d, en;
  wire o, q, l;
  mux2 m (o, s, a, b);
  dff f (q, clk, d);
  latch lt (l, en, d);
  initial begin
    clk = 0; en = 0; d = 0;
    #1 $display("init q=%b", q);
    {s, a, b} = 3'b001; #1 $display("o=%b", o);
    {s, a, b} = 3'b011; #1 $display("o=%b", o);
    {s, a, b} = 3'b100; #1 $display("o=%b", o);
    {s, a, b} = 3'b101; #1 $display("o=%b", o);
    d = 1; #1 $display("q=%b", q);
    clk = 1; #1 $display("q=%b", q);
    d = 0; #1 $display("q=%b", q);
    clk = 0; #1 $display("q=%b", q);
    clk = 1; #1 $display("q=%b", q);
    en = 1; d = 1; #1 $display("l=%b", l);
    d = 0; #1 $display("l=%b", l);
    en = 0; d = 1; #1 $display("l=%b", l);
    $finish;
  end
endmodule
