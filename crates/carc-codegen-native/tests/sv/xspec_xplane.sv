// lane v9-xplane: five instances of one module whose comb units store a part of, and select a part from, a 192-bit variable
// that is only partly written (the rest stays X for ever), at a different offset each: the shared bodies take the offsets from a
// table, so the part selects and stores are run-time offsets of a split wide variable (aligned, straddling a limb, near the end
// of the variable where the 8-byte window is clamped, and one that is X in its whole range).
module lane #(parameter int OFF = 0, parameter int RD = 0) (
    input logic [4:0] a,
    input logic [4:0] b,
    input logic s,
    output logic [4:0] y,
    output logic [4:0] z
);
  logic [191:0] vec, vec2;
  always_comb begin
    vec[OFF +: 5] = a | b;
    vec[OFF+5 +: 2] = a[1:0] & b[1:0];
  end
  assign y = vec[OFF +: 5] ^ {5{s}};
  always_comb vec2[OFF +: 4] = a[3:0] ^ b[3:0];
  assign z = vec[RD +: 5] ^ vec2[(RD + 2) % 188 +: 5];
endmodule

module top;
  logic [4:0] a = 0, b = 0;
  logic s = 0;
  logic [4:0] y0, y1, y2, y3, y4, z0, z1, z2, z3, z4;
  lane #(0, 7) l0 (a, b, s, y0, z0);
  lane #(3, 10) l1 (a, b, s, y1, z1);
  lane #(61, 63) l2 (a, b, s, y2, z2);
  lane #(130, 130) l3 (a, b, s, y3, z3);
  lane #(185, 100) l4 (a, b, s, y4, z4);
  task automatic show(input int n);
    $display("n=%0d y=%h %h %h %h %h z=%h %h %h %h %h", n, y0, y1, y2, y3, y4, z0, z1, z2, z3, z4);
  endtask
  integer i;
  initial begin
    #1 show(0);
    for (i = 0; i < 40; i = i + 1) begin
      a = i[4:0] * 5'd3;
      b = i[4:0] ^ 5'h15;
      s = i[0];
      #1 show(1 + i);
    end
    a = 5'bx0x01;
    b = 5'b0z101;
    #1 show(50);
    a = 5'b11111;
    b = 5'bxxxxx;
    #1 show(51);
    a = 5'b00000;
    #1 show(52);
    for (i = 0; i < 10; i = i + 1) begin
      a = i[4:0];
      b = 5'd1;
      #1 show(60 + i);
    end
  end
endmodule
