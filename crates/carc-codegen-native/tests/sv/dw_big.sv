// More comb clusters than the old 3 072 limit of the dirty-walk bit tests (lane v9-bigdw), with `CARC_CLUSTER=1` (one step per
// cluster): 1 100 pairs of wires and a register each: three clusters per index. The shift register
// moves every cycle, so every word of dirty bits is walked.
module tb;
  localparam int N = 1100;
  reg clk = 0;
  reg [N-1:0] a = {N{1'b0}} | 3'b101;
  wire [N-1:0] q;
  reg [31:0] acc = 0;
  always #5 clk = ~clk;
  genvar i;
  generate
    for (i = 0; i < N; i = i + 1) begin : g
      wire x = a[i] ^ a[(i + 1) % N];
      wire y = x & ~a[(i + 2) % N];
      reg r = 0;
      always @(posedge clk) r <= y;
      assign q[i] = r;
    end
  endgenerate
  always @(posedge clk) begin
    a <= {a[N-2:0], a[N-1] ^ a[N-3] ^ a[0]};
    acc <= acc * 3 + {31'b0, ^q};
  end
  initial begin
    #1000 $display("acc=%0d a=%b", acc, a[63:0]);
    $finish;
  end
endmodule
