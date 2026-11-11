// Lvalue concatenations whose parts are four-state function locals and elements of arrays of four-state
// elements (`{a, b} = f(x)`), with unknown bits in the stored value: each part takes its slice, in the four-state
// body of the function and in the static unit that holds the arrays (CALIPTRA's ECC and register-file code).
module tb;
  reg clk = 0;
  reg [3:0] n = 0;
  reg [63:0] d = 64'h0123456789abcdef;
  reg [15:0] xs;  // never written: X
  logic [7:0] m [0:3];
  logic [39:0] w [0:3];
  logic [99:0] v [0:2];
  reg [6:0] r_hi;
  reg [56:0] r_lo;
  reg [63:0] r_m;
  reg [39:0] r_w;
  reg [99:0] r_v;

  function automatic logic [63:0] mix(input logic [63:0] x);
    mix = {x[31:0], x[63:32]} ^ 64'h5400000000000000;
  endfunction

  function automatic logic [6:0] split(input logic [63:0] x);
    logic [6:0] hi;
    logic [56:0] lo;
    {hi, lo} = mix(x);
    split = hi ^ lo[6:0];
  endfunction

  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    d <= {d[62:0], d[63] ^ xs[0] ^ n[3]};
    {r_hi, r_lo} <= mix(d);
    r_hi <= split(d);
    {m[1], m[0]} = d[15:0] ^ {15'b0, xs[1]};
    {m[3], m[2]} <= {d[7:0], d[15:8]};
    {w[1], w[0]} = d[63:0] | {24'b0, xs, 24'b0};
    {v[2], v[1], v[0]} = {d[63:0], d[63:0], d[71:0]} ^ {200'b0, xs[3:0]};
    r_m <= {m[3], m[2], m[1], m[0], m[1], m[0], m[3], m[2]};
    r_w <= w[n[1:0]] + w[0];
    r_v <= v[n[1:0] % 3] ^ v[1];
  end
  initial begin
    repeat (12) begin
      #10 $display("t=%0t n=%0d hi=%b lo=%h m=%b w=%h v=%h", $time, n, r_hi, r_lo, r_m, r_w, r_v);
    end
    $finish;
  end
endmodule
