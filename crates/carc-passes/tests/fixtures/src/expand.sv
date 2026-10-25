module expand(input logic clk, input logic [127:0] a, input logic [127:0] b,
              input logic [199:0] w200, input logic [6:0] vi, input logic [31:0] n32,
              input logic [47:0] q48, input logic [3:0] nib, input logic bit1,
              output logic [127:0] o1, output logic [127:0] o2, output logic [63:0] o3,
              output logic [31:0] o4, output logic [199:0] o5, output logic [95:0] o6,
              output logic [15:0] o7, output logic [3:0] o8, output logic o9,
              output logic [127:0] o10, output logic [63:0] o11);
  logic [127:0] t;
  logic [31:0] m;
  logic [63:0] qd;
  always_ff @(posedge clk) begin
    o1 <= a & b;
    o2 <= ~a | b;
    o3 <= {n32, n32};
    o4 <= a[95:64] ^ b[31:0];                  // aligned sel from wide
    o5 <= {w200[150:0], nib, 45'h0};           // concat wide
    o6 <= a[100:5];                            // unaligned const sel
    o7 <= a[vi +: 16];                         // var sel from wide
    o3 <= w200[vi +: 64];                      // quad from wide var
    o8 <= {2{nib}};                            // replicate narrow
    o10 <= {4{n32}};                           // replicate wide
    o9 <= (a == b) ^ (w200 != 200'h0) ^ (&a) ^ (|b) ^ (^a);
    o11 <= {q48, 16'h1234} >> 3;
    m[7:0] <= n32[7:0];                        // narrow assign to const sel
    m[vi[4:0] +: 4] <= nib;                    // narrow assign to var sel
    t = a;
    t[vi] = bit1;                              // wide one bit var assign
    t[70:60] = nib;                            // wide const sel assign
    o2 <= t;
    qd = {32'h0, n32};
    o11 <= qd << 4;
    o1 <= a << 64;
    o10 <= b >> 32;
    o5 <= {72'h0, a};                          // extend
    o6 <= bit1 ? a[95:0] : b[95:0];
    o7 <= ~{14'h0, nib[1:0]};
  end
endmodule
