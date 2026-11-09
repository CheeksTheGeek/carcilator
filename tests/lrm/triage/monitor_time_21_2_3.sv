// LRM 21.2.3: $monitor prints when an argument changes; $time as an argument is evaluated at each print (here it is one of
// the monitored expressions, so every print shows the current time).
module t;
  reg [3:0] x;
  initial begin
    x = 0;
    $monitor("MON %0t %0d", $time, x);
    #5 x = 1;
    #5 x = 2;
    #1 $finish;
  end
endmodule
