// v8-clj: adjacent clocked units that wake for different reasons get dispatch bits of their own
// (big bodies with disjoint reads), tiny ones with few reads still share a bit.
module clusterjoin(input clock, input [15:0] a, input [15:0] b, input [15:0] c, input [15:0] d, output [63:0] q);
  reg [15:0] ra, rb, rc, rd, t0, t1, t2, t3;
  initial begin ra = 0; rb = 0; rc = 0; rd = 0; t0 = 0; t1 = 0; t2 = 0; t3 = 0; end
  always @(posedge clock) ra <= ((a * 16'd3 + (a >> 2)) ^ (a << 3)) + ((a & 16'h0f0f) | (a ^ 16'h5a5a)) - (a >> 5) + (a * a) + ((a << 1) ^ (a >> 7)) + (a * 16'd9) + ((a * 16'd13 + (a >> 12)) ^ (a << 13)) + ((a & 16'h0f0f) | (a ^ 16'h5a5a)) - (a >> 15) + (a * a) + ((a << 11) ^ (a >> 17)) + (a * 16'd19) + ((a * 16'd3 + (a >> 2)) | (a << 3)) + ((a & 16'h0f0f) | (a | 16'h5a5a)) - (a >> 5) + (a * a) + ((a << 1) | (a >> 7)) + (a * 16'd9);
  always @(posedge clock) rb <= ((b * 16'd5 + (b >> 3)) ^ (b << 2)) + ((b & 16'h0ff0) | (b ^ 16'ha5a5)) - (b >> 4) + (b * b) + ((b << 2) ^ (b >> 6)) + (b * 16'd7) + ((b * 16'd15 + (b >> 13)) ^ (b << 12)) + ((b & 16'h0ff0) | (b ^ 16'ha5a5)) - (b >> 14) + (b * b) + ((b << 12) ^ (b >> 16)) + (b * 16'd17) + ((b * 16'd5 + (b >> 3)) | (b << 2)) + ((b & 16'h0ff0) | (b | 16'ha5a5)) - (b >> 4) + (b * b) + ((b << 2) | (b >> 6)) + (b * 16'd7);
  always @(posedge clock) rc <= ((c * 16'd7 + (c >> 1)) ^ (c << 4)) + ((c & 16'h00ff) | (c ^ 16'h3c3c)) - (c >> 3) + (c * c) + ((c << 3) ^ (c >> 5)) + (c * 16'd11) + ((c * 16'd17 + (c >> 11)) ^ (c << 14)) + ((c & 16'h00ff) | (c ^ 16'h3c3c)) - (c >> 13) + (c * c) + ((c << 13) ^ (c >> 15)) + (c * 16'd111) + ((c * 16'd7 + (c >> 1)) | (c << 4)) + ((c & 16'h00ff) | (c | 16'h3c3c)) - (c >> 3) + (c * c) + ((c << 3) | (c >> 5)) + (c * 16'd11);
  always @(posedge clock) rd <= ((d * 16'd9 + (d >> 4)) ^ (d << 1)) + ((d & 16'hff00) | (d ^ 16'hc3c3)) - (d >> 2) + (d * d) + ((d << 4) ^ (d >> 4)) + (d * 16'd13) + ((d * 16'd19 + (d >> 14)) ^ (d << 11)) + ((d & 16'hff00) | (d ^ 16'hc3c3)) - (d >> 12) + (d * d) + ((d << 14) ^ (d >> 14)) + (d * 16'd113) + ((d * 16'd9 + (d >> 4)) | (d << 1)) + ((d & 16'hff00) | (d | 16'hc3c3)) - (d >> 2) + (d * d) + ((d << 4) | (d >> 4)) + (d * 16'd13);
  always @(posedge clock) begin t0 <= a ^ b; t1 <= b ^ c; t2 <= c ^ d; t3 <= d ^ a; end
  assign q = {ra ^ t0, rb ^ t1, rc ^ t2, rd ^ t3};
endmodule

module top;
  reg clock = 0;
  always #5 clock = ~clock;
  reg [15:0] a = 0, b = 0, c = 0, d = 0;
  reg [15:0] n = 0;
  reg [31:0] acc = 0;
  wire [63:0] q;
  clusterjoin u(.clock(clock), .a(a), .b(b), .c(c), .d(d), .q(q));
  always @(posedge clock) begin
    n <= n + 1;
    if (n % 3 == 0) a <= a * 16'd5 + 16'd1;
    if (n % 5 == 0) b <= b + 16'd77;
    if (n % 7 == 0) c <= c ^ n;
    if (n % 11 == 0) d <= d + n;
    if (n == 16'd400) begin
      $display("acc=%0d", acc);
      $finish;
    end
  end
  always @(negedge clock) acc <= acc * 31 + q[63:32] + q[31:0] * 3;
endmodule
