module top;
  logic clk = 0;
  logic [1:0] mode = 0;
  logic en = 0;
  logic [3:0][7:0] flip;
  logic [7:0] sum;
  int ii;
  function automatic logic [7:0] mask(input logic dbl);
    logic [7:0] m;
    m = 8'h1 << ($urandom % 8);
    if (dbl) m = m | (8'h1 << ($urandom % 8));
    return m;
  endfunction
  always_ff @(clk) begin : inject
    if (mode == 0) begin
      flip <= '{default: 0};
    end else if (en) begin
      for (ii = 0; ii < 4; ii++) begin
        flip[ii] <= mask(mode[1]);
      end
    end
  end
  assign sum = flip[0] ^ flip[1] ^ flip[2] ^ flip[3];
  int cyc = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 3) mode <= 1;
    if (cyc == 6) en <= 1;
    if (cyc == 10) mode <= 2;
    if (cyc == 14) en <= 0;
    if (cyc == 16) mode <= 0;
    $display("%0t cyc=%0d mode=%0d en=%b flip=%h sum=%h", $time, cyc, mode, en, flip, sum);
    if (cyc == 20) $finish;
  end
endmodule
