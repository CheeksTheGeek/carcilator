// lane v10-carm: tier S, a COLD clocked arm next to a HOT arm that writes the same variable. `w` (wide, 100 bits) is written in two bit ranges by two
// always_ff blocks: the cold block shifts its low half, the hot block (it reads the hot h) writes its top half from h. `x` (narrow) is assigned by the hot arm
// in one branch and by a cold arm in the other. Several cold narrow and wide registers around them exercise the value-only shadow initialisation of cold
// targets (their unknown-plane copies are dropped from the flag blocks that also hold a hot target). X appears and leaves again through h.
module tiers_carm;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  reg [7:0] h = 0;
  reg [7:0] p = 0, q = 0, r = 0, x = 0, y = 0;
  reg [99:0] w = 100'd1;
  reg [99:0] z = 100'd2;
  always @(posedge clk) cnt <= cnt + 8'd1;
  always @(posedge clk) h <= (cnt == 8'd4 || cnt == 8'd5 || cnt == 8'd17) ? 8'bx : cnt;
  // cold: the low half of w, and a few registers
  always @(posedge clk) begin
    w[49:0] <= {w[48:0], w[49]} ^ {42'd0, cnt};
    p <= cnt + 8'd3;
    q <= p ^ cnt;
    z <= {z[98:0], z[99]};
  end
  // hot: the top half of w from h, and x
  always @(posedge clk) begin
    w[99:50] <= {42'd0, h} + {42'd0, cnt};
    if (cnt[0]) x <= h + 8'd1;
  end
  // cold again: the other branch of x, and registers that read the hot-written ones
  always @(posedge clk) begin
    if (!cnt[0]) x <= q;
    r <= x ^ q;
    y <= r + p;
  end
  wire [7:0] u = p ^ q ^ r;
  initial begin
    repeat (40) begin
      @(negedge clk);
      $display("%0d h=%b p=%b q=%b r=%b x=%b y=%b u=%b w=%h z=%h", cnt, h, p, q, r, x, y, u, w, z);
    end
    $finish;
  end
endmodule
