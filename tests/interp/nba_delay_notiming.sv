// With --no-timing Verilator ignores assignment delays (V3Width.cpp:7055-7067) and `#` statements
// (V3Width.cpp:915-925): the NBA lands in the same time step and no time passes.
module t;
  logic [3:0] a;
  logic [3:0] b;
  logic [3:0] c;
  initial begin
    a = 1;
    c = 2;
    a <= #10 4'd7;
    b = #3 4'd9;
    #20;
    $display("%0d %0d %0d t=%0t", a, b, c, $time);
    $finish;
  end
endmodule
