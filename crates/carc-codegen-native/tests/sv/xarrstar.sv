// `@*` / `always_comb` over a whole unpacked array read through an index (lane v9-xconst). LRM 9.4.2.2: the implicit
// event control is sensitive to the expressions read (`t[ri]` and `ri`), not to the whole array: a store to another
// element with `ri` unchanged, or a store of the value an element already holds, must not run the block.
// Native used to run it on every element store (1002 runs where the interpreter gives 501).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [7:0]  t8 [0:7];
  logic [63:0] t64 [0:7];
  bit [31:0]   t32 [0:7];
  logic [7:0]  p8 [0:3];
  logic [7:0][7:0] pk;
  reg [2:0] ri = 0;
  reg [2:0] wi = 1;
  integer n8 = 0, n64 = 0, n32 = 0, nc = 0, npk = 0, ncomb = 0, nsame = 0;
  reg [7:0] r8, rc, rpk, rsame, rcomb;
  reg [63:0] r64;
  reg [31:0] r32;
  integer i;
  // the same reads in event-driven processes (a system call keeps them on the event kernel)
  integer nd8 = 0, nd64 = 0, ndc = 0, ndsame = 0, ndpk = 0;
  reg [7:0] d8, dc, dsame, dpk;
  reg [63:0] d64;
  initial begin
    for (i = 0; i < 8; i = i + 1) begin t8[i] = 0; t64[i] = 0; t32[i] = 0; pk[i] = 0; end
    for (i = 0; i < 4; i = i + 1) p8[i] = 0;
  end
  // element store to wi (never the one read through ri, except when the counters meet) and a store of the held value
  always @(posedge clk) begin
    t8[wi]  <= t8[wi] + 8'd1;
    t64[wi] <= t64[wi] + 64'd1;
    t32[wi] <= t32[wi] + 32'd1;
    pk[wi]  <= pk[wi] + 8'd1;
    p8[wi[1:0]] <= p8[wi[1:0]];       // the held value
    wi <= (wi == 7) ? 3'd1 : wi + 3'd1;
  end
  // ri moves slowly: every 4th clock
  reg [1:0] div = 0;
  always @(posedge clk) begin div <= div + 2'd1; if (div == 3) ri <= ri + 3'd1; end
  always @* begin r8 = t8[ri]; n8 = n8 + 1; end
  always @* begin r64 = t64[ri]; n64 = n64 + 1; end
  always @* begin r32 = t32[ri]; n32 = n32 + 1; end
  always @* begin rc = t8[3]; nc = nc + 1; end              // constant index
  always @* begin rpk = pk[ri]; npk = npk + 1; end          // element of a packed array
  always @* begin rsame = p8[ri[1:0]]; nsame = nsame + 1; end // stores only of the held value
  always @* begin d8 = t8[ri]; nd8 = nd8 + 1; if (nd8 < 0) $display("never"); end
  always @* begin d64 = t64[ri]; nd64 = nd64 + 1; if (nd64 < 0) $display("never"); end
  always @* begin dc = t8[3]; ndc = ndc + 1; if (ndc < 0) $display("never"); end
  always @* begin dpk = pk[ri]; ndpk = ndpk + 1; if (ndpk < 0) $display("never"); end
  always @* begin dsame = p8[ri[1:0]]; ndsame = ndsame + 1; if (ndsame < 0) $display("never"); end
  always_comb begin ncomb = ncomb + 1; rcomb = t8[ri] ^ 8'h0; end
  initial begin
    #1000;
    $display("runs %0d %0d %0d %0d %0d %0d %0d", n8, n64, n32, nc, npk, nsame, ncomb);
    $display("dyn %0d %0d %0d %0d %0d", nd8, nd64, ndc, ndpk, ndsame);
    $display("vals %0d %0d %0d %0d %0d %0d %0d", r8, r64, r32, rc, rpk, rsame, rcomb);
    $finish;
  end
endmodule
