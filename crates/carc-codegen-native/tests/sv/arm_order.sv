module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] in0;
  logic [7:0] r0;
  logic [7:0] r1;
  logic [7:0] r2;
  logic [7:0] w0;
  logic [7:0] w1;
  assign w0 = ((r1 & r0) - r1);
  assign w1 = in0;
  always @(posedge clk) r0 <= ((r2 + w0) & (w0 ^ 8'd233));
  always @(posedge clk) r1 <= r2;
  always @(posedge clk) r2 <= (r2 ^ (r2 ^ r2));
  always @(posedge clk) begin
    $display("m0 %0t r0=%0d r2=%0d", $time, r0, r2);
    #1;
  end
  always @(posedge clk) begin
    $display("m1 %0t w1=%0d w1=%0d", $time, w1, w1);
    #1;
  end
  initial begin
    in0 = 8'd206;
    #2
    #20
    in0 = 8'd132;
    #10
    in0 = 8'd169;
    #30
    in0 = 8'd56;
    #30
    in0 = 8'd170;
    #30
    in0 = 8'd122;
    #200 $finish;
  end
  initial begin
    wait (r0 > 8'd37);
    $display("wait %0t r0=%0d", $time, r0);
  end
endmodule
