// Sequence and property local variables (IEEE 1800-2023 16.10): match items assign at a fixed age
// of the attempt and a read K ticks later sees the value the right-hand side had K ticks before.
// Random stimulus against a history model; every property is an implication, so a failing tick
// runs the fail action once.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[5];
  wire [1:0] d = crc[9:8], e = crc[25:24];
  int f1 = 0, f2 = 0, f3 = 0, f4 = 0, f5 = 0, f6 = 0;
  int m1 = 0, m2 = 0, m3 = 0, m4 = 0, m5 = 0, m6 = 0;

  // Overlapped, two ticks later.
  property p1;
    int x;
    @(posedge clk) (a, x = d) |-> ##2 (e == x);
  endproperty
  // Non-overlapped, then one more tick: K = 2.
  property p2;
    int x;
    @(posedge clk) (a, x = d) |=> ##1 (e == x + 1);
  endproperty
  // Two variables, one tick later.
  property p3;
    int x, y;
    @(posedge clk) (a, x = d, y = d + 1) |-> ##1 (e == x + y);
  endproperty
  // Declaration initializer.
  property p4;
    int x = 3;
    @(posedge clk) a |-> ##1 (d != x);
  endproperty
  // A later match item reads an earlier variable.
  property p5;
    int x, y;
    @(posedge clk) (a, x = d) ##1 (b, y = x + e) |-> ##1 (d == y);
  endproperty
  // Same tick, through a named property instance with an argument.
  property p6(logic [1:0] s);
    int x;
    @(posedge clk) (a, x = s) |-> (x == d);
  endproperty

  assert property (p1) else f1++;
  assert property (p2) else f2++;
  assert property (p3) else f3++;
  assert property (p4) else f4++;
  assert property (p5) else f5++;
  assert property (p6(d)) else f6++;

  logic ah[0:4];
  logic bh[0:4];
  logic [1:0] dh[0:4];
  logic [1:0] eh[0:4];
  always @(posedge clk) begin
    for (int i = 4; i > 0; i--) begin
      ah[i] = ah[i-1];
      bh[i] = bh[i-1];
      dh[i] = dh[i-1];
      eh[i] = eh[i-1];
    end
    ah[0] = a;
    bh[0] = b;
    dh[0] = d;
    eh[0] = e;
    if (cyc >= 2 && ah[2] && e != dh[2]) m1++;
    if (cyc >= 2 && ah[2] && e != dh[2] + 1) m2++;
    if (cyc >= 1 && ah[1] && e != dh[1] + dh[1] + 1) m3++;
    if (cyc >= 1 && ah[1] && d == 3) m4++;
    if (cyc >= 2 && ah[2] && bh[1] && d != int'(dh[2]) + int'(eh[1])) m5++;
    if (a && d != d) m6++;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 200) begin
      if (f1 != m1 || f2 != m2 || f3 != m3 || f4 != m4 || f5 != m5 || f6 != m6 || f1 == 0 ||
          f2 == 0 || f3 == 0 || f4 == 0 || f5 == 0)
        $display("FAIL local %0d/%0d %0d/%0d %0d/%0d %0d/%0d %0d/%0d %0d/%0d", f1, m1, f2, m2, f3,
                 m3, f4, m4, f5, m5, f6, m6);
      else $display("PASS");
      $finish;
    end
  end
endmodule
