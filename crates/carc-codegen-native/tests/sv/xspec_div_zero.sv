// Division and modulo by zero are X; the divisor becomes non-zero later.
module tb;
  reg clk = 0;
  reg [7:0] a = 8'd100;
  reg [7:0] d = 8'd0;
  reg [7:0] q, m;
  wire [7:0] qc = a / d;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    q <= a / d;
    m <= a % d;
    d <= d + 8'd2;
    a <= a - 8'd7;
  end
  initial begin
    repeat (6) begin
      #10 $display("t=%0t d=%0d q=%b m=%b qc=%b", $time, d, q, m, qc);
    end
    $finish;
  end
endmodule
