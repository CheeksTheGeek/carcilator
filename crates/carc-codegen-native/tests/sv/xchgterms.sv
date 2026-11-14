// Many change terms (`always @(a or b)` with a non-blocking write: a clocked group, not a comb unit) in one design (lane v9-piton): each is its own trigger source of a dense round
// unless the sparse round is generated. 40 small combinational blocks over 3- and 2-bit inputs that move at different
// rates, some of them driven by values with X and Z bits (a change from X to X is no change; X to 0 is one).
module chg #(parameter K = 0) (input [2:0] a, input [1:0] b, output reg [3:0] y);
  always @(a or b) y <= {1'b0, a} + {2'b0, b} + K;
endmodule

module tb;
  reg clk = 0;
  reg [5:0] cnt = 0;
  reg [2:0] xr = 3'b0x1;
  reg xsel = 0;
  wire [3:0] y [0:39];
  genvar i;
  generate
    for (i = 0; i < 40; i = i + 1) begin : u
      wire [2:0] a = (i % 7 == 0 && xsel) ? xr : (cnt >> (i % 4)) + i;
      wire [1:0] b = (i % 5 == 0) ? 2'd1 : cnt[i % 3 +: 2];
      chg #(.K(i % 3)) c (.a(a), .b(b), .y(y[i]));
    end
  endgenerate
  always @(posedge clk) cnt <= cnt + 1;
  integer k;
  reg [31:0] h;
  task tick; begin #1 clk = 1'b1; #1 clk = 1'b0; end endtask
  initial begin
    repeat (9) tick;
    xsel = 1;
    repeat (4) tick;
    xr = 3'bz00;
    #1;
    repeat (3) tick;
    xsel = 0;
    repeat (11) tick;
    #1;
    h = 0;
    for (k = 0; k < 40; k = k + 1) h = h * 31 + y[k];
    $display("h=%0d y0=%b y7=%b y35=%b", h, y[0], y[7], y[35]);
    $finish;
  end
endmodule
