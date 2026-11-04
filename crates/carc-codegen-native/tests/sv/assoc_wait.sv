// A process waits on an element of an associative array that a clocked body stores to.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bit [7:0] mem[bit [31:0]];
  int cyc = 0;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    mem[32'h10] = cyc[7:0];
  end
  initial #500 begin $display("timeout"); $finish; end
  initial begin
    wait (mem[32'h10] == 8'd6);
    $display("%0t: woke at cyc=%0d", $time, cyc);
    #30 $finish;
  end
endmodule
