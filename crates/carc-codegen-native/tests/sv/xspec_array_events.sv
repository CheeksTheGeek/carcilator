// A four-state memory the testbench writes (whole elements, bits, X) and watches.
module tb;
  reg clk = 0;
  reg [7:0] mem [0:7];
  reg [7:0] rd;
  reg [2:0] ra = 0;
  reg [15:0] mem2 [0:3];
  integer chg = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    rd <= mem[ra];
    ra <= ra + 3'd1;
    mem2[ra[1:0]] <= {mem[ra], rd};
  end
  always @(mem[2]) begin chg = chg + 1; $display("t=%0t mem[2] changed to %b", $time, mem[2]); end
  initial begin
    mem[0] = 8'h10; mem[1] = 8'h21; mem[2] = 8'h32;
    #17 mem[3] = 8'hz4;
    mem[4][3:0] = 4'b1x01;
    #10 mem[2] = 8'h33;
    mem[5] = 8'hff; mem[6] = 8'h00; mem[7] = 8'h7e;
    #10 mem[4] = 8'h44;
    #10 mem[2][7] = 1'bx;
    repeat (10) begin
      #10 $display("t=%0t ra=%0d rd=%b m3=%b m4=%b mem2=%h %h %h %h chg=%0d", $time, ra, rd, mem[3], mem[4], mem2[0], mem2[1], mem2[2], mem2[3], chg);
    end
    $finish;
  end
endmodule
