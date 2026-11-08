// v8-guard: registers that read a free-running counter only under an enable (Chisel's
// `if (en) r <= timer;`) are woken by the counter only while the enable holds. Guarded readers
// (positive, negative, equality and nested guards, a guard that rises at the very edge the counter
// moves, two readers with different guards that may share a dispatch bit) beside unguarded ones
// (a read outside the branch, a read that is also the guard).
module guardwake(input clock, input reset, input [7:0] din, output [127:0] q);
  reg [15:0] timer;
  reg en, en2;
  reg [3:0] sel;
  reg [15:0] g_pos, g_eq, g_nest, g_neg, g_two_a, g_two_b, u_plain, u_mixed, u_self;
  reg [15:0] g_rst, g_else, g_and, g_cw, g_cw2, g_x, g_f, g_q;
  reg fq;   // a genuinely four-state guard: it takes Z
  reg fx;   // a four-state guard: unknown until the first data edge
  reg fg;   // a guard the testbench forces for a while
  wire [15:0] cw = timer ^ {din, din} ^ {sel, 12'h0};   // a combinational data wire
  initial begin
    timer = 16'h0; en = 0; en2 = 0; sel = 0;
    g_pos = 16'h1; g_eq = 16'h2; g_nest = 16'h3; g_neg = 16'h4; g_two_a = 16'h5; g_two_b = 16'h6;
    u_plain = 16'h7; u_mixed = 16'h8; u_self = 16'h9; g_rst = 16'ha; g_else = 16'hb; g_and = 16'hc; g_cw = 16'hd; g_cw2 = 16'he; g_x = 16'hf; g_f = 16'h10; fg = 0; g_q = 16'h11; fq = 0;
  end
  always @(posedge clock) timer <= timer + 16'd1;
  always @(posedge clock) begin
    en <= (din[2:0] == 3'd3) | (din[7:5] == 3'd6);
    en2 <= din[4];
    sel <= din[3:0] ^ din[7:4];
  end
  always @(posedge clock or posedge reset)
    if (reset) g_pos <= 16'h0; else if (en) g_pos <= timer;
  always @(posedge clock) if (sel == 4'd5) g_eq <= timer;
  always @(posedge clock) begin
    if (en) begin
      if (sel == 4'd3) g_nest <= timer;
    end
  end
  always @(posedge clock) if (!en) g_neg <= timer + 16'd1;
  always @(posedge clock) if (en) g_two_a <= timer;
  always @(posedge clock) if (en2) g_two_b <= timer;
  always @(posedge clock) if (en & en2) g_and <= timer ^ 16'h5a5a;
  always @(posedge clock) if (en) g_else <= 16'h1; else g_else <= timer;
  always @(posedge clock) u_plain <= timer ^ {8'h0, din};
  always @(posedge clock) begin
    u_mixed <= timer;
    if (en) u_mixed <= timer + 16'd7;
  end
  always @(posedge clock) if (u_self[3:0] != 4'd4) u_self <= u_self + timer;
  always @(posedge clock) if (din[0] & din[3]) fx <= din[1];
  always @(posedge clock) if (fx) g_x <= timer;
  always @(posedge clock) fq <= din[2] ? 1'bz : din[5];
  always @(posedge clock) if (fq) g_q <= timer ^ 16'h0f0f;
  always @(posedge clock) fg <= din[6];
  always @(posedge clock) if (fg) g_f <= timer ^ 16'h3333;
  always @(posedge clock) if (en) g_cw <= cw;
  always @(posedge clock) if (sel == 4'd2) g_cw2 <= cw + 16'd1;
  always @(posedge clock or posedge reset)
    if (reset) g_rst <= 16'h0; else if (en2) g_rst <= timer;
  assign q = {g_pos ^ g_eq, g_nest ^ g_neg, g_two_a ^ g_two_b, u_plain ^ u_mixed, u_self ^ g_rst, g_else ^ g_and, timer ^ g_cw ^ g_cw2, g_x ^ g_f ^ g_q};
endmodule

module top;
  reg clock = 0;
  always #5 clock = ~clock;
  reg [7:0] din = 0;
  reg reset = 0;
  wire [127:0] q;
  reg [15:0] n = 0;
  reg [31:0] acc = 0;
  guardwake u(.clock(clock), .reset(reset), .din(din), .q(q));
  always @(posedge clock) begin
    n <= n + 1;
    din <= (n % 7 == 0) ? 8'd3 : (n % 5 == 0) ? 8'hc3 : (n % 3 == 0) ? n[7:0] * 8'd13 : (n % 11 == 0) ? 8'h35 : din;
    reset <= (n == 16'd120);
    if (n == 16'd600) begin
      $display("acc=%0d", acc);
      $finish;
    end
  end
  initial begin
    #2105 force u.fg = 1'b1;
    #1500 release u.fg;
    #400 force u.fg = 1'b0;
    #700 release u.fg;
  end
  always @(negedge clock) acc <= acc * 31 + q[127:96] + q[95:64] * 3 + q[63:32] * 5 + q[31:0];
endmodule
