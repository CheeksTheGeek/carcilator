// A memory written word by word: unwritten words read X, written ones are known; reads of both
// (and of an unwritten word that is then written) go through a clocked and a comb reader.
module tb;
  reg clk = 0;
  reg [7:0] mem [0:7];
  reg [2:0] wa = 0, ra = 0;
  reg we = 0;
  reg [7:0] wd = 8'h10;
  reg [7:0] q;
  wire [7:0] qc = mem[ra] + 8'd1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (we) mem[wa] <= wd;
    q <= mem[ra];
  end
  always @(posedge clk) begin
    wd <= wd + 8'd3;
    wa <= wa + 3'd2;
    ra <= ra + 3'd1;
  end
  initial begin
    #1 we = 1;
    repeat (12) begin
      #10 $display("t=%0t wa=%0d ra=%0d q=%b qc=%b", $time, wa, ra, q, qc);
    end
    $finish;
  end
endmodule
