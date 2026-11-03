// Units with loops: a counted loop, nested loops, a while loop with break/continue, an indexed
// read of a wide packed array (the BTB read mux of VeeR EL2), and a loop in a clocked block.
module t;
  reg clk = 0;
  reg [31:0] lfsr = 32'hace1;
  reg [7:0] ia = 0, ib = 0;
  reg [31:0] tab [0:31];
  reg [255:0][21:0] wide;
  reg [21:0] ra, rb;
  reg [31:0] acc, nest, wh;
  reg [4:0] first;
  integer cyc = 0;
  reg [31:0] sum = 0;
  always #5 clk = ~clk;
  initial begin
    for (int k = 0; k < 32; k++) tab[k] = k * 32'h9e3779b1;
    for (int k = 0; k < 256; k++) wide[k] = 22'(k * 22'h2f1b3 + 7);
  end
  // counted loop with an early `break`
  always @* begin
    acc = 0;
    first = 5'd31;
    for (int i = 0; i < 32; i++) begin
      if (tab[i][3:0] == lfsr[3:0]) begin first = i[4:0]; break; end
      acc = acc + tab[i][7:0];
    end
  end
  // nested loops, `continue`
  always @* begin
    nest = 0;
    for (int i = 0; i < 6; i++) begin
      if (i == lfsr[2:0]) continue;
      for (int j = 0; j < 5; j++) nest = nest + i * j + lfsr[j];
    end
  end
  // while loop with a data-dependent exit
  always @* begin
    automatic logic [31:0] x = lfsr | 1;
    wh = 0;
    while (x != 0 && wh < 40) begin
      x = x >> 1;
      wh = wh + 1;
    end
  end
  // indexed reads of a wide array
  always @* begin
    ra = '0;
    rb = '0;
    for (int j = 0; j < 256; j++) begin
      if (ia == 8'(j)) ra = wide[j];
    end
    for (int j = 0; j < 256; j++) begin
      if (ib == 8'(j)) rb = wide[j];
    end
  end
  always @(posedge clk) begin
    automatic logic [31:0] t = 0;
    for (int i = 0; i < 8; i++) t = t + (lfsr >> i);
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    ia <= lfsr[7:0];
    ib <= lfsr[15:8];
    cyc <= cyc + 1;
    sum <= sum * 31 + acc + nest + wh + t + ra + rb + first;
    if (cyc == 300) begin
      $display("sum=%h acc=%h nest=%h wh=%0d ra=%h rb=%h first=%0d", sum, acc, nest, wh, ra, rb, first);
      $finish;
    end
  end
endmodule
