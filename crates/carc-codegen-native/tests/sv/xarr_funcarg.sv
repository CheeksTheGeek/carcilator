// A function with an unpacked array argument of four-state elements (aes_mvm): a constant table
// (package parameter), a module array and a local array as actual arguments, X in one element.
package tbl_pkg;
  localparam logic [7:0] SBOX [8] = '{8'h63, 8'h7c, 8'h77, 8'h7b, 8'hf2, 8'h6b, 8'h6f, 8'hc5};
  function automatic logic [7:0] lookup(logic [7:0] t [8], logic [2:0] i);
    return t[i] ^ 8'h0f;
  endfunction
  function automatic logic [7:0] sum(logic [7:0] t [8]);
    logic [7:0] s = 0;
    for (int k = 0; k < 8; k++) s = s + t[k];
    return s;
  endfunction
endpackage
module tb;
  import tbl_pkg::*;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 8'h01;
  logic [7:0] mem [8];
  wire [7:0] a = lookup(SBOX, cnt[2:0]);
  wire [7:0] b = lookup(mem, cnt[2:0]);
  wire [7:0] c = sum(mem);
  logic [7:0] d;
  always_comb begin
    logic [7:0] loc [8];
    for (int k = 0; k < 8; k++) loc[k] = cnt + k;
    loc[5] = 8'bx;
    d = lookup(loc, cnt[2:0]);
  end
  logic [7:0] r1, r2, r3, r4;
  always @(posedge clk) begin
    cnt <= cnt + 8'd5;
    if (cnt > 20) for (int k = 0; k < 7; k++) mem[k] <= cnt + k;   // mem[7] stays X
    r1 <= a; r2 <= b; r3 <= c; r4 <= d;
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t %b %b %b %b", $time, r1, r2, r3, r4);
    end
    $finish;
  end
endmodule
