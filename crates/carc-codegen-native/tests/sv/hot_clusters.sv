// Comb clusters that run without the test of their dirty bit: a chain of assigns fed by flops that
// change every cycle (always dirty, safe), a `case` that is dirty only now and then, an always_comb
// that prints (a side effect: it must keep its test or the print repeats), a latch and an array
// element written combinationally (neither may run unconditionally).
module t;
  reg clk = 0;
  reg [7:0] cnt = 0;
  reg [31:0] lfsr = 32'hace1;
  reg [7:0] mem[0:3];
  integer cyc = 0;
  wire [7:0] w1 = cnt + 8'd1;
  wire [7:0] w2 = w1 ^ lfsr[7:0];
  wire [7:0] w3 = w2 + w1;
  reg [7:0] sel;
  always_comb begin
    case (lfsr[10:9])
      2'd0: sel = w1;
      2'd1: sel = w2;
      2'd2: sel = w3;
      default: sel = 8'd0;
    endcase
  end
  reg [7:0] seen;
  always_comb begin
    seen = lfsr[17:10];
    if (lfsr[17:10] == 8'h5a) $display("SEEN %0d", cyc);
  end
  reg [7:0] lat;
  always_latch if (lfsr[3]) lat = w3;
  wire [7:0] m1 = mem[lfsr[1:0]];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + sel;
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    mem[lfsr[3:2]] <= w3;
    cyc <= cyc + 1;
    if (cyc % 11 == 0) $display("cyc=%0d cnt=%h sel=%h lat=%h m1=%h", cyc, cnt, sel, lat, m1);
    if (cyc == 400) $finish;
  end
endmodule
