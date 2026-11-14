// Where the field-grain guard pays (lane v9-xfgate): `fw` has every bit written by some block, so its X never outlives the
// writer's result and the narrowed test of a reader of one byte would only add a data-dependent branch; `pw` has bits 31:16
// that nobody writes (X for the whole run), the case the narrowed test is for. Both are read in part.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [31:0] fw;        // every bit written
  logic [31:0] pw;        // 31:16 never written
  logic [15:0] ra, rb;
  always_comb ra = fw[7:0] + 16'd1;
  always_comb rb = pw[15:8] ^ 8'h5a;
  always @(posedge clk) begin
    n <= n + 1;
    fw[15:0] <= (n % 5 == 2) ? {n[7:0], 8'bx} : n[15:0] * 16'd3;
    pw[15:0] <= n[15:0] * 16'd7;
  end
  always @(posedge clk) fw[31:16] <= n[15:0] + 16'd1;
  always @(negedge clk) begin
    $display("%0d ra=%h rb=%h", n, ra, rb);
    if (n == 40) $finish;
  end
endmodule
