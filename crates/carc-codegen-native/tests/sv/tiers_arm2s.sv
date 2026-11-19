// lane v10-arm2s: COLD clocked arms in the two-state unit shape. Four enable flops with an async reset (the EH2 shape
// `q <= rst ? 0 : (en ? d : q)`), a wide register with a partial NBA, a counter (a unit reading its own output), and a
// HOT arm writing another field of the same wide variable. X comes and goes through h (a hot register) in the middle of an edge.
module tiers_arm2s;
  reg clk = 0;
  always #5 clk = ~clk;
  reg rst_n = 0;
  reg [7:0] cnt = 0;
  reg [7:0] h = 0;
  reg [7:0] a = 0, b = 0, c = 0, d = 0, e = 0, f = 0;
  reg [99:0] w = 100'd1;
  reg [7:0] k = 0;
  reg [7:0] m = 0;
  wire en_a = cnt[0];
  wire en_b = cnt[1];
  wire [7:0] din = cnt ^ 8'h5a;
  always @(posedge clk) cnt <= cnt + 8'd1;
  always @(posedge clk) h <= (cnt == 8'd9 || cnt == 8'd10 || cnt == 8'd21) ? 8'bx : cnt;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) a <= 8'd0; else if (en_a) a <= din;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) b <= 8'd0; else if (en_b) b <= a + 8'd1;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) c <= 8'd0; else if (en_a & en_b) c <= b ^ din;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) d <= 8'd0; else if (!en_a) d <= c + a;
  // a unit reading its own output
  always @(posedge clk) k <= k + 8'd3;
  // a hold-only flop (the self-mark case): never changes after reset
  always @(posedge clk or negedge rst_n)
    if (!rst_n) m <= 8'd7; else if (cnt == 8'd250) m <= cnt;
  // a wide partial NBA: the cold low half, the hot top half from h
  always @(posedge clk) w[49:0] <= {w[48:0], w[49]} ^ {42'd0, cnt};
  always @(posedge clk) w[99:50] <= {42'd0, h} + {42'd0, cnt};
  // cold arms reading the hot-written variable only after X has left again
  // enable flops written as a mux of the flop's own output (the EH2 `rvdffe` shape: a select that reads q, the idempotent hold)
  wire [7:0] e_nx = en_b ? d : e;
  always @(posedge clk) e <= e_nx;
  wire [7:0] f_nx = (cnt > 8'd30) ? e + k : f;
  always @(posedge clk) f <= f_nx;
  // a hold whose value is also read otherwise (not idempotent: the arm must wake itself)
  reg [7:0] g = 0;
  wire [7:0] g_nx = en_a ? g + 8'd1 : g;
  always @(posedge clk) g <= g_nx;
  // four enable flops with an async reset that only the display reads (direct stores in one arm; the hold select reads the flop itself)
  reg [7:0] q0 = 0, q1 = 0, q2 = 0, q3 = 0;
  always @(posedge clk or negedge rst_n) if (!rst_n) q0 <= 8'd0; else q0 <= (cnt[2:0] == 3'd1) ? cnt : q0;
  always @(posedge clk or negedge rst_n) if (!rst_n) q1 <= 8'd0; else q1 <= (cnt[2:0] == 3'd3) ? cnt + 8'd1 : q1;
  always @(posedge clk or negedge rst_n) if (!rst_n) q2 <= 8'd0; else q2 <= (cnt[3] & cnt[0]) ? ~cnt : q2;
  always @(posedge clk or negedge rst_n) if (!rst_n) q3 <= 8'd0; else q3 <= (cnt[1] & ~cnt[0]) ? h : q3;
  initial begin
    #12 rst_n = 1;
    #40 rst_n = 0;
    #7 rst_n = 1;
    repeat (50) begin
      @(negedge clk);
      $display("%0d h=%b a=%h b=%h c=%h d=%h e=%h f=%h g=%h k=%h m=%h w=%h q=%h %h %h %h", cnt, h, a, b, c, d, e, f, g, k, m, w, q0, q1, q2, q3);
    end
    $finish;
  end
endmodule
