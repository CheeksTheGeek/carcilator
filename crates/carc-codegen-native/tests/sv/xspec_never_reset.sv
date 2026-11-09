// A register nothing resets stays X: it poisons what reads it, while the reset datapath beside it
// converges to known values.
module tb;
  reg clk = 0;
  reg rst_n = 0;
  reg [7:0] cnt;
  reg [7:0] lone;
  reg [7:0] mixed;
  reg [7:0] clean;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (!rst_n) cnt <= 8'd0;
    else cnt <= cnt + 8'd1;
  end
  always @(posedge clk) lone <= lone + 8'd1;
  always @(posedge clk) mixed <= (cnt[0] ? lone : cnt) & 8'hf0;
  always @(posedge clk) clean <= cnt + 8'd5;
  initial begin
    #12 rst_n = 1;
    repeat (6) begin
      #10 $display("t=%0t cnt=%b lone=%b mixed=%b clean=%b", $time, cnt, lone, mixed, clean);
    end
    $finish;
  end
endmodule
