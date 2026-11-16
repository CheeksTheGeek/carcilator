// lane v9-bp1: four instances of one module whose comb units read a RAM that is only partly written (so the array's X-present bit
// stays set and the readers take their four-state bodies, which count their entries and rescan the array now and then: `xat`).
// The instances' bodies are one shared function, and the entry tick of each unit is made by the unit's wrapper. One unit reads the
// RAM twice (one tick, not two); the RAM of the last instance becomes known (the rescan clears its bit).
module lane #(parameter int K = 1, parameter int FILL = 0) (
    input logic clk,
    input logic [2:0] wa,
    input logic [2:0] ra,
    input logic [2:0] rb,
    input logic [7:0] d,
    input logic we,
    output logic [7:0] y,
    output logic [7:0] y2
);
  logic [7:0] mem[0:7];
  logic [7:0] r;
  always_ff @(posedge clk) begin
    if (we) mem[wa] <= d + K[7:0];
    r <= mem[ra] ^ d;
  end
  assign y = mem[ra] + r;
  assign y2 = mem[ra] ^ mem[rb];
  integer i;
  initial if (FILL) for (i = 0; i < 8; i = i + 1) mem[i] = i[7:0] * 8'd3;
endmodule

module top;
  logic clk = 0;
  logic [2:0] wa = 0, ra = 0, rb = 0;
  logic [7:0] d = 0;
  logic we = 0;
  logic [7:0] y0, y1, y2, y3, z0, z1, z2, z3;
  lane #(1, 0) l0 (clk, wa, ra, rb, d, we, y0, z0);
  lane #(3, 0) l1 (clk, wa, ra, rb, d, we, y1, z1);
  lane #(5, 0) l2 (clk, wa, ra, rb, d, we, y2, z2);
  lane #(7, 1) l3 (clk, wa, ra, rb, d, we, y3, z3);
  always #5 clk = ~clk;
  task automatic show(input int n);
    $display("n=%0d y=%h %h %h %h z=%h %h %h %h", n, y0, y1, y2, y3, z0, z1, z2, z3);
  endtask
  integer i;
  initial begin
    #2 show(0);
    // read unwritten words: X in the instances 0..2, known in 3
    for (i = 0; i < 8; i = i + 1) begin
      ra = i[2:0];
      rb = (i + 3) % 8;
      #10 show(1 + i);
    end
    // write every word of every instance, then read: the arrays become known
    we = 1;
    for (i = 0; i < 8; i = i + 1) begin
      wa = i[2:0];
      d = 8'h10 + i[7:0];
      #10;
    end
    we = 0;
    for (i = 0; i < 40; i = i + 1) begin
      ra = i[2:0];
      rb = (i * 5) % 8;
      #10;
    end
    show(20);
    // X again into one word
    we = 1;
    wa = 3;
    d = 8'hxx;
    #10 we = 0;
    ra = 3;
    rb = 4;
    #10 show(21);
    ra = 2;
    #10 show(22);
    $finish;
  end
endmodule
