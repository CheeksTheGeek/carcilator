// Branching clocked units whose non-blocking targets are stored in place (lane v9-e902): a read of the target that no
// store of the same unit can reach (the hold arm of a flop with enable) sees the old value, as it does against a shadow;
// a read that follows a store on some path keeps the shadow. LRM 4.9.4 / 10.4.2: every right-hand side of the time
// step is evaluated before any non-blocking update lands. And `casez`/`casex` decoders: a pattern with `?` is a
// wildcard (LRM 12.5.1/12.5.2), with a known selector the unit takes its fast body; an X selector bit does not match
// a pattern bit that is not a wildcard (LRM 12.5.1 for `casez`: only z/? are wildcards), the four-state body decides.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] n = 0;
  always @(posedge clk) n <= n + 4'd1;
  reg rst = 1;
  initial begin
    #12 rst = 0;
  end

  // (a) reset / enable / hold: the hold arm reads the target before any store of its path
  reg [7:0] a;
  wire [7:0] d = (n == 4'd6) ? 8'hx3 : {4'd0, n};
  wire en = n[0] | (n == 4'd8);
  always @(posedge clk) begin
    if (rst) a <= 8'd0;
    else if (en) a <= d;
    else a <= a;
  end

  // (b) an enable with the hold arm written as a read-modify of the target
  reg [3:0] b;
  always @(posedge clk) begin
    if (rst) b <= 4'd0;
    else if (n[1]) b <= b + 4'd1;
  end

  // (c) a read after a store on a path: the old value of `p` (shadow), the in-place form would read the new one
  reg [7:0] p, r;
  always @(posedge clk) begin
    if (n[0]) p <= {4'd0, n};
    else p <= 8'hf0 | n;
    r <= p;
  end

  // (d) a store on one path only, a read in the join block: the join is reached after the store
  reg [3:0] u, v;
  always @(posedge clk) begin
    if (n[2]) u <= n;
    v <= u;
  end

  // (e) a read in a block no store reaches, a store in the other arm
  reg [3:0] w, x;
  always @(posedge clk) begin
    if (n[3]) begin
      w <= n;
    end else begin
      x <= w;
    end
  end

  // (f) decoders: `casez` with `?` wildcards, `casex`, a plain `case` with an X item
  reg [3:0] sel;
  always @(posedge clk) sel <= (n == 4'd9) ? 4'b1x01 : (n == 4'd10) ? 4'b0z10 : n;
  reg [2:0] yz, yx, yc;
  always @* begin
    casez (sel)
      4'b1???: yz = 3'd1;
      4'b01??: yz = 3'd2;
      4'b001?: yz = 3'd3;
      4'b0001: yz = 3'd4;
      4'bz000: yz = 3'd5;
      default: yz = 3'd0;
    endcase
    casex (sel)
      4'b1x0x: yx = 3'd1;
      4'b0x1?: yx = 3'd2;
      4'bxx01: yx = 3'd3;
      default: yx = 3'd7;
    endcase
    case (sel)
      4'b0101: yc = 3'd1;
      4'b01x1: yc = 3'd2;
      4'b1zzz: yc = 3'd3;
      default: yc = 3'd4;
    endcase
  end

  initial begin
    repeat (20) begin
      @(negedge clk);
      $display("t=%0t n=%0d a=%b b=%b p=%b r=%b u=%b v=%b w=%b x=%b sel=%b yz=%b yx=%b yc=%b", $time, n, a, b, p, r, u,
               v, w, x, sel, yz, yx, yc);
    end
    $finish;
  end
endmodule
