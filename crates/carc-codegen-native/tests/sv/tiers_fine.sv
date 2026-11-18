// lane v10-fine: bit-range guards of the plane units of hot clusters. `bus` is hot (its data field is X at some cycles) but
// the units that read only its valid field must run their two-state body when those bits are known, and the plane body the
// moment one of them is X; `w` is written in two halves by two units (the known half while the other half is X).
module tiers_fine;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  wire dx = (cnt >= 8'd5 && cnt <= 8'd8) || cnt == 8'd20;
  wire vx = cnt == 8'd13 || cnt == 8'd14;
  wire [9:0] d = dx ? 10'bx : {cnt[7:0], 2'b01};
  wire [1:0] vv0 = vx ? 2'bx1 : cnt[1:0];
  wire [11:0] bus = {vv0, d};
  // readers of the valid field only, of the data field only, of both, and of a bit in the middle
  wire vld = bus[11] & bus[10];
  wire [1:0] vv = bus[11:10];
  wire [9:0] dp = bus[9:0] + 10'd1;
  wire lo = bus[0] ^ bus[1];
  wire mix = (bus[11:10] == 2'b11) ? bus[5] : 1'b0;
  wire [11:0] all1 = bus | 12'h001;
  // a variable written in two halves by two units
  wire [11:0] w;
  assign w[11:10] = cnt[1:0];
  assign w[9:0] = d;
  wire wv = w[11] ^ w[10];
  wire [3:0] wd = w[7:4];
  // a table with X and known elements
  reg [7:0] tbl [0:3];
  always @(posedge clk) begin
    tbl[cnt[1:0]] <= (cnt[3:2] == 2'b01) ? 8'bx : cnt;
  end
  wire [7:0] te = tbl[cnt[3:2]];
  wire t0 = te[0] & 1'b1;
  initial begin
    repeat (40) begin
      @(negedge clk);
      $display("%0d bus=%b vld=%b vv=%b dp=%b lo=%b mix=%b all1=%b w=%b wv=%b wd=%b te=%b t0=%b", cnt, bus, vld, vv, dp, lo, mix, all1, w, wv, wd, te, t0);
    end
    $finish;
  end
endmodule
