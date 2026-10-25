// Concatenation lvalues in every writing context.
module sub(input [3:0] i, output [3:0] o); assign o = i + 1; endmodule
module concat_lvalue_forms;
  logic [1:0] a, b, c, d, e, f, g, h;
  logic [3:0] w;
  task automatic t(output [3:0] o); o = 4'b1001; endtask
  function automatic void fn(output [3:0] o); o = 4'b0110; endfunction
  sub u (.i(4'd9), .o({a, b}));
  assign {g, h} = 4'b1101;
  initial begin
    #1;
    t({e, f});
    $display("%b %b %b %b %b %b %b %b", a, b, g, h, e, f, c, d);
    fn({e, f});
    {a, b} += 4'd3;
    {c, d} <= #1 4'b0011;
    #2;
    $display("%b %b %b %b %b %b %b %b", a, b, g, h, e, f, c, d);
    {a, b} = 4'b0101;
    {c, d} = {a, b} << 1;
    $display("%b %b %b %b", a, b, c, d);
    {a, {b, c}} = 6'b110010;
    $display("%b %b %b", a, b, c);
    {{a, b}, c} = 6'b011100;
    $display("%b %b %b", a, b, c);
    $finish;
  end
endmodule
