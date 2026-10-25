module t;
  reg [3:0] a = 4'h1;
  wire [3:0] #3 w = a;
  wire [3:0] v;
  assign #2 v = a;
  initial begin
    $display("%0t w=%h v=%h", $time, w, v);
    #1 $display("%0t w=%h v=%h", $time, w, v);
    #3 $display("%0t w=%h v=%h", $time, w, v);
    #4 a = 4'h7;
    #1 $display("%0t w=%h v=%h", $time, w, v);
    #3 $display("%0t w=%h v=%h", $time, w, v);
    #2 $display("%0t w=%h v=%h", $time, w, v);
    $finish;
  end
endmodule
