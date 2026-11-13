// A four-state wire wider than the native planes (128 bits) is not folded into its reader (lane v9-vortex). Folded, the reader of
// Vortex's FPU (a variable-position select of a concatenation of four 600-bit pieces) became a unit over heap `BitVec`s and cost 15 %
// of the run's instructions; kept as a wire, its parts are plane stores. The values are the same either way (LRM 11.5.1: a select
// copies the unknown and high-impedance bits with the value; 11.5.1 an X select position reads X): the data holds X and Z in some
// phases and the select position is X in one.
module top;
  reg clk = 0;
  reg [255:0] src = 256'h0123456789abcdef_fedcba9876543210_0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
  reg [255:0] oth = 256'hdeadbeefcafef00d_0badc0de12345678_a5a5a5a55a5a5a5a_ffff0000ffff0000;
  reg [7:0] pos = 0;
  wire [255:0] w;
  wire [63:0] o;
  assign w[0 +: 64] = src[0 +: 64];
  assign w[64 +: 64] = src[128 +: 64];
  assign w[128 +: 64] = oth[128 +: 64];
  assign w[192 +: 64] = {src[0 +: 32], oth[224 +: 32]};
  assign o = w[pos +: 64];
  reg [15:0] n = 0;
  reg [31:0] lf = 32'h9e37_79b9;
  reg [63:0] acc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 16'd1;
    lf <= {lf[30:0], lf[31] ^ lf[21] ^ lf[1] ^ lf[0]};
    src <= {src[254:0], src[255] ^ src[5] ^ oth[9]} ^ {224'b0, lf};
    oth <= {oth[0], oth[255:1]} ^ {248'b0, lf[7:0]};
    pos <= lf[7:0] % 8'd190;
    case (n[7:6])
      2'd1: begin
        src[70] <= 1'bx;
        src[150] <= 1'bz;
        oth[3] <= 1'bx;
      end
      2'd3: pos <= 8'bx0000001;
      default: ;
    endcase
    acc <= {acc[62:0], acc[63]} ^ o;
  end
  parameter BLOCKS = 12;
  initial begin
    repeat (BLOCKS) begin
      repeat (31) @(posedge clk);
      #1 $display("n=%0d o=%b acc=%b", n, o, acc);
    end
    $finish;
  end
endmodule
