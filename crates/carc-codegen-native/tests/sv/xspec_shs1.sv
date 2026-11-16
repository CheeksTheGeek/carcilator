// lane v9-shs1: five instances of one module fill a 192-bit variable completely with three 64-bit part stores, at offsets that differ per
// instance (a shared body takes them from a table: run-time offsets). The X-present bit of the variable follows the unknown plane: it goes
// up when a store brings an unknown bit, comes down only when the last unknown bit is overwritten, and a known store over known bits while
// another part is unknown changes neither the plane nor the bit (the epilogue skips the rescan then).
module lane #(parameter int P0 = 0, parameter int P1 = 64, parameter int P2 = 128) (
    input logic [63:0] a,
    input logic [63:0] b,
    input logic [63:0] c,
    output logic [63:0] y,
    output logic [7:0] z
);
  logic [191:0] vec;
  always_comb begin
    vec[P0 +: 64] = a;
    vec[P1 +: 64] = b;
    vec[P2 +: 64] = c;
  end
  assign y = vec[P0 +: 64] ^ vec[P1 +: 64] ^ vec[P2 +: 64];
  assign z = vec[P1+3 +: 8];
endmodule

module top;
  logic [63:0] a = 0, b = 0, c = 0;
  logic [63:0] y0, y1, y2, y3, y4;
  logic [7:0] z0, z1, z2, z3, z4;
  lane #(0, 64, 128) l0 (a, b, c, y0, z0);
  lane #(64, 0, 128) l1 (a, b, c, y1, z1);
  lane #(128, 64, 0) l2 (a, b, c, y2, z2);
  lane #(0, 128, 64) l3 (a, b, c, y3, z3);
  lane #(64, 128, 0) l4 (a, b, c, y4, z4);
  task automatic show(input int n);
    $display("n=%0d y=%h %h %h %h %h z=%h %h %h %h %h", n, y0, y1, y2, y3, y4, z0, z1, z2, z3, z4);
  endtask
  function automatic logic [63:0] pick(input int k, input int i);
    case (k % 6)
      0: pick = 64'h0123_4567_89ab_cdef * (i + 1);
      1: pick = 64'hxxxx_xxxx_xxxx_xxxx;
      2: pick = 64'hffff_0000_ffff_0000 ^ i;
      3: pick = 64'h0000_00x0_0000_000z;
      4: pick = ~(64'h1 << (i % 64));
      default: pick = 64'hzzzz_zzzz_0000_0000;
    endcase
  endfunction
  integer i;
  initial begin
    #1 show(0);
    // every combination of known and unknown values of the three inputs, in an order that holds each pattern for a few steps
    for (i = 0; i < 216; i = i + 1) begin
      a = pick(i / 36, i);
      b = pick(i / 6, i + 1);
      c = pick(i, i + 2);
      #1 show(1 + i);
    end
    // known over known while one part stays unknown, then the last unknown part cleared
    c = 64'hx;
    for (i = 0; i < 20; i = i + 1) begin
      a = 64'h1111 * i;
      b = 64'h2222 + i;
      #1 show(300 + i);
    end
    c = 64'h5;
    #1 show(400);
    a = 64'hx;
    #1 show(401);
    a = 64'h6;
    #1 show(402);
  end
endmodule
