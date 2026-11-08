// Gated clocks as the bits of a 288-bit vector (NVDLA: one trigger per bit of a wide vector), and
// one narrow gated vector with the same structure: every trigger names its vector as its mark source.
module t;
  reg clk = 0;
  reg [31:0] lfsr = 32'hdeadbeef;
  reg [287:0] en = 0;
  reg [15:0] en16 = 0;
  wire [287:0] gk = {288{clk}} & en;
  wire [15:0] g16 = {16{clk}} & en16;
  reg [7:0] r [0:41];
  reg [7:0] q [0:15];
  reg [15:0] sum = 0;
  integer cyc = 0;
  integer i;
  initial for (i = 0; i < 42; i = i + 1) r[i] = i;
  initial for (i = 0; i < 16; i = i + 1) q[i] = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    en <= {en[255:0], lfsr} ^ (288'd1 << (lfsr[8:0] % 288));
    en16 <= lfsr[15:0] & lfsr[31:16];
    cyc <= cyc + 1;
  end
  genvar k;
  for (k = 0; k < 42; k = k + 1) begin : w
    reg [7:0] c = 0;
    always @(posedge gk[k*7]) c <= c + k + 1;
  end
  for (k = 0; k < 16; k = k + 1) begin : n
    reg [7:0] c = 0;
    always @(posedge g16[k]) c <= c + 3;
    always @(negedge g16[k]) c <= c ^ 8'h5a;
  end
  always @(posedge clk) begin
    sum <= sum + w[0].c + w[7].c + w[13].c + w[28].c + w[41].c + n[0].c + n[5].c + n[15].c;
    if (cyc == 400) begin
      $display("end sum=%0d %0d %0d", sum, w[3].c, n[9].c);
      $finish;
    end
  end
endmodule
