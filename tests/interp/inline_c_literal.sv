// $c / $cN with an integer-literal body are optimisation barriers: their value is the literal.
`define IMPURE_ONE 8'($c(1))
module t;
  integer i, j;
  logic x;
  logic [7:0] y;
  initial begin
    j = 0;
    for (i = $c32("1"); i < $c32("3"); i = i + $c32("1")) j++;
    x = $c1("1");
    y = $c8("200") + `IMPURE_ONE;
    $c("");
    if ($c1("0")) $display("bad");
    $display("%0d %0d %0d", j, x, y);
    $finish;
  end
endmodule
