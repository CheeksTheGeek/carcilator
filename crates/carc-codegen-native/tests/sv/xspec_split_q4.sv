// A clocked process with a delay in the middle of one path (a split unit, as XuanTie's testbench
// `always @(posedge clk) if (..) begin #10; $display(..); $finish; end`) whose clock starts as X
// and passes through X and Z: 0 -> X, X -> 1, 1 -> Z and Z -> 0 are edges (LRM 9.4.2, table 9-2).
// The unit must stay static like with --two-state, and equal the interpreter.
module tb;
  reg clk;
  reg [7:0] cnt = 8'h00;
  reg [7:0] a = 8'h00;
  initial begin
    clk = 1'b0;
    #3 clk = 1'bx;
    #2 clk = 1'b1;
    #4 clk = 1'b0;
    #3 clk = 1'bz;
    #2 clk = 1'b0;
    forever #5 clk = ~clk;
  end
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    a <= a ^ cnt;
    if (cnt == 8'd7) begin
      #10;
      $display("done");
      $finish;
    end
  end
  always @(cnt) $display("t=%0t cnt=%0d a=%h clk=%b", $time, cnt, a, clk);
endmodule
