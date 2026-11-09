// An out-of-range bit select and array index read X; in range they are known.
module tb;
  reg clk = 0;
  reg [7:0] v = 8'hA5;
  reg [3:0] i = 0;
  reg [7:0] arr [0:3];
  reg b, e;
  reg [3:0] p;
  always #5 clk = ~clk;
  initial begin
    arr[0] = 8'h11; arr[1] = 8'h22; arr[2] = 8'h33; arr[3] = 8'h44;
  end
  always @(posedge clk) begin
    b <= v[i];
    p <= v[i +: 4];
    e <= arr[i[2:0]][0];
    i <= i + 4'd3;
  end
  wire [7:0] ae = arr[i];
  initial begin
    repeat (8) begin
      #10 $display("t=%0t i=%0d b=%b p=%b e=%b ae=%b", $time, i, b, p, e, ae);
    end
    $finish;
  end
endmodule
