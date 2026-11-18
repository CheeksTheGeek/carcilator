// A register-file read and write decode in one combinational block: loops over a 31-entry table of 32-bit words whose outputs
// (the read ports `rd0`, `rd1`, the one-hot write enables `wv`, the write data table `gin`) are stored every iteration. The
// fast body stores known bits only, so the X-present check of an output after its first whole store is dead in the loops
// (lane v9-xloop). X enters the table through the write data (`wd` unknown on two cycles) and through a read address
// (`ra1` unknown once): the slow branch must give the interpreter's answer there.
module tb;
  reg clk = 0;
  reg [991:0] tbl;
  reg [4:0] ra0, ra1, wa;
  reg ren0, ren1, wen;
  reg [31:0] wd;
  logic [31:0] rd0, rd1;
  logic [31:1] wv;
  logic [31:1][31:0] gin;
  always #5 clk = ~clk;
  always_comb begin
    rd0 = 32'b0;
    rd1 = 32'b0;
    wv = 31'b0;
    gin = '0;
    for (int j = 1; j < 32; j++) begin
      rd0 |= {32{ren0 & (ra0 == 5'(j))}} & tbl[(j - 1) * 32 +: 32];
      rd1 |= {32{ren1 & (ra1 == 5'(j))}} & tbl[(j - 1) * 32 +: 32];
    end
    for (int j = 1; j < 32; j++) begin
      wv[j] = wen & (wa == 5'(j));
      gin[j] = {32{wv[j]}} & wd;
    end
  end
  always @(posedge clk) begin
    for (int j = 1; j < 32; j++) if (wv[j]) tbl[(j - 1) * 32 +: 32] <= gin[j];
  end
  integer n = 0;
  initial begin
    tbl = '0;
    ra0 = 0; ra1 = 0; wa = 0; ren0 = 0; ren1 = 0; wen = 0; wd = 0;
    repeat (40) begin
      @(negedge clk);
      n = n + 1;
      wa = n % 31 + 1;
      ra0 = (n * 7) % 31 + 1;
      ra1 = (n * 3) % 31 + 1;
      ren0 = n[0] | n[2];
      ren1 = !n[1];
      wen = n % 5 != 0;
      wd = {n[4:0], 27'(n * 2654435761)};
      if (n == 12 || n == 13) wd = 32'hxxxx_0f0f;
      if (n == 25) ra1 = 5'bx0101;
      if (n == 30) ren0 = 1'bx;
      #1 $display("n=%0d rd0=%h rd1=%h wv=%h gin1=%h gin2=%h", n, rd0, rd1, wv, gin[1], gin[2]);
    end
    $finish;
  end
endmodule
