// Unpacked arrays with nonblocking assignment: a register file, a memory with
// read-modify-write, a shift register built from NBAs, and an NBA swap.
module arrays_nba;
  logic clk = 0;
  logic [31:0] rf [0:7];
  logic [7:0] mem [0:15];
  logic [7:0] sh [0:3];
  logic [3:0] wp;
  logic [7:0] x, y;
  integer cyc;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    rf[wp[2:0]] <= rf[wp[2:0] - 3'd1] + cyc;
    mem[wp] <= mem[wp] + {4'd0, wp} + 8'd1;
    sh[0] <= x;
    sh[1] <= sh[0];
    sh[2] <= sh[1];
    sh[3] <= sh[2];
    x <= x + 8'd3;
    wp <= wp + 4'd1;
    cyc <= cyc + 1;
  end
  // swap through NBAs
  always @(posedge clk) begin
    x <= y;
    y <= x;
  end

  integer k;
  initial begin
    for (k = 0; k < 8; k = k + 1) rf[k] = k * 100;
    for (k = 0; k < 16; k = k + 1) mem[k] = k;
    for (k = 0; k < 4; k = k + 1) sh[k] = 8'hff;
    wp = 0; x = 8'd1; y = 8'd2; cyc = 0;
    repeat (20) begin
      @(posedge clk);
      #1 $display("cyc=%0d wp=%0d x=%0d y=%0d sh=%0d,%0d,%0d,%0d rf=%0d,%0d,%0d mem=%0d,%0d", cyc, wp, x, y,
                  sh[0], sh[1], sh[2], sh[3], rf[0], rf[1], rf[7], mem[0], mem[15]);
    end
    $finish;
  end
endmodule
