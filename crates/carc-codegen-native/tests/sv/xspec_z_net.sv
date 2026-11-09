// A net nobody drives is Z; a tri-state driver turns it known and back.
module tb;
  reg clk = 0;
  reg en = 0;
  reg [3:0] dv = 4'h9;
  wire [3:0] pad = en ? dv : 4'bzzzz;
  wire [3:0] und;
  wire [3:0] cp = pad;
  reg [3:0] a, b;
  reg eqz;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= cp + 4'd1;
    b <= und | 4'd1;
    eqz <= (cp === 4'bzzzz);
    en <= ~en;
    dv <= dv + 4'd1;
  end
  initial begin
    repeat (7) begin
      #10 $display("t=%0t en=%b pad=%b a=%b b=%b eqz=%b", $time, en, pad, a, b, eqz);
    end
    $finish;
  end
endmodule
