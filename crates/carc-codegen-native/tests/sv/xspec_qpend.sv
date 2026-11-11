// A four-state array that one process writes both whole (`mem[i] <= v`) and by bits (`mem[i][3:0] <= v`) with
// non-blocking assignments. The commit of the queue tests its pending bit (`fast::qpend`), so every push of the
// queue must set it: a bit-part push that does not is lost on the steps no whole-element push accompanies
// (lane v8-xport). The elements start unknown, so the planes matter.
module tb;
  reg clk = 0;
  reg [7:0] mem [0:3];
  reg [1:0] i = 0;
  reg [5:0] n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 6'd1;
    i <= i + 2'd1;
    if (n[1]) mem[i] <= {n[3:0], 4'ha};
    else mem[i][3:0] <= n[3:0];
  end
  initial begin
    repeat (24) begin
      #10 $display("t=%0t n=%0d m0=%b m1=%b m2=%b m3=%b", $time, n, mem[0], mem[1], mem[2], mem[3]);
    end
    $finish;
  end
endmodule
