// Constant-bound `for` loops whose counter indexes a four-state array or selects bits of a vector: the select lies
// inside the value on every iteration (LRM 11.5.1, 7.4.6), so the fast body of each unit may run and the cluster
// keeps its guarded fast branch. Some cycles hold X in the data (the four-state body runs); the counter itself is
// always known. Equal to the interpreter, X where the data is X.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] a [0:3];
  reg [15:0] bus;
  reg [3:0] sel;
  reg [3:0] r1;
  reg [7:0] r2;
  reg [3:0] hit;
  reg [15:0] m;
  reg [3:0] r3;
  reg [3:0] selb;
  reg [3:0] wrb [0:3];
  reg [1:0] addr;
  localparam bit [31:0] NU = 4;
  reg [3:0] r4;
  integer cyc = 0;
  always_comb begin
    r1 = 4'd0;
    for (int i = 0; i < 4; i++) r1 = r1 | (a[i] & {4{sel[i]}});
  end
  always_comb begin
    r2 = 8'd0;
    for (int j = 0; j < 4; j++) r2 = r2 ^ {4'd0, bus[j*4 +: 4]};
  end
  always_comb for (int j = 0; j <= 3; j++) hit[j] = bus[j*4];
  always_comb for (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) m[i*8+j*4 +: 4] = a[i*2+j] ^ bus[i*8+j*4 +: 4];
  always_comb begin
    r3 = 4'd0;
    for (int i = 3; i >= 0; i--) r3 = {r3[2:0], a[i][0]};
  end
  // the counter indexes a variable the unit stores in the same iteration (a read before a dynamic-index store: the
  // unit cannot be redone from its start, so its fast body needs the select proved inside)
  always_comb begin
    for (int i = 0; i < 4; i++) begin
      selb[i] = (addr == i[1:0]);
      wrb[i] = selb[i] ? a[i] : {4{bus[i]}};
    end
  end
  // the bound is an unsigned parameter: `(unsigned)i < NU`
  always_comb begin
    r4 = 4'd0;
    for (int i = 0; i < NU; i++) begin
      selb[i] = (addr == i[1:0]);
      r4 = r4 ^ (selb[i] ? a[i] : {4{bus[i+4]}});
    end
  end
  always @(posedge clk) begin
    addr <= addr + 2'd1;
    cyc <= cyc + 1;
    sel <= sel + 4'd3;
    a[0] <= a[0] + 4'd1;
    a[1] <= (cyc == 7) ? 4'bx : a[1] ^ 4'd5;
    a[2] <= a[2] + 4'd7;
    a[3] <= {a[3][2:0], a[3][3]};
    bus <= (cyc == 11) ? {bus[15:4], 4'bxz01} : {bus[14:0], bus[15] ^ bus[0]};
    if (cyc < 30)
      $display("%0d r1=%b r2=%b hit=%b m=%b r3=%b selb=%b wrb=%b %b %b %b r4=%b", cyc, r1, r2, hit, m, r3, selb, wrb[0], wrb[1], wrb[2], wrb[3], r4);
    if (cyc == 30) $finish;
  end
  initial begin
    a[0] = 4'd1; a[1] = 4'd2; a[2] = 4'd3; a[3] = 4'd9;
    bus = 16'hbeef; sel = 4'b0101; addr = 0;
  end
endmodule
