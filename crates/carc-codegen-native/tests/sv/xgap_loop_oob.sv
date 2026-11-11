// Loops whose counter can reach one past the array (or step past it): the read at that value is outside, so it reads X
// (LRM 7.4.6 for an unpacked array element, 11.5.1 for a bit select) and the fast body must not take it: a read of
// the counter after the loop (i == 4), `a[i+1]` in the last iteration, an `i <= 4` bound, a second write to the
// counter inside the body, a bit select at i*4 beyond the vector.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] a [0:3];
  reg [15:0] bus;
  reg [3:0] sel;
  reg [3:0] n2, n3, n4, n5, n6;
  reg [3:0] selb;
  reg [3:0] wrb [0:3];
  reg [1:0] addr;
  localparam bit [31:0] NU = 4;
  reg [3:0] n7;
  integer cyc = 0;
  always_comb begin
    int k;
    for (k = 0; k < 4; k++) ;
    n2 = a[k];
  end
  always_comb begin
    n3 = 4'd0;
    for (int i = 0; i < 4; i++) n3[i] = a[i+1][0];
  end
  always_comb begin
    n4 = 4'd0;
    for (int i = 0; i < 4; i++) begin
      if (sel[i]) i = i + 2;
      n4[0] = n4[0] ^ a[i][0];
    end
  end
  always_comb begin
    n5 = 4'd0;
    for (int i = 0; i <= 4; i++) n5[0] = n5[0] ^ a[i][1];
  end
  always_comb begin
    n6 = 4'd0;
    for (int i = 0; i < 4; i++) n6 = n6 ^ bus[i*4+4 +: 4];
  end
  always_comb begin
    for (int i = 0; i < 4; i++) begin
      selb[i] = (addr == i[1:0]);
      wrb[i] = selb[i] ? a[i+1] : {4{bus[i]}};
    end
  end
  // an unsigned bound with `<=`: the last iteration reads a[4]
  always_comb begin
    n7 = 4'd0;
    for (int i = 0; i <= NU; i++) begin
      selb[i % 4] = (addr == i[1:0]);
      n7 = n7 ^ (selb[i % 4] ? a[i] : 4'd1);
    end
  end
  always @(posedge clk) begin
    addr <= addr + 2'd1;
    cyc <= cyc + 1;
    sel <= sel + 4'd3;
    a[0] <= a[0] + 4'd1;
    a[1] <= a[1] ^ 4'd5;
    a[2] <= a[2] + 4'd7;
    a[3] <= {a[3][2:0], a[3][3]};
    bus <= {bus[14:0], bus[15] ^ bus[0]};
    if (cyc < 12)
      $display("%0d n2=%b n3=%b n4=%b n5=%b n6=%b selb=%b wrb=%b %b %b %b n7=%b", cyc, n2, n3, n4, n5, n6, selb, wrb[0], wrb[1], wrb[2], wrb[3], n7);
    if (cyc == 12) $finish;
  end
  initial begin
    a[0] = 4'd1; a[1] = 4'd2; a[2] = 4'd3; a[3] = 4'd9;
    bus = 16'hbeef; sel = 4'b0101; addr = 0;
  end
endmodule
