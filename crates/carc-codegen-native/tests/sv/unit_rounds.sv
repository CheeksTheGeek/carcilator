// Clocked units run from the set bits of the dirty-unit mask of the fired groups: two domains
// (a clock and its gated copy, whose prints come in the delta after the clock's), a flop that holds (partial non-blocking write), two blocks writing different bits of one
// register (several writers: those units always run when their group fires), an array written
// non-blockingly, and blocking writes that comb logic and a later unit read.
module t;
  reg clk = 0;
  reg en = 0;
  reg en_l = 0;
  wire gclk = clk & en_l;
  always @(clk or en) if (!clk) en_l = en;
  reg [7:0] a = 0, b = 0, c = 0, d = 0;
  reg [15:0] hold = 0;
  reg [7:0] m[0:3];
  reg [31:0] lfsr = 32'hace1;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire [7:0] ab = a ^ b;
  always #5 clk = ~clk;
  // hold: only some cycles write it
  always @(posedge clk) if (lfsr[0]) a <= a + 8'd3;
  always @(posedge clk) begin
    b <= b + ab;
    if (cyc % 7 == 0) $display("A cyc=%0d a=%h b=%h", cyc, a, b);
  end
  // the gated domain
  always @(posedge gclk) begin
    c <= c + a;
    $display("G cyc=%0d c=%h", cyc, c);
  end
  always @(posedge clk) begin
    d <= d ^ c;
  end
  // two writers of one register, different bits
  always @(posedge clk) if (lfsr[1]) hold[7:0] <= hold[7:0] + 8'd1;
  always @(posedge clk) if (lfsr[2]) hold[15:8] <= hold[15:8] + 8'd2;
  always @(posedge clk) m[lfsr[4:3]] <= m[lfsr[6:5]] + a;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    cyc <= cyc + 1;
    en <= lfsr[7];
    sum <= sum * 31 + {a, b, c, d} + {16'b0, hold} + {24'b0, m[lfsr[9:8]]} + {24'b0, ab};
    if (cyc == 120) begin
      $display("sum=%h", sum);
      $finish;
    end
  end
  initial begin
    m[0] = 0;
    m[1] = 0;
    m[2] = 0;
    m[3] = 0;
  end
endmodule
