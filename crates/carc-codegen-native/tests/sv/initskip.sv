// v8-xs4: registers that a zero-time `initial` block also writes (Chisel's randomised register
// initialisation) must still be skippable clocked units: the initial block runs once before any edge.
// Some registers change every cycle, some rarely, some never; `hold` keeps its initial value until
// `din` is 77.
module initskip(input clock, input [7:0] din, output [31:0] q);
  reg [7:0] a, b, c, d, hold, cnt;
  reg [7:0] e;
  initial begin
    a = 8'h11; b = 8'h22; c = 8'h33; d = 8'h44; hold = 8'h55; cnt = 8'h66; e = 8'h77;
  end
  always @(posedge clock) begin
    a <= din;
    b <= din ^ 8'h5a;
    if (din > 8'd200) c <= din;
    d <= a + b;
    if (din == 8'd77) hold <= din;
    cnt <= cnt + 8'd1;
    e <= hold ^ c;
  end
  assign q = {a ^ e, b + d, c, hold ^ cnt};
endmodule

module top;
  reg clock = 0;
  always #5 clock = ~clock;
  reg [7:0] din = 0;
  wire [31:0] q;
  reg [15:0] n = 0;
  reg [31:0] acc = 0;
  initskip u(.clock(clock), .din(din), .q(q));
  always @(posedge clock) begin
    n <= n + 1;
    din <= (n % 11 == 0) ? 8'd77 : (n % 5 == 0) ? 8'd250 : (n % 3 == 0) ? n[7:0] * 8'd13 : din;
    if (n == 16'd300) begin
      $display("acc=%0d", acc);
      $finish;
    end
  end
  always @(negedge clock) acc <= acc * 31 + q;
endmodule
