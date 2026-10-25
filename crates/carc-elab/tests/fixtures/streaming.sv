// Streaming concatenation on integral operands.
module t;
  logic [7:0] a = 8'b1100_1010;
  logic [15:0] w;
  logic [11:0] odd = 12'hABC;
  logic [11:0] o2;
  logic [7:0] x, y;
  initial begin
    w = {>>{a, a}};
    $display("%h", w);
    w = {<<{a, a}};
    $display("%h", w);
    x = {<<4{a}};
    $display("%h", x);
    x = {<<2{a}};
    $display("%b", x);
    o2 = {<<8{odd}};
    $display("%h", o2);
    o2 = {<<4{odd}};
    $display("%h", o2);
    y = {<<{a[3:0], a[7:4]}};
    $display("%b", y);
    w = {>>{a}};
    $display("%h", w);
    w = {<<4{a}};
    $display("%h", w);
    $finish;
  end
endmodule
