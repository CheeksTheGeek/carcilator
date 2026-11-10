// X before reset: registers are X until the reset clock edge, then known. A comb chain and a
// clocked accumulator read them; the display shows X then the known values.
module tb;
  reg clk = 0;
  reg rst_n = 0;
  reg [7:0] r, s;
  reg [7:0] acc;
  wire [7:0] sum = r + s;
  wire flag = |sum;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (!rst_n) begin
      r <= 8'd3;
      s <= 8'd4;
    end else begin
      r <= r + 8'd1;
      s <= s ^ r;
    end
  end
  always @(posedge clk) acc <= sum + acc;
  initial begin
    #2 $display("t=%0t r=%b s=%b sum=%b flag=%b acc=%b", $time, r, s, sum, flag, acc);
    #10 rst_n = 1;
    #3 $display("t=%0t r=%b s=%b sum=%b flag=%b acc=%b", $time, r, s, sum, flag, acc);
    repeat (6) begin
      #10 $display("t=%0t r=%b s=%b sum=%b flag=%b acc=%b", $time, r, s, sum, flag, acc);
    end
    $finish;
  end
endmodule
