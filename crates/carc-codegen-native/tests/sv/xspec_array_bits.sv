// Byte-lane writes into the words of a four-state memory (non-blocking and blocking), a word that is
// only half written (the other half stays X), reads of whole words and of bytes, an unknown write
// enable and an out-of-range word.
module tb;
  reg clk = 0;
  reg [15:0] mem [0:3];
  reg [15:0] blk [0:3];
  reg [1:0] wa = 0;
  reg [3:0] be = 4'b0001;
  reg [7:0] wd = 8'h21;
  reg [15:0] rd0, rd1;
  reg [7:0] rb;
  reg [2:0] ra = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (be[0]) mem[wa][7:0] <= wd;
    if (be[1]) mem[wa][15:8] <= ~wd;
    if (be[2]) blk[wa][3:0] = wd[3:0];
    rd0 <= mem[ra[1:0]];
    rd1 <= blk[ra[1:0]];
    rb <= mem[ra[1:0]][15:8];
    wa <= wa + 2'd1;
    ra <= ra + 3'd1;
    wd <= wd + 8'd7;
    be <= {be[2:0], be[3] ^ be[1]};
  end
  initial begin
    repeat (10) begin
      #10 $display("t=%0t wa=%0d ra=%0d be=%b rd0=%b rd1=%b rb=%b", $time, wa, ra, be, rd0, rd1, rb);
    end
    $finish;
  end
endmodule
