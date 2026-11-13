// Plane-closed units in the guarded slow sequence (lane v9-bp4s). BlackParrot's X cones are bit plumbing: a generate loop that
// copies, reverses and mixes the bits of a vector one unit per bit (`bsg_encode_one_hot`, `bsg_mux_one_hot`, struct field copies).
// The vector `d` holds X in bit 63 and Z in bits 3:2 in some phases of the run and is known in the others, so the clusters that read it
// take their guarded slow sequence in those phases, while the known bits change every cycle (they wake the clusters). Selects, concatenations, replications,
// bitwise operators and reductions copy or combine the unknown and the high-impedance bits exactly as the operator tables say
// (LRM 11.4); the values printed must equal the interpreter's with X and Z in them.
module plumb (
    input [63:0] d,
    input [31:0] e,
    output [63:0] y,
    output [31:0] z,
    output hit,
    output [7:0] rv
);
  wire [63:0] r;
  wire [63:0] s1;
  genvar i;
  for (i = 0; i < 64; i = i + 1) begin : g
    assign r[i] = d[63-i];
    assign s1[i] = r[i] ^ e[(i*5)%32];
  end
  wire [63:0] a1 = s1 & {e, e};
  wire [63:0] o1 = r | {d[31:0], d[63:32]};
  assign y = ~(a1 ^ o1);
  wire [7:0] pk = {a1[63], o1[0], r[7:6], {2{e[3]}}, s1[1:0]};
  assign z = {pk, pk, pk, pk} & e;
  assign hit = |y[40:32];
  assign rv = {^r[15:8], &s1[7:0], |o1[7:0], ~^a1[7:0], y[3:0]};
endmodule

module tb;
  reg clk = 0;
  reg [63:0] d;
  reg [31:0] e = 32'h1234_5678;
  reg [31:0] lf = 32'h9e37_79b9;
  reg [15:0] n = 0;
  wire [63:0] y;
  wire [31:0] z;
  wire hit;
  wire [7:0] rv;
  reg [31:0] acc = 0;
  reg [63:0] racc = 0;
  plumb p (.d(d), .e(e), .y(y), .z(z), .hit(hit), .rv(rv));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 16'd1;
    lf <= {lf[30:0], lf[31] ^ lf[21] ^ lf[1] ^ lf[0]};
    e <= lf;
    // four phases of 128 cycles: all known; X in bit 63 and Z in bits 3:2; all known again; X in bit 63 only. The known bits move
    // every cycle, so the clusters that read `d` run in every phase and the X-present bits of the wires between them must follow.
    case (n[8:7])
      2'd1: d <= {1'bx, lf[30:0], lf[27:0], 2'bzz, lf[1:0]};
      2'd3: d <= {1'bx, lf[30:0], lf[27:0], lf[3:2], lf[1:0]};
      default: d <= {lf[0], lf[30:0], lf[27:0], lf[3:2], lf[1:0]};
    endcase
    acc <= acc ^ y[31:0] ^ z;
    racc <= {racc[62:0], hit} ^ {56'd0, rv};
  end
  parameter BLOCKS = 30;
  initial begin
    repeat (BLOCKS) begin
      repeat (97) @(posedge clk);
      #1 $display("n=%0d d=%b y=%b z=%b hit=%b rv=%b acc=%b racc=%b", n, d, y, z, hit, rv, acc, racc);
    end
    $finish;
  end
endmodule
