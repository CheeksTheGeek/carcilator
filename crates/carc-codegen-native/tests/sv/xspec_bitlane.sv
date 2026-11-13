// Bit lanes and wire folding on four-state values (lane v9-dcfast). BlackParrot's selectors are generate loops of one-bit continuous
// assignments (`bsg_mux_one_hot`: a gather wire per bit, reduced with `|`). Two-state builds merge the lanes into word operations
// (`bitlane.rs`); the four-state default kept every one-bit process (55 000 of them in BlackParrot against 17 000). The merged
// word must do per bit exactly what the lanes did on both planes: & | ^ ~ are the LRM 11.4.8 tables, `c ? a : b` with a one-bit
// condition is 11.4.11 (an X condition merges the two operands bit by bit: equal bits stay, the others turn X), a reduction over a
// concatenation is the OR/AND/XOR of the reductions of its parts (11.4.9), and a select of constant position copies the unknown and
// high-impedance bits with the value (11.5.1).
// The data `a`, `b` hold X and Z in some phases of the run and the condition `c` is X in some: the values printed carry them.
// A `tri0` net reads 0 where its single driver gives z (LRM 6.6.5): a fold of it into its reader like a plain `wire` would print z or x
// (its drivers are not plain assignments today, so the pass does not reach it; the reducer keeps it so that a change that does is caught).
// `x6` carries a constant with an unknown bit (11.4.8: `a | 1'bx` is 1 or x): such lanes are not merged.
module top;
  reg clk = 0;
  reg [127:0] a = 128'h0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
  reg [127:0] b = 128'hfedcba9876543210_0123456789abcdef;
  reg c = 1;
  reg [3:0] sel = 4'b0001;
  wire [99:0] x1, x2, x3, x4, x5, x6;
  wire [3:0][31:0] dm;
  wire [31:0] o;
  wire gz;
  tri0 [7:0] t;
  wire [7:0] tw;
  for (genvar i = 0; i < 100; i++) begin : g
    assign x1[i] = a[i] ^ b[i + 3];
    assign x2[i] = ~(a[i + 1] & b[i]);
    assign x3[i] = c ? a[i] : b[i + 7];
    assign x4[i] = a[i] | c;
    assign x5[i] = x1[i] ^ x4[i];
    assign x6[i] = a[i + 20] | 1'bx;   // a constant with an unknown bit: not a lane (the merged word would lose it)
  end
  // the one-hot multiplexer shape: masked words, a gather wire per bit, a reduction per gather
  for (genvar j = 0; j < 4; j++) begin : m
    assign dm[j] = a[32*j +: 32] & {32{sel[j]}};
  end
  for (genvar i = 0; i < 32; i++) begin : r
    wire [3:0] gather;
    for (genvar j = 0; j < 4; j++) begin : r2
      assign gather[j] = dm[j][i];
    end
    assign o[i] = |gather;
  end
  // a wire driven by one-bit pieces, one of them constant z, read once through a reduction
  wire [3:0] zz;
  assign zz[0] = 1'bz;
  assign zz[1] = a[5];
  assign zz[2] = b[6];
  assign zz[3] = 1'b1;
  assign gz = &zz;
  // tri0 net: its z bits read 0
  assign t[0] = 1'bz;
  assign t[1] = a[9];
  assign t[2] = 1'bz;
  assign t[3] = b[9];
  assign t[4] = a[10];
  assign t[5] = 1'bz;
  assign t[6] = b[11];
  assign t[7] = 1'b1;
  assign tw = t ^ {a[7:0]};
  reg [15:0] n = 0;
  reg [31:0] lf = 32'h9e37_79b9;
  reg [255:0] acc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 16'd1;
    lf <= {lf[30:0], lf[31] ^ lf[21] ^ lf[1] ^ lf[0]};
    sel <= {sel[2:0], sel[3] ^ lf[4]};
    a <= {a[126:0], a[127] ^ a[5] ^ b[9]} ^ {96'b0, lf};
    b <= {b[0], b[127:1]} ^ {120'b0, lf[7:0]};
    // four phases of 64 cycles: all known; X and Z bits in the data; all known; X condition
    case (n[7:6])
      2'd1: begin
        a[70] <= 1'bx;
        a[9] <= 1'bz;
        b[3] <= 1'bx;
        b[11] <= 1'bz;
        c <= ~c ^ lf[3];
      end
      2'd3: c <= 1'bx;
      default: c <= ~c ^ lf[3];
    endcase
    acc <= {acc[254:0], acc[255]} ^ {156'b0, x1} ^ {156'b0, x2} ^ {156'b0, x3} ^ {156'b0, x4} ^ {156'b0, x5} ^ {156'b0, x6} ^ {224'b0, o} ^ {255'b0, gz} ^ {248'b0, tw};
  end
  parameter BLOCKS = 12;
  initial begin
    repeat (BLOCKS) begin
      repeat (31) @(posedge clk);
      #1 $display("n=%0d x1=%b x2=%b x3=%b x4=%b x5=%b x6=%b o=%b gz=%b t=%b tw=%b acc=%b", n, x1, x2, x3, x4, x5, x6, o, gz, t, tw, acc);
    end
    $finish;
  end
endmodule
