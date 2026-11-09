module t;
  reg [3:0] a = 0; reg [3:0] m = 0;
  initial begin
    $monitor("mon t=%0t a=%0d m=%0d", $time, a, m);
    a = 1;
    a = 2;
    #1 m = 5; a = 3; m = 6;
    #1 $monitoroff;
    #1 a = 4;
    #1 $monitoron;
    #1 a = 5;
    #1 $monitor("second mon a=%0d", a);
    #1 a = 6;
    #1 $monitoroff;
    #1 $strobe("strobe a=%0d", a);
    $display("display a=%0d", a);
    a = 7;
    #1 $finish;
  end
endmodule
