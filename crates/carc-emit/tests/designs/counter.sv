module tb;
  logic clk = 0;
  logic rst_n = 0;
  logic [7:0] q;
  logic [7:0] cnt;
  always @(posedge clk) begin
    if (!rst_n) cnt <= 0; else cnt <= cnt + 1;
  end
  initial forever #5 clk = ~clk;
  initial begin
    #12 rst_n = 1;
    #100;
    $display("cnt=%0d", cnt);
    $finish;
  end
endmodule
