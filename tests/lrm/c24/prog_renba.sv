// LRM 4.4/24.3.1: program code's #0 resumes in the Re-Inactive region (after every Reactive event) and
// its nonblocking assignments update in the Re-NBA region (after Re-Inactive).
module t;
  bit clk = 0; always #5 clk = ~clk;
  program p(input clk);
    int a = 0;
    initial begin
      @(posedge clk);
      a <= 1;
      #0 $display("A after #0 a=%0d", a);
      #0 $display("A second #0 a=%0d", a);
    end
    initial begin
      @(posedge clk);
      $display("B reactive a=%0d", a);
    end
    initial begin
      @(posedge clk);
      #0 $display("C re-inactive a=%0d", a);
    end
    initial begin
      @(posedge clk); #1 $display("D later a=%0d", a);
    end
  endprogram
  p pi(clk);
  initial #7 $finish;
endmodule
