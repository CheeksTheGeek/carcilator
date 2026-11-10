// Dynamic indexes whose range the fast body can prove (an unsigned index of as many bits as the
// dimension needs, scaled and added) take the fast body; an index that can go outside (LRM
// 11.5.1 / 7.4.6: X on a read) must still read X. Equal to the interpreter, X included.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [3:0][7:0] pk;
  reg [7:0] mem [0:3];
  reg [15:0] wide;
  reg [7:0] r1, r2, r3, r4, r5, r6;
  reg [2:0] big;
  wire [1:0] ix = cnt[1:0];
  wire [2:0] iy = cnt[4:2];
  always #5 clk = ~clk;
  initial begin
    pk = 32'h0102_0304;
    mem[0] = 8'h11; mem[1] = 8'h22; mem[2] = 8'h33; mem[3] = 8'h44;
    wide = 16'hbeef;
  end
  always @(posedge clk) cnt <= cnt + 8'd3;
  always @(posedge clk) r1 <= pk[ix];
  always @(posedge clk) r2 <= mem[ix];
  always @(posedge clk) r3 <= mem[ix][3:0] + wide[{1'b0, ix} * 4 +: 4];
  always @(posedge clk) r4 <= pk[iy];            // 3-bit index into 4 elements: out of range reads X
  always @(posedge clk) r5 <= mem[iy];           // same
  always @(posedge clk) r6 <= wide[iy * 3 +: 8]; // may run past the end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t r=%h %h %h %b %b %b", $time, r1, r2, r3, r4, r5, r6);
    end
    $finish;
  end
endmodule
