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
  reg [31:1][31:0] gpr;
  reg [31:0] rd0, rd1;
  wire [31:1][31:0] gpr_out = gpr;
  reg [4:0] wa;
  integer cyc = 0;
  reg [31:0] sum = 0;
  reg [31:0] kk = 0;
  reg [7:0] ix;
  reg [15:0] cnt2;
  reg [7:0] kb = 0;
  reg [31:0] jfin, jhit;
  reg [19:0] sel_a, sel_b, sel_c;
  always #5 clk = ~clk;
  initial begin
    for (int k = 0; k < 32; k++) tab[k] = k * 32'h9e3779b1;
    wa = 0;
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
  // the guard compared at the width of the loop variable (32 bits), with and without a zero extension
  always @* begin
    sel_a = '0; sel_b = '0; sel_c = '0;
    for (int j = 0; j < 40; j++) begin
      if (kk[5:0] == j) sel_a = {j[9:0], kk[19:10]};
    end
    for (int j = 0; j < 40; j++) begin
      if (ib == j) sel_b = sel_b + j;
    end
    for (int j = 0; j < 64; j++) begin
      if (kk == j) sel_c = 20'(j) + 20'd1000;
    end
  end
  // not scans: the body writes the scanned variable (the match chains on), and the loop
  // variable is read after the loop (its final value is observed)
  always @* begin
    automatic int jj;
    ix = ia;
    cnt2 = 0;
    for (int j = 0; j < 256; j++) if (ix == 8'(j)) begin ix = ix + 1; cnt2 = cnt2 + 1; end
    jhit = 0;
    for (jj = 0; jj < 64; jj++) if (kb == 8'(jj)) jhit = jhit + jj + 1;
    jfin = jj;
  end
  // a register file read by index: each iteration reads the 992-bit variable
  always @* begin
    rd0 = 0;
    rd1 = 0;
    for (int j = 1; j < 32; j++) begin
      rd0 |= {32{ia[4:0] == 5'(j)}} & gpr_out[j][31:0];
      rd1 |= {32{ib[4:0] == 5'(j)}} & gpr_out[j][31:0];
    end
  end
  always @(posedge clk) begin
    automatic logic [31:0] t = 0;
    if (wa != 0) gpr[wa] <= lfsr ^ {cyc[15:0], 16'h5a5a};
    wide[cyc[7:0]] <= 22'(cyc * 22'h2f1b3 + 7);
    wa <= lfsr[20:16];
    for (int i = 0; i < 8; i++) t = t + (lfsr >> i);
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    ia <= lfsr[7:0];
    ib <= lfsr[15:8];
    kk <= {26'd0, lfsr[5:0]} + (cyc[4:0] < 5'd3 ? 32'd0 : lfsr[31:6]);
    kb <= lfsr[13:6];
    cyc <= cyc + 1;
    sum <= sum * 31 + {16'd0, cnt2} + jfin + jhit + {12'd0, sel_a} + {12'd0, sel_b} + {12'd0, sel_c} + rd0 + rd1 + acc + nest + wh + t + ra + rb + first;
    if (cyc == 300) begin
      $display("cnt2=%0d jfin=%0d jhit=%0d sum=%h sel=%h/%h/%h rd0=%h rd1=%h acc=%h nest=%h wh=%0d ra=%h rb=%h first=%0d", cnt2, jfin, jhit, sum, sel_a, sel_b, sel_c, rd0, rd1, acc, nest, wh, ra, rb, first);
      $finish;
    end
  end
endmodule
